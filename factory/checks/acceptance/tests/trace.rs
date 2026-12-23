//! Refuse required scenarios that don't trace to a cited source and a client release the suite
//! runs. The refusals happen before any container starts, so only the last test needs Podman.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

mod support;

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn scratch(name: &str) -> String {
    format!("trace-{}-{name}", std::process::id())
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read JSON")).expect("parse JSON")
}

/// Writes a copy of a fixture suite and its pack to the temporary directory. The copied suite
/// names the copied pack, and `edit` changes the pack's scenarios first.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn suite_with_pack(suite: &str, pack: &str, edit: impl FnOnce(&mut Vec<Value>)) -> PathBuf {
    let mut scenarios = read_json(&fixture(pack))["scenarios"]
        .as_array()
        .expect("the pack lists scenarios")
        .clone();
    edit(&mut scenarios);
    let pack_name = scratch(pack);
    let pack_text = serde_json::to_string_pretty(&json!({"scenarios": scenarios}))
        .expect("serialize the pack copy");
    fs::write(env::temp_dir().join(&pack_name), pack_text).expect("write the pack copy");
    let text = fs::read_to_string(fixture(suite)).expect("read the suite");
    let from = format!("pack = \"{pack}\"");
    assert!(text.contains(&from), "{suite} has no `{from}`");
    let path = env::temp_dir().join(scratch(suite));
    let to = format!("pack = \"{pack_name}\"");
    fs::write(&path, text.replacen(&from, &to, 1)).expect("write the suite copy");
    path
}

fn case<'a>(scenarios: &'a mut [Value], id: &str) -> &'a mut Value {
    scenarios
        .iter_mut()
        .map(|scenario| &mut scenario["case"])
        .find(|case| case["id"] == id)
        .unwrap_or_else(|| panic!("the pack has no case {id}"))
}

/// The check on `suite`, writing `report`, with Podman's default capabilities as the engine's
/// defaults, whatever the engine host's containers.conf files set.
fn check(suite: &Path, report: &Path) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION")
        .args(["--image", IMAGE, "--suite"])
        .arg(suite)
        .arg("--report")
        .arg(report)
        .env("CONTAINERS_CONF_OVERRIDE", support::defaults())
        .output()
        .expect("start the acceptance check");
    writeln!(
        io::stdout().lock(),
        "=== {}: {}\n{}",
        suite.display(),
        output.status,
        String::from_utf8_lossy(&output.stderr)
    )
    .expect("write the run log");
    output
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn untraced_scenarios_are_refused() {
    let suite = suite_with_pack("counts.toml", "counts-pack.json", |scenarios| {
        scenarios.retain(|scenario| scenario["case"]["id"] != "product-answers");
        case(scenarios, "skipped-scenario")["expected_result"] =
            json!({"status": "undetermined", "investigation": "sample-question"});
        case(scenarios, "error-scenario")["client"]["version"] = json!("3.11.9");
        case(scenarios, "missing-scenario")
            .as_object_mut()
            .unwrap()
            .remove("client");
    });
    let report = env::temp_dir().join(scratch("untraced.json"));
    let output = check(&suite, &report);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        !stderr.contains("Run ID:"),
        "no harness run starts: {stderr}"
    );
    let report = read_json(&report);
    assert_eq!(report["accepted"], false);
    assert!(report.get("run").is_none(), "{report:#}");
    assert_eq!(
        report["reasons"],
        json!([
            "required scenario product-answers has no case in the specification pack",
            "required scenario skipped-scenario has no settled expected result (undetermined; investigation sample-question)",
            "required scenario error-scenario targets python 3.11.9, which no suite client declares",
            "required scenario missing-scenario names no client release",
        ])
    );
    for reason in report["reasons"].as_array().unwrap() {
        assert!(stderr.contains(reason.as_str().unwrap()), "{stderr}");
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn invalid_pack_cannot_run() {
    let suite = suite_with_pack("pass.toml", "pass-pack.json", |scenarios| {
        case(scenarios, "app-answers")["expected"] = json!("Status 200.");
    });
    let report = env::temp_dir().join(scratch("invalid.json"));
    let output = check(&suite, &report);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("is not a valid specification pack") && stderr.contains("unknown field"),
        "{stderr}"
    );
    assert!(!stderr.contains("Run ID:"), "{stderr}");
    assert!(!report.exists(), "no report for a run that couldn't start");
}

/// Removes a test's own directory when the test ends, whether it passes or not.
struct Private(PathBuf);

