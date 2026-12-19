//! Runs `cargo xtask deny` on the workspace and on fixtures that break the
//! dependency policy in `deny.toml`.
//!
//! Every run gets a new directory of its own under the system temporary
//! directory, so runs that overlap, in one test process or in several, never
//! share or delete each other's inputs. A fixture run copies
//! `tests/deny-fixtures` there and runs cargo-deny on its copy, and the
//! workspace run copies the workspace there.
//!
//! Cargo and cargo-deny read `.cargo/config.toml` in every directory above the
//! one they run in, and the deepest file's value for a key wins. On Windows the
//! temporary directory sits in the user's profile, whose `.cargo/config.toml`
//! is the default Cargo home's configuration, so a file above the run is
//! common there, and it often points crates.io at a mirror. Each run's
//! directory therefore holds a `.cargo/config.toml` of its own that sets
//! crates.io's source, which overrides that setting in every file above it. A
//! file above the run can still change what Cargo resolves through keys that
//! no file can unset, so a test fails with a message naming the file if one
//! sets them. The tests also remove `CARGO_REGISTRIES_CRATES_IO_PROTOCOL`,
//! which chooses the crates.io index.
//!
//! Each run's Cargo home holds a Git repository built from
//! `tests/deny-fixtures/advisory-db` in place of the advisory database that
//! `cargo deny fetch` downloads. Its advisories are byte-for-byte copies of
//! the same files in `rustsec/advisory-db` at commit
//! `9af89d8dc6de67777f9d58b78106c8add835ea2b`, including the trailing
//! whitespace that `git diff --check` reports.
//!
//! A fixture's Cargo home also holds crates.io index entries for the stub
//! crates in `tests/deny-fixtures/vendor`. The workspace's Cargo home holds a
//! copy of every crate in the workspace's `Cargo.lock`, made by `cargo vendor`
//! from the crates already downloaded, and an index entry for each. No test
//! reads the advisory database in the contributor's Cargo home. Running
//! `cargo xtask deny` checks the workspace against that database.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use toml::{Table, Value};

/// Where cargo-deny looks for the advisory database inside a Cargo home. The
/// directory name ends with a hash of the database URL.
const ADVISORY_DATABASE: [&str; 2] = ["advisory-dbs", "advisory-db-3157b0e258782691"];

/// Where cargo-deny reads the crates.io index inside a Cargo home: the cache of
/// the index that [`RUN_CONFIG`] replaces crates.io with. The directory name
/// ends with a hash of the index URL.
const CRATES_IO_INDEX: &str = "registry/index/crates-io.example.invalid-401a7b0dcb733f01/.cache";

/// The source `Cargo.lock` records for a crate from crates.io.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// The crates.io releases that the stub crates stand in for, and whether each
/// release is yanked.
const RELEASES: [(&str, &str, bool); 18] = [
    ("ansi_term", "0.12.1", false),
    ("atty", "0.2.14", false),
    ("duplicate-dependency", "1.0.0", false),
    ("duplicate-dependency", "2.0.0", false),
    ("getrandom", "0.2.17", false),
    ("getrandom", "0.4.4", false),
    ("rand", "0.8.5", false),
    ("rand", "0.8.8", false),
    ("rand", "0.10.5", false),
    ("rand_core", "0.6.4", false),
    ("rand_core", "0.10.1", false),
    ("registry-dependency", "0.1.0", false),
    ("smallvec", "1.6.0", false),
    ("terminal-dependency", "0.1.0", false),
    ("windows-sys", "0.52.0", false),
    ("windows-sys", "0.59.0", false),
    ("windows-sys", "0.61.2", false),
    ("yanked-dependency", "0.1.0", true),
];

/// The line the task prints before each advisory database commit.
const COMMIT_LINE: &str = "Advisory database commit: ";

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits inside the workspace")
}

fn fixtures() -> PathBuf {
    workspace_root().join("tests").join("deny-fixtures")
}

