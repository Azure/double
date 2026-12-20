//! The control run that shows the required scenarios test the product: a control product that
//! closes every connection must fail them.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

/// Files a test writes, removed when the test ends, whether it passes or fails.
struct Scratch(Vec<PathBuf>);

impl Drop for Scratch {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

const IMAGE: &str = "mcr.microsoft.com/azurelinux/base/python@sha256:8c6133f05d3247d5a6ae893737dc5a442c56c8315d5e6bdc2a05882696ef7545";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// A copy of the sample suite whose runner names the test behind `product-answers` and records
/// why that test failed when the product doesn't answer. The sample's other scenarios keep their
/// outcomes: `app-answers` asks the sample app, and `name-resolves-locally` reports an error, not
/// a failure, when its request gets no answer.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn named_suite() -> PathBuf {
    let mut text = fs::read_to_string(fixture("pass.toml")).expect("read the sample suite");
    let pack = fixture("pass-pack.json");
    text = text.replacen(
        "pack = \"pass-pack.json\"",
        &format!("pack = '{}'", pack.display()),
        1,
    );
    let from = r#"{"id": "product-answers", "outcome": outcome("http://127.0.0.1:8080/")}"#;
    assert!(
        text.contains(from),
        "the sample runner reports product-answers"
    );
    let to = r#"{"id": "product-answers", **checked("http://127.0.0.1:8080/"), "tests": ["run.py::test_product_answers"]}"#;
    text = text.replacen(from, to, 1);
    let from = "import json, urllib.request\n";
    assert!(text.contains(from), "the sample runner imports urllib");
    let to = r#"import json, urllib.request

def checked(url):
    try:
        with urllib.request.urlopen(url, timeout=10) as response:
            return {"outcome": "passed" if response.status == 200 else "failed"}
    except OSError as error:
        return {"outcome": "failed", "detail": f"{type(error).__name__}: {error}"}
"#;
    text = text.replacen(from, to, 1);
    let path = env::temp_dir().join(format!("control-run-{}-named.toml", std::process::id()));
    fs::write(&path, text).expect("write the suite");
    path
}

/// A copy of the sample suite whose runner writes its results only when the product answers, so
/// under control it exits without results.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn silent_suite() -> PathBuf {
    let mut text = fs::read_to_string(fixture("pass.toml")).expect("read the sample suite");
    let pack = fixture("pass-pack.json");
    text = text.replacen(
        "pack = \"pass-pack.json\"",
        &format!("pack = '{}'", pack.display()),
        1,
    );
    let from = "with open(\"/tmp/results.json\", \"w\") as results:\n";
    assert!(text.contains(from), "the sample runner writes its results");
    let to = format!(
        "if outcome(\"http://127.0.0.1:8080/\") != \"passed\":\n    raise SystemExit(3)\n{from}"
    );
    text = text.replacen(from, &to, 1);
    let path = env::temp_dir().join(format!("control-run-{}-silent.toml", std::process::id()));
    fs::write(&path, text).expect("write the suite");
    path
}

fn field<'a>(list: &'a Value, id: &str, name: &str) -> &'a Value {
    &list
        .as_array()
        .expect("a list of scenario results")
        .iter()
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("no result for {id}"))[name]
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn control_product_needs_a_recorded_failure_for_each_required_scenario() {
    let suite = named_suite();
    let report = env::temp_dir().join(format!("control-run-{}-report.json", std::process::id()));
    let _scratch = Scratch(vec![suite.clone(), report.clone()]);
    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .args(["--image", IMAGE, "--suite"])
        .arg(&suite)
        .arg("--report")
        .arg(&report)
        .arg("--control")
        .output()
        .expect("start the acceptance check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    writeln!(io::stdout().lock(), "{}\n{stderr}", output.status).expect("write the run log");
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    let report: Value =
        serde_json::from_slice(&fs::read(&report).expect("read the report")).expect("JSON");

    let tested = report["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == "product-answers")
        .unwrap();
    assert_eq!(tested["tests"], json!(["run.py::test_product_answers"]));

    // Only product-answers records a failure under control. The sample's app-answers asks the
    // sample app, not the product, so it passes, and name-resolves-locally reports an error.
    // Neither shows that its test fails without the product.
    let control = &report["control"]["scenarios"];
    assert_eq!(
        field(control, "app-answers", "outcome"),
        "passed",
        "{report:#}"
    );
    assert_eq!(
        field(control, "name-resolves-locally", "outcome"),
        "error",
        "{report:#}"
    );
    assert_eq!(
        field(control, "product-answers", "outcome"),
        "failed",
        "{report:#}"
    );
    let detail = field(control, "product-answers", "detail")
        .as_str()
        .expect("the control records why product-answers failed");
    assert!(
        detail.to_lowercase().contains("connection"),
        "product-answers failed because the product closed the connection: {report:#}"
    );
    assert!(report["control"]["run"].is_string(), "{report:#}");

    assert_eq!(
        report["reasons"],
        json!([
            "required scenario app-answers passed against a control product that closes every connection, so its test never reaches the product",
            "required scenario name-resolves-locally had an error against a control product that closes every connection; only a recorded failure shows that its test needs the product",
        ])
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn control_in_which_no_runner_gave_results_is_rejected() {
    let suite = silent_suite();
    let report = env::temp_dir().join(format!("control-run-{}-silent.json", std::process::id()));
    let _scratch = Scratch(vec![suite.clone(), report.clone()]);
    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .args(["--image", IMAGE, "--suite"])
        .arg(&suite)
        .arg("--report")
        .arg(&report)
        .arg("--control")
        .output()
        .expect("start the acceptance check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    writeln!(io::stdout().lock(), "{}\n{stderr}", output.status).expect("write the run log");
    let report: Value =
        serde_json::from_slice(&fs::read(&report).expect("read the report")).expect("JSON");
    assert_eq!(output.status.code(), Some(1), "{report:#}");

    // The product run gave results, so only the control's lack of them is a reason.
    let reasons = report["reasons"].as_array().expect("a list of reasons");
    assert_eq!(reasons.len(), 1, "{report:#}");
    let reason = reasons[0].as_str().unwrap();
    assert!(
        reason.starts_with(
            "no runner gave results against the control product: runner gave no results \
             (exit status 3): "
        ),
        "{report:#}"
    );
    for id in ["product-answers", "app-answers", "name-resolves-locally"] {
        assert_eq!(
            field(&report["control"]["scenarios"], id, "outcome"),
            "missing",
            "{report:#}"
        );
    }
}
