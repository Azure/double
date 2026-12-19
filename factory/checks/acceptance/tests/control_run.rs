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

/// A copy of the sample suite whose runner names the test behind `product-answers`.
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
    let to = r#"{"id": "product-answers", "outcome": outcome("http://127.0.0.1:8080/"), "tests": ["run.py::test_product_answers"]}"#;
    text = text.replacen(from, to, 1);
    let path = env::temp_dir().join(format!("control-run-{}-named.toml", std::process::id()));
    fs::write(&path, text).expect("write the suite");
    path
}

fn outcome<'a>(list: &'a Value, id: &str) -> &'a Value {
    &list
        .as_array()
        .expect("a list of scenario results")
        .iter()
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("no result for {id}"))["outcome"]
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn control_product_fails_the_scenarios_that_reach_the_product() {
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

    // The sample's app-answers asks the sample app, not the product, so it passes under control.
    let control = &report["control"]["scenarios"];
    assert_eq!(outcome(control, "app-answers"), "passed", "{report:#}");
    assert_ne!(outcome(control, "product-answers"), "passed", "{report:#}");
    assert_ne!(
        outcome(control, "name-resolves-locally"),
        "passed",
        "{report:#}"
    );
    assert!(report["control"]["run"].is_string(), "{report:#}");

    assert_eq!(
        report["reasons"],
        json!([
            "required scenario app-answers passed against a control product that closes every connection, so its test never reaches the product"
        ])
    );
}
