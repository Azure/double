//! Explicit engine checks for the isolated CI command.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn runtime() -> String {
    let runtime = env::var("DOUBLE_TEST_RUNTIME").expect("set DOUBLE_TEST_RUNTIME=podman");
    assert_eq!(runtime, "podman", "Azure Double uses Podman only");
    runtime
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

#[test]
fn single_runtime_acceptance() {
    let runtime = runtime();
    let result = Command::new(env!("CARGO"))
        .args(["xtask", "ci", "--runtime", &runtime])
        .env_remove("DOUBLE_TEST_CI_STEPS")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    writeln!(io::stdout().lock(), "{output}").unwrap();
    let id = output
        .lines()
        .find_map(|s| s.strip_prefix("Run ID: "))
        .expect("the outer run prints its ID");
    checked(&result);
    assert!(output.contains("all 11 steps passed"));
    let versions = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target/hermetic")
        .join(id)
        .join("manifest");
    // The highest-numbered version is the current manifest.
    let latest = fs::read_dir(&versions)
        .unwrap()
        .filter_map(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_str()?
                .strip_suffix(".json")?
                .parse::<u64>()
                .ok()
        })
        .max()
        .expect("the run saved a manifest");
    let manifest = fs::read_to_string(versions.join(format!("{latest}.json"))).unwrap();
    writeln!(io::stdout().lock(), "{manifest}").unwrap();
    let doc: Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(doc["run"], id);
    assert_eq!(doc["runtime"], runtime);
    assert!(
        doc["resources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "image")
    );
    assert_no_resources(&runtime, id);
}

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
