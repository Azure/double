//! Runs `start` with HTTPS origins in an executable that adds the example provider. It checks
//! that each HTTPS listener reports the origin it's bound to, completes a TLS handshake with the
//! certificate chosen by the server name the client sends, serves the same routes it serves over
//! plain HTTP, and answers with a fault rule the way a plain listener does.
//!
//! The clients are rustls clients that trust only the root a test names: the installation root
//! that `azure-double certificate export` prints, or an operator's own root, as the acceptance
//! harness creates for the Microsoft host names. Azure Double never issues certificates for those
//! names.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

#[path = "support/https.rs"]
mod support;

use support::{
    BIN, HANG_LIMIT, OperatorAuthority, Scratch, Server, client, export_root, https_port,
    https_request, manage,
};

const LOGIN: &str = "login.microsoftonline.com";
const GRAPH: &str = "graph.microsoft.com";

/// With port 0 in each origin, every listener reports the port it's bound to. A provider sees
/// the same origins, and each HTTPS listener serves its routes over TLS with the installation
/// root's leaf, while the portal stays on plain HTTP.
#[test]
fn https_listeners_report_their_bound_origins_and_serve_over_tls() {
    let state = Scratch::new("bound-origins");
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
            "--authority-origin",
            "https://localhost:0",
            "--graph-origin",
            "https://127.0.0.1:0",
            "--key-vault-origin",
            "https://localhost:0",
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let resource_manager = https_port(&endpoints["resourceManager"], "localhost");
    let authority = https_port(&endpoints["authority"], "localhost");
    let graph = https_port(&endpoints["graph"], "127.0.0.1");
    let key_vault = https_port(&endpoints["keyVault"], "localhost");
    let trusts_root = client(&[&export_root(&state)]);

    let host = format!("localhost:{resource_manager}");
    let (status, head, body) = https_request(
        &trusts_root,
        resource_manager,
        "localhost",
        &host,
        "/example/v1.0/origins",
    )
    .expect("the Resource Manager listener answers over TLS");
    assert_eq!(status, 200, "{head}");
    let origins: Value = serde_json::from_slice(&body).expect("the origins are JSON");
    assert_eq!(
        &origins, endpoints,
        "a provider sees the origins start reports"
    );

    let host = format!("localhost:{authority}");
    let (status, head, body) = https_request(
        &trusts_root,
        authority,
        "localhost",
        &host,
        "/example/v1.0/authority/host",
    )
    .expect("the authority listener answers over TLS");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());

    // A client that connects to an IP address sends no server name, and the leaf names the
    // loopback addresses too.
    let host = format!("127.0.0.1:{graph}");
    let (status, head, body) = https_request(
        &trusts_root,
        graph,
        "127.0.0.1",
        &host,
        "/example/v1.0/graph/host",
    )
    .expect("the Microsoft Graph listener answers over TLS");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());

    // A Key Vault client reaches each vault at its own name under vault.localhost.
    for vault in ["contoso", "fabrikam"] {
        let name = format!("{vault}.vault.localhost");
        let host = format!("{name}:{key_vault}");
        let (status, head, body) =
            https_request(&trusts_root, key_vault, &name, &host, "/example/v1.0/host")
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(status, 200, "{name}: {head}");
        assert_eq!(body, host.as_bytes());
    }

    let portal = endpoints["portal"].as_str().expect("an origin");
    let portal: u16 = portal
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("the portal stays on plain HTTP: {portal}"));
    let answer = plain_request(portal, "/example/v1.0/echo/hi");
    assert!(answer.starts_with(b"HTTP/1.1 200 "), "{answer:?}");

    let answer = plain_request(resource_manager, "/example/v1.0/origins");
    assert!(
        !answer.starts_with(b"HTTP/"),
        "an HTTPS listener doesn't answer plain HTTP: {answer:?}"
    );
}