/// The Cargo configuration at the root of every run. It replaces crates.io
/// with an index that only the run's Cargo home holds, so a file above the run
/// that replaces crates.io with a mirror no longer applies. Cargo uses a
/// fixture's own replacement, which sits deeper. cargo-deny looks up the
/// crates.io index in the first file that replaces crates.io with a registry
/// it defines, and skips the fixtures' replacements, which are directories, so
/// it reads this one. Cargo rejects a second definition of crates.io's own
/// index, so the replacement has an address of its own, under a domain that
/// never resolves. Every run is offline, so nothing contacts it.
const RUN_CONFIG: &str = "[source.crates-io]\nreplace-with = \"crates-io-index\"\n\n\
                          [source.crates-io-index]\n\
                          registry = \"sparse+https://crates-io.example.invalid/index/\"\n";

/// Panics if a Cargo configuration file at or above `directory` sets a key
/// that changes what Cargo resolves and that the run's own configuration
/// doesn't override: a patch, a path override, or a replacement for any source
/// other than crates.io.
fn assert_no_cargo_config_above(directory: &Path) {
    for ancestor in directory.ancestors() {
        for name in ["config", "config.toml"] {
            let config = ancestor.join(".cargo").join(name);
            let Ok(text) = fs::read_to_string(&config) else {
                continue;
            };
            let table: Table = text
                .parse()
                .unwrap_or_else(|error| panic!("{} isn't valid TOML: {error}", config.display()));
            let replaced = table
                .get("source")
                .and_then(Value::as_table)
                .into_iter()
                .flatten()
                .filter(|(source, value)| {
                    *source != "crates-io" && value.get("replace-with").is_some()
                })
                .map(|(source, _)| format!("source.{source}.replace-with"));
            let keys: Vec<String> = ["patch", "paths"]
                .into_iter()
                .filter(|key| table.contains_key(*key))
                .map(str::to_owned)
                .chain(replaced)
                .collect();
            assert!(
                keys.is_empty(),
                "{} sets {} and would change the deny test run in {}, because Cargo reads \
                 .cargo/config.toml in every directory above the one it runs in. Point the \
                 temporary directory (TMPDIR, or TMP on Windows) at a directory with no such \
                 file above it.",
                config.display(),
                keys.join(", "),
                directory.display()
            );
        }
    }
}

/// The inputs of one run, in a new directory of its own under the system
/// temporary directory: the run's Cargo configuration, a Cargo home and, for a
/// fixture run, copies of the fixture and the stub crates it uses, or for the
/// workspace run, a copy of the workspace. Dropping it removes the directory.
struct CargoHome {
    root: PathBuf,
    path: PathBuf,
}

