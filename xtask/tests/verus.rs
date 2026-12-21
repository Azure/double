//! Exercise the verification command in a disposable checkout of the pilot.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

const PROOF: &str = "crates/azure-double-state/verus/Cargo.toml";
const SOURCE: &str = "crates/azure-double-state/src/lib.rs";

struct Pilot(PathBuf);

impl Pilot {
    fn new(name: &str) -> Self {
        let dir =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("verus-{name}-{}", process::id()));
        let git = Command::new("git")
            .args(["clone", "--quiet", "--no-local", "--depth=1", "--no-tags"])
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
            .arg(&dir)
            .output()
            .expect("git starts");
        assert!(
            git.status.success(),
            "{}",
            String::from_utf8_lossy(&git.stderr)
        );
        Self(dir)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command.current_dir(&self.0).arg("verus");
        command
    }

    fn rejects(&self, file: &str, from: &str, to: &str, expected: &str) {
        let path = self.0.join(file);
        let original = fs::read_to_string(&path).expect("read the pilot input");
        let changed = original.replacen(from, to, 1);
        assert_ne!(changed, original, "no {from} in {file}");
        fs::write(&path, changed).expect("change the disposable copy");
        let output = self.command().output().expect("xtask starts");
        fs::write(path, original).expect("restore the input for the next case");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{from}: {stderr}");
        assert!(stderr.contains(expected), "expected {expected}: {stderr}");
    }
}

impl Drop for Pilot {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove the disposable checkout");
    }
}

#[test]
fn checks_the_opt_in_and_production_target_before_starting_verus() {
    let pilot = Pilot::new("inventory");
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

#[cfg(feature = "verus-tests")]
#[test]
fn verus_rechecks_the_decision_and_rejects_each_fault() {
    const PINS: &str = "xtask/ci/verus.toml";
    let pilot = Pilot::new("verification");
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
    let pins: toml::Table = fs::read_to_string(pilot.0.join(PINS))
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
