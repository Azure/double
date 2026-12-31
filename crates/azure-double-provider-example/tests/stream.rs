//! Runs `start` in an executable that adds the example provider, and checks that the server hands
//! each connection on a stream listener to the provider that declares it, over plain TCP and over
//! TLS.
//!
//! The example's stream listener first writes one line, `<host> <server name> <portal origin>`,
//! with `-` for a connection without a server name, and then writes back what it reads.

#[expect(
    dead_code,
    reason = "these tests need no operator's certificate and no HTTPS request"
)]
#[path = "support/https.rs"]
mod support;

#[cfg(unix)]
use std::io::ErrorKind;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Output};
use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConnection, StreamOwned};
use serde_json::Value;

#[cfg(unix)]
use support::child::Child;
use support::{BIN, HANG_LIMIT, Scratch, Server, client, export_root, unseeded};

/// Every listener that runs by default on its own free port over plain HTTP.
const PLAIN: [&str; 13] = [
    "start",
    "--portal-port",
    "0",
    "--resource-manager-port",
    "0",
    "--authority-port",
    "0",
    "--graph-port",
    "0",
    "--key-vault-port",
    "0",
    "--output",
    "json",
];

/// An executable that lists a provider with a handler for every host before the example.
const CATCH_ALL_BIN: &str = env!("CARGO_BIN_EXE_azure-double-example-with-catch-all");

const NAME: &str = "example.azure-double.localhost";

fn with<'a>(more: &[&'a str]) -> Vec<&'a str> {
    PLAIN.iter().chain(more).copied().collect()
}

/// The port of `endpoint`, which must be `<scheme>://<name>:<port>/`.
fn port(endpoint: &Value, scheme: &str, name: &str) -> u16 {
    endpoint
        .as_str()
        .and_then(|origin| origin.strip_prefix(&format!("{scheme}://{name}:")))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{endpoint} is a {scheme} origin at {name} with a port"))
}

fn connect(port: u16) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("a read timeout");
    stream
}

/// Reads the greeting, then checks that `text`, which isn't HTTP, comes back unchanged.
fn greeting_then_echo(stream: &mut (impl Read + Write), text: &[u8]) -> String {
    let mut stream = BufReader::new(stream);
    let mut greeting = String::new();
    stream.read_line(&mut greeting).expect("a greeting");
    stream.get_mut().write_all(text).expect("a write");
    stream.get_mut().flush().expect("a flush");
    let mut echoed = vec![0; text.len()];
    stream.read_exact(&mut echoed).expect("the bytes come back");
    assert_eq!(echoed, text);
    greeting.trim_end().to_owned()
}

/// The checks that `status` reports for the instance `ready` describes.
fn status_checks(state: &Scratch, ready: &Value) -> Vec<Value> {
    let output = Command::new(BIN)
        .args(["status", "--output", "json", "--portal"])
        .arg(ready["endpoints"]["portal"].as_str().expect("a portal"))
        .env("XDG_STATE_HOME", state.path())
        .output()
        .expect("the example executable runs");
    let report: Value = serde_json::from_slice(&output.stdout).expect("a JSON report");
    report["checks"].as_array().expect("checks").clone()
}

fn check<'a>(checks: &'a [Value], name: &str) -> &'a Value {
    checks
        .iter()
        .find(|check| check["name"] == name)
        .unwrap_or_else(|| panic!("{checks:?} has a check named {name}"))
}

fn refused(args: &[&str]) -> String {
    let output: Output = unseeded::command(BIN)
        .args(args)
        .output()
        .expect("the example executable runs");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    String::from_utf8(output.stderr).expect("UTF-8 errors")
}

#[test]
fn a_plain_stream_listener_gives_its_provider_the_connection() {
    let state = Scratch::new("stream-plain");
    let server = Server::start(&state, &with(&["--example-stream-port", "0"]));
    let endpoints = &server.ready["endpoints"];
    let port = port(&endpoints["exampleStream"], "example", "localhost");

    let greeting = greeting_then_echo(&mut connect(port), b"\x00\x01 not HTTP \xff");
    let portal = endpoints["portal"].as_str().expect("a portal origin");
    assert_eq!(greeting, format!("exampleStream - {portal}"));

    let host = server.ready["hosts"]
        .as_array()
        .expect("readiness hosts")
        .iter()
        .find(|host| host["service"] == "exampleStream")
        .expect("readiness lists the stream listener");
    assert_eq!(host["scheme"], "example");
    assert_eq!(host["host"], "localhost");
    assert_eq!(host["port"], port);

    let checks = status_checks(&state, &server.ready);
    assert_eq!(check(&checks, "instance")["state"], "ready", "{checks:?}");
    assert_eq!(
        check(&checks, "root trust")["state"],
        "not needed",
        "{checks:?}"
    );
}

