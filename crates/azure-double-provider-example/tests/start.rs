//! Runs `start` in an executable that adds the example provider, and checks that each listener
//! serves the routes declared on its host, and that a provider receives the origin of every host.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);

#[test]
fn each_listener_serves_the_routes_on_its_host() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    let port = |name: &str| port_of(&endpoints[name]);

    let (status, head, body) = request(port("portal"), "GET", "/example/v1.0/echo/hi");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, b"hi");

    // The origins route is declared on the Resource Manager host only.
    let (status, head, body) = request(port("resourceManager"), "GET", "/example/v1.0/origins");
    assert_eq!(status, 200, "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    let origins: Value = serde_json::from_slice(&body).expect("the origins are JSON");
    assert_eq!(
        &origins, endpoints,
        "a provider sees the origins start reports"
    );

    let (status, head, _) = request(port("resourceManager"), "DELETE", "/example/v1.0/origins");
    assert_eq!(status, 405, "{head}");
    assert!(head.lines().any(|line| line == "allow: get"), "{head}");

    let (status, head, _) = request(port("portal"), "GET", "/example/v1.0/origins");
    assert_eq!(status, 404, "{head}");
    for name in ["authority", "graph", "keyVault"] {
        let (status, head, _) = request(port(name), "GET", "/example/v1.0/origins");
        assert_eq!(status, 501, "{name}: {head}");
    }
    for name in ["resourceManager", "authority", "graph", "keyVault"] {
        let (status, head, _) = request(port(name), "GET", "/example/v1.0/echo/hi");
        assert_eq!(status, 501, "{name}: {head}");
        let (status, head, _) = request(port(name), "GET", "/");
        assert_eq!(
            status, 501,
            "only the portal serves its pages: {name}: {head}"
        );
    }
    let (status, head, _) = request(port("portal"), "GET", "/");
    assert_eq!(status, 200, "{head}");
}

/// The request log names the provider route that answered a request by the route's ID, and a
/// path served only with other methods as unrouted.
#[test]
fn the_request_log_names_the_route_that_answered() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    let portal = port_of(&endpoints["portal"]);
    let resource_manager = port_of(&endpoints["resourceManager"]);

    let (status, head, _) = request(resource_manager, "GET", "/example/v1.0/origins");
    assert_eq!(status, 200, "{head}");
    let (status, head, _) = request(resource_manager, "DELETE", "/example/v1.0/origins");
    assert_eq!(status, 405, "{head}");
    let (status, head, _) = request(portal, "GET", "/example/v1.0/echo/hi?api-version=1&word=x");
    assert_eq!(status, 200, "{head}");

    let (status, head, body) = request(portal, "GET", "/api/management/requests");
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the entries are JSON");
    let summary: Vec<(String, String, String, u64)> = entries
        .as_array()
        .expect("an array")
        .iter()
        .filter(|entry| {
            entry["path"]
                .as_str()
                .is_some_and(|path| path.starts_with("/example/"))
        })
        .map(|entry| {
            (
                entry["host"].as_str().expect("a host").to_owned(),
                entry["query"].as_str().expect("a query").to_owned(),
                entry["answeredBy"].as_str().expect("answeredBy").to_owned(),
                entry["status"].as_u64().expect("a status"),
            )
        })
        .collect();
    let expected = [
        ("resourceManager", "", "route:origins", 200),
        ("resourceManager", "", "unrouted", 405),
        (
            "portal",
            "api-version=1&word=REDACTED",
            "route:echo-word",
            200,
        ),
    ]
    .map(|(host, query, by, status)| (host.to_owned(), query.to_owned(), by.to_owned(), status));
    assert_eq!(summary, expected);
}

