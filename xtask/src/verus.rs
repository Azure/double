//! Verify production libraries in their separate proof workspaces.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::{content, deny, moment::Moment, run::Run, succeeded};

mod list;

use list::{Proof, Target};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Inputs = BTreeMap<String, String>;

const PINS: &str = "xtask/ci/verus.toml";

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let list = match args.next() {
        None => false,
        Some(arg) if arg == "--list-manifests" && args.next().is_none() => true,
        Some(_) => return Err("Usage: cargo xtask verus [--list-manifests]".into()),
    };
    let root = content::repository()?.canonicalize()?;
    if list {
        // Preparation fetches each proof's locked crates from this list, so it reads the pins
        // exactly as the check does.
        let mut out = io::stdout().lock();
        for manifest in list::manifests(&root)? {
            writeln!(out, "{manifest}")?;
        }
        return Ok(());
    }
    let (mut before, proofs) = list::read(&root)?;
    let mut targets = Vec::new();
    for proof in &proofs {
        let (found, links) = list::check(&root, proof)?;
        before.extend(links);
        targets.push(found);
    }
    let (worker, version) = tools(&before)?;
    for proof in &proofs {
        deny::check(&root, &root.join(&proof.manifest))
            .map_err(|error| format!("{}: {error}", describe(proof)))?;
    }

    // Roots share the run's fresh build folder, so the first one compiles and verifies vstd and
    // the others reuse that build. No root reuses a result from an earlier run.
    let run = Run::at(&root)?;
    let build = run.directory("verus")?;
    let start = Moment::now();
    let mut roots = Vec::new();
    let mut failures = Vec::new();
    let mut dependency = false;
    for (proof, targets) in proofs.iter().zip(&targets) {
        let begun = Moment::now();
        let result = output(
            Command::new(&worker)
                .current_dir(&root)
                .args(["verus", "verify", "--manifest-path", &proof.manifest])
                .args(["--locked", "--offline", "--check-toolchain", "--target-dir"])
                .arg(&build)
                .env("CARGO_BUILD_BUILD_DIR", &build)
                .args(["--fwd-verus-args-to", "roots", "--"])
                .args(["--no-cheating", "--output-json", "--time"]),
        );
        let duration = begun.elapsed();
        match result.and_then(|stdout| report(&stdout, &version, targets)) {
            Ok(root) => {
                dependency |= root.dependency;
                roots.push(json!({
                    "package": proof.package, "manifest": proof.manifest,
                    "source": proof.source, "verified": root.verified,
                    "duration_ms": duration.as_millis(),
                    "targets": targets.iter().map(|t| json!({
                        "function": t.function, "mode": "exec", "success": true
                    })).collect::<Vec<_>>(),
                }));
            }
            Err(error) => failures.push(format!("{}: {error}", describe(proof))),
        }
    }
    let duration = start.elapsed();
    let cleanup = run.cleanup();
    if !failures.is_empty() {
        return Err(failures.join("\n").into());
    }
    cleanup?;
    if !dependency {
        return Err("no root verified vstd in this run's build folder".into());
    }
    if changed(&root, &before) {
        return Err(
            "The proof inputs changed during verification. Run cargo xtask verus again.".into(),
        );
    }
    let verified: u64 = roots.iter().filter_map(|r| r["verified"].as_u64()).sum();
    let summary = json!({
        "verus": version, "verified": verified, "errors": 0,
        "duration_ms": duration.as_millis(), "roots": roots
    });
    writeln!(io::stdout(), "{summary}")?;
    Ok(())
}

fn describe(proof: &Proof) -> String {
    format!("{} ({})", proof.package, proof.manifest)
}

fn output(command: &mut Command) -> Result<String> {
    let tool = command.get_program().display().to_string();
    let result = command
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .map_err(|error| format!("could not start {tool}: {error}"))?;
    succeeded(result, &tool)
}

