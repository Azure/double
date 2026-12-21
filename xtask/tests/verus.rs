//! Run the pinned verifier on the production decision and on deliberate faults.

#[path = "support/verus.rs"]
mod pilot;

use std::fs;

use pilot::{SOURCE, Scratch};

#[test]
fn verus_rechecks_the_decision_and_rejects_each_fault() {
    const PINS: &str = "xtask/ci/verus.toml";
    let pilot = Scratch::pilot("verification");
    let output = pilot.command().output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let result: serde_json::Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(result["target"], "azure_double_state::Precondition::check");
    assert!(result["verified"].as_u64().unwrap() > 0);
    assert_eq!(result["errors"], 0);
    assert!(result["duration_ms"].as_u64().unwrap() > 0);
    let pins: toml::Table = fs::read_to_string(pilot.path(PINS))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(result["verus"], pins["version"].as_str().unwrap());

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
