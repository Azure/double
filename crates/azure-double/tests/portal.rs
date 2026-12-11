//! Starts the built CLI and exercises the live portal over loopback HTTP.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TIMEOUT: Duration = Duration::from_secs(10);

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
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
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
    assert_eq!(request(port, "POST", "/").0, 405);

    let (status, headers, body) = request(port, "HEAD", "/");
    assert_eq!(status, 405);
    assert!(headers.to_ascii_lowercase().contains("\r\nallow: get"));
    assert_eq!(body, b"Method not allowed.\n");
}