impl CargoHome {
    /// Creates an empty Cargo home in a new directory whose name starts with
    /// `name`, beside the run's [`RUN_CONFIG`]. Creating a directory that
    /// already exists fails, so the next number is tried, and no two runs ever
    /// get the same directory.
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn empty(name: &str) -> Self {
        let parent = std::env::temp_dir().join("azure-double-deny-tests");
        fs::create_dir_all(&parent).expect("the parent of the test runs is created");
        assert_no_cargo_config_above(&parent);
        let mut number = 0_u32;
        loop {
            let root = parent.join(format!("{name}-{number}"));
            match fs::create_dir(&root) {
                Ok(()) => {
                    let config = root.join(".cargo");
                    fs::create_dir(&config).expect("the run's Cargo directory is created");
                    fs::write(config.join("config.toml"), RUN_CONFIG)
                        .expect("the run's Cargo configuration is written");
                    let path = root.join("cargo-home");
                    fs::create_dir(&path).expect("the Cargo home is created");
                    return Self { root, path };
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
                Err(error) => panic!("{} isn't created: {error}", root.display()),
            }
        }
    }

    /// Copies `tests/deny-fixtures` into this run's directory, because
    /// fixtures name the stub crates in `vendor` and each other's crates by
    /// relative path, and returns the copied manifest of the fixture `name`.
    fn copy_fixture(&self, name: &str) -> PathBuf {
        let copies = self.root.join("deny-fixtures");
        if !copies.exists() {
            copy_dir(&fixtures(), &copies);
        }
        copies.join(name).join("Cargo.toml")
    }

    /// Creates a Cargo home for a fixture, with the fixture advisory database
    /// and index entries for every release in [`RELEASES`].
    fn fixture(name: &str) -> Self {
        let home = Self::empty(name);
        home.add_advisory_database();
        for (name, version, yanked) in RELEASES {
            home.add_index_entry(name, version, yanked);
        }
        home
    }

    /// Creates a Cargo home for the workspace, with the fixture advisory
    /// database, a vendored copy of every crate in the workspace's
    /// `Cargo.lock`, and an index entry for each crate from crates.io, and
    /// returns the manifest of a copy of the workspace. `cargo vendor` copies
    /// the crates from the Cargo home that runs the tests, so it needs the
    /// crates that `cargo fetch` downloads.
    ///
    /// cargo-deny runs in the copy, so that the run's Cargo configuration
    /// applies instead of any file above the checkout. The copy holds every
    /// file in the checkout that Git doesn't ignore, and sits one directory
    /// below a configuration that replaces crates.io with the vendored crates.
    /// Cargo reads that replacement, which is deeper than [`RUN_CONFIG`], and
    /// cargo-deny skips it, because the vendored crates are a directory, and
    /// looks up the crates.io index in [`RUN_CONFIG`].
    fn workspace() -> (Self, PathBuf) {
        let home = Self::empty("workspace");
        home.add_advisory_database();
        let vendor = home.path.join("vendor");
        let output = Command::new(env!("CARGO"))
            .args([
                "vendor",
                "--offline",
                "--locked",
                "--respect-source-config",
                "--versioned-dirs",
                "--manifest-path",
            ])
            .arg(workspace_root().join("Cargo.toml"))
            .arg(&vendor)
            .output()
            .expect("cargo vendor starts");
        assert!(
            output.status.success(),
            "cargo vendor: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        // A literal TOML string keeps the path's characters as they are.
        let config = format!(
            "[source.crates-io]\nreplace-with = \"vendored\"\n\n[source.vendored]\ndirectory = '{}'\n",
            vendor.display()
        );
        let parent = home.root.join("workspace");
        fs::create_dir_all(parent.join(".cargo")).expect("the workspace's parent is created");
        fs::write(parent.join(".cargo").join("config.toml"), config)
            .expect("the Cargo configuration is written");
        let copy = parent.join("checkout");
        let files = git(
            workspace_root(),
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
        );
        for file in files.split('\0').filter(|file| !file.is_empty()) {
            let from = workspace_root().join(file);
            // A file that Git tracks but the checkout deleted isn't copied.
            if from.is_file() {
                let to = copy.join(file);
                fs::create_dir_all(to.parent().expect("the file has a directory"))
                    .expect("the file's directory is created");
                fs::copy(&from, &to).expect("the workspace file is copied");
            }
        }
        let lock: Table = fs::read_to_string(workspace_root().join("Cargo.lock"))
            .expect("Cargo.lock is readable")
            .parse()
            .expect("Cargo.lock is TOML");
        let packages = lock["package"]
            .as_array()
            .expect("Cargo.lock lists packages");
        for package in packages {
            if package.get("source").and_then(Value::as_str) == Some(CRATES_IO) {
                let field = |key: &str| {
                    package[key]
                        .as_str()
                        .expect("the package has a name and version")
                };
                home.add_index_entry(field("name"), field("version"), false);
            }
        }
        (home, copy.join("Cargo.toml"))
    }

    fn database(&self) -> PathBuf {
        self.path
            .join(ADVISORY_DATABASE.iter().collect::<PathBuf>())
    }

    fn advisory_commit(&self) -> String {
        git(&self.database(), &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    }

    /// Adds a Git repository built from `tests/deny-fixtures/advisory-db` where
    /// cargo-deny looks for the advisory database.
    fn add_advisory_database(&self) {
        let database = self.database();
        copy_dir(&fixtures().join("advisory-db"), &database);
        git(&database, &["init", "--quiet"]);
        git(&database, &["add", "--all"]);
        git(
            &database,
            &[
                "-c",
                "user.name=dev",
                "-c",
                "user.email=dev@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--message",
                "Add the advisories the fixtures need",
            ],
        );
        // cargo-deny reads the time of the last fetch from FETCH_HEAD, so a new
        // file keeps the database from counting as stale.
        fs::write(
            database.join(".git").join("FETCH_HEAD"),
            self.advisory_commit(),
        )
        .expect("FETCH_HEAD is written");
    }

    /// Appends a release to the crate's file in Cargo's sparse index cache: a
    /// header, then the version and its index line, each ending in a NUL byte.
    fn add_index_entry(&self, name: &str, version: &str, yanked: bool) {
        let file = self.path.join(CRATES_IO_INDEX).join(index_path(name));
        fs::create_dir_all(file.parent().expect("the file has a directory"))
            .expect("the index directory is created");
        let mut entry = Vec::new();
        if !file.exists() {
            entry.extend_from_slice(b"\x03\x02\x00\x00\x00Unknown\x00");
        }
        let checksum = "0".repeat(64);
        let line = format!(
            r#"{{"name":"{name}","vers":"{version}","deps":[],"cksum":"{checksum}","features":{{}},"yanked":{yanked}}}"#
        );
        for field in [version, &line] {
            entry.extend_from_slice(field.as_bytes());
            entry.push(0);
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .and_then(|mut cache| cache.write_all(&entry))
            .expect("the index entry is written");
    }
}

impl Drop for CargoHome {
    fn drop(&mut self) {
        // A directory left behind changes no later run, which gets its own.
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Returns a crate's path in a sparse index, which groups crates by the
/// length and first characters of their lowercase names.
fn index_path(name: &str) -> PathBuf {
    let name = name.to_lowercase();
    let directory = match name.len() {
        1 => PathBuf::from("1"),
        2 => PathBuf::from("2"),
        3 => Path::new("3").join(&name[..1]),
        _ => Path::new(&name[..2]).join(&name[2..4]),
    };
    directory.join(name)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the directory is created");
    for entry in fs::read_dir(from).expect("the directory is readable") {
        let entry = entry.expect("the directory entry is readable");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("the file is copied");
        }
    }
}

fn git(directory: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .expect("git starts");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Builds the task's command. cargo-deny reads
/// `CARGO_REGISTRIES_CRATES_IO_PROTOCOL` to choose which crates.io index to
/// read, so the variable is removed to keep the index the test builds.
fn xtask_deny() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command
        .arg("deny")
        .env_remove("CARGO_REGISTRIES_CRATES_IO_PROTOCOL");
    command
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn run(command: &mut Command) -> (Output, String) {
    let output = command.output().expect("xtask starts");
    let text = text(&output);
    (output, text)
}

/// Runs the task on a copy of a fixture with a Cargo home built for this run.
fn deny(name: &str) -> (Output, String) {
    let home = CargoHome::fixture(name);
    let manifest = home.copy_fixture(name);
    run(xtask_deny()
        .arg("--manifest-path")
        .arg(manifest)
        .env("CARGO_HOME", &home.path))
}

fn advisory_commits(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|line| line.strip_prefix(COMMIT_LINE))
        .collect()
}

/// Splits cargo-deny's output into diagnostics. Each one starts at a line such
/// as `error[vulnerability]: ...` and runs until the next one starts.
fn diagnostics(text: &str) -> Vec<String> {
    let mut diagnostics = Vec::<String>::new();
    for line in text.lines() {
        if ["error[", "warning[", "note[", "help["]
            .iter()
            .any(|start| line.starts_with(start))
        {
            diagnostics.push(String::new());
        }
        if let Some(diagnostic) = diagnostics.last_mut() {
            diagnostic.push_str(line);
            diagnostic.push('\n');
        }
    }
    diagnostics
}

/// Returns the one diagnostic in `text` that contains `needle`.
fn diagnostic(text: &str, needle: &str) -> String {
    let mut matching: Vec<String> = diagnostics(text)
        .into_iter()
        .filter(|diagnostic| diagnostic.contains(needle))
        .collect();
    assert_eq!(
        matching.len(),
        1,
        "one diagnostic contains {needle} in:\n{text}"
    );
    matching.remove(0)
}

#[test]
fn deny_passes_on_workspace() {
    let (home, manifest) = CargoHome::workspace();
    let (output, text) = run(xtask_deny()
        .arg("--manifest-path")
        .arg(manifest)
        .env("CARGO_HOME", &home.path));

    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("advisories ok, bans ok, licenses ok, sources ok"),
        "{text}"
    );
    assert_eq!(
        advisory_commits(&text),
        [home.advisory_commit().as_str()],
        "{text}"
    );
}

#[test]
fn deny_rejects_disallowed_license() {
    let (output, text) = deny("disallowed-license");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(text.contains("gpl-dependency v0.1.0"), "{text}");
    assert!(text.contains("license = \"GPL-3.0-only\""), "{text}");
}

#[test]
fn deny_reads_its_log_when_cargo_term_color_forces_colors() {
    let name = "disallowed-license";
    let home = CargoHome::fixture(name);
    let manifest = home.copy_fixture(name);
    let (output, text) = run(xtask_deny()
        .arg("--manifest-path")
        .arg(manifest)
        .env("CARGO_HOME", &home.path)
        .env("CARGO_TERM_COLOR", "always"));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(!text.contains('\u{1b}'), "{text}");
}

#[test]
fn deny_rejects_git_source() {
    let (output, text) = deny("git-source");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("sources FAILED"), "{text}");
    assert!(
        text.contains("git+https://example.invalid/git-dependency.git"),
        "{text}"
    );
}

#[test]
fn deny_rejects_advisory() {
    let (output, text) = deny("advisory");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("advisories FAILED"), "{text}");
    for (id, code) in [
        ("RUSTSEC-2021-0003", "error[vulnerability]"),
        ("RUSTSEC-2021-0139", "error[unmaintained]"),
        ("RUSTSEC-2021-0145", "error[unsound]"),
    ] {
        let diagnostic = diagnostic(&text, id);
        assert!(diagnostic.starts_with(&format!("{code}: ")), "{diagnostic}");
    }
}

#[test]
fn deny_rejects_transitive_advisory() {
    let (output, text) = deny("transitive-advisory");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("advisories FAILED"), "{text}");
    assert!(text.contains("RUSTSEC-2021-0139"), "{text}");
    assert!(text.contains("RUSTSEC-2021-0145"), "{text}");
}

#[test]
fn deny_checks_optional_features() {
    let (output, text) = deny("optional-feature");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(text.contains("gpl-dependency v0.1.0"), "{text}");
    assert!(text.contains("license = \"GPL-3.0-only\""), "{text}");
}

#[test]
fn deny_rejects_yanked_version() {
    let (output, text) = deny("yanked-version");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("advisories FAILED"), "{text}");
    assert!(text.contains("error[yanked]"), "{text}");
    assert!(text.contains("yanked-dependency 0.1.0"), "{text}");
}

