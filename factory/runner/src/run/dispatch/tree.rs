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

/// How the processes a stopped program started ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Stopped {
    /// The platform's tool stopped every one of them.
    All,
    /// The tool stopped what still ran, and the rest had exited before it reached them.
    #[cfg_attr(
        not(any(windows, test)),
        expect(
            dead_code,
            reason = "only `taskkill` reports processes that already exited"
        )
    )]
    Exited,
}

/// Stops `child` and the processes it started, then waits for `child`. `Ok(Err(text))` means
/// `child` stopped but the processes it started may still run, for the reason in `text`.
pub(super) fn stop(child: &mut Child) -> io::Result<Result<Stopped, String>> {
    let tree = stop_tree(child.id());
    child.kill()?;
    child.wait()?;
    Ok(tree)
}

#[cfg(unix)]
fn stop_tree(id: u32) -> Result<Stopped, String> {
    // A negative process ID names the process group the child leads.
    finish(
        "kill",
        Command::new("kill").args(["-s", "KILL", "--", &format!("-{id}")]),
    )
    .map(|()| Stopped::All)
    .map_err(|(error, _)| error)
}

#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn stop_tree(id: u32) -> Result<Stopped, String> {
    // The system copy, so a `taskkill` earlier on the search path can't stand in for it.
    let taskkill = std::env::var_os("SystemRoot").map_or_else(
        || "taskkill.exe".into(),
        |root| {
            std::path::PathBuf::from(root)
                .join("System32")
                .join("taskkill.exe")
        },
    );
    match finish(
        "taskkill",
        Command::new(taskkill).args(["/PID", &id.to_string(), "/T", "/F"]),
    ) {
        Ok(()) => Ok(Stopped::All),
        Err((_, said)) if only_exited(&said) => Ok(Stopped::Exited),
        Err((error, _)) => Err(error),
    }
}

#[cfg(not(any(unix, windows)))]
fn stop_tree(_: u32) -> Result<Stopped, String> {
    Err("this platform has no way to stop the processes it started".into())
}

/// Runs `command`. A failure gives the error to report and what the tool wrote to its error
/// output.
#[cfg(any(unix, windows))]
fn finish(tool: &str, command: &mut Command) -> Result<(), (String, String)> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| (format!("`{tool}` could not start: {error}"), String::new()))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    Err((
        format!("`{tool}` exited with {}: {said}", output.status),
        said,
    ))
}

/// Whether every process `taskkill` couldn't stop had already exited. It walks the tree
/// before it stops each process, so a process that exits in between fails with a reason that
/// says no instance of it runs, and the whole command exits with status 255.
#[cfg(any(windows, test))]
fn only_exited(said: &str) -> bool {
    let errors = said
        .lines()
        .filter(|line| line.trim_start().starts_with("ERROR:"))
        .count();
    let exited = said
        .lines()
        .filter(|line| line.trim() == "Reason: There is no running instance of the task.")
        .count();
    errors > 0 && errors == exited
}

#[cfg(test)]
mod tests {
    use super::only_exited;

    /// What `taskkill /T /F` said when it stopped a dispatch program at its time limit and one
    /// of the processes the program started had exited while it walked the tree.
    const EXITED: &str = "ERROR: The process with PID 41652 (child process of PID 4628) could \
                          not be terminated.\r\nReason: There is no running instance of the task.";

    #[test]
    fn a_process_that_already_exited_is_not_still_running() {
        assert!(only_exited(EXITED));
        assert!(only_exited(&format!("{EXITED}\r\n{EXITED}")));
    }

    #[test]
    fn a_process_taskkill_could_not_stop_may_still_run() {
        let denied = "ERROR: The process with PID 4628 (child process of PID 3120) could not \
                      be terminated.\r\nReason: Access is denied.";
        assert!(!only_exited(denied));
        assert!(!only_exited(&format!("{EXITED}\r\n{denied}")));
        assert!(!only_exited(""));
    }
}