/// A fault rule answers on an HTTPS listener the way it does on a plain one: before the route,
/// over TLS, until its count runs out. The rule names the listener's host, not its transport.
#[test]
fn a_fault_rule_answers_over_https() {
    let state = Scratch::new("fault-rule");
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
            "--authority-port",
            "0",
            "--graph-port",
            "0",
            "--key-vault-port",
            "0",
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let resource_manager = https_port(&endpoints["resourceManager"], "localhost");
    let portal = endpoints["portal"].as_str().expect("an origin");
    // Microsoft documents IMDS's 410 without a body, so this body is the test's own.
    let body = r#"{"error":"updating","error_description":"IMDS is going through updates."}"#;
    let output = Command::new(BIN)
        .args([
            "fault",
            "set",
            "--name",
            "imds",
            "--host",
            "resourceManager",
            "--path",
            "/metadata/identity/oauth2/token",
            "--status",
            "410",
            "--body",
            body,
            "--count",
            "1",
            "--portal",
            portal,
        ])
        .env("XDG_STATE_HOME", state.path())
        .stdin(Stdio::null())
        .output()
        .expect("azure-double-example runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let trusts_root = client(&[&export_root(&state)]);
    let host = format!("localhost:{resource_manager}");
    let path = "/metadata/identity/oauth2/token?api-version=2018-02-01";
    let (status, head, answer) =
        https_request(&trusts_root, resource_manager, "localhost", &host, path)
            .expect("the Resource Manager listener answers over TLS");
    assert_eq!(status, 410, "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    let answer: Value = serde_json::from_slice(&answer).expect("the body is JSON");
    assert_eq!(answer, serde_json::from_str::<Value>(body).expect("JSON"));

    let (status, head, answer) =
        https_request(&trusts_root, resource_manager, "localhost", &host, path)
            .expect("the Resource Manager listener answers over TLS");
    assert_eq!(status, 200, "{head}");
    assert_eq!(answer, b"example token");
}

/// The sign-in authority listener serves an operator's certificate for
/// `login.microsoftonline.com` on its own port, chosen by the server name, and still serves the
/// installation root's leaf for `localhost`. MSAL.NET 4.90.0 keeps the authority's port when it
/// asks `login.microsoftonline.com` for instance discovery. The Microsoft Graph listener answers
/// at `graph.microsoft.com`, the address the Microsoft Graph .NET client calls when the
/// application passes it no base address.
#[test]
fn https_listeners_serve_operator_certificates_by_server_name() {
    let state = Scratch::new("operator");
    let operator = OperatorAuthority::new();
    let login = operator.issue_files(&state, LOGIN);
    let graph_files = operator.issue_files(&state, GRAPH);
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-origin",
            "https://localhost:0",
            "--graph-origin",
            "https://graph.microsoft.com:0",
            "--key-vault-port",
            "0",
            "--host-certificate",
            &login,
            "--host-certificate",
            &graph_files,
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let authority = https_port(&endpoints["authority"], "localhost");
    let graph = https_port(&endpoints["graph"], GRAPH);
    let trusts_operator = client(&[operator.certificate()]);
    let trusts_root = client(&[&export_root(&state)]);

    let host = format!("{LOGIN}:{authority}");
    let (status, head, body) = https_request(
        &trusts_operator,
        authority,
        LOGIN,
        &host,
        "/example/v1.0/authority/host",
    )
    .expect("the authority listener answers for login.microsoftonline.com");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());

    let host = format!("localhost:{authority}");
    let (status, head, _) = https_request(
        &trusts_root,
        authority,
        "localhost",
        &host,
        "/example/v1.0/authority/host",
    )
    .expect("the authority listener still answers for localhost");
    assert_eq!(status, 200, "{head}");
    let refused = https_request(
        &trusts_operator,
        authority,
        "localhost",
        &host,
        "/example/v1.0/authority/host",
    );
    assert!(
        refused.is_err(),
        "localhost gets the installation root's leaf, not the operator's certificate"
    );

    let host = format!("{GRAPH}:{graph}");
    let (status, head, body) = https_request(
        &trusts_operator,
        graph,
        GRAPH,
        &host,
        "/example/v1.0/graph/host",
    )
    .expect("the Microsoft Graph listener answers for graph.microsoft.com");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());
}