#[test]
fn deny_rejects_alternate_registry() {
    let (output, text) = deny("alternate-registry");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("sources FAILED"), "{text}");
    assert!(
        text.contains("sparse+https://example.invalid/index/"),
        "{text}"
    );
}

#[test]
fn deny_rejects_wildcard() {
    let (output, text) = deny("wildcard");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("bans FAILED"), "{text}");
    let diagnostic = diagnostic(&text, "error[wildcard]");
    assert!(
        diagnostic.contains("registry-dependency = \"*\""),
        "{diagnostic}"
    );
}

#[test]
fn deny_rejects_duplicate_versions() {
    let (output, text) = deny("duplicate-versions");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("error[duplicate]"), "{text}");
    assert!(text.contains("bans FAILED"), "{text}");
    assert!(text.contains("duplicate-dependency v1.0.0"), "{text}");
    assert!(text.contains("duplicate-dependency v2.0.0"), "{text}");
}

/// Each older version that the `skip` list in `deny.toml` allows sits beside
/// the newer version of the same crate, and the check passes.
#[test]
fn deny_allows_listed_duplicate_versions() {
    let (output, text) = deny("allowed-duplicates");

    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("advisories ok, bans ok, licenses ok, sources ok"),
        "{text}"
    );
    assert!(!text.contains("error[duplicate]"), "{text}");
}