/// A client reaches a vault at the vault's name followed by the Key Vault DNS suffix that `start`
/// prints, so the Key Vault listener gets one host name for each vault, and a provider tells the
/// vaults apart by the request's `Host` header.
#[test]
fn a_provider_on_the_key_vault_host_receives_the_vault_host_name() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    let key_vault = port_of(&endpoints["keyVault"]);

    for vault in ["contoso", "fabrikam"] {
        let host = format!("{vault}.vault.localhost:{key_vault}");
        let (status, head, body) = request_to(key_vault, &host, "GET", "/example/v1.0/host");
        assert_eq!(status, 200, "{host}: {head}");
        assert_eq!(body, host.as_bytes(), "{host}");
    }
    for name in ["portal", "resourceManager", "authority", "graph"] {
        let (status, head, _) = request(port_of(&endpoints[name]), "GET", "/example/v1.0/host");
        let unrouted = if name == "portal" { 404 } else { 501 };
        assert_eq!(status, unrouted, "{name}: {head}");
    }
}

/// `portal start` runs only the portal listener, so a route on another host isn't served there.
#[test]
fn portal_start_serves_only_the_portal_host() {
    let server = Server::start(&["portal", "start", "--port", "0", "--output", "json"]);
    let port = port_of(&server.ready["url"]);

    let (status, head, _) = request(port, "GET", "/example/v1.0/origins");
    assert_eq!(status, 404, "{head}");
    let (status, head, _) = request(port, "GET", "/example/v1.0/echo/hi");
    assert_eq!(status, 200, "{head}");
}

/// Resource Manager compares the names in a request URL without regard to case
/// (<https://github.com/Azure/azure-resource-manager-rpc/blob/8231d7df51aec87e6ccb5bcc04478136758b0a4c/v1.0/common-api-details.md#case-insensitivity-for-requests>),
/// and released clients rely on it: its specification writes `resourceGroups`, but
/// Azure.ResourceManager 1.14.0 (`ResourceGroupsRestOperations.cs`, line 45) and
/// azure-mgmt-resource 26.0.0, which the Azure CLI uses (`resources/operations/_operations.py`,
/// line 76), send `resourcegroups`. So a Resource Manager route answers its path in any case, and
/// the name it captures keeps the case the client sent. Other hosts don't document this, so their
/// routes still match only their own case.
#[test]
fn a_resource_manager_route_answers_its_path_in_any_case() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    let resource_manager = port_of(&endpoints["resourceManager"]);
    let subscription = "/subscriptions/00000000-0000-0000-0000-000000000000";

    for path in [
        format!("{subscription}/resourceGroups/MyGroup"),
        format!("{subscription}/resourcegroups/MyGroup"),
        format!("{subscription}/RESOURCEGROUPS/MyGroup?api-version=2024-11-01"),
    ] {
        let (status, head, body) = request(resource_manager, "GET", &path);
        assert_eq!(status, 200, "{path}: {head}");
        assert_eq!(body, b"MyGroup", "{path}");
    }

    let (status, head, _) = request(
        port_of(&endpoints["portal"]),
        "GET",
        "/EXAMPLE/v1.0/echo/hi",
    );
    assert_eq!(status, 404, "{head}");
}

/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    child: Child,
    ready: Value,
}

impl Server {
    fn start(args: &[&str]) -> Self {
        let mut child = Command::new(BIN)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double-example starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                panic!("the server printed no first line ({other:?}); standard error: {stderr}");
            }
        };
        let ready = serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        Self { child, ready }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The port of an endpoint written `http://127.0.0.1:<port>/`.
fn port_of(endpoint: &Value) -> u16 {
    endpoint
        .as_str()
        .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{endpoint} is http://127.0.0.1:<port>/"))
}

/// Sends one HTTP/1.1 request and returns the status code, the lowercase header block, and the
/// body.
fn request(port: u16, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    request_to(port, &format!("127.0.0.1:{port}"), method, path)
}

/// Sends one HTTP/1.1 request with the `Host` header `host` to the listener on `port`.
fn request_to(port: u16, host: &str, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\n\
         Connection: close\r\n\r\n"
    );
    stream
        .write_all(head.as_bytes())
        .expect("the request is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the listener answers");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the response has a header block");
    let head = String::from_utf8(response[..end].to_vec())
        .expect("the header block is text")
        .to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    (status, head, response[end + 4..].to_vec())
}
