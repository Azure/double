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

/// Checks that run the executable with its standard streams on a pseudo-terminal.
#[cfg(target_os = "linux")]
mod terminal {
    use super::{Command, Stdio, run};
    use std::fs;
    use std::path::{Path, PathBuf};

    const ESCAPE: u8 = 0x1b;

    struct Terminal {
        status: Option<i32>,
        shown: Vec<u8>,
    }

    /// Runs a shell command on a pseudo-terminal that `script` from util-linux creates. The
    /// command finds the executable in `$AZURE_DOUBLE`. Returns the exit status and the bytes the
    /// terminal displayed, without the terminal's carriage returns.
    fn run_on_terminal(command: &str, env: &[(&str, &str)]) -> Terminal {
        let output = Command::new("script")
            .args(["--quiet", "--return", "--command", command, "/dev/null"])
            .env("AZURE_DOUBLE", env!("CARGO_BIN_EXE_azure-double"))
            .env("SHELL", "/bin/sh")
            .env_remove("NO_COLOR")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .output()
            .expect("script from util-linux starts");
        let shown = output.stdout.into_iter().filter(|&byte| byte != b'\r');
        Terminal {
            status: output.status.code(),
            shown: shown.collect(),
        }
    }

    /// Runs a shell command on a pseudo-terminal, expects success, and returns what it showed.
    fn show(command: &str, env: &[(&str, &str)]) -> Vec<u8> {
        let terminal = run_on_terminal(command, env);
        assert_eq!(terminal.status, Some(0), "{command}");
        terminal.shown
    }

    /// The banner draws its art with block elements, which the help and errors never contain.
    fn has_banner_art(bytes: &[u8]) -> bool {
        String::from_utf8_lossy(bytes).contains(['▀', '▄', '█'])
    }

    fn temp_file(name: &str) -> PathBuf {
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(name)
    }

    #[test]
    fn banner_only_on_terminal() {
        let terminal = show(r#""$AZURE_DOUBLE""#, &[]);
        assert!(has_banner_art(&terminal), "banner on the terminal");
        assert!(terminal.contains(&ESCAPE), "color on the terminal");

        let stderr_file = temp_file("banner_only_on_terminal.stderr");
        let stderr_path = stderr_file.to_str().unwrap();
        let terminal = show(r#""$AZURE_DOUBLE" 2>"$OUT""#, &[("OUT", stderr_path)]);
        let redirected = fs::read(&stderr_file).unwrap();
        for shown in [terminal, redirected] {
            assert!(!has_banner_art(&shown), "no banner art");
            assert!(!shown.contains(&ESCAPE), "no ANSI escape bytes");
        }
    }

    #[test]
    fn no_color_respected() {
        let terminal = show(r#""$AZURE_DOUBLE" --help"#, &[("NO_COLOR", "1")]);
        assert!(!terminal.contains(&ESCAPE), "no ANSI escape bytes");
    }

    #[test]
    fn no_color_keeps_banner() {
        let terminal = show(r#""$AZURE_DOUBLE" --help"#, &[("NO_COLOR", "1")]);
        let help = run(&["--help"]).stdout;
        let banner = terminal.strip_suffix(help.as_slice());
        assert!(
            banner.is_some_and(has_banner_art),
            "the banner, then the help:\n{}",
            String::from_utf8_lossy(&terminal)
        );
        assert!(!terminal.contains(&ESCAPE), "no ANSI escape bytes");
    }

    #[test]
    fn empty_no_color_keeps_color() {
        let terminal = show(r#""$AZURE_DOUBLE" --help"#, &[("NO_COLOR", "")]);
        assert!(has_banner_art(&terminal), "banner on the terminal");
        assert!(terminal.contains(&ESCAPE), "color on the terminal");
    }

    #[test]
    fn banner_precedes_help() {
        let terminal = show(r#""$AZURE_DOUBLE""#, &[]);
        let help = run(&["--help"]).stdout;
        let banner = terminal.strip_suffix(help.as_slice());
        assert!(
            banner.is_some_and(has_banner_art),
            "the banner, then the help:\n{}",
            String::from_utf8_lossy(&terminal)
        );
    }

    #[test]
    fn help_redirected_to_file_stays_plain() {
        let stdout_file = temp_file("help_redirected_to_file_stays_plain.stdout");
        let stdout_path = stdout_file.to_str().unwrap();
        let terminal = show(r#""$AZURE_DOUBLE" --help >"$OUT""#, &[("OUT", stdout_path)]);
        let redirected = fs::read(&stdout_file).unwrap();
        assert_eq!(
            redirected,
            run(&["--help"]).stdout,
            "the file holds the help"
        );
        assert!(
            !redirected.contains(&ESCAPE),
            "no ANSI escape bytes in the file"
        );
        assert!(has_banner_art(&terminal), "banner on the terminal");
    }

    #[test]
    fn usage_errors_on_terminal_show_only_the_error() {
        for args in [&["nonesuch"][..], &["--help", "extra"]] {
            let terminal = run_on_terminal(&format!(r#""$AZURE_DOUBLE" {}"#, args.join(" ")), &[]);
            assert_eq!(terminal.status, Some(2), "{args:?}");
            let error = run(args).stderr;
            assert_eq!(String::from_utf8_lossy(&error).lines().count(), 1);
            assert_eq!(
                terminal.shown,
                error,
                "{args:?} shows only the error:\n{}",
                String::from_utf8_lossy(&terminal.shown)
            );
        }
    }

    #[test]
    fn version_on_terminal_has_no_banner() {
        let terminal = show(r#""$AZURE_DOUBLE" --version"#, &[]);
        assert_eq!(
            terminal,
            format!("azure-double {}\n", env!("CARGO_PKG_VERSION")).as_bytes()
        );
    }
}
