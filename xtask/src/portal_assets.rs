use std::error::Error;
use std::path::Path;
use std::process::Command;

pub(super) fn run() -> Result<(), Box<dyn Error>> {
    let portal = Path::new(env!("CARGO_MANIFEST_DIR")).join("../portal");
    let status = Command::new("node")
        .arg("build.mjs")
        .current_dir(portal)
        .status()
        .map_err(|error| format!("could not start node; check that Node.js is on PATH: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("portal asset build failed: {status}").into())
    }
}
