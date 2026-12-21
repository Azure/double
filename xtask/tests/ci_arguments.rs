//! `cargo xtask ci` rejects invalid runtime arguments and step names without starting a run, runs
//! only the steps that `--steps` names, and runs every step when `DOUBLE_TEST_CI_STEPS` is set
//! without `--runtime`.

use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn ci_rejects_missing_unknown_or_extra_runtime_arguments() {
    for args in [
        vec!["--runtime"],
        vec!["--runtime", "other"],
        vec!["podman"],
        vec!["--runtime", "docker"],
        vec!["--runtime", "podman", "extra"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("ci")
            .args(args)
            .env("CARGO", "nonexistent-cargo-for-argument-test")
            .env_remove("DOUBLE_TEST_CI_STEPS")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("--runtime podman"), "{stderr}");
        assert_eq!(out.stdout, Vec::<u8>::new());
    }
}

/// A Cargo that always succeeds stands in for the real one, so the result doesn't depend on the
/// formatting of the working tree.
#[cfg(unix)]
fn succeeding_cargo(name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;

    // The process ID keeps two test runs in one checkout out of each other's directories.
    let scratch =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).expect("create the scratch directory");
    let cargo = scratch.join("cargo");
    fs::write(&cargo, "#!/bin/sh\nexit 0\n").expect("write the stand-in Cargo");
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))
        .expect("make the stand-in Cargo executable");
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
        stdout.starts_with("Runs 1 of 12 steps.\n==> fmt: cargo fmt --all -- --check\n"),
        "{stdout}"
    );
    assert!(stdout.ends_with("ok fmt\nthe 1 step passed\n"), "{stdout}");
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
    // `--steps` prints how many steps it runs; a plain run runs them all and says nothing.
    assert!(!stdout.contains(" of 12 steps."), "{stdout}");
    assert_eq!(
        stdout
            .lines()
            .filter(|line| line.starts_with("==> "))
            .count(),
        12,
        "{stdout}"
    );
    assert!(stdout.ends_with("all 12 steps passed\n"), "{stdout}");
}

#[cfg(unix)]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn an_unknown_step_name_starts_no_isolated_run() {
    use std::os::unix::fs::PermissionsExt;

    let scratch =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("unknown-step-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).unwrap();
    let log = scratch.join("podman.log");
    let engine = scratch.join("podman");
    fs::write(
        &engine,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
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
        stderr.contains("from fmt, build, test, clippy, doc, lint-fixtures, lint-map, content, coverage, deny, portal-assets, notices; not 'docs'"),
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

/// A Cargo that stands in for the real one: `test` waits until `clippy` has run, and `clippy`
/// waits until `test` has started, and each fails after ten seconds. Both succeed only when the
/// two run at the same time. `FAKE_CLIPPY_SECONDS` makes `clippy` last longer.
#[cfg(unix)]
fn overlapping_cargo(name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let scratch =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).expect("create the scratch directory");
    let cargo = scratch.join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\n\
         dir=$(dirname \"$0\")\n\
         wait_for() {\n  \
           i=0\n  \
           while [ ! -e \"$dir/$1\" ]; do\n    \
             i=$((i + 1))\n    \
             [ $i -gt 100 ] && echo \"no $1 beside this step\" >&2 && exit 1\n    \
             sleep 0.1\n  \
           done\n\
         }\n\
         case \"$1\" in\n  \
           test) : > \"$dir/test-started\"; wait_for clippy-ran ;;\n  \
           clippy) wait_for test-started; sleep \"${FAKE_CLIPPY_SECONDS:-0}\"; : > \"$dir/clippy-ran\" ;;\n\
         esac\n\
         exit 0\n",
    )
    .expect("write the stand-in Cargo");
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))
        .expect("make the stand-in Cargo executable");
    cargo
}

/// The steps after `test` run while it runs. With a Cargo whose `test` can only finish after
/// `clippy` has run, the suite passes only when the two overlap.
#[cfg(unix)]
#[test]
fn the_steps_after_the_tests_run_while_the_tests_run() {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("ci")
        .env("CARGO", overlapping_cargo("overlap"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(
        stdout.contains(
            "Runs clippy, doc, lint-fixtures, lint-map, content, coverage, deny, portal-assets, notices beside test, and prints their output after its result.\n==> test: "
        ),
        "{stdout}"
    );
    assert!(stdout.ends_with("all 12 steps passed\n"), "{stdout}");
}

/// A test of the workspace can run `cargo xtask ci` while an outer run's steps beside the tests
/// write their files. The runs don't share files: the run whose `clippy` ends first doesn't
/// take away the output of the other.
#[cfg(unix)]
#[test]
fn two_runs_at_once_keep_their_own_output() {
    let cargo = overlapping_cargo("two-runs");
    let start = |seconds: &str| {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("ci")
            .env("CARGO", &cargo)
            .env("FAKE_CLIPPY_SECONDS", seconds)
            .output()
            .unwrap()
    };
    let (short, long) = std::thread::scope(|scope| {
        let short = scope.spawn(|| start("0.3"));
        let long = scope.spawn(|| start("1.5"));
        (short.join().unwrap(), long.join().unwrap())
    });
    for out in [short, long] {
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{stdout}");
        assert!(stdout.ends_with("all 12 steps passed\n"), "{stdout}");
    }
}