/// An operator who runs several emulators on `localhost` gives Azure Double one certificate from
/// their own certificate authority, for `localhost`, every vault under `vault.localhost`, and
/// `login.microsoftonline.com`, the sign-in authority's other name. Each HTTPS listener presents
/// it, a client that trusts only that authority reaches each one, and since every name has the
/// operator's certificate, Azure Double creates no installation root.
#[test]
fn an_operator_certificate_for_localhost_serves_every_listener_without_the_installation_root() {
    let state = Scratch::new("operator-localhost");
    let operator = OperatorAuthority::new();
    let (certificate, key) =
        operator.issue(&state, &["localhost", "*.vault.localhost", LOGIN], true);
    let files = |name: &str| format!("{name}={},{}", certificate.display(), key.display());
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
            "--authority-origin",
            "https://localhost:0",
            "--graph-origin",
            "https://localhost:0",
            "--key-vault-origin",
            "https://*.vault.localhost:0",
            "--host-certificate",
            &files("localhost"),
            "--host-certificate",
            &files("*.vault.localhost"),
            "--host-certificate",
            &files(LOGIN),
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let trusts_operator = client(&[operator.certificate()]);

    for (endpoint, path) in [
        ("resourceManager", "/example/v1.0/origins"),
        ("authority", "/example/v1.0/authority/host"),
        ("graph", "/example/v1.0/graph/host"),
    ] {
        let port = https_port(&endpoints[endpoint], "localhost");
        let host = format!("localhost:{port}");
        let (status, head, _) = https_request(&trusts_operator, port, "localhost", &host, path)
            .unwrap_or_else(|error| panic!("{endpoint}: {error}"));
        assert_eq!(status, 200, "{endpoint}: {head}");
    }

    let authority = https_port(&endpoints["authority"], "localhost");
    let host = format!("{LOGIN}:{authority}");
    let (status, head, _) = https_request(
        &trusts_operator,
        authority,
        LOGIN,
        &host,
        "/example/v1.0/authority/host",
    )
    .expect("the authority listener answers for login.microsoftonline.com");
    assert_eq!(status, 200, "{head}");

    let key_vault = https_port(&endpoints["keyVault"], "*.vault.localhost");
    let name = "contoso.vault.localhost";
    let host = format!("{name}:{key_vault}");
    let (status, head, _) = https_request(
        &trusts_operator,
        key_vault,
        name,
        &host,
        "/example/v1.0/host",
    )
    .expect("the Key Vault listener answers for a vault");
    assert_eq!(status, 200, "{head}");

    let root = state
        .path()
        .join("azure-double")
        .join("installation-root.pem");
    assert!(!root.exists(), "{} exists", root.display());
}

/// A Key Vault origin that isn't a wildcard serves each vault at `<vault>.vault.localhost` too,
/// which only the installation root's leaf certifies, so an operator's certificate for every
/// origin's own host still leaves `start` creating the installation root.
#[test]
fn a_key_vault_origin_that_isnt_a_wildcard_still_needs_the_installation_root() {
    let state = Scratch::new("operator-localhost-vaults");
    let operator = OperatorAuthority::new();
    let (certificate, key) = operator.issue(&state, &["localhost"], true);
    let host_certificate = format!("localhost={},{}", certificate.display(), key.display());
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--graph-port",
            "0",
            "--key-vault-origin",
            "https://localhost:0",
            "--host-certificate",
            &host_certificate,
            "--output",
            "json",
        ],
    );
    assert_eq!(server.ready["ready"], true, "{}", server.ready);
    let root = state
        .path()
        .join("azure-double")
        .join("installation-root.pem");
    assert!(root.is_file(), "{} doesn't exist", root.display());
}