impl Drop for Private {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn unknown_suite_keys_are_still_refused() {
    // `addresses` is a suite key, so a misspelled key that would silently add nothing, or a key
    // the check doesn't define, still stops the check before a container starts. The suite is
    // read before its pack, so the copies need no pack beside them.
    let dir = Private(Path::new(env!("CARGO_TARGET_TMPDIR")).join(scratch("unknown-keys")));
    fs::create_dir_all(&dir.0).expect("create the test directory");
    let text = fs::read_to_string(fixture("pass.toml")).expect("read the suite");
    for key in ["adresses", "networks"] {
        let edited = dir.0.join(format!("{key}.toml"));
        let line = format!("{key} = [\"169.254.169.254\"]\n");
        fs::write(&edited, format!("{line}{text}")).expect("write the edited suite");
        let report = dir.0.join(format!("{key}.json"));
        let output = check(&edited, &report);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{key}: {stderr}");
        assert!(
            stderr.contains("invalid suite") && stderr.contains(&format!("unknown field `{key}`")),
            "{key}: {stderr}"
        );
        assert!(!stderr.contains("Run ID:"), "{key}: {stderr}");
        assert!(
            !report.exists(),
            "{key}: no report for a run that couldn't start"
        );
    }
}

/// Runs the check on an evaluation file that it writes in `dir`: `--evaluation` names it, and
/// `--report -` means standard output only. The check runs in the test's own working directory,
/// the package's directory, because it runs the pack validator of the workspace that holds its
/// working directory, as it does in a service worktree. `dir` is outside that workspace when the
/// build's target directory is, as in the build image.
fn evaluated(dir: &Path, evaluation: &Value) -> Output {
    let path = dir.join("evaluation.json");
    fs::write(&path, evaluation.to_string()).expect("write the evaluation");
    Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION")
        .arg("--evaluation")
        .arg(&path)
        .args(["--report", "-"])
        .output()
        .expect("start the acceptance check")
}

/// A private directory in the build's temporary directory holding `suite.toml`, a copy of the
/// fixture `suite`, beside its pack with `edit` applied. Its own directory keeps it apart from
/// other copies.
fn suite_copy(name: &str, suite: &str, pack: &str, edit: impl FnOnce(&mut Vec<Value>)) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(scratch(name));
    fs::create_dir_all(&dir).expect("create the suite's directory");
    let mut scenarios = read_json(&fixture(pack))["scenarios"]
        .as_array()
        .expect("the pack lists scenarios")
        .clone();
    edit(&mut scenarios);
    let text = serde_json::to_string_pretty(&json!({"scenarios": scenarios}))
        .expect("serialize the pack copy");
    fs::write(dir.join(pack), text).expect("place the pack");
    fs::copy(fixture(suite), dir.join("suite.toml")).expect("place the suite");
    dir
}

#[test]
fn evaluation_option_reads_the_evaluation() {
    let dir = suite_copy(
        "evaluation",
        "counts.toml",
        "counts-pack.json",
        |scenarios| {
            scenarios.retain(|scenario| scenario["case"]["id"] != "product-answers");
        },
    );
    let evaluation = json!({
        "package": { "image": IMAGE.rsplit_once('@').unwrap().1, "suite": dir.join("suite.toml") }
    });
    let output = evaluated(&dir, &evaluation);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    let report: Value = serde_json::from_slice(&output.stdout).expect("the report is on stdout");
    assert_eq!(report["accepted"], false);
    assert_eq!(
        report["reasons"][0],
        "required scenario product-answers has no case in the specification pack"
    );
    assert!(!Path::new("-").exists(), "`--report -` writes no file");

    let unsuited = json!({ "package": { "image": evaluation["package"]["image"] } });
    let output = evaluated(&dir, &unsuited);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("package.suite") && stderr.contains("check-and-repair"),
        "{stderr}"
    );

    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION")
        .current_dir(&dir)
        .args([
            "--image",
            "evaluation.json",
            "--suite",
            "suite.toml",
            "--report",
            "-",
        ])
        .output()
        .expect("start the acceptance check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("--evaluation"), "{stderr}");
    fs::remove_dir_all(&dir).expect("remove the suite's directory");
}

/// The engine reads a timeout of zero as no limit, so the check takes only a positive number.
#[test]
fn a_timeout_that_is_not_a_positive_number_of_seconds_is_invalid() {
    for timeout in ["soon", "0", "-5", "1.5"] {
        let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
            .env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION")
            .args(["--image", IMAGE, "--suite", "suite.toml", "--report", "-"])
            .args(["--timeout", timeout])
            .current_dir(env!("CARGO_TARGET_TMPDIR"))
            .output()
            .expect("start the acceptance check");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{timeout}: {stderr}");
        assert!(
            stderr.starts_with(&format!(
                "--timeout takes a whole number of seconds above zero, not {timeout}\n"
            )),
            "{stderr}"
        );
    }
}

/// The check runs the product, and with `--control` a control product; it takes no other
/// image to run the suite against.
#[test]
fn only_the_product_and_the_control_run() {
    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .env_remove("DOUBLE_FACTORY_ENGINE_ADMISSION")
        .args(["--image", IMAGE, "--suite", "suite.toml", "--report", "-"])
        .args(["--control", "--other", &format!("name={IMAGE}")])
        .current_dir(env!("CARGO_TARGET_TMPDIR"))
        .output()
        .expect("start the acceptance check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.starts_with("unknown argument --other\n"), "{stderr}");
    assert!(
        !stderr.contains("NAME=IMAGE"),
        "the usage offers no such option: {stderr}"
    );
    assert!(!stderr.contains("Run ID:"), "{stderr}");
}

#[cfg(feature = "engine")]
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn scenarios_trace_to_sources() {
    let report = env::temp_dir().join(scratch("traced.json"));
    let output = check(&fixture("pass.toml"), &report);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let report = read_json(&report);
    assert_eq!(report["accepted"], true, "{report:#}");
    assert!(
        report["pack"].as_str().unwrap().ends_with("pass-pack.json"),
        "{report:#}"
    );
    let pack = read_json(&fixture("pass-pack.json"));
    let required = ["product-answers", "app-answers", "name-resolves-locally"];
    let traced = report["trace"].as_object().unwrap();
    assert_eq!(traced.len(), required.len(), "{report:#}");
    for id in required {
        let case = pack["scenarios"]
            .as_array()
            .unwrap()
            .iter()
            .map(|scenario| &scenario["case"])
            .find(|case| case["id"] == id)
            .unwrap();
        let trace = &traced[id];
        assert_eq!(trace["source"], case["source"], "{id}");
        assert_eq!(trace["api_version"], "HTTP/1.0", "{id}");
        assert_eq!(
            trace["client"],
            json!({"name": "python", "version": "3.12.16"})
        );
        assert_eq!(trace["level"], "inventoried", "{id}");
        assert_eq!(trace["expected_result"], case["expected_result"], "{id}");
    }
}
