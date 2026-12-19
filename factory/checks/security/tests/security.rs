//! The security check runs every case against a package and names each case that fails.
#![cfg(test)]

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

const CASES: [&str; 5] = [
    "anonymous-rejected",
    "reader-cannot-write",
    "tenant-isolation",
    "unknown-token-rejected",
    "writer-can-write",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Builds one example package from this crate and returns the executable Cargo reports for it.
fn package(example: &str) -> PathBuf {
    let out = Command::new(env!("CARGO"))
        .current_dir(root())
        .args(["build", "--locked", "--message-format=json"])
        .args(["-p", "factory-security-check", "--example", example])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
        .unwrap()
}

/// Numbers each check run in this process. Tests run on parallel threads with one process ID,
/// so each run needs its own number to get its own report file.
static RUNS: AtomicUsize = AtomicUsize::new(0);

/// Runs the check on the tenant-store cases and returns its output and the report it wrote.
fn check(example: &str) -> (Output, Value) {
    check_cases(example, "tenant-store")
}

/// Runs the check on one fixtures directory and returns its output and the report it wrote.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn check_cases(example: &str, fixtures: &str) -> (Output, Value) {
    let report = std::env::temp_dir().join(format!(
        "factory-security-report-{}-{}-{example}.json",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    let out = Command::new(env!("CARGO_BIN_EXE_security"))
        .arg("--artifact")
        .arg(package(example))
        .arg("--fixtures")
        .arg(root().join("factory/fixtures/security").join(fixtures))
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    let value = fs::read(&report)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    let _ = fs::remove_file(&report);
    (out, value)
}

fn passed(report: &Value, name: &str) -> bool {
    report["cases"]
        .as_array()
        .and_then(|cases| cases.iter().find(|case| case["case"] == name))
        .unwrap_or_else(|| panic!("the report has no case `{name}`: {report:#}"))["passed"]
        .as_bool()
        .unwrap()
}

/// The tenant store meets every case, so the check passes it and reports no failure.
#[test]
fn security_passes_the_tenant_store() {
    let (out, report) = check("tenant-store");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}\n{report:#}");
    for name in CASES {
        assert!(passed(&report, name), "{report:#}");
    }
    assert_eq!(report["failed"], 0, "{report:#}");
}

/// A case states the source of the behavior it expects, in the format a specification pack uses,
/// so each expectation traces to documentation, an API contract, or client source.
#[test]
fn security_requires_a_source() {
    let (out, report) = check_cases("tenant-store", "sources");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}\n{report:#}");
    for (name, source) in [
        (
            "sourced",
            serde_json::json!({
                "location": "../tenant-store/contract.md",
                "license": "MIT",
                "version": "1"
            }),
        ),
        (
            "retrieved",
            serde_json::json!({
                "location": "../tenant-store/contract.md",
                "license": "MIT",
                "retrieved_on": "2024-02-29",
                "content": "A request without a token returns 401."
            }),
        ),
    ] {
        assert!(passed(&report, name), "{report:#}");
        let case = report["cases"]
            .as_array()
            .and_then(|cases| cases.iter().find(|case| case["case"] == name))
            .unwrap();
        assert_eq!(case["source"], source, "{report:#}");
    }
    let malformed =
        "a source with location, license and either version or retrieved_on and content";
    for (name, reason) in [
        ("unsourced", "missing field `source`"),
        ("version-and-date", malformed),
        ("invalid-date", malformed),
    ] {
        assert!(!passed(&report, name), "{report:#}");
        let line = stderr
            .lines()
            .find(|line| line.starts_with(&format!("case `{name}` failed")))
            .unwrap_or_else(|| panic!("{stderr}"));
        assert!(line.contains(reason), "{line}");
    }
}