/// Two host certificates for the same name, here `localhost` and `LocalHost`, are refused before
/// `start` reads or creates the installation root, which this Key Vault origin needs, so
/// the refused start leaves no root behind, on every system.
#[test]
fn a_name_given_twice_is_refused_before_the_root_is_created() {
    let state = Scratch::new("operator-duplicate");
    let operator = OperatorAuthority::new();
    let (certificate, key) = operator.issue(&state, &["localhost"], true);
    let files = |name: &str| format!("{name}={},{}", certificate.display(), key.display());
    let output = Command::new(BIN)
        .env("XDG_STATE_HOME", state.path())
        .args([
            "start",
            "--portal-port",
            "0",
            "--key-vault-origin",
            "https://localhost:0",
            "--host-certificate",
            &files("localhost"),
            "--host-certificate",
            &files("LocalHost"),
        ])
        .stdin(Stdio::null())
        .output()
        .expect("azure-double-example runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(
        stderr,
        "Azure Double can't serve HTTPS: host certificate for localhost: the name is given more \
         than once\n"
    );
    let root = state
        .path()
        .join("azure-double")
        .join("installation-root.pem");
    assert!(!root.exists(), "{} exists", root.display());
}

/// A client that connects and never sends a `ClientHello` doesn't hold up another client, and the
/// server closes its connection once the 10-second handshake limit passes. The checks use read
/// timeouts: the connection is still open 9 seconds after it was made, and closed by 16 seconds.
#[test]
fn a_stalled_handshake_blocks_no_other_client_and_is_closed_after_the_limit() {
    let state = Scratch::new("stalled-handshake");
    let server = Server::start(&state, &one_https_listener());
    let port = https_port(&server.ready["endpoints"]["resourceManager"], "localhost");
    let mut stalled = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");

    let trusts_root = client(&[&export_root(&state)]);
    let host = format!("localhost:{port}");
    let (status, head, _) = https_request(
        &trusts_root,
        port,
        "localhost",
        &host,
        "/example/v1.0/origins",
    )
    .expect("a second client completes its request while the first one stalls");
    assert_eq!(status, 200, "{head}");

    let mut byte = [0; 1];
    stalled
        .set_read_timeout(Some(Duration::from_secs(9)))
        .expect("the timeout is valid");
    let open = stalled.read(&mut byte);
    assert!(
        open.as_ref().is_err_and(|error| matches!(
            error.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut
        )),
        "the stalled connection is still open within the limit: {open:?}"
    );
    stalled
        .set_read_timeout(Some(Duration::from_secs(7)))
        .expect("the timeout is valid");
    let closed = stalled.read(&mut byte);
    assert!(
        match &closed {
            Ok(read) => *read == 0,
            Err(error) => !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
        },
        "the server closes the stalled connection after the limit: {closed:?}"
    );
}

/// The listeners serve HTTP/1.1 only, so a client that offers only HTTP/2 through ALPN gets a
/// `no_application_protocol` alert instead of a connection it can't use.
#[test]
fn a_client_that_offers_only_http2_is_refused() {
    let state = Scratch::new("alpn-h2");
    let server = Server::start(&state, &one_https_listener());
    let port = https_port(&server.ready["endpoints"]["resourceManager"], "localhost");
    let mut config = (*client(&[&export_root(&state)])).clone();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let host = format!("localhost:{port}");
    let refused = https_request(
        &Arc::new(config),
        port,
        "localhost",
        &host,
        "/example/v1.0/origins",
    );
    let error = refused.expect_err("an HTTP/2-only client is refused");
    assert!(
        error.to_string().contains("NoApplicationProtocol"),
        "{error}"
    );
}

/// `start` arguments with the Resource Manager listener on HTTPS and the others on plain HTTP, all
/// on ports the operating system picks.
fn one_https_listener() -> [&'static str; 13] {
    [
        "start",
        "--portal-port",
        "0",
        "--resource-manager-origin",
        "https://localhost:0",
        "--authority-port",
        "0",
        "--graph-port",
        "0",
        "--key-vault-port",
        "0",
        "--output",
        "json",
    ]
}