/// The `skip` list names exact versions, so an older `rand` that it doesn't
/// list still fails beside the newer one.
#[test]
fn deny_rejects_unlisted_duplicate_version() {
    let (output, text) = deny("unlisted-duplicate");

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("bans FAILED"), "{text}");
    let diagnostic = diagnostic(&text, "error[duplicate]");
    assert!(
        diagnostic.contains("found 2 duplicate entries for crate 'rand'"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("rand v0.8.5"), "{diagnostic}");
    assert!(diagnostic.contains("rand v0.10.5"), "{diagnostic}");
}

#[test]
fn deny_accepts_relative_manifest_path() {
    let home = CargoHome::fixture("relative-manifest-path");
    home.copy_fixture("disallowed-license");
    let (output, text) = run(xtask_deny()
        .args([
            "--manifest-path",
            "deny-fixtures/disallowed-license/Cargo.toml",
        ])
        .current_dir(&home.root)
        .env("CARGO_HOME", &home.path));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(text.contains("gpl-dependency v0.1.0"), "{text}");
}

#[test]
fn deny_reports_missing_advisory_database() {
    let home = CargoHome::empty("missing-advisory-database");
    let (output, text) = run(xtask_deny()
        .arg("--manifest-path")
        .arg(home.copy_fixture("disallowed-license"))
        .env("CARGO_HOME", &home.path));

    assert!(!output.status.success(), "{text}");
    let expected = format!(
        "advisory database not found at {}; run cargo deny fetch db",
        home.database().display()
    );
    assert!(text.contains(&expected), "{text}");
}

