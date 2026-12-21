//! Runs the container engine to completion and captures what it printed.

use std::process::{Command, Output, Stdio};

/// Runs `engine` with `args` and standard input closed.
pub(crate) fn output(engine: &str, args: &[&str]) -> Result<Output, String> {
    Command::new(engine)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("could not start {engine}: {error}"))
}

/// Runs `engine` with `args` and fails with its standard error when it exits unsuccessfully.
pub(crate) fn output_ok(engine: &str, args: &[&str]) -> Result<Output, String> {
    let output = output(engine, args)?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "{engine} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}