/// `host name list` names each HTTPS listener whose origin has a public DNS name, in the order of
/// the listeners, and then each name a provider gives, so `hosts apply` can point those names at
/// the listeners. A listener at `localhost` or at an IP address needs no entry, so it isn't
/// listed.
#[test]
fn host_names_list_the_public_names_of_https_origins() {
    let state = Scratch::new("host-names");
    let operator = OperatorAuthority::new();
    let login = operator.issue_files(&state, LOGIN);
    let graph = operator.issue_files(&state, GRAPH);
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
            "--authority-origin",
            "https://login.microsoftonline.com:0",
            "--graph-origin",
            "https://graph.microsoft.com:0",
            "--key-vault-origin",
            "https://127.0.0.1:0",
            "--host-certificate",
            &graph,
            "--host-certificate",
            &login,
            "--output",
            "json",
        ],
    );
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("an origin");
    manage(
        &state,
        portal,
        &[
            "example", "item", "set", "--name", "contoso", "--value", "blue",
        ],
    );

    let port = |service: &str| {
        server.ready["hosts"]
            .as_array()
            .and_then(|hosts| hosts.iter().find(|host| host["service"] == service))
            .unwrap_or_else(|| panic!("no {service} entry in {}", server.ready))["port"]
            .clone()
    };
    assert_eq!(
        manage(&state, portal, &["host", "name", "list"]),
        json!([
            { "name": LOGIN, "address": "127.0.0.1", "port": port("authority"), "host": "authority" },
            { "name": GRAPH, "address": "127.0.0.1", "port": port("graph"), "host": "graph" },
            { "name": "contoso.example.test", "address": "127.0.0.1", "port": port("keyVault"), "host": "keyVault" },
        ])
    );
}

/// Each name maps to the loopback address its listener listens on, with the listener's port, so the
/// entries `hosts apply` writes reach the listener after `start --bind`. A listener on every IPv4
/// address, `0.0.0.0`, is reached at `127.0.0.1`.
#[test]
fn host_names_map_to_the_address_the_listener_listens_on() {
    for (scratch, bind, address) in [
        ("host-names-bind-one", "127.0.0.2", "127.0.0.2"),
        ("host-names-bind-every", "0.0.0.0", "127.0.0.1"),
    ] {
        let state = Scratch::new(scratch);
        let login = OperatorAuthority::new().issue_files(&state, LOGIN);
        let server = Server::start(
            &state,
            &[
                "start",
                "--portal-port",
                "0",
                "--resource-manager-port",
                "0",
                "--authority-origin",
                "https://login.microsoftonline.com:0",
                "--graph-port",
                "0",
                "--key-vault-port",
                "0",
                "--host-certificate",
                &login,
                "--bind",
                bind,
                "--output",
                "json",
            ],
        );
        let portal = server.ready["endpoints"]["portal"]
            .as_str()
            .expect("an origin");
        let port = &server.ready["hosts"]
            .as_array()
            .and_then(|hosts| hosts.iter().find(|host| host["service"] == "authority"))
            .unwrap_or_else(|| panic!("no authority entry in {}", server.ready))["port"];

        assert_eq!(
            manage(&state, portal, &["host", "name", "list"]),
            json!([{ "name": LOGIN, "address": address, "port": port, "host": "authority" }]),
            "--bind {bind}"
        );
    }
}

/// Sends one plain-HTTP request and returns whatever arrives before the connection closes.
fn plain_request(port: u16, path: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let head = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\n\
         Connection: close\r\n\r\n"
    );
    stream
        .write_all(head.as_bytes())
        .expect("the request is sent");
    let mut response = Vec::new();
    // A TLS listener may reset the connection after it rejects the bytes.
    let _ = stream.read_to_end(&mut response);
    response
}
