//! Verify the state store's production library in its separate proof workspace.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::{cargo, content, deny, moment::Moment, run::Run, succeeded};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Inputs = BTreeMap<String, String>;

const PROOF: &str = "crates/azure-double-state/verus/Cargo.toml";
const SOURCE: &str = "crates/azure-double-state/src/lib.rs";
const DECISION: &str = "azure_double_state::Precondition::check";
const PINS: &str = "xtask/ci/verus.toml";

pub(super) fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    if args.next().is_some() {
        return Err("Usage: cargo xtask verus".into());
    }
    let root = content::repository()?.canonicalize()?;
    let before = inputs(&root)?;
    check_library(&root, "Cargo.toml", "azure-double-state")?;
    check_library(&root, PROOF, "azure-double-state-proof")?;
    let (worker, version) = tools(&before)?;
    deny::check(&root, &root.join(PROOF))?;

    let run = Run::at(&root)?;
    let target = run.directory("verus")?;
    let start = Moment::now();
    let result = output(
        Command::new(worker)
            .current_dir(&root)
            .args(["verus", "verify", "--manifest-path", PROOF])
            .args(["--locked", "--offline", "--check-toolchain", "--target-dir"])
            .arg(&target)
            .env("CARGO_BUILD_BUILD_DIR", &target)
            .args(["--fwd-verus-args-to", "roots", "--"])
            .args(["--no-cheating", "--output-json", "--time"]),
    );
    let duration = start.elapsed();
    let cleanup = run.cleanup();
    let verified = report(&result?, &version)?;
    cleanup?;
    if inputs(&root)? != before {
        return Err(
            "The proof inputs changed during verification. Run cargo xtask verus again.".into(),
        );
    }
    let summary = json!({
        "target": DECISION, "verus": version, "verified": verified,
        "errors": 0, "duration_ms": duration.as_millis()
    });
    writeln!(io::stdout(), "{summary}")?;
    Ok(())
}

fn output(command: &mut Command) -> Result<String> {
    let tool = command.get_program().display().to_string();
    let result = command
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .map_err(|error| format!("could not start {tool}: {error}"))?;
    succeeded(result, &tool)
}

// The proof workspace isn't a member of the product workspace. Include new manifests
// in the working tree, but leave out dependency policy and lint fixtures.
fn inputs(root: &Path) -> Result<Inputs> {
    let manifests = output(Command::new("git").current_dir(root).args([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
        "Cargo.toml",
        "**/Cargo.toml",
        ":!tests",
    ]))?;
    let mut inputs = Inputs::new();
    let mut enabled = Vec::new();
    for path in manifests.split_terminator('\0').chain([
        SOURCE,
        "crates/azure-double-state/verus/Cargo.lock",
        PINS,
        "rust-toolchain.toml",
        "deny.toml",
    ]) {
        let text = fs::read_to_string(root.join(path))
            .map_err(|error| format!("cannot read {path}: {error}"))?;
        if path.ends_with("Cargo.toml") {
            let manifest: Value =
                toml::from_str(&text).map_err(|error| format!("cannot parse {path}: {error}"))?;
            if manifest["package"]["metadata"]["verus"]["verify"] == true {
                enabled.push(path);
            }
        }
        inputs.insert(path.to_owned(), text);
    }
    if enabled != [PROOF] {
        return Err(format!(
            "expected package.metadata.verus.verify = true only in {PROOF}; found {enabled:?}"
        )
        .into());
    }
    Ok(inputs)
}

fn check_library(root: &Path, manifest: &str, name: &str) -> Result<()> {
    let metadata: Value = serde_json::from_str(&output(
        Command::new(cargo())
            .current_dir(root)
            .args([
                "metadata",
                "--locked",
                "--offline",
                "--no-deps",
                "--format-version=1",
            ])
            .args(["--manifest-path", manifest]),
    )?)?;
    let package = metadata["packages"]
        .as_array()
        .and_then(|packages| packages.iter().find(|package| package["name"] == name))
        .ok_or_else(|| format!("{manifest} must include {name}"))?;
    if manifest == PROOF
        && (package["features"]["default"] != json!(["verus"])
            || package["features"]["verus"] != json!(["dep:vstd"]))
    {
        return Err(format!("{PROOF} must enable verus and its vstd dependency by default").into());
    }
    let source = package["targets"]
        .as_array()
        .and_then(|targets| {
            targets.iter().find(|target| {
                target["kind"] == json!(["lib"]) && target["name"] == "azure_double_state"
            })
        })
        .and_then(|target| target["src_path"].as_str());
    let source = source
        .map(fs::canonicalize)
        .transpose()
        .map_err(|error| format!("cannot resolve the library source for {name}: {error}"))?;
    if source.as_deref() != Some(&root.join(SOURCE)) {
        return Err(format!("{name} must build its library from {SOURCE}").into());
    }
    Ok(())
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

fn report(stdout: &str, version: &str) -> Result<u64> {
    // Only vstd prints a text summary. The root must supply one complete JSON document.
    let (summary, document) = stdout.split_once('\n').ok_or("missing Verus root result")?;
    let dependency = summary
        .trim_end()
        .strip_prefix("verification results:: ")
        .and_then(|s| s.strip_suffix(" verified, 0 errors"))
        .and_then(|n| n.parse::<u64>().ok());
    if dependency.is_none_or(|n| n == 0) {
        return Err(format!("invalid vstd verification summary: {summary}").into());
    }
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
    let mut decisions = Vec::new();
    for module in modules {
        let functions = module["function-breakdown"]
            .as_array()
            .ok_or("missing Verus function breakdown")?;
        decisions.extend(functions.iter().filter(|f| f["function"] == DECISION));
    }
    if !matches!(decisions.as_slice(), [f] if f["mode:"] == "exec" && f["success"] == true) {
        return Err(format!(
            "Verus verified {verified} functions. Expected one successful result for {DECISION} in exec mode."
        )
        .into());
    }
    Ok(verified)
}

#[cfg(test)]
mod tests;