/// Writes a shell script that the task runs in place of Cargo, because the
/// task runs the program named by `CARGO`. The script runs the real Cargo,
/// named by `REAL_CARGO`, when it finishes.
#[cfg(unix)]
fn stand_in_cargo(home: &CargoHome, name: &str, script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    let cargo = home.path.join(name);
    fs::write(&cargo, script).expect("the stand-in for Cargo is written");
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))
        .expect("the stand-in for Cargo is executable");
    cargo
}

/// Stands in for Cargo. When the full check starts, it reports that on
/// standard error and waits until its standard input closes.
#[cfg(unix)]
const PAUSING_CARGO: &str = r#"#!/bin/sh
case " $* " in
*" licenses "*)
    echo "The check started." >&2
    cat > /dev/null
    ;;
esac
exec "$REAL_CARGO" "$@"
"#;

/// The first run of the advisory fixture holds its full check open while a
/// second run of the same fixture prepares its inputs, checks, and removes its
/// Cargo home. Then the first run's check reads its own inputs.
#[cfg(unix)]
#[test]
fn overlapping_runs_of_one_fixture_both_complete() {
    use std::io::{BufRead as _, BufReader, Read as _};
    use std::process::Stdio;

    let first_home = CargoHome::fixture("advisory");
    let manifest = first_home.copy_fixture("advisory");
    let cargo = stand_in_cargo(&first_home, "pausing-cargo", PAUSING_CARGO);
    let mut first = xtask_deny()
        .arg("--manifest-path")
        .arg(&manifest)
        .env("CARGO_HOME", &first_home.path)
        .env("CARGO", &cargo)
        .env("REAL_CARGO", env!("CARGO"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("xtask starts");
    let mut first_stderr = BufReader::new(first.stderr.take().expect("standard error is piped"));
    let mut line = String::new();
    while line != "The check started.\n" {
        line.clear();
        let read = first_stderr
            .read_line(&mut line)
            .expect("the first run's standard error is read");
        assert_ne!(read, 0, "the first run ended before its check started");
    }

    let (second, second_text) = deny("advisory");
    drop(first.stdin.take());
    let mut first_text = String::new();
    first_stderr
        .read_to_string(&mut first_text)
        .expect("the first run's standard error is read");
    let first_output = first.wait_with_output().expect("the first run finishes");
    first_text.push_str(&String::from_utf8_lossy(&first_output.stdout));

    assert!(!second.status.success(), "{second_text}");
    assert!(second_text.contains("advisories FAILED"), "{second_text}");
    assert!(!first_output.status.success(), "{first_text}");
    assert!(first_text.contains("advisories FAILED"), "{first_text}");
    assert_eq!(
        advisory_commits(&first_text),
        [first_home.advisory_commit().as_str()],
        "{first_text}"
    );
}

/// Stands in for Cargo. Before each full check, while the count in the file
/// named by `REFRESHES` is above zero, it lowers the count and commits to the
/// advisory database, as a `cargo deny fetch` that finishes then would.
#[cfg(unix)]
const REFRESHING_CARGO: &str = r#"#!/bin/sh
case " $* " in
*" licenses "*)
    remaining=$(cat "$REFRESHES")
    if [ "$remaining" -gt 0 ]; then
        echo $((remaining - 1)) > "$REFRESHES"
        git -C "$ADVISORY_DATABASE" -c user.name=dev -c user.email=dev@example.invalid \
            -c commit.gpgsign=false commit --quiet --allow-empty --message Refresh
    fi
    ;;
esac
exec "$REAL_CARGO" "$@"
"#;

/// Runs the task on a fixture while the advisory database changes during the
/// first `refreshes` full checks.
#[cfg(unix)]
fn deny_with_refreshes(home: &CargoHome, refreshes: u32) -> (Output, String) {
    let cargo = stand_in_cargo(home, "refreshing-cargo", REFRESHING_CARGO);
    let remaining = home.path.join("refreshes");
    fs::write(&remaining, refreshes.to_string()).expect("the refresh count is written");
    run(xtask_deny()
        .arg("--manifest-path")
        .arg(home.copy_fixture("disallowed-license"))
        .env("CARGO_HOME", &home.path)
        .env("CARGO", &cargo)
        .env("REAL_CARGO", env!("CARGO"))
        .env("REFRESHES", &remaining)
        .env("ADVISORY_DATABASE", home.database()))
}

#[cfg(unix)]
#[test]
fn deny_prints_the_commit_its_check_read_after_a_refresh() {
    let home = CargoHome::fixture("refresh-once");
    let before = home.advisory_commit();
    let (output, text) = deny_with_refreshes(&home, 1);
    let after = home.advisory_commit();

    assert_ne!(before, after);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(
        text.contains("The advisory database changed during the check, so the check runs again."),
        "{text}"
    );
    assert_eq!(advisory_commits(&text), [after.as_str()], "{text}");
}

#[cfg(unix)]
#[test]
fn deny_stops_when_the_database_changes_during_every_check() {
    let home = CargoHome::fixture("refresh-always");
    let (output, text) = deny_with_refreshes(&home, 3);

    assert!(!output.status.success(), "{text}");
    assert!(
        text.contains("the advisory database changed during each of 3 checks"),
        "{text}"
    );
    assert!(advisory_commits(&text).is_empty(), "{text}");
}
