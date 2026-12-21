//! Explicit engine checks for the isolated CI command.

#[path = "support/manifests.rs"]
mod manifests;

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn runtime() -> String {
    let runtime = env::var("DOUBLE_TEST_RUNTIME").expect("set DOUBLE_TEST_RUNTIME=podman");
    assert_eq!(runtime, "podman", "Azure Double uses Podman only");
    runtime
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf()
}

fn checked(out: &Output) -> String {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout.clone()).expect("UTF-8 command output")
}

fn assert_no_resources(runtime: &str, id: &str) {
    for (kind, list) in [
        ("container", vec!["ls", "-a", "-q"]),
        ("image", vec!["ls", "-q"]),
        ("network", vec!["ls", "-q"]),
        ("volume", vec!["ls", "-q"]),
    ] {
        let filter = format!("label=org.azure.double.run={id}");
        let value = checked(
            &Command::new(runtime)
                .arg(kind)
                .args(list)
                .args(["--filter", &filter])
                .output()
                .expect("list labeled resources"),
        );
        writeln!(
            io::stdout().lock(),
            "{kind} leftovers ({filter}): {value:?}"
        )
        .expect("write inventory");
        assert_eq!(value.trim(), "");
    }
}

/// Runs `cargo xtask ci --runtime podman` and checks the run: its summary line, its saved
/// manifest and the cleanup of every resource it made. `steps` names the steps for the run, and
/// `None` runs the whole suite.
fn acceptance(steps: Option<&str>, summary: &str) {
    let runtime = runtime();
    let mut command = Command::new(env!("CARGO"));
    command.args(["xtask", "ci", "--runtime", &runtime]);
    match steps {
        Some(steps) => command.env("DOUBLE_TEST_CI_STEPS", steps),
        None => command.env_remove("DOUBLE_TEST_CI_STEPS"),
    };
    let result = command
        .current_dir(root())
        .output()
        .expect("run the isolated CI command");
    let output = String::from_utf8_lossy(&result.stdout);
    writeln!(io::stdout().lock(), "{output}").expect("write the output");
    let id = output
        .lines()
        .find_map(|s| s.strip_prefix("Run ID: "))
        .expect("the outer run prints its ID");
    checked(&result);
    assert!(output.contains(summary), "{output}");
    let versions = root().join("target/hermetic").join(id).join("manifest");
    let latest = manifests::newest(&versions)
        .expect("read the manifest folder")
        .expect("the run saved a manifest");
    let manifest = fs::read_to_string(latest).expect("read the manifest");
    writeln!(io::stdout().lock(), "{manifest}").expect("write the manifest");
    let doc: Value = serde_json::from_str(&manifest).expect("the manifest is JSON");
    assert_eq!(doc["run"], id);
    assert_eq!(doc["runtime"], runtime);
    assert!(
        doc["resources"]
            .as_array()
            .expect("the manifest lists its resources")
            .iter()
            .any(|r| r["kind"] == "image")
    );
    assert_no_resources(&runtime, id);
}

/// The whole suite through the isolated run. The CI workflow runs it on a push to `main`.
#[test]
fn single_runtime_acceptance() {
    acceptance(None, "all 12 steps passed");
}

/// The isolated run with one quick step. The CI workflow runs it on a pull request, where the
/// `cargo xtask ci` and `cargo xtask lint` jobs already run the whole suite offline. It still provisions the image,
/// starts the offline container, saves the manifest and removes every resource.
#[test]
fn quick_runtime_acceptance() {
    acceptance(Some("fmt"), "the 1 step passed");
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn failed_acceptance(failure: &str) -> (Output, String) {
    let runtime = runtime();
    let path = env::var_os("PATH").expect("the engine is on PATH");
    let engine = env::split_paths(&path)
        .map(|dir| dir.join(format!("{runtime}{}", env::consts::EXE_SUFFIX)))
        .find(|path| path.is_file())
        .expect("the engine executable");
    let scratch =
        env::temp_dir().join(format!("double-ci-engine-{}-{failure}", std::process::id()));
    fs::create_dir(&scratch).expect("create the engine proxy directory");
    checked(
        &Command::new("rustc")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/ci_engine.rs"))
            .args(["--edition=2024", "-o"])
            .arg(scratch.join(format!("{runtime}{}", env::consts::EXE_SUFFIX)))
            .output()
            .expect("compile the engine proxy"),
    );
    let paths: Vec<PathBuf> = [scratch.clone()]
        .into_iter()
        .chain(env::split_paths(&path))
        .collect();
    let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["ci", "--runtime", &runtime])
        .env(
            "PATH",
            env::join_paths(paths).expect("prepend the engine proxy"),
        )
        .env("DOUBLE_TEST_REAL_PODMAN", engine)
        .env("DOUBLE_TEST_ENGINE_FAILURE", failure)
        // These tests check the run's failure and cleanup, which one quick step exercises.
        .env("DOUBLE_TEST_CI_STEPS", "fmt")
        .output()
        .expect("run the isolated CI command");
    fs::remove_dir_all(scratch).expect("remove the engine proxy directory");
    let output = String::from_utf8_lossy(&result.stdout);
    writeln!(io::stdout().lock(), "{output}").expect("write the isolated CI output");
    writeln!(
        io::stderr().lock(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    )
    .expect("write the isolated CI errors");
    let id = output
        .lines()
        .find_map(|line| line.strip_prefix("Run ID: "))
        .expect("the outer run prints its ID")
        .to_owned();
    (result, id)
}

#[test]
fn failed_check_preserves_failure_and_removes_resources() {
    let (result, id) = failed_acceptance("step");
    assert_eq!(result.status.code(), Some(1));
    assert_no_resources(&runtime(), &id);
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(output.contains("FAILED fmt:"), "{output}");
    assert!(!String::from_utf8_lossy(&result.stderr).contains("Cleanup failed"));
}

#[test]
fn failed_cleanup_makes_a_passing_check_fail() {
    let (result, id) = failed_acceptance("cleanup");
    let cleanup = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["run", "--runtime", &runtime(), "cleanup", &id])
        .output()
        .unwrap();
    checked(&cleanup);
    assert_no_resources(&runtime(), &id);
    assert_eq!(result.status.code(), Some(1));
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(output.contains("the 1 step passed"), "{output}");
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(error.contains("Cleanup failed"), "{error}");
    assert!(error.contains("engine cleanup unavailable"), "{error}");
}
