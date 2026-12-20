use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Builds `azure-double`, then runs the portal's AI-Scan check against it.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
pub(super) fn run() -> Result<(), Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--locked", "--package", "azure-double"])
        .current_dir(&root)
        .status()?;
    if !status.success() {
        return Err(format!("building azure-double failed: {status}").into());
    }
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let executable = target.join(format!("debug/azure-double{}", env::consts::EXE_SUFFIX));
    let status = Command::new("node")
        .arg("ai-scan.mjs")
        .current_dir(root.join("portal"))
        .env("AZURE_DOUBLE", executable)
        .status()
        .map_err(|error| format!("could not start node; check that Node.js is on PATH: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("AI-Scan check failed: {status}; see portal/ai-scan-report").into())
    }
}