#[test]
fn a_tls_stream_listener_gives_its_provider_the_decrypted_connection() {
    let state = Scratch::new("stream-tls");
    let origin = format!("examples://{NAME}:0");
    // Only the stream listener uses TLS, so what status says about TLS comes from it alone.
    let Some(server) = Server::start_https(&state, &with(&["--example-stream-origin", &origin]))
    else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let port = port(&endpoints["exampleStream"], "examples", NAME);

    let config = client(&[&export_root(&state)]);
    let name = ServerName::try_from(NAME).expect("a server name");
    let session = ClientConnection::new(Arc::clone(&config), name).expect("a TLS client");
    let mut stream = StreamOwned::new(session, connect(port));
    let greeting = greeting_then_echo(&mut stream, b"\x00\x01 not HTTP \xff");
    let portal = endpoints["portal"].as_str().expect("a portal origin");
    assert_eq!(greeting, format!("exampleStream {NAME} {portal}"));

    // The client ends its side. Rustls reports a connection that closes without a TLS closing
    // alert as an error, so a read of zero bytes shows that the provider sent one.
    stream.conn.send_close_notify();
    stream.flush().expect("a flush");
    let read = stream.read(&mut [0; 1]).expect("a TLS closing alert");
    assert_eq!(read, 0);

    let checks = status_checks(&state, &server.ready);
    assert_eq!(check(&checks, "instance")["state"], "ready", "{checks:?}");
    assert_ne!(
        check(&checks, "root trust")["state"],
        "not needed",
        "{checks:?}"
    );
    let certificates = check(&checks, "served certificates");
    assert_eq!(certificates["state"], "ready", "{checks:?}");
    let detail = certificates["detail"].as_str().expect("a detail");
    assert!(
        detail.contains(&format!("{NAME} on port {port}")),
        "{detail}"
    );
}

#[test]
fn a_stream_listener_closes_connections_when_its_service_does_not_run() {
    let state = Scratch::new("stream-not-selected");
    let server = Server::start(
        &state,
        &with(&["--service", "monitor", "--example-stream-port", "0"]),
    );
    let port = port(
        &server.ready["endpoints"]["exampleStream"],
        "example",
        "localhost",
    );
    let read = connect(port).read(&mut [0; 1]).expect("an orderly close");
    assert_eq!(read, 0);
}

#[test]
fn another_providers_handler_never_serves_a_stream_listener() {
    for (selection, serves) in [
        (
            &["--service", "catch-all", "--service", "example"][..],
            true,
        ),
        (&["--service", "catch-all"][..], false),
    ] {
        let state = Scratch::new("stream-catch-all");
        let args = with(&[selection, &["--example-stream-port", "0"]].concat());
        let server = Server::try_start_with(CATCH_ALL_BIN, &state, &args)
            .unwrap_or_else(|stderr| panic!("{selection:?}: {stderr}"));
        let endpoints = &server.ready["endpoints"];
        let mut stream = connect(port(&endpoints["exampleStream"], "example", "localhost"));
        if serves {
            let greeting = greeting_then_echo(&mut stream, b"\x00\x01 not HTTP \xff");
            assert!(greeting.starts_with("exampleStream - "), "{greeting}");
        } else {
            let mut received = Vec::new();
            stream.read_to_end(&mut received).expect("an orderly close");
            assert_eq!(received, b"", "{selection:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn an_open_stream_connection_does_not_keep_the_server_running() {
    let mut child =
        Child::spawn(unseeded::command(BIN).args(with(&["--example-stream-port", "0"])));
    let ready = child.ready();
    let port = port(&ready["endpoints"]["exampleStream"], "example", "localhost");
    let mut stream = BufReader::new(connect(port));
    stream
        .read_line(&mut String::new())
        .expect("the provider holds the connection");

    // The shell's own `kill`, because the Azure Linux image has no `kill` program.
    let sent = Command::new("sh")
        .args(["-c", "kill -INT \"$0\""])
        .arg(child.id().to_string())
        .status()
        .expect("the shell runs");
    assert!(sent.success(), "{sent}");
    let (status, _, stderr) = child.exit_within(HANG_LIMIT);
    assert!(status.success(), "{status}: {stderr}");

    match stream.read(&mut [0; 1]) {
        Ok(0) => {}
        Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
        other => panic!("the connection closes with the server: {other:?}"),
    }
}

#[test]
fn a_stream_listener_shares_its_port_with_no_other_listener() {
    let stream = format!("examples://{NAME}:18443");
    for other in [
        ["--example-origin", "https://localhost:18443"],
        ["--example-port", "18443"],
    ] {
        let error = refused(&with(&[
            other[0],
            other[1],
            "--example-stream-origin",
            &stream,
        ]));
        for text in [
            other[0],
            "--example-stream-origin",
            "both choose port",
            "18443",
        ] {
            assert!(error.contains(text), "{error}");
        }
    }
}

#[test]
fn a_stream_origin_needs_its_own_scheme_and_a_port() {
    for origin in [
        "https://localhost:18443",
        "example://localhost:18443",
        "examples://localhost",
        "examples://localhost:18443/path",
    ] {
        let error = refused(&["start", "--example-stream-origin", origin]);
        assert!(error.contains("Invalid origin"), "{error}");
        assert!(error.contains(origin), "{error}");
    }
    let error = refused(&[
        "start",
        "--example-stream-origin",
        "examples://example.localhost:18443",
    ]);
    assert!(
        error.contains(&format!("Use examples://{NAME}:18443 instead.")),
        "{error}"
    );
}

#[test]
fn start_help_gives_the_form_of_a_stream_origin() {
    let output = unseeded::command(BIN)
        .args(["start", "--help"])
        .output()
        .expect("the example executable runs");
    let help = String::from_utf8(output.stdout).expect("UTF-8 help");
    for text in [
        "--example-stream-port <port>",
        "--example-stream-origin <origin>",
        "examples://<host>:<port>",
    ] {
        assert!(help.contains(text), "{help}");
    }
}
