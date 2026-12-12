//! Runs `cargo xtask notices` on the fixture workspaces in
//! `tests/notices-fixtures`.
//!
//! Every run copies the fixtures into a new directory of its own under the
//! system temporary directory, so a test can change its copy and runs never
//! share inputs. The fixtures depend only on path crates in
//! `tests/notices-fixtures/vendor`, and each run gets an empty Cargo home and
//! runs Cargo offline, so no run reads a registry.

use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";

/// The copy of the notices that the executable embeds and serves.
const PORTAL_COPY: &str = "portal/dist/notices.txt";

/// The hand-edited notices of the portal's web assets.
const PORTAL_NOTICES: &str = "portal/THIRD-PARTY-NOTICES.txt";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits inside the workspace")
        .join("tests")
        .join("notices-fixtures")
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the copy's directory is created");
    for entry in fs::read_dir(from).expect("the fixture directory is readable") {
        let entry = entry.expect("the fixture entry is readable");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("the entry has a type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("the fixture file is copied");
        }
    }
}

/// One run's copy of the fixtures and its empty Cargo home. Dropping it
/// removes the directory.
struct Run {
    root: PathBuf,
}

impl Run {
    fn new(name: &str) -> Self {
        let parent = env::temp_dir().join("azure-double-notices-tests");
        fs::create_dir_all(&parent).expect("the parent of the test runs is created");
        let mut number = 0_u32;
        loop {
            let root = parent.join(format!("{name}-{number}"));
            match fs::create_dir(&root) {
                Ok(()) => {
                    copy_dir(&fixtures(), &root.join("fixtures"));
                    fs::create_dir(root.join("cargo-home")).expect("the Cargo home is created");
                    return Self { root };
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
                Err(error) => panic!("{} isn't created: {error}", root.display()),
            }
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join("fixtures").join(relative)
    }

    /// Runs a Cargo command with this run's Cargo home, offline, using the
    /// toolchain that builds the tests.
    fn cargo(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        let cargo = PathBuf::from(env!("CARGO"));
        let rustc = cargo.with_file_name(format!("rustc{}", env::consts::EXE_SUFFIX));
        if rustc.is_file() {
            command.env("RUSTC", rustc);
        }
        command
            .env("CARGO", &cargo)
            .env("CARGO_HOME", self.root.join("cargo-home"))
            .env("CARGO_NET_OFFLINE", "true")
            .env_remove("CARGO_TARGET_DIR");
        command
    }

    fn notices(&self, fixture: &str, args: &[&str]) -> Output {
        self.cargo(Path::new(env!("CARGO_BIN_EXE_xtask")))
            .arg("notices")
            .args(args)
            .arg("--manifest-path")
            .arg(self.path(fixture).join("Cargo.toml"))
            .output()
            .expect("xtask starts")
    }

    fn read_notices(&self, fixture: &str) -> String {
        fs::read_to_string(self.path(fixture).join(NOTICES)).expect("the notices are readable")
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "status {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        stderr(output)
    );
}

#[test]
fn missing_license_text_fails_and_names_the_crate() {
    let run = Run::new("missing-license");

    for args in [&["--check"][..], &[]] {
        let output = run.notices("missing-license", args);

        assert!(!output.status.success(), "{args:?} succeeded");
        let message = stderr(&output);
        assert!(
            message.contains("unlicensed-dependency 0.1.0"),
            "{args:?}: {message}"
        );
        assert!(
            !message
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .any(|word| word == "licensed-dependency"),
            "{args:?} names a crate that ships its license: {message}"
        );
    }
    for file in [NOTICES, PORTAL_COPY] {
        assert!(
            !run.path("missing-license").join(file).exists(),
            "the task wrote {file} without a crate's license"
        );
    }
}

#[test]
fn changed_dependency_version_reports_stale() {
    let run = Run::new("stale");
    assert_success(&run.notices("complete", &[]));
    assert_success(&run.notices("complete", &["--check"]));

    let manifest = run.path("vendor/licensed-dependency/Cargo.toml");
    let changed = fs::read_to_string(&manifest)
        .expect("the dependency manifest is readable")
        .replace("version = \"0.1.0\"", "version = \"0.2.0\"");
    fs::write(&manifest, changed).expect("the dependency manifest is written");
    let lock = run
        .cargo(Path::new(env!("CARGO")))
        .args(["generate-lockfile", "--offline", "--manifest-path"])
        .arg(run.path("complete/Cargo.toml"))
        .output()
        .expect("cargo starts");
    assert_success(&lock);

    let output = run.notices("complete", &["--check"]);

    assert!(
        !output.status.success(),
        "the check passed on stale notices"
    );
    let message = stderr(&output);
    assert!(message.contains("stale"), "{message}");
    assert!(message.contains("licensed-dependency 0.2.0"), "{message}");
    assert!(message.contains("licensed-dependency 0.1.0"), "{message}");
    assert!(message.contains("cargo xtask notices"), "{message}");
}

#[test]
fn regenerated_output_is_byte_stable() {
    let run = Run::new("stable");
    let file = run.path("complete").join(NOTICES);

    assert_success(&run.notices("complete", &[]));
    let first = fs::read(&file).expect("the notices are written");
    assert_success(&run.notices("complete", &[]));
    let second = fs::read(&file).expect("the notices are written");

    assert_eq!(first, second, "a second run changed the notices");
    assert_success(&run.notices("complete", &["--check"]));
    let copy = fs::read(run.path("complete").join(PORTAL_COPY)).expect("the copy is written");
    assert_eq!(first, copy, "the portal's copy differs from the notices");
}

#[test]
fn notices_list_shipped_crates_with_their_license_texts() {
    let run = Run::new("contents");

    assert_success(&run.notices("complete", &[]));

    let notices = run.read_notices("complete");
    assert!(
        notices.starts_with("Example Web Font\n\nCopyright (c) The Example Web Font authors\n"),
        "the portal's notices don't come first:\n{notices}"
    );
    for expected in [
        "licensed-dependency 0.1.0\nLicense: MIT\nRepository: https://example.com/licensed-dependency\n",
        "Copyright (c) The licensed-dependency authors",
        "transitive-dependency 0.1.0\nLicense: Apache-2.0\n",
        "--- NOTICE ---",
        "Copyright The transitive-dependency authors",
    ] {
        assert!(
            notices.contains(expected),
            "missing {expected:?}:\n{notices}"
        );
    }
    let root = run.root.display().to_string();
    assert!(!notices.contains(&root), "names the run directory");
    assert!(!notices.contains('\r'), "has a carriage return");
}

/// A crate's `license-file` can name a path that no license prefix matches,
/// so the task reads it from the manifest and heads its text with that path.
#[test]
fn declared_license_file_ships_under_its_path() {
    let run = Run::new("license-file");

    assert_success(&run.notices("complete", &[]));

    let notices = run.read_notices("complete");
    let Some((_, entry)) = notices.split_once("transitive-dependency 0.1.0\n") else {
        panic!("transitive-dependency isn't listed:\n{notices}");
    };
    assert!(
        entry.contains(
            "\n--- legal/terms.txt ---\n\n\
             Terms for the transitive-dependency fixture, read from its declared license-file.\n"
        ),
        "the declared license file is missing:\n{notices}"
    );
}

#[test]
fn only_normal_dependencies_of_the_release_package_ship() {
    let run = Run::new("shipped");

    assert_success(&run.notices("complete", &[]));

    let notices = run.read_notices("complete");
    let listed: Vec<&str> = notices
        .lines()
        .filter_map(|line| line.strip_suffix(" 0.1.0"))
        .collect();
    assert_eq!(
        listed,
        ["licensed-dependency", "transitive-dependency"],
        "a build dependency, a procedural macro, the crates only they use, a \
         development dependency, a feature only a development dependency turns on, \
         and a dependency of another target don't ship:\n{notices}"
    );
}

#[test]
fn portal_copy_is_written_and_checked() {
    let run = Run::new("portal-copy");
    let fixture = run.path("complete");
    assert_success(&run.notices("complete", &[]));
    assert_eq!(
        fs::read(fixture.join(PORTAL_COPY)).expect("the copy is written"),
        fs::read(fixture.join(NOTICES)).expect("the notices are written"),
    );

    fs::write(fixture.join(PORTAL_COPY), "Old notices\n").expect("the copy is changed");
    let output = run.notices("complete", &["--check"]);

    assert!(!output.status.success(), "the check passed on a stale copy");
    let message = stderr(&output);
    assert!(message.contains(PORTAL_COPY), "{message}");
    assert!(message.contains("cargo xtask notices"), "{message}");

    assert_success(&run.notices("complete", &[]));
    let mut portal = fs::read_to_string(fixture.join(PORTAL_NOTICES)).expect("readable");
    portal.push_str("\nExample Icons\n\nCopyright (c) The Example Icons authors\n");
    fs::write(fixture.join(PORTAL_NOTICES), portal).expect("the portal's notices are changed");
    let output = run.notices("complete", &["--check"]);

    assert!(!output.status.success(), "the check missed a portal notice");
    let message = stderr(&output);
    assert!(message.contains(NOTICES), "{message}");
    assert!(message.contains(PORTAL_NOTICES), "{message}");
}

#[test]
fn missing_portal_notices_fail() {
    let run = Run::new("missing-portal-notices");
    fs::remove_file(run.path("complete").join(PORTAL_NOTICES)).expect("the file is removed");

    for args in [&["--check"][..], &[]] {
        let output = run.notices("complete", args);

        assert!(!output.status.success(), "{args:?} succeeded");
        let message = stderr(&output);
        assert!(message.contains(PORTAL_NOTICES), "{args:?}: {message}");
    }
}
#[test]
fn override_supplies_text_for_a_crate_that_ships_none() {
    let run = Run::new("override");

    assert_success(&run.notices("override", &[]));
    assert_success(&run.notices("override", &["--check"]));

    let notices = run.read_notices("override");
    assert!(
        notices.contains(
            "--- override from https://example.com/unlicensed-dependency/blob/v0.1.0/LICENSE ---"
        ),
        "{notices}"
    );
    assert!(
        notices.contains("Copyright (c) The unlicensed-dependency authors"),
        "{notices}"
    );
}

#[test]
fn override_for_a_crate_that_ships_text_fails() {
    let run = Run::new("needless-override");
    fs::write(
        run.path("vendor/unlicensed-dependency/LICENSE"),
        "Copyright (c) The unlicensed-dependency authors\n",
    )
    .expect("the license is written");

    let output = run.notices("override", &["--check"]);

    assert!(!output.status.success(), "a needless override passed");
    let message = stderr(&output);
    assert!(message.contains("unlicensed-dependency 0.1.0"), "{message}");
    assert!(message.contains("override"), "{message}");
}

#[test]
fn override_for_a_crate_not_shipped_fails() {
    let run = Run::new("unused-override");
    fs::copy(
        run.path("override/THIRD-PARTY-NOTICES.overrides.toml"),
        run.path("complete/THIRD-PARTY-NOTICES.overrides.toml"),
    )
    .expect("the override is copied");

    let output = run.notices("complete", &[]);

    assert!(!output.status.success(), "an unused override passed");
    let message = stderr(&output);
    assert!(message.contains("unlicensed-dependency 0.1.0"), "{message}");
    assert!(message.contains("override"), "{message}");
}
