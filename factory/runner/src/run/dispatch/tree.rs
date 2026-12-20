//! Stopping a dispatch program together with the processes it started.
//!
//! An agent host such as Copilot starts its own processes. Stopping only the program the runner
//! started would leave them working, and spending, after the runner moved on. On Unix the
//! program leads its own process group, and the whole group is stopped. On Windows the
//! system's `taskkill /T` stops the program's process tree. Both use the platform's own tools,
//! so the runner needs no unsafe code.
use std::{
    io,
    process::{Child, Command, Stdio},
};

/// Prepares `command` so that `stop` can reach every process it starts.
pub(super) fn contain(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(not(unix))]
    let _ = command;
}

/// Stops `child` and the processes it started, then waits for `child`. `Ok(Err(text))` means
/// `child` stopped but the processes it started may still run, for the reason in `text`.
pub(super) fn stop(child: &mut Child) -> io::Result<Result<(), String>> {
    let tree = stop_tree(child.id());
    child.kill()?;
    child.wait()?;
    Ok(tree)
}

#[cfg(unix)]
fn stop_tree(id: u32) -> Result<(), String> {
    // A negative process ID names the process group the child leads.
    finish(
        "kill",
        Command::new("kill").args(["-s", "KILL", "--", &format!("-{id}")]),
    )
}

#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn stop_tree(id: u32) -> Result<(), String> {
    // The system copy, so a `taskkill` earlier on the search path can't stand in for it.
    let taskkill = std::env::var_os("SystemRoot").map_or_else(
        || "taskkill.exe".into(),
        |root| {
            std::path::PathBuf::from(root)
                .join("System32")
                .join("taskkill.exe")
        },
    );
    finish(
        "taskkill",
        Command::new(taskkill).args(["/PID", &id.to_string(), "/T", "/F"]),
    )
}

#[cfg(not(any(unix, windows)))]
fn stop_tree(_: u32) -> Result<(), String> {
    Err("this platform has no way to stop the processes it started".into())
}

#[cfg(any(unix, windows))]
fn finish(tool: &str, command: &mut Command) -> Result<(), String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("`{tool}` could not start: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "`{tool}` exited with {}: {}",
        output.status,
        said.trim()
    ))
}
