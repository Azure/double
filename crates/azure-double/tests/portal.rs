//! Starts the built CLI and exercises the live portal over loopback HTTP.

use crate::support::child;
use crate::support::version;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};

use serde_json::Value;

use child::{Child, HANG_LIMIT};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

struct Portal {
    #[cfg_attr(not(unix), expect(dead_code, reason = "only Unix signals the portal"))]
    child: Child,
    ready: String,
}

impl Portal {
    fn start() -> Self {
        let mut child =
            Child::spawn(Command::new(BIN).args(["portal", "start", "--output", "json"]));
        let ready = child.line();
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

fn request(port: u16, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the portal accepts loopback");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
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
    assert_eq!(status["version"], version::expected());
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

/// Every page of the shell loads the extension host, and the executable serves the host and the
/// list of what its providers add to the portal. The product's one portal addition is the
/// observability page, a header action and a page with their own files, so the list holds it and
/// nothing is refused; a file no installed provider serves is not served.
#[test]
fn built_cli_serves_the_extension_host_and_lists_the_observability_page() {
    let portal = Portal::start();
    let port = portal.port();

    for path in [
        "/",
        "/about",
        "/management.html",
        "/directory.html",
        "/faults.html",
    ] {
        let (status, _, page) = request(port, "GET", path);
        assert_eq!(status, 200, "{path}");
        let page = String::from_utf8(page).expect("the built page is UTF-8");
        assert_eq!(
            page.matches(r#"<script src="./extensions/host.js" defer></script>"#)
                .count(),
            1,
            "{path}"
        );
    }

    let (status, headers, body) = request(port, "GET", "/api/portal/extensions");
    assert_eq!(status, 200);
    assert_eq!(
        header(&headers, "content-type").as_deref(),
        Some("application/json")
    );
    let listing: Value = serde_json::from_slice(&body).expect("the list is JSON");
    assert_eq!(listing["refused"], serde_json::json!([]), "{listing}");
    let extensions = listing["extensions"].as_array().expect("a list");
    assert_eq!(extensions.len(), 2, "{listing}");
    assert_eq!(extensions[0]["provider"], "storage", "{listing}");
    let observability = &extensions[1];
    assert_eq!(observability["provider"], "observability", "{listing}");
    assert_eq!(
        observability["title"], "Monitoring",
        "the page's navigation group is named Monitoring, not after its only entry: {listing}"
    );
    assert_eq!(
        observability["headerAction"],
        serde_json::json!({
            "id": "observe",
            "label": "Observe services",
            "module": "./extensions/observability/action.js"
        }),
        "{listing}"
    );
    assert_eq!(
        observability["pages"][0]["module"], "./extensions/observability/view.js",
        "{listing}"
    );

    // The host and each file the page serves are the files the portal's build wrote.
    let built = |name: &str| {
        let folder = if name.contains('/') {
            "modules"
        } else {
            "dist"
        };
        std::fs::read(format!(
            "{}/../../portal/extensions/{folder}/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap_or_else(|error| panic!("{name} is built: {error}"))
    };
    for (path, content_type) in [
        ("host.js", "text/javascript; charset=utf-8"),
        ("host.css", "text/css; charset=utf-8"),
        ("observability/action.js", "text/javascript; charset=utf-8"),
        ("observability/view.js", "text/javascript; charset=utf-8"),
    ] {
        let (status, headers, body) = request(port, "GET", &format!("/extensions/{path}"));
        assert_eq!(status, 200, "{path}");
        assert_eq!(
            header(&headers, "content-type").as_deref(),
            Some(content_type),
            "{path}"
        );
        assert_eq!(body, built(path), "{path} is the built file");
    }
    for path in [
        "/extensions/example/items.js",
        "/extensions/observability/missing.js",
        "/extensions/observability/../host.js",
        "/extensions/missing.js",
        "/extensions/",
    ] {
        assert_eq!(request(port, "GET", path).0, 404, "{path}");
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

    let (status, _, _) = portal.child.exit_within(HANG_LIMIT);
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
