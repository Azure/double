//! The trace from each required scenario to its specification: a cited source, a settled
//! expected result, and the client release the scenario targets.

use std::collections::BTreeSet;
use std::fs::File;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::suite::Suite;
use factory_build_image::Cargo;

/// Checks the pack with the factory's pack validator, then traces each required scenario.
///
/// Returns the trace for the report and a reason for each required scenario that has no case,
/// has no settled expected result, or targets a client release that no suite client declares.
pub fn trace(suite: &Suite, pack: &Path, cargo: &Cargo) -> Result<(Value, Vec<String>), String> {
    let rows = validate(pack, cargo)?;
    let releases: BTreeSet<(&str, &str)> = suite
        .client
        .iter()
        .flat_map(|c| c.versions.iter())
        .map(|(name, version)| (name.as_str(), version.as_str()))
        .collect();
    let mut traced = Map::new();
    let mut reasons = Vec::new();
    for id in &suite.required {
        let Some(row) = rows.iter().find(|row| row["scenario"] == id.as_str()) else {
            reasons.push(format!(
                "required scenario {id} has no case in the specification pack"
            ));
            continue;
        };
        let case = &row["evidence"]["case"];
        if let Some(route) = row["investigation"].as_str() {
            let level = row["level"].as_str().unwrap_or_default();
            reasons.push(format!(
                "required scenario {id} has no settled expected result ({level}; investigation {route})"
            ));
        }
        let client = &case["client"];
        match (client["name"].as_str(), client["version"].as_str()) {
            (Some(name), Some(version)) if releases.contains(&(name, version)) => {}
            (Some(name), Some(version)) => reasons.push(format!(
                "required scenario {id} targets {name} {version}, which no suite client declares"
            )),
            _ => reasons.push(format!("required scenario {id} names no client release")),
        }
        traced.insert(
            id.clone(),
            json!({"source": case["source"], "api_version": case["api_version"],
                "client": client, "level": row["level"],
                "expected_result": case["expected_result"]}),
        );
    }
    Ok((Value::Object(traced), reasons))
}

/// Runs the factory's pack validator, which reads the pack on standard input and prints one
/// checked row per scenario.
fn validate(pack: &Path, cargo: &Cargo) -> Result<Vec<Value>, String> {
    let input = File::open(pack).map_err(|e| format!("{}: {e}", pack.display()))?;
    let out = cargo
        .command()?
        .args([
            "run",
            "-q",
            "--locked",
            "-p",
            "factory-schemas",
            "--",
            "validate",
        ])
        .stdin(input)
        .output()
        .map_err(|e| format!("start the pack validator: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{} is not a valid specification pack: {}",
            pack.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("pack validator output: {e}"))
}
