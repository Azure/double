//! Starts real child processes through the component that every other test starts Azure Double
//! with, and checks the first line, later lines, a process that never prints, and one that exits
//! before it prints. The processes are short shell scripts: `sh` on Unix and Windows PowerShell on
//! Windows.

#[path = "support/child_process.rs"]
mod child_process;

use std::process::Command;
use std::time::Duration;

use child_process::{ChildProcess, Silence};

/// A command that runs `unix` with `sh` on Unix, or `windows` with Windows PowerShell on Windows.
/// Each Unix script replaces its shell with its last command, so the process the test stops is the
/// one that's running.
fn script(unix: &str, windows: &str) -> Command {
    if cfg!(windows) {
        let mut command = Command::new("powershell");
        command.args(["-NoProfile", "-NonInteractive", "-Command", windows]);
        command
    } else {
        let mut command = Command::new("sh");
        command.args(["-c", unix]);
        command
    }
}

/// A process that prints `lines`, one at a time, and then waits a minute.
fn printing(lines: &[&str]) -> ChildProcess {
    let unix: Vec<String> = lines.iter().map(|line| format!("echo {line}")).collect();
    let windows: Vec<String> = lines
        .iter()
        .map(|line| format!("Write-Output {line}"))
        .collect();
    ChildProcess::spawn(&mut script(
        &format!("{}; exec sleep 60", unix.join("; ")),
        &format!("{}; Start-Sleep -Seconds 60", windows.join("; ")),
    ))
}

/// Whether the process `id` still exists, as a running process or one that nobody reaped.
#[cfg(unix)]
fn exists(id: u32) -> bool {
    Command::new("sh")
        .args(["-c", "kill -0 \"$0\" 2>/dev/null"])
        .arg(id.to_string())
        .status()
        .expect("sh runs")
        .success()
}

#[test]
fn the_first_line_is_the_ready_line() {
    let mut process = printing(&["ready"]);
    assert_eq!(process.line().trim_end(), "ready");
    assert!(
        process.child().try_wait().expect("a status").is_none(),
        "the process keeps running after its first line"
    );
}

#[test]
fn later_lines_arrive_in_order_after_the_first() {
    let mut process = printing(&["ready", "second", "third"]);
    let lines: Vec<String> = (0..3)
        .map(|_| process.line().trim_end().to_owned())
        .collect();
    assert_eq!(lines, ["ready", "second", "third"]);
}

#[test]
fn a_process_that_never_prints_times_out_and_is_killed_and_reaped() {
    let mut process = ChildProcess::spawn(&mut script(
        "echo waiting >&2; exec sleep 60",
        "[Console]::Error.WriteLine('waiting'); Start-Sleep -Seconds 60",
    ));
    let id = process.id();
    let silence = process
        .line_within(Duration::from_secs(3))
        .expect_err("no line arrives");
    assert!(
        matches!(&silence, Silence::TimedOut { limit, stderr, .. }
            if *limit == Duration::from_secs(3) && stderr.trim_end() == "waiting"),
        "{silence:?}"
    );
    let message = silence.to_string();
    assert!(
        message.starts_with(&format!(
            "process {id} printed no line within 3s, so it was stopped"
        )),
        "{message}"
    );
    let status = process
        .child()
        .try_wait()
        .expect("a status")
        .expect("the stopped process has been reaped");
    assert!(!status.success(), "{status}");
    #[cfg(unix)]
    assert!(!exists(id), "process {id} is gone");
}

#[test]
fn a_process_that_exits_before_printing_reports_its_status_and_error() {
    let mut process = ChildProcess::spawn(&mut script(
        "echo gone >&2; exit 3",
        "[Console]::Error.WriteLine('gone'); exit 3",
    ));
    let silence = process
        .line_within(Duration::from_secs(30))
        .expect_err("no line arrives");
    match &silence {
        Silence::Ended { status, stderr, .. } => {
            assert_eq!(
                status.and_then(|status| status.code()),
                Some(3),
                "{silence}"
            );
            assert_eq!(stderr.trim_end(), "gone", "{silence}");
        }
        Silence::TimedOut { .. } => panic!("the process exited, but the wait timed out: {silence}"),
    }
}

#[test]
fn finish_returns_the_status_and_the_output_after_the_lines_read() {
    let mut process = ChildProcess::spawn(&mut script(
        "echo ready; echo rest; echo problem >&2; exit 4",
        "Write-Output ready; Write-Output rest; [Console]::Error.WriteLine('problem'); exit 4",
    ));
    assert_eq!(process.line().trim_end(), "ready");
    let (status, stdout, stderr) = process.finish();
    assert_eq!(status.code(), Some(4));
    assert_eq!(stdout.trim_end(), "rest");
    assert_eq!(stderr.trim_end(), "problem");
}

#[cfg(unix)]
#[test]
fn dropping_a_running_process_kills_and_reaps_it() {
    let mut process = printing(&["ready"]);
    process.line();
    let id = process.id();
    assert!(exists(id), "process {id} runs before the drop");
    drop(process);
    assert!(!exists(id), "process {id} is gone after the drop");
}

#[cfg(unix)]
#[test]
fn a_panicking_test_kills_and_reaps_its_process() {
    let mut id = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut process = printing(&["ready"]);
        process.line();
        id = Some(process.id());
        panic!("the test fails while its process runs");
    }));
    assert!(result.is_err());
    let id = id.expect("the process started");
    assert!(!exists(id), "process {id} is gone after the panic");
}
