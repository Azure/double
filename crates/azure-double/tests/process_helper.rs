//! Checks the process helper that every integration test starts Azure Double through, with `sh`
//! standing in for a server that never gets ready, never exits, or starts a process that keeps
//! its outputs open. Each check runs on a thread of its own and must give up within a bound well
//! below the time those processes hold on, so a helper that waits without a deadline fails the
//! check instead of stalling it. The check then looks in `/proc` to see that the helper reaped
//! the process it started before it gave up, rather than leaving that to the drop at the end.
//! The last checks cover how the helper ends a process with and without coverage counters.
#![cfg(target_os = "linux")]

use crate::support::child;
use std::any::Any;
use std::os::unix::process::ExitStatusExt as _;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use child::Child;

/// The limit each check gives the wait it tests.
const LIMIT: Duration = Duration::from_millis(300);
/// The limit for the line a script prints once it's started, generous so a busy machine doesn't
/// fail a check before the wait it tests.
const STARTED: Duration = Duration::from_secs(3);
/// How long each check may take in all: well above [`STARTED`], [`LIMIT`] and the cleanup after
/// it, and well below [`HOLD`].
const BOUND: Duration = Duration::from_secs(10);
/// How long, in seconds, the processes below hold on.
const HOLD: &str = "30";
/// How long, in seconds, a process that ignores the request to stop holds on: far longer than
/// any wait in the helper, so it ends with the kill signal only if the helper kills it.
const OUTLAST: &str = "3600";
/// How long the kill check waits before it calls the helper hung. The exit signal, not this limit,
/// shows that the helper killed the process, so the limit stays far above the helper's own waits,
/// which a busy machine stretches.
const HUNG: Duration = Duration::from_secs(600);

/// Starts `script` under `sh`, runs `check` against it on a thread of its own, and returns the
/// panic message `check` ended with and the process IDs the script printed on its first line.
/// Fails if `check` doesn't panic, if it takes longer than [`BOUND`], or if the helper hadn't
/// reaped the process when it panicked. Then stops the processes the script left behind.
fn gives_up(script: &str, check: fn(&mut Child, &Sender<String>)) -> String {
    let (sender, receiver) = mpsc::channel();
    let (left_sender, left) = mpsc::channel();
    let script = script.to_owned();
    thread::spawn(move || {
        let mut child = Child::spawn(Command::new("sh").args(["-c", &script]));
        let pid = child.id();
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| check(&mut child, &left_sender)));
        let reaped = !Path::new(&format!("/proc/{pid}")).exists();
        let _ = sender.send((outcome.err().map(|payload| message(&*payload)), reaped));
    });
    let outcome = receiver.recv_timeout(BOUND);
    for pid in left.try_iter() {
        let _ = Command::new("kill").arg(pid.trim()).status();
    }
    let (failure, reaped) =
        outcome.unwrap_or_else(|_| panic!("the helper didn't give up within {BOUND:?}"));
    let failure = failure.expect("the helper reports the wait that ran out");
    assert!(
        reaped,
        "the helper gave up without reaping the process: {failure}"
    );
    failure
}

fn message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|text| (*text).to_owned())
        })
        .unwrap_or_default()
}

#[test]
fn a_process_that_never_gets_ready_is_killed_and_reaped() {
    let failure = gives_up(
        &format!("echo starting >&2; echo started; exec sleep {HOLD}"),
        |child, _| {
            child.line_within(STARTED);
            child.line_within(LIMIT);
        },
    );
    assert!(
        failure.contains("printed no line (nothing within 300ms)"),
        "{failure}"
    );
    assert!(failure.contains("standard error: starting"), "{failure}");
}

#[test]
fn a_process_that_never_exits_is_killed_and_reaped() {
    let failure = gives_up(&format!("exec sleep {HOLD}"), |child, _| {
        child.exit_within(LIMIT);
    });
    assert!(failure.contains("did not exit within 300ms"), "{failure}");
}

/// The script exits at once, and the `sleep` it started keeps both outputs open.
#[test]
fn an_output_a_started_process_holds_open_doesnt_stall_the_exit() {
    let failure = gives_up(&format!("sleep {HOLD} & echo $!; exit 0"), |child, left| {
        let _ = left.send(child.line_within(STARTED));
        child.exit_within(LIMIT);
    });
    assert!(failure.contains("exited (exit status: 0)"), "{failure}");
    assert!(failure.contains("stayed open past 300ms"), "{failure}");
}

/// The script never exits, and once the helper kills it, the `sleep` it started keeps standard
/// error open.
#[test]
fn an_output_a_started_process_holds_open_doesnt_stall_the_cleanup() {
    let failure = gives_up(
        &format!("sleep {HOLD} & echo $!; exec sleep {HOLD}"),
        |child, left| {
            let _ = left.send(child.line_within(STARTED));
            child.exit_within(LIMIT);
        },
    );
    assert!(failure.contains("did not exit within 300ms"), "{failure}");
}

/// Says when it's asked to stop, and otherwise runs until it's killed.
const STOPPABLE: &str =
    "trap 'echo asked to stop >&2; exit 0' TERM; echo started; while :; do sleep 0.05; done";

#[test]
fn a_process_with_coverage_counters_is_asked_to_stop() {
    let mut child = Child::spawn(
        Command::new("sh")
            .args(["-c", STOPPABLE])
            .env("LLVM_PROFILE_FILE", "/dev/null"),
    );
    child.line_within(STARTED);
    assert_eq!(child.stop(), "asked to stop\n");
}

#[test]
fn a_process_without_coverage_counters_is_killed() {
    let mut child = Child::spawn(
        Command::new("sh")
            .args(["-c", STOPPABLE])
            .env_remove("LLVM_PROFILE_FILE"),
    );
    child.line_within(STARTED);
    assert_eq!(child.stop(), "");
}

#[test]
fn a_process_with_coverage_counters_that_ignores_the_request_is_killed() {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut child = Child::spawn(
            Command::new("sh")
                .args([
                    "-c",
                    &format!("trap '' TERM; echo started; exec sleep {OUTLAST}"),
                ])
                .env("LLVM_PROFILE_FILE", "/dev/null"),
        );
        child.line_within(STARTED);
        child.stop();
        let _ = sender.send(child.try_wait().expect("the exit status is readable"));
    });
    let status = receiver
        .recv_timeout(HUNG)
        .expect("the helper kills the process");
    let killed = 9;
    assert_eq!(status.and_then(|status| status.signal()), Some(killed));
}
