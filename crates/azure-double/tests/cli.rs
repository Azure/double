//! Exercises the CLI as a person or script running the executable.

use crate::support::canned_server::{answering, answering_json};
use crate::support::version;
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
    assert!(help.contains("portal") && help.contains("Run the Azure Double portal"));
    assert!(
        help.lines()
            .any(|line| line.trim_start().starts_with("certificate")
                && line.contains("installation root"))
    );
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
        format!("azure-double {}\n", version::expected()).as_bytes()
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

#[test]
fn help_lists_the_start_command() {
    let output = run(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    assert!(
        help.lines()
            .any(|line| line.trim_start().starts_with("start ")
                && line.contains("Run Azure Double on this machine.")),
        "{help}"
    );
    assert!(
        help.contains("Run 'azure-double start --help' for its options."),
        "{help}"
    );
}

#[test]
fn start_help_lists_each_listener_option_and_its_default() {
    let output = run(&["start", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    assert!(help.starts_with("Usage: azure-double start"), "{help}");
    for (option, default) in [
        ("--portal-port <port>", "7400"),
        ("--resource-manager-port <port>", "7401"),
        ("--authority-port <port>", "7402"),
        ("--graph-port <port>", "7403"),
        ("--key-vault-port <port>", "7404"),
    ] {
        let line = help
            .lines()
            .find(|line| line.trim_start().starts_with(option))
            .unwrap_or_else(|| panic!("no {option} line in:\n{help}"));
        assert!(line.contains(&format!("Default: {default}.")), "{line}");
    }
    for expected in [
        "--output json",
        "127.0.0.1",
        "az cloud register",
        "Ctrl+C",
        "--portal-bind moves the portal's listener",
    ] {
        assert!(help.contains(expected), "{expected}: {help}");
    }
    let portal_bind = help
        .lines()
        .find(|line| line.trim_start().starts_with("--portal-bind <address>"))
        .unwrap_or_else(|| panic!("no --portal-bind option line in:\n{help}"));
    assert!(
        portal_bind.contains("Listen on this IP address for the portal."),
        "{portal_bind}"
    );
    assert!(
        help.contains("\n\nOptions:\n"),
        "a blank line precedes Options: {help}"
    );
}

#[test]
fn start_rejects_invalid_arguments_with_its_help() {
    for (args, expected) in [
        (&["start", "--bogus"][..], "Unexpected argument \"--bogus\""),
        (&["start", "extra"], "Unexpected argument \"extra\""),
        (
            &["start", "--portal-port"],
            "Missing a value for \"--portal-port\"",
        ),
        (
            &["start", "--graph-port", "70000"],
            "Invalid port \"70000\"",
        ),
        (&["start", "--authority-port", "-1"], "Invalid port \"-1\""),
        (
            &["start", "--resource-manager-port", "x"],
            "Invalid port \"x\"",
        ),
        (
            &["start", "--output", "xml"],
            "Unsupported output format \"xml\"",
        ),
        (
            &["start", "--host-certificate", ""],
            "Invalid host certificate \"\"",
        ),
        (&["start", "--service", ""], "Invalid service name \"\""),
        (
            &[
                "start",
                "--portal-port",
                "7411",
                "--resource-manager-port",
                "7411",
            ],
            "--portal-port and --resource-manager-port both choose port \"7411\"",
        ),
        (
            &["start", "--graph-port", "7400"],
            "--portal-port and --graph-port both choose port \"7400\"",
        ),
        (
            &["start", "--key-vault-port", "7403"],
            "--graph-port and --key-vault-port both choose port \"7403\"",
        ),
        (
            &["start", "--key-vault-port", "vault"],
            "Invalid port \"vault\"",
        ),
        (
            &[
                "start",
                "--authority-origin",
                "https://localhost:18443",
                "--graph-origin",
                "https://LocalHost:18443",
            ],
            "--authority-origin and --graph-origin both serve localhost on port \"18443\"",
        ),
        (
            &[
                "start",
                "--authority-origin",
                "https://localhost:18443",
                "--graph-port",
                "18443",
            ],
            "--authority-origin and --graph-port both choose port \"18443\"",
        ),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        assert_eq!(
            String::from_utf8(output.stderr).expect("error is UTF-8"),
            format!("{expected}. Run 'azure-double start --help' for usage.\n"),
            "{args:?}"
        );
    }
}

#[test]
fn status_reads_its_options_as_cloud_register_does() {
    for (options, expected) in [
        (
            &[
                "--portal",
                "http://127.0.0.1:1/",
                "--portal",
                "http://127.0.0.1:2/",
            ][..],
            "Unexpected argument \"--portal\"",
        ),
        (
            &["--portal", "--output", "json"],
            "Missing a value for \"--portal\"",
        ),
        (
            &["--output", "json", "--output", "json"],
            "Unexpected argument \"--output\"",
        ),
        (&["--output", "xml"], "Unknown output format \"xml\""),
        (
            &["--portal", "http://example.com:7400/"],
            "--portal must be a loopback http:// address, such as http://127.0.0.1:7400/, not \
             \"http://example.com:7400/\"",
        ),
    ] {
        for (command, help) in [
            (&["status"][..], "azure-double status --help"),
            (&["cloud", "register"], "azure-double cloud --help"),
        ] {
            let args: Vec<&str> = command.iter().chain(options).copied().collect();
            let output = run(&args);
            assert_eq!(output.status.code(), Some(2), "{args:?}");
            assert_eq!(output.stdout, b"", "{args:?}");
            assert_eq!(
                String::from_utf8(output.stderr).expect("error is UTF-8"),
                format!("{expected}. Run '{help}' for usage.\n"),
                "{args:?}"
            );
        }
    }
    for (args, expected) in [
        (
            &["status", "--client", "azure-cli"][..],
            "Unexpected argument \"--client\". Run 'azure-double status --help' for usage.\n",
        ),
        (
            &["cloud", "status"],
            "Unknown cloud command or option \"status\". Run 'azure-double cloud --help' for \
             usage.\n",
        ),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(
            String::from_utf8(output.stderr).expect("error is UTF-8"),
            expected,
            "{args:?}"
        );
    }
}

/// A service that answers `/api/status` with 200 and a JSON body that isn't a readiness report,
/// such as another local service or an older portal, doesn't make the machine ready.
#[test]
fn status_needs_a_readiness_report_not_just_json() {
    for body in [
        "{}",
        r#"{"status":"ready","addressing":"localhost"}"#,
        r#"{"status":"ready","addressing":"localhost","endpoints":{"blob":"http://localhost:7406/"}}"#,
    ] {
        let server = answering_json(body);
        let output = run(&["status", "--portal", &server.url(), "--output", "json"]);
        assert_eq!(output.status.code(), Some(1), "{body}");
        let report: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("a JSON report");
        assert_eq!(report["ready"], false, "{body}: {report}");
        let instance = &report["checks"][0];
        assert_eq!(instance["name"], "instance", "{report}");
        assert_eq!(instance["state"], "unknown", "{body}: {report}");
        assert!(
            instance["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("isn't a readiness report")),
            "{report}"
        );
    }
}

/// A listener that another executable declares can have a scheme this one doesn't know. Only
/// that listener is unknown, and the rest of the instance is still checked. A scheme that one of
/// this executable's own listeners declares, here Service Bus's `amqp`, says nothing about whether
/// a listener on another host uses TLS, so the root trust check doesn't vouch for it either.
#[test]
fn status_reports_only_a_listener_with_an_unfamiliar_scheme_as_unknown() {
    for origin in ["redis://localhost:6379/", "amqp://localhost:5672/"] {
        let server = answering_json(&format!(
            r#"{{"status":"ready","addressing":"localhost","endpoints":{{"portal":"http://127.0.0.1:7400/","futureCache":"{origin}"}}}}"#,
        ));
        let output = run(&["status", "--portal", &server.url(), "--output", "json"]);
        assert_eq!(output.status.code(), Some(1));
        let report: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("a JSON report");
        let checks = report["checks"].as_array().expect("checks");
        let check = |name: &str| {
            checks
                .iter()
                .find(|check| check["name"] == name)
                .unwrap_or_else(|| panic!("{report} has a check named {name}"))
        };
        assert_eq!(check("instance")["state"], "ready", "{report}");
        assert_eq!(check("root trust")["state"], "not needed", "{report}");
        assert!(
            check("root trust")["detail"]
                .as_str()
                .is_some_and(|detail| detail
                    .contains("can't tell whether a listener with an unfamiliar scheme uses TLS")),
            "{report}"
        );
        assert_eq!(check("futureCache")["state"], "unknown", "{report}");
    }
}

/// When another program uses the portal's port, `azure-double start` can't listen there, so status
/// reports the gap and how to close it, and names no command.
#[test]
fn status_names_no_start_command_for_a_port_another_program_uses() {
    let state = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("status-port-in-use");
    for (answer, why) in [
        (
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "{url} didn't answer as Azure Double's portal does (status 404).",
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
            "{url} didn't answer as Azure Double's portal does (status 200).",
        ),
        (
            "",
            "Something at {url} accepted the connection but didn't answer as Azure Double does \
             (the answer isn't an HTTP response).",
        ),
    ] {
        let expected = |url: &str| {
            format!(
                "{} Stop the program that uses that port, then start Azure Double, or start it on \
                 another port with --portal-port. To check an instance on another port, pass \
                 --portal with the portal address 'azure-double start' prints.",
                why.replace("{url}", url)
            )
        };
        let server = answering(answer);
        let url = server.url();
        let (code, report) = status_with_state(&url, &state);
        assert_eq!(code, Some(1), "{report}");
        assert_eq!(report["ready"], false, "{report}");
        assert_eq!(
            report["checks"][0],
            serde_json::json!({"name": "instance", "state": "gap", "detail": expected(&url)}),
            "{report}"
        );

        let server = answering(answer);
        let url = server.url();
        let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
            .args(["status", "--portal", &url])
            .env("XDG_STATE_HOME", &state)
            .output()
            .expect("azure-double starts");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let text = String::from_utf8(output.stdout).expect("a UTF-8 report");
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some(format!("gap         instance: {}", expected(&url)).as_str()),
            "{text}"
        );
        // The next check follows at once, with no `Run:` line for this one.
        assert!(
            lines
                .next()
                .is_some_and(|line| line.contains("  root trust: ")),
            "{text}"
        );
    }
}

/// Runs `azure-double status` with the portal at `portal` and `state` as its state directory,
/// and returns its exit code and its JSON report.
fn status_with_state(portal: &str, state: &std::path::Path) -> (Option<i32>, serde_json::Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(["status", "--portal", portal, "--output", "json"])
        .env("XDG_STATE_HOME", state)
        .output()
        .expect("azure-double starts");
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output.status.code(), report)
}

/// A state directory of the test's own, named `name`, with an installation root, so `status`
/// checks the certificate each HTTPS listener serves.
fn state_with_a_root(name: &str) -> std::path::PathBuf {
    let state = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).expect("the state directory");
    let output = Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(["certificate", "env"])
        .env("XDG_STATE_HOME", &state)
        .output()
        .expect("azure-double starts");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    state
}

/// On Windows and macOS, `status` loads the root but doesn't read the system trust store.
/// `tests/trust_store.rs` checks a damaged root on Linux, where `status` reads the system bundle
/// first.
#[cfg(not(target_os = "linux"))]
#[test]
fn status_reports_root_trust_unknown_with_a_damaged_root() {
    let state = state_with_a_root("status-damaged-root");
    let root = state.join("azure-double").join("installation-root.pem");
    std::fs::write(&root, "not a root").expect("the root is replaced");
    let (code, report) = status_with_state("http://127.0.0.1:1/", &state);
    assert_eq!(code, Some(1), "{report}");
    let trust = report["checks"]
        .as_array()
        .expect("the checks")
        .iter()
        .find(|check| check["name"] == "root trust")
        .unwrap_or_else(|| panic!("a root trust check: {report}"));
    assert_eq!(trust["state"], "unknown", "{report}");
    assert_eq!(trust.get("command"), None, "{report}");
    let refusal = format!("{} does not hold an installation root: ", root.display());
    assert!(
        trust["detail"]
            .as_str()
            .is_some_and(|detail| detail.starts_with(&refusal)),
        "{report}"
    );
}

/// The portal's report names the listeners `status` connects to, but restricting the portal to
/// loopback doesn't restrict the addresses in its report, so `status` connects to none that
/// isn't loopback. On Linux, a connection to 0.0.0.0 reaches a listener on 127.0.0.1, so the
/// listener here sees any connection `status` makes to the address the report names.
#[test]
fn status_connects_to_no_address_a_report_names_off_loopback() {
    use std::net::TcpListener;

    let state = state_with_a_root("status-off-loopback");
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener
        .set_nonblocking(true)
        .expect("the listener doesn't block");
    let port = listener.local_addr().expect("an address").port();
    let server = answering_json(
        &serde_json::json!({
            "status": "ready",
            "addressing": "localhost",
            "endpoints": {
                "portal": "http://127.0.0.1:7400/",
                "keyVault": format!("https://0.0.0.0:{port}/"),
            },
        })
        .to_string(),
    );
    let (code, report) = status_with_state(&server.url(), &state);
    let connection = listener.accept();
    assert!(
        connection
            .as_ref()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock),
        "status connected to the address the report names: {connection:?}"
    );
    assert_eq!(code, Some(1), "{report}");
    let checks = report["checks"].as_array().expect("the checks");
    let certificates = checks
        .iter()
        .find(|check| check["name"] == "served certificates")
        .unwrap_or_else(|| panic!("a served certificates check: {report}"));
    assert_eq!(certificates["state"], "unknown", "{report}");
    assert!(
        certificates["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("isn't loopback")),
        "{report}"
    );
}

/// An endpoint at an address that isn't loopback is one a client leaves the machine to reach,
/// so `status` doesn't report the machine ready for it, whatever its scheme.
#[test]
fn status_reports_an_endpoint_off_loopback_as_unknown() {
    let server = answering_json(
        &serde_json::json!({
            "status": "ready",
            "addressing": "localhost",
            "endpoints": {
                "portal": "http://127.0.0.1:7400/",
                "graph": "http://192.0.2.1:7403/",
            },
        })
        .to_string(),
    );
    let state = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("status-off-loopback-http");
    let (code, report) = status_with_state(&server.url(), &state);
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(report["ready"], false, "{report}");
    let graph = report["checks"]
        .as_array()
        .expect("the checks")
        .iter()
        .find(|check| check["name"] == "graph")
        .unwrap_or_else(|| panic!("a check of the graph endpoint: {report}"));
    assert_eq!(graph["state"], "unknown", "{report}");
}

#[test]
fn help_lists_the_status_command_and_its_help_names_its_exit_code() {
    let output = run(&["--help"]);
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    assert!(
        help.lines()
            .any(|line| line.trim_start().starts_with("status ")
                && line.contains("ready for the running Azure Double")),
        "{help}"
    );
    let output = run(&["status", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stderr, b"");
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    assert!(help.starts_with("Usage: azure-double status"), "{help}");
    assert!(
        help.contains("Exits with 1 when any check isn't ready."),
        "{help}"
    );
}

#[test]
fn portal_help_lists_start_options() {
    for args in [
        &["portal"][..],
        &["portal", "--help"],
        &["portal", "start", "--help"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let help = String::from_utf8(output.stdout).expect("help is UTF-8");
        for expected in [
            "azure-double portal start",
            "--port <port>",
            "--output json",
        ] {
            assert!(help.contains(expected), "{args:?}: {help}");
        }
    }
}

#[test]
fn portal_rejects_invalid_arguments_with_group_help() {
    for (args, unexpected) in [
        (&["portal", "nonesuch"][..], "nonesuch"),
        (&["portal", "start", "--port", "65536"], "65536"),
        (&["portal", "start", "--port"], "--port"),
        (&["portal", "start", "--output", "yaml"], "yaml"),
        (&["portal", "start", "extra"], "extra"),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        let error = String::from_utf8(output.stderr).expect("error is UTF-8");
        assert!(
            error.contains(unexpected) && error.contains("azure-double portal --help"),
            "{args:?}: {error}"
        );
    }
}

/// Checks that run the executable with its standard streams on a pseudo-terminal.
#[cfg(target_os = "linux")]
mod terminal {
    use super::{Command, Stdio, run, version};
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
            format!("azure-double {}\n", version::expected()).as_bytes()
        );
    }
}

/// When no instance answers at a portal on a port other than the default, the command status
/// names starts one that answers there, so following it makes the instance check ready.
#[cfg(unix)]
#[test]
fn the_start_command_status_names_starts_an_instance_where_status_looks() {
    use crate::support::child::Child as Running;

    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("status-start-remedy");
    let _ = std::fs::remove_dir_all(&root);
    let (state, bin) = (root.join("state"), root.join("bin"));
    for directory in [&state, &bin] {
        std::fs::create_dir_all(directory).expect("a directory");
    }
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_azure-double"), bin.join("azure-double"))
        .expect("a link to azure-double");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port();
    assert_ne!(port, 7400);
    let portal = format!("http://127.0.0.1:{port}/");
    let (code, report) = status_with_state(&portal, &state);
    assert_eq!(code, Some(1), "{report}");
    let instance = &report["checks"][0];
    assert_eq!(instance["name"], "instance", "{report}");
    assert_eq!(instance["state"], "gap", "{report}");
    let command = instance["command"].as_str().expect("a command");
    // The other listeners take any free port, so the test needs none of their defaults.
    let mut started = Running::spawn(
        Command::new("/bin/sh")
            .arg("-c")
            .arg(format!(
                "exec {command} --resource-manager-port 0 --authority-port 0 --graph-port 0 \
                 --key-vault-port 0 --output json"
            ))
            .env("PATH", &bin)
            .env("XDG_STATE_HOME", &state)
            .env_remove("AZURE_DOUBLE_SEED")
            .env_remove("AZURE_DOUBLE_SERVICES"),
    );
    started.ready();
    let (_, report) = status_with_state(&portal, &state);
    assert_eq!(report["checks"][0]["name"], "instance", "{report}");
    assert_eq!(report["checks"][0]["state"], "ready", "{command}: {report}");
}
