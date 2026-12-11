//! Exercises the CLI as a person or script running the executable.

use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(args)
        .output()
        .expect("azure-double starts")
}

#[test]
fn help_lists_groups_and_notice() {
    let output = run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("<group> [<subgroup>] <command> [arguments]"));
    assert!(help.contains("Command groups:"));
    assert!(help.contains("--help") && help.contains("--version"));
    assert!(help.lines().any(|line| line.contains("test double")
        && line.contains("never stands in for Azure in production")));
    let default = run(&[]);
    assert_eq!(default.status.code(), Some(0));
    assert_eq!(default.stderr, b"");
    assert_eq!(default.stdout, help.as_bytes());
}

#[test]
fn version_output_is_machine_readable() {
    let output = run(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    assert_eq!(
        output.stdout,
        format!("azure-double {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
    );
}

#[test]
fn closed_stdin_does_not_block() {
    for args in [&[][..], &["--help"], &["--version"], &["nonesuch"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_azure-double"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        drop(child.stdin.take());
        wait_within_five_seconds(&mut child, args);
    }
}

/// Waits for `child` to exit, and kills it and panics after five seconds.
#[expect(
    clippy::disallowed_methods,
    reason = "The test bounds a real child process, so it measures real elapsed time."
)]
fn wait_within_five_seconds(child: &mut Child, args: &[&str]) {
    let start = Instant::now();
    while child.try_wait().expect("azure-double status").is_none() {
        if start.elapsed() >= Duration::from_secs(5) {
            child.kill().expect("azure-double stops");
            child.wait().expect("azure-double exits");
            panic!("azure-double {args:?} did not exit within five seconds");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn unknown_command_is_actionable() {
    for (args, unexpected) in [
        (&["nonesuch"][..], "nonesuch"),
        (&["--bogus"], "--bogus"),
        (&["--help", "extra"], "extra"),
        (&["--version", "extra"], "extra"),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(unexpected) && error.contains("azure-double --help"),
            "{error}"
        );
    }
}