/// Reads the inputs again, including the module files read after the first pass.
fn changed(root: &Path, before: &Inputs) -> bool {
    let Ok((mut after, _)) = list::read(root) else {
        return true;
    };
    for path in before.keys() {
        if !after.contains_key(path) {
            match fs::read_to_string(root.join(path)) {
                Ok(text) => after.insert(path.clone(), text),
                Err(_) => return true,
            };
        }
    }
    &after != before
}
#[expect(
    clippy::disallowed_methods,
    reason = "the contributor selects the unpacked Verus release"
)]
fn tools(inputs: &Inputs) -> Result<(PathBuf, String)> {
    let pins: Value = toml::from_str(&inputs[PINS])?;
    let pin = |key: &str| {
        pins[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("missing {key} in {PINS}"))
    };
    let version = pin("version")?;
    let rust = pin("rust")?;
    let z3 = pin("z3")?;
    let solver = std::env::var_os("VERUS_Z3_PATH")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.ends_with("z3"))
        .ok_or("set VERUS_Z3_PATH to the full path of z3 in the pinned Verus release")?;
    let toolchain: Value = toml::from_str(&inputs["rust-toolchain.toml"])?;
    let rustc = output(Command::new("rustc").arg("--version"))?;
    if toolchain["toolchain"]["channel"] != rust || !rustc.starts_with(&format!("rustc {rust} ")) {
        return Err(
            format!("{PINS} requires Rust {rust} in rust-toolchain.toml and on PATH").into(),
        );
    }
    let solver_version = output(Command::new(&solver).arg("-version"))?;
    if !solver_version.starts_with(&format!("Z3 version {z3} ")) {
        return Err(format!("VERUS_Z3_PATH must point to Z3 {z3} from Verus {version}").into());
    }
    // cargo-verus runs the verus driver beside it. Use the same release for all three tools.
    let driver: Value = serde_json::from_str(&output(
        Command::new(solver.with_file_name("verus")).args(["--version", "--output-json"]),
    )?)?;
    if driver["verus"]["version"] != version {
        return Err(format!("install Verus {version} as described in docs/local-checks.md").into());
    }
    Ok((solver.with_file_name("cargo-verus"), version.to_owned()))
}

/// One root's result.
#[derive(Debug)]
struct Root {
    /// Whether vstd was verified before the root, which happens once in each build folder.
    dependency: bool,
    verified: u64,
}

fn report(stdout: &str, version: &str, targets: &[Target]) -> Result<Root> {
    // Only vstd prints a text summary. The root must supply one complete JSON document.
    let (dependency, document) = match stdout.strip_prefix("verification results:: ") {
        Some(rest) => {
            let (summary, document) = rest.split_once('\n').ok_or("missing Verus root result")?;
            let count = summary
                .trim_end()
                .strip_suffix(" verified, 0 errors")
                .and_then(|n| n.parse::<u64>().ok());
            if count.is_none_or(|n| n == 0) {
                return Err(format!("invalid vstd verification summary: {summary}").into());
            }
            (true, document)
        }
        None => (false, stdout),
    };
    let data: Value = serde_json::from_str(document)
        .map_err(|error| format!("invalid Verus root result: {error}"))?;
    let results = &data["verification-results"];
    let verified = results["verified"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("Verus reported no verified functions for the root")?;
    if data["verus"]["version"] != version
        || results["success"] != true
        || results["is-verifying-entire-crate"] != true
        || results["encountered-error"] != false
        || results["encountered-vir-error"] != false
        || results["errors"] != 0
    {
        return Err(format!(
            "expected a full successful verification by Verus {version}: {results}"
        )
        .into());
    }
    let modules = data["times-ms"]["smt"]["smt-run-module-times"]
        .as_array()
        .ok_or("missing Verus module times")?;
    let mut functions = Vec::new();
    for module in modules {
        functions.extend(
            module["function-breakdown"]
                .as_array()
                .ok_or("missing Verus function breakdown")?,
        );
    }
    for target in targets {
        let found: Vec<_> = functions
            .iter()
            .filter(|f| f["function"] == target.reported.as_str())
            .collect();
        if !matches!(found.as_slice(), [f] if f["mode:"] == "exec" && f["success"] == true) {
            let reported = if target.reported == target.function {
                String::new()
            } else {
                format!(", reported as {}", target.reported)
            };
            return Err(format!(
                "Verus verified {verified} functions. Expected one successful result for {} in exec mode{reported}, found {}.",
                target.function,
                found.len()
            )
            .into());
        }
    }
    Ok(Root {
        dependency,
        verified,
    })
}

#[cfg(test)]
mod tests;
