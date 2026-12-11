//! Exercise the public asset task with a missing or failing Node.js executable.

use std::env;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{self, Command, Output};

const XTASK: &str = env!("CARGO_BIN_EXE_xtask");

fn build_with_path(path: &Path) -> std::io::Result<Output> {
    Command::new(XTASK)
        .arg("portal-assets")
        .env("PATH", path)
        .output()
}

#[test]
fn missing_node_explains_how_to_build() -> Result<(), Box<dyn Error>> {
    let result = build_with_path(&Path::new(XTASK).with_extension("missing-tools"))?;
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr)?;
    assert!(
        message.contains("node") && message.contains("PATH"),
        "{message}"
    );
    Ok(())
}

#[test]
fn failed_node_build_fails_the_task() -> Result<(), Box<dyn Error>> {
    let bin = env::current_exe()?.with_file_name(format!("portal-tools-{}", process::id()));
    fs::create_dir(&bin)?;
    // The task runner is a portable stand-in that rejects "build.mjs" as an unknown task. A hard
    // link, unlike a copy, never holds the new file open for writing, so a child that another test
    // forks meanwhile can't inherit that handle and make running it fail with `ETXTBSY`.
    fs::hard_link(XTASK, bin.join(format!("node{}", env::consts::EXE_SUFFIX)))?;
    let result = build_with_path(&bin);
    fs::remove_dir_all(bin)?;
    let result = result?;
    assert!(!result.status.success());
    let message = String::from_utf8(result.stderr)?;
    assert!(message.contains("Usage: cargo xtask"), "{message}");
    assert!(message.contains("portal asset build failed"), "{message}");
    Ok(())
}
