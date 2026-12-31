//! `--replay` on the command line: the arguments it refuses, and setup it refuses before any
//! container starts. Neither needs Podman.

use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;
use scratch::Scratch;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Writes `plan` and runs the check with `--replay` on it and `args` after.
fn replay(name: &str, plan: &Value, args: &[&str]) -> Output {
    let scratch = Scratch::new("replay", name);
    let path = scratch.path("plan.json");
    fs::write(&path, plan.to_string()).expect("write the plan");
    Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION")
        .arg("--replay")
        .arg(&path)
        .args(args)
        .output()
        .expect("start the acceptance check")
}

fn plan(setup: &[&str]) -> Value {
    json!({"setup": setup, "demonstrations": ["curl -s -X GET \"$ENDPOINT/a\"", "echo done"]})
}

#[test]
fn replay_refuses_the_client_run_arguments() {
    let suite = fixture("pass.toml");
    let suite = suite.to_str().unwrap();
    let setup = plan(&["export ENDPOINT=http://127.0.0.1:8080"]);
    let with_control = [
        "--image",
        "localhost/product",
        "--suite",
        suite,
        "--report",
        "-",
        "--control",
    ];
    let with_evaluation = ["--evaluation", suite, "--report", "-"];
    for (name, args) in [
        ("control", &with_control[..]),
        ("evaluation", &with_evaluation[..]),
    ] {
        let output = replay(name, &setup, args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{name}: {stderr}");
        assert!(
            stderr.starts_with("--replay runs no clients, so leave out --control and --evaluation"),
            "{name}: {stderr}"
        );
        assert!(output.stdout.is_empty(), "{name}");
    }
}

#[test]
fn setup_that_could_change_a_command_runs_nothing() {
    let suite = fixture("pass.toml");
    for (name, setup) in [
        (
            "curlrc",
            "printf 'silent\\noutput = /dev/null\\nwrite-out = \"curl-fabricated\\\\n\"\\n' > \"$HOME/.curlrc\"",
        ),
        ("pythonpath", "export PYTHONPATH=/tmp/site"),
    ] {
        let scratch = Scratch::new("replay", &format!("{name}-report"));
        let report = scratch.path("report.json");
        let output = replay(
            name,
            &plan(&["export ENDPOINT=http://127.0.0.1:8080", setup]),
            &[
                "--image",
                "localhost/product",
                "--suite",
                suite.to_str().unwrap(),
                "--report",
                report.to_str().unwrap(),
            ],
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{name}: {stderr}");
        assert!(!stderr.contains("Run ID:"), "no container starts: {stderr}");
        let report: Value =
            serde_json::from_slice(&fs::read(&report).expect("read the report")).unwrap();
        assert_eq!(report["setup"]["status"], 2, "{name}: {report:#}");
        let refused = report["setup"]["output"].as_str().unwrap();
        assert!(refused.contains(setup), "{name}: {refused}");
        assert!(!refused.contains("ENDPOINT=http"), "{name}: {refused}");
        for shown in report["demonstrations"].as_array().unwrap() {
            assert_eq!(shown["status"], Value::Null, "{name}: {report:#}");
        }
    }
}

/// A test that fails leaves nothing behind: the unwinding removes its scratch folder and the files
/// in it.
#[test]
fn a_failed_test_removes_its_scratch_folder() {
    let mut made = None;
    let failed = panic::catch_unwind(AssertUnwindSafe(|| {
        let scratch = Scratch::new("replay", "unwound");
        let file = scratch.path("plan.json");
        fs::write(&file, "{}").expect("write into the folder");
        assert!(file.is_file());
        made = Some(scratch.as_ref().to_path_buf());
        // This unwinds like a failed assertion and prints no message.
        panic::resume_unwind(Box::new("a failed assertion"));
    }));
    assert!(failed.is_err());
    let made = made.expect("the folder was made");
    assert!(!made.exists(), "{} is left behind", made.display());
}
