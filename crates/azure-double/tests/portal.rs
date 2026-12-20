//! Starts the built CLI and exercises the live portal over loopback HTTP.

#[path = "support/build_version.rs"]
mod build_version;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use build_version::build_version;
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(unix)]
const STEP: Duration = Duration::from_millis(20);

struct Portal {
    child: Child,
    ready: String,
}

impl Portal {
    fn start() -> Self {
        let mut child = Command::new(BIN)
            .args(["portal", "start", "--output", "json"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
        let output = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(output).read_line(&mut line).map(|_| line);
            let _ = sender.send(result);
        });
        let ready = match receiver.recv_timeout(TIMEOUT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            result => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the portal did not report readiness: {result:?}");
            }
        };
        Self { child, ready }
    }

    fn port(&self) -> u16 {
        let value: Value = serde_json::from_str(&self.ready).expect("readiness is JSON");
        assert_eq!(value["ready"], true);
        value["url"]
            .as_str()
            .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
            .and_then(|url| url.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .expect("readiness URL uses a loopback address and a port")
    }
}

impl Drop for Portal {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn request(port: u16, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the portal accepts loopback");
    stream
        .set_read_timeout(Some(TIMEOUT))
        .expect("the socket timeout is set");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .expect("the request is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the portal returns a response");
    let separator = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the response contains headers");
    let headers = String::from_utf8(response[..separator].to_vec()).expect("headers are text");
    let status = headers
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response contains a status code");
    (status, headers, response[separator + 4..].to_vec())
}

#[test]
fn built_cli_serves_portal_routes_and_live_status() {
    let portal = Portal::start();
    let port = portal.port();

    let (status, _, overview) = request(port, "GET", "/");
    assert_eq!(status, 200);
    let overview = String::from_utf8(overview).expect("the built page is UTF-8");
    assert!(overview.contains("<h1>Overview</h1>"));
    assert!(overview.contains("Checking the local runtime"));
    assert!(overview.contains("./portal.js"));

    let (status, _, about) = request(port, "GET", "/about");
    assert_eq!(status, 200);
    assert!(
        String::from_utf8(about)
            .expect("the built page is UTF-8")
            .contains("<h1>About</h1>")
    );

    let (status, headers, body) = request(port, "GET", "/api/status");
    assert_eq!(status, 200);
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("\r\ncontent-type: application/json")
    );
    let status: Value = serde_json::from_slice(&body).expect("status response is JSON");
    assert_eq!(status["status"], "ready");
    assert_eq!(status["version"], build_version());
    assert_eq!(status["portal"]["status"], "running");
    assert_eq!(
        status["portal"]["address"],
        format!("http://127.0.0.1:{port}/")
    );
    assert_eq!(
        status["capabilities"],
        serde_json::json!(["directory check"])
    );

    assert_eq!(request(port, "GET", "/missing").0, 404);
}

#[test]
fn head_answers_like_get_without_a_body() {
    let portal = Portal::start();
    let port = portal.port();

    for path in ["/", "/about", "/api/status", "/shell.css"] {
        let (get_status, get_headers, get_body) = request(port, "GET", path);
        let (status, headers, body) = request(port, "HEAD", path);
        assert_eq!(status, 200, "HEAD {path}");
        assert_eq!(status, get_status, "HEAD {path}");
        assert_eq!(body, [] as [u8; 0], "HEAD {path}");
        assert_eq!(
            header(&headers, "content-type"),
            header(&get_headers, "content-type"),
            "HEAD {path}"
        );
        assert_eq!(
            header(&headers, "content-length"),
            Some(get_body.len().to_string()),
            "HEAD {path}"
        );
    }
    assert_eq!(request(port, "HEAD", "/missing").0, 404);
}

#[test]
fn other_methods_get_405_naming_get_and_head() {
    let portal = Portal::start();
    let port = portal.port();

    for method in ["POST", "PUT", "DELETE", "OPTIONS"] {
        let (status, headers, _) = request(port, method, "/");
        assert_eq!(status, 405, "{method} /");
        assert_eq!(
            header(&headers, "allow").as_deref(),
            Some("GET, HEAD"),
            "{method} /"
        );
    }
}

#[test]
fn port_in_use_exits_with_status_1_and_names_the_port() {
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port is free");
    let port = taken.local_addr().expect("the port is known").port();

    let output = Command::new(BIN)
        .args(["portal", "start", "--port", &port.to_string()])
        .stdin(Stdio::null())
        .output()
        .expect("azure-double runs");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8(output.stderr).expect("the error is UTF-8");
    assert!(
        stderr.contains(&format!("Port {port} is already in use")),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn sigint_stops_the_portal_with_status_0() {
    stops_with_status_0("INT");
}

#[cfg(unix)]
#[test]
fn sigterm_stops_the_portal_with_status_0() {
    stops_with_status_0("TERM");
}

/// Sends `signal` to a started portal, then checks that the command exits with status 0 and
/// that the port no longer accepts connections.
#[cfg(unix)]
fn stops_with_status_0(signal: &str) {
    let mut portal = Portal::start();
    let port = portal.port();
    assert_eq!(request(port, "GET", "/").0, 200);

    let sent = Command::new("kill")
        .args([format!("-{signal}"), portal.child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(sent.success(), "kill -{signal} failed: {sent}");

    // Polls in fixed steps for up to TIMEOUT, so the test reads no clock.
    let mut waited = Duration::ZERO;
    let status = loop {
        if let Some(status) = portal
            .child
            .try_wait()
            .expect("the exit status is readable")
        {
            break status;
        }
        assert!(
            waited < TIMEOUT,
            "the portal kept running after SIG{signal}"
        );
        thread::sleep(STEP);
        waited += STEP;
    };
    assert_eq!(status.code(), Some(0), "SIG{signal}: {status}");
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "the port still accepts connections after SIG{signal}"
    );
}

fn header(headers: &str, name: &str) -> Option<String> {
    headers.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}
