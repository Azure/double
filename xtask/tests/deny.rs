//! Runs `cargo xtask deny` on the workspace and on fixtures that break the
//! dependency policy in `deny.toml`.
//!
//! The workspace run reads the advisory database prepared in the contributor's
//! Cargo home. Every fixture run instead gets its own Cargo home that holds
//! only what the fixtures need: a Git repository built from
//! `tests/deny-fixtures/advisory-db`, whose advisories are copied unchanged
//! from `rustsec/advisory-db`, and crates.io index entries for the stub crates
//! in `tests/deny-fixtures/vendor`.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Where cargo-deny looks for the advisory database inside a Cargo home. The
/// directory name ends with a hash of the database URL.
const ADVISORY_DATABASE: &str = "advisory-dbs/advisory-db-3157b0e258782691";

/// Where Cargo caches crates.io's sparse index inside a Cargo home.
const CRATES_IO_INDEX: &str = "registry/index/index.crates.io-1949cf8c6b5b557f/.cache";

/// The crates.io releases that the stub crates stand in for, and whether each
/// release is yanked.
const RELEASES: [(&str, &str, bool); 8] = [
    ("ansi_term", "0.12.1", false),
    ("atty", "0.2.14", false),
    ("duplicate-dependency", "1.0.0", false),
    ("duplicate-dependency", "2.0.0", false),
    ("registry-dependency", "0.1.0", false),
    ("smallvec", "1.6.0", false),
    ("terminal-dependency", "0.1.0", false),
    ("yanked-dependency", "0.1.0", true),
];

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits inside the workspace")
}

fn fixtures() -> PathBuf {
    workspace_root().join("tests").join("deny-fixtures")
}

fn fixture(name: &str) -> PathBuf {
    fixtures().join(name).join("Cargo.toml")
}

/// Creates an empty Cargo home named `name` under the integration test
/// directory, replacing any left from an earlier run.
fn empty_cargo_home(name: &str) -> PathBuf {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("deny-cargo-home")
        .join(name);
    if home.exists() {
        fs::remove_dir_all(&home).expect("the old Cargo home is removed");
    }
    fs::create_dir_all(&home).expect("the Cargo home is created");
    home
}

/// Creates a Cargo home named `name` with the fixture advisory database and
/// index entries for every release in [`RELEASES`].
fn cargo_home(name: &str) -> PathBuf {
    let home = empty_cargo_home(name);
    let database = home.join(ADVISORY_DATABASE);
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
    let head = git(&database, &["rev-parse", "HEAD"]);
    // cargo-deny reads the time of the last fetch from FETCH_HEAD, so a new
    // file keeps the database from counting as stale.
    fs::write(database.join(".git").join("FETCH_HEAD"), head).expect("FETCH_HEAD is written");
    for (name, version, yanked) in RELEASES {
        add_index_entry(&home, name, version, yanked);
    }
    home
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

/// Appends a release to the crate's file in Cargo's sparse index cache: a
/// header, then the version and its index line, each ending in a NUL byte.
fn add_index_entry(home: &Path, name: &str, version: &str, yanked: bool) {
    let file = home
        .join(CRATES_IO_INDEX)
        .join(&name[..2])
        .join(&name[2..4])
        .join(name);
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

fn xtask_deny() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.arg("deny");
    command
}

fn run(command: &mut Command) -> (Output, String) {
    let output = command.output().expect("xtask starts");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output, text)
}

/// Runs the task on the workspace, or on a fixture manifest with a Cargo home
/// built for that fixture.
fn deny(manifest: Option<&Path>) -> (Output, String) {
    let mut command = xtask_deny();
    if let Some(manifest) = manifest {
        let name = manifest
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .expect("the fixture has a name");
        command
            .arg("--manifest-path")
            .arg(manifest)
            .env("CARGO_HOME", cargo_home(name));
    }
    run(&mut command)
}

fn is_commit(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[test]
fn deny_passes_on_workspace() {
    let (output, text) = deny(None);

    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("advisories ok, bans ok, licenses ok, sources ok"),
        "{text}"
    );
    let commit = text
        .lines()
        .find_map(|line| line.strip_prefix("Advisory database commit: "))
        .unwrap_or_else(|| panic!("no advisory database commit in:\n{text}"));
    assert!(is_commit(commit), "{commit}");
}

