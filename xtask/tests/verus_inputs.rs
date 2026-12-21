//! Check proof inputs and command arguments without installing Verus.

#[path = "support/verus.rs"]
mod pilot;

use pilot::{SOURCE, Scratch};

const PROOF: &str = "crates/azure-double-state/verus/Cargo.toml";

#[test]
fn checks_the_opt_in_and_production_target_before_starting_verus() {
    let pilot = Scratch::pilot("inventory");
    for setting in ["", "verify = false"] {
        pilot.rejects(
            PROOF,
            "verify = true",
            setting,
            "package.metadata.verus.verify",
        );
    }
    pilot.rejects(
        "xtask/Cargo.toml",
        "[features]",
        "[package.metadata.verus]\nverify = true\n[features]",
        "xtask/Cargo.toml",
    );
    pilot.rejects(PROOF, "default = [\"verus\"]", "default = []", "default");
    pilot.rejects(PROOF, "../src/lib.rs", "../build.rs", SOURCE);
    pilot.rejects(
        "crates/azure-double-state/Cargo.toml",
        "[dependencies]",
        "[lib]\npath = \"build.rs\"\n[dependencies]",
        SOURCE,
    );
    let missing = pilot
        .command()
        .env_remove("VERUS_Z3_PATH")
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("VERUS_Z3_PATH"));
    let extra = pilot.command().arg("--no-verify").output().unwrap();
    assert_eq!(extra.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&extra.stderr).contains("Usage: cargo xtask verus"));
}
