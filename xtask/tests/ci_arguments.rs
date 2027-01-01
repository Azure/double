//! `cargo xtask ci` rejects invalid runtime arguments and step names without starting a run, runs
//! only the steps that `--steps` names, and runs every step when `DOUBLE_TEST_CI_STEPS` is set
//! without `--runtime`.

#[cfg(unix)]
#[path = "support/executable.rs"]
mod executable;

#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::path::Path;
use std::process::Command;

#[test]
fn ci_rejects_missing_unknown_or_extra_arguments() {
    const USAGE: &str = "[--runtime podman | --steps <names> | --groups <names>]";
    for (args, expected) in [
        (vec!["--runtime"], "--runtime podman"),
        (vec!["--runtime", "other"], "--runtime podman"),
        (vec!["podman"], "--runtime podman"),
        (vec!["--runtime", "docker"], "--runtime podman"),
        (vec!["--runtime", "podman", "extra"], "--runtime podman"),
        (vec!["--groups"], USAGE),
        (vec!["--groups", "tests", "extra"], USAGE),
        (vec!["--groups", "tests", "--steps", "fmt"], USAGE),
        (vec!["--runtime", "podman", "--groups", "tests"], USAGE),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("ci")
            .args(&args)
            .env("CARGO", "nonexistent-cargo-for-argument-test")
            .env_remove("DOUBLE_TEST_CI_STEPS")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
        assert_eq!(out.stdout, Vec::<u8>::new(), "{args:?}");
    }
}

/// A Cargo that always succeeds stands in for the real one, so the result doesn't depend on the
/// formatting of the working tree.
#[cfg(unix)]
fn succeeding_cargo(name: &str) -> std::path::PathBuf {
    // The process ID keeps two test runs in one checkout out of each other's directories.
    let scratch =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).expect("create the scratch directory");
    let cargo = scratch.join("cargo");
    executable::write_executable(&cargo, "#!/bin/sh\nexit 0\n");
    cargo
}

#[cfg(unix)]
#[test]
fn ci_runs_only_the_named_steps_and_says_how_many() {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["ci", "--steps", "fmt"])
        .env_remove("DOUBLE_TEST_CI_STEPS")
        .env("CARGO", succeeding_cargo("named-steps"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(
        stdout.starts_with("Runs 1 of 14 steps.\n==> fmt: cargo fmt --all -- --check\n"),
        "{stdout}"
    );
    assert!(stdout.ends_with("ok fmt\nthe 1 step passed\n"), "{stdout}");
}

/// The CI workflow gives each job the groups it runs, so no two jobs run the same step.
#[cfg(unix)]
#[test]
fn groups_run_only_the_steps_of_the_named_groups_in_suite_order() {
    for (names, steps) in [
        (
            "tests,portal",
            vec!["build", "test", "portal-assets", "notices"],
        ),
        (
            "portal, tests",
            vec!["build", "test", "portal-assets", "notices"],
        ),
        ("factory", vec!["factory-test"]),
        ("portal", vec!["portal-assets"]),
        (
            "lint",
            vec![
                "fmt",
                "clippy",
                "doc",
                "lint-fixtures",
                "lint-map",
                "content",
                "release-notes",
                "coverage",
                "deny",
            ],
        ),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["ci", "--groups", names])
            .env("CARGO", succeeding_cargo("groups"))
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{names}: {stdout}");
        let ran: Vec<&str> = stdout
            .lines()
            .filter_map(|line| line.strip_prefix("==> "))
            .filter_map(|line| line.split(':').next())
            .collect();
        assert_eq!(ran, steps, "{names}: {stdout}");
        let count = steps.len();
        assert!(
            stdout.starts_with(&format!("Runs {count} of 14 steps.\n")),
            "{names}: {stdout}"
        );
    }
}

#[test]
fn a_name_that_isnt_a_group_fails_before_any_step_runs() {
    for (names, unknown) in [("tests,fast", "fast"), ("", ""), ("tests,", "")] {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["ci", "--groups", names])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{names:?}");
        assert!(
            stderr.contains(&format!(
                "from tests, factory, lint, portal; not '{unknown}'"
            )),
            "{names:?}: {stderr}"
        );
        assert!(!String::from_utf8_lossy(&out.stdout).contains("==> "));
    }
}

/// A shell that exported the variable for a test still gets the whole suite from a plain run.
#[cfg(unix)]
#[test]
fn a_plain_run_ignores_the_test_variable_and_runs_every_step() {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("ci")
        .env("DOUBLE_TEST_CI_STEPS", "fmt")
        .env("CARGO", succeeding_cargo("plain-run"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(!stdout.contains("Runs "), "{stdout}");
    assert_eq!(
        stdout
            .lines()
            .filter(|line| line.starts_with("==> "))
            .count(),
        14,
        "{stdout}"
    );
    assert!(stdout.ends_with("all 14 steps passed\n"), "{stdout}");
}

#[cfg(unix)]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn an_unknown_step_name_starts_no_isolated_run() {
    let scratch =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("unknown-step-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).unwrap();
    let log = scratch.join("podman.log");
    let engine = scratch.join("podman");
    executable::write_executable(
        &engine,
        &format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display()),
    );
    let path = std::env::join_paths(
        std::iter::once(scratch.clone())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["ci", "--runtime", "podman"])
        .env("DOUBLE_TEST_CI_STEPS", "docs")
        .env("PATH", path)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("from fmt, build, test, factory-test, clippy, doc, lint-fixtures, lint-map, content, release-notes, coverage, deny, portal-assets, notices; not 'docs'"),
        "{stderr}"
    );
    // A run prints its ID first, so empty output means no run started.
    assert_eq!(out.stdout, Vec::<u8>::new());
    assert!(
        !log.exists(),
        "{}",
        fs::read_to_string(&log).unwrap_or_default()
    );
}

#[cfg(unix)]
#[test]
fn a_step_list_that_isnt_unicode_is_refused() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["ci", "--runtime", "podman"])
        .env("DOUBLE_TEST_CI_STEPS", OsStr::from_bytes(b"fmt,\xff"))
        .env("CARGO", "nonexistent-cargo-for-argument-test")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("DOUBLE_TEST_CI_STEPS takes step names, and its value isn't Unicode"),
        "{stderr}"
    );
    assert_eq!(out.stdout, Vec::<u8>::new());
}