#[test]
fn deny_rejects_disallowed_license() {
    let (output, text) = deny(Some(&fixture("disallowed-license")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(text.contains("gpl-dependency v0.1.0"), "{text}");
    assert!(text.contains("license = \"GPL-3.0-only\""), "{text}");
}

#[test]
fn deny_rejects_git_source() {
    let (output, text) = deny(Some(&fixture("git-source")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("sources FAILED"), "{text}");
    assert!(
        text.contains("git+https://example.invalid/git-dependency.git"),
        "{text}"
    );
}

#[test]
fn deny_rejects_advisory() {
    let (output, text) = deny(Some(&fixture("advisory")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("advisories FAILED"), "{text}");
    assert!(text.contains("error[vulnerability]"), "{text}");
    assert!(text.contains("RUSTSEC-2021-0003"), "{text}");
    assert!(text.contains("error[unmaintained]"), "{text}");
    assert!(text.contains("RUSTSEC-2021-0139"), "{text}");
    assert!(text.contains("error[unsound]"), "{text}");
    assert!(text.contains("RUSTSEC-2021-0145"), "{text}");
}

#[test]
fn deny_rejects_transitive_advisory() {
    let (output, text) = deny(Some(&fixture("transitive-advisory")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("advisories FAILED"), "{text}");
    assert!(text.contains("RUSTSEC-2021-0139"), "{text}");
    assert!(text.contains("RUSTSEC-2021-0145"), "{text}");
}

#[test]
fn deny_checks_optional_features() {
    let (output, text) = deny(Some(&fixture("optional-feature")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(text.contains("gpl-dependency v0.1.0"), "{text}");
    assert!(text.contains("license = \"GPL-3.0-only\""), "{text}");
}
#[test]
fn deny_rejects_yanked_version() {
    let (output, text) = deny(Some(&fixture("yanked-version")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("advisories FAILED"), "{text}");
    assert!(text.contains("error[yanked]"), "{text}");
    assert!(text.contains("yanked-dependency 0.1.0"), "{text}");
}

#[test]
fn deny_rejects_alternate_registry() {
    let (output, text) = deny(Some(&fixture("alternate-registry")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("sources FAILED"), "{text}");
    assert!(
        text.contains("sparse+https://example.invalid/index/"),
        "{text}"
    );
}

#[test]
fn deny_rejects_wildcard() {
    let (output, text) = deny(Some(&fixture("wildcard")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("error[wildcard]"), "{text}");
    assert!(text.contains("bans FAILED"), "{text}");
}

#[test]
fn deny_rejects_duplicate_versions() {
    let (output, text) = deny(Some(&fixture("duplicate-versions")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("error[duplicate]"), "{text}");
    assert!(text.contains("bans FAILED"), "{text}");
    assert!(text.contains("duplicate-dependency v1.0.0"), "{text}");
    assert!(text.contains("duplicate-dependency v2.0.0"), "{text}");
}

#[test]
fn deny_accepts_relative_manifest_path() {
    let (output, text) = run(xtask_deny()
        .args([
            "--manifest-path",
            "tests/deny-fixtures/disallowed-license/Cargo.toml",
        ])
        .current_dir(workspace_root())
        .env("CARGO_HOME", cargo_home("relative-manifest-path")));

    assert!(!output.status.success(), "{text}");
    assert!(text.contains("licenses FAILED"), "{text}");
    assert!(text.contains("gpl-dependency v0.1.0"), "{text}");
}

#[test]
fn deny_reports_missing_advisory_database() {
    let home = empty_cargo_home("missing-advisory-database");
    let (output, text) = run(xtask_deny()
        .arg("--manifest-path")
        .arg(fixture("disallowed-license"))
        .env("CARGO_HOME", &home));

    assert!(!output.status.success(), "{text}");
    let expected = format!(
        "advisory database not found at {}; run cargo deny fetch db",
        home.join(ADVISORY_DATABASE).display()
    );
    assert!(text.contains(&expected), "{text}");
}
