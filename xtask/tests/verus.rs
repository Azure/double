//! Run the pinned verifier on the production decision and on deliberate faults.

#[path = "support/verus.rs"]
mod pilot;
#[path = "support/verus_report.rs"]
mod report;

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use pilot::{SOURCE, Scratch};

const PINS: &str = "xtask/ci/verus.toml";

fn pins(pilot: &Scratch) -> toml::Table {
    fs::read_to_string(pilot.path(PINS))
        .expect("read the verifier pins")
        .parse()
        .expect("the pins are TOML")
}

fn verified(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("UTF-8 output");
    let result: Value = serde_json::from_str(stdout.lines().last().expect("the proof summary"))
        .expect("a JSON summary");
    assert_eq!(result["target"], "azure_double_state::Precondition::check");
    assert!(result["verified"].as_u64().is_some_and(|n| n > 0));
    assert_eq!(result["errors"], 0);
    result
}

#[test]
fn verus_reports_the_verified_decision() {
    let pilot = Scratch::pilot("verification");
    let result = verified(pilot.command().output().unwrap());
    assert!(result["duration_ms"].as_u64().unwrap() > 0);
    let pins = pins(&pilot);
    assert_eq!(result["verus"], pins["version"].as_str().unwrap());
}

#[test]
fn verus_rejects_each_fault() {
    let pilot = Scratch::pilot("faults");
    let pins = pins(&pilot);
    for (tool, error) in [("version", "Verus"), ("z3", "Z3"), ("rust", "Rust")] {
        pilot.rejects(PINS, pins[tool].as_str().unwrap(), "0.0.0", error);
    }
    pilot.rejects(
        "crates/azure-double-state/verus/Cargo.lock",
        "azure-double-state-proof",
        "other-package",
        "--locked",
    );
    pilot.rejects(
        SOURCE,
        "let holds =",
        "vstd::prelude::proof! { vstd::prelude::admit(); }\n        let holds =",
        "no-cheating",
    );
    pilot.rejects(
        SOURCE,
        "found.0 == version.0",
        "found.0 != version.0",
        "postcondition",
    );
    pilot.rejects(
        SOURCE,
        "feature = \"verus\", vstd::prelude::verus_spec",
        "any(), vstd::prelude::verus_spec",
        "one successful result for azure_double_state::Precondition::check in exec mode",
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test uses the configured Verus installation"
)]
fn verus_rejects_an_input_change_during_verification() {
    let pilot = Scratch::pilot("input-change");
    let tools = Scratch::new("xtask-verus", "worker");
    let solver = PathBuf::from(std::env::var_os("VERUS_Z3_PATH").expect("set VERUS_Z3_PATH"));
    for tool in ["z3", "verus"] {
        symlink(solver.with_file_name(tool), tools.path(tool)).unwrap();
    }
    let root = report::root(pins(&pilot)["version"].as_str().unwrap());
    let build = Command::new("rustc")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/verus_worker.rs"))
        .args(["--edition=2024", "-o"])
        .arg(tools.path("cargo-verus"))
        .env(
            "DOUBLE_TEST_VERUS_REPORT",
            format!("{}{root}", report::DEPENDENCY),
        )
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let mut check = pilot.command();
    check
        .env("VERUS_Z3_PATH", tools.path("z3"))
        .env_remove("DOUBLE_TEST_VERUS_EDIT");
    let accepted = verified(check.output().unwrap());
    assert_eq!(
        accepted["verified"],
        root["verification-results"]["verified"]
    );

    let source = pilot.path(SOURCE);
    let before = fs::read(&source).unwrap();
    let rejected = check
        .env("DOUBLE_TEST_VERUS_EDIT", &source)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        fs::read(&source).unwrap() != before,
        "the worker did not edit the source"
    );
    assert_eq!(rejected.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("The proof inputs changed during verification."),
        "{stderr}"
    );
    let stdout = String::from_utf8(rejected.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .all(|line| serde_json::from_str::<Value>(line).is_err()),
        "{stdout}"
    );
}
