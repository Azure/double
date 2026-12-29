//! Runs `start` with HTTPS origins in an executable that adds the example provider. It checks
//! that each HTTPS listener reports the origin it's bound to, completes a TLS handshake with the
//! certificate chosen by the server name the client sends, serves the same routes it serves over
//! plain HTTP, and answers with a fault rule the way a plain listener does.
//!
//! The clients are rustls clients that trust only the root a test names: the installation root
//! that `azure-double certificate export` prints, or an operator's own root for explicit
//! local DNS certificates.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

#[path = "support/https.rs"]
#[expect(
    dead_code,
    reason = "these tests need no intermediate authority and no root file for --trust-root"
)]
mod support;

use support::{
    HANG_LIMIT, OperatorAuthority, Scratch, Server, client, export_root, https_port, https_request,
};

const GRAPH: &str = "graph.azure-double.localhost";
const FAULT_BIN: &str = env!("CARGO_BIN_EXE_azure-double-example-with-faults");

#[cfg(target_os = "linux")]
#[test]
fn startup_returns_an_error_when_a_descendant_holds_stderr_open() {
    use std::fs;
    use std::path::Path;
    use std::sync::mpsc;
    use std::thread;

    let state = Scratch::new("open-stderr");
    let child_pid = state.path().join("child.pid");
    let parent_pid = state.path().join("parent.pid");
    let pipe = state.path().join("stderr.pipe");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = Server::try_start_with(
            "sh",
            &state,
            &[
                "-c",
                "readlink /proc/$$/fd/2 > \"$XDG_STATE_HOME/stderr.pipe\"; \
                 echo $$ > \"$XDG_STATE_HOME/parent.pid\"; echo starting >&2; \
                 sleep 30 >/dev/null & echo $! > \"$XDG_STATE_HOME/child.pid\"; exit 1",
            ],
        );
        let _ = sender.send((result.err(), state));
    });
    let result = receiver.recv_timeout(HANG_LIMIT * 2);
    let inherited_pipe = fs::read_to_string(child_pid).ok().and_then(|pid| {
        let pid: u32 = pid.trim().parse().expect("the child process ID");
        let inherited_pipe = fs::read_link(format!("/proc/{pid}/fd/2")).ok();
        let _ = Command::new("kill").arg(pid.to_string()).status();
        inherited_pipe
    });
    let (error, _state) = result.expect("startup returns while the descendant holds stderr open");
    let error = error.expect("the process did not report readiness");
    assert!(error.contains("standard output ended"), "{error}");
    assert!(error.contains("standard error: starting"), "{error}");
    let pipe = fs::read_to_string(pipe).expect("the direct child reports its standard error pipe");
    assert!(pipe.starts_with("pipe:["), "{pipe}");
    assert_eq!(
        inherited_pipe.as_deref(),
        Some(Path::new(pipe.trim())),
        "the descendant still holds the same pipe when startup returns"
    );
    let pid = fs::read_to_string(parent_pid).expect("the direct child reports its process ID");
    assert!(!Path::new(&format!("/proc/{}", pid.trim())).exists());
}

#[cfg(unix)]
#[test]
fn the_https_refusal_check_reads_the_exit_without_creating_a_root() {
    check_https_refusal("refusal", "");
}

#[cfg(unix)]
#[test]
#[should_panic(expected = "unexpected refusal output")]
fn the_https_refusal_check_rejects_stdout() {
    check_https_refusal("refusal-stdout", "unexpected refusal output");
}

#[cfg(unix)]
fn check_https_refusal(test: &str, stdout: &str) {
    let state = Scratch::new(test);
    support::check_https_refusal(
        "sh",
        &state,
        &[
            "-c",
            "printf '%s' \"$1\"; echo \"Azure Double can't serve HTTPS: Azure Double keeps an \
             installation root only on Unix systems\" >&2; exit 1",
            "refusal",
            stdout,
        ],
    );
}

/// With port 0 in each origin, every listener reports the port it's bound to. A provider sees
/// the same origins, and each HTTPS listener serves its routes over TLS with the installation
/// root's leaf, while the portal stays on plain HTTP.
#[test]
fn https_listeners_report_their_bound_origins_and_serve_over_tls() {
    let state = Scratch::new("bound-origins");
    let Some(server) = Server::start_https(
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
            "https://contoso.vault.azure-double.localhost:0",
            "--example-origin",
            "https://example.azure-double.localhost:0",
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let resource_manager = https_port(&endpoints["resourceManager"], "localhost");
    let authority = https_port(&endpoints["authority"], "localhost");
    let graph = https_port(&endpoints["graph"], "127.0.0.1");
    let key_vault = https_port(
        &endpoints["keyVault"],
        "contoso.vault.azure-double.localhost",
    );
    let trusts_root = client(&[&export_root(&state)]);

    let name = "example.azure-double.localhost";
    let port = https_port(&endpoints["example"], name);
    let host = format!("{name}:{port}");
    let (status, head, body) =
        https_request(&trusts_root, port, name, &host, "/example/v1.0/listener")
            .expect("the provider's listener answers over TLS");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, b"example");

    assert_served_certificate(&state, &endpoints["portal"], name, port);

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

    // The listener's certificate covers every name under vault.azure-double.localhost.
    for vault in ["contoso", "fabrikam"] {
        let name = format!("{vault}.vault.azure-double.localhost");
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

/// macOS gives the loopback interface only `127.0.0.1`.
#[cfg(not(target_os = "macos"))]
#[test]
fn status_checks_a_dedicated_https_listener_on_its_bound_loopback_address() {
    let state = Scratch::new("bound-status");
    let name = "localhost";
    let Some(server) = Server::start_https(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--bind",
            "127.0.0.2",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--graph-port",
            "0",
            "--key-vault-port",
            "0",
            "--example-origin",
            "https://localhost:0",
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let port = https_port(&endpoints["example"], name);
    let (report, succeeded) = assert_served_certificate(&state, &endpoints["portal"], name, port);

    // The certificate probe connects to the bound address, but localhost never leads clients there.
    let reachable = report["checks"]
        .as_array()
        .expect("status checks")
        .iter()
        .find(|check| check["name"] == "example")
        .expect("the status command checks the example listener's localhost address");
    assert_eq!(reachable["state"], "gap", "{reachable}");
    assert_eq!(
        reachable["addresses"],
        serde_json::json!(["127.0.0.2"]),
        "{reachable}"
    );
    assert_eq!(report["ready"], false, "{report}");
    assert!(!succeeded, "status fails while clients can't connect");
}

/// Runs `status`, checks that it verified the certificate served for `name` on `port`, and returns
/// its JSON report and whether it exited successfully.
fn assert_served_certificate(
    state: &Scratch,
    portal: &Value,
    name: &str,
    port: u16,
) -> (Value, bool) {
    let status = Command::new(env!("CARGO_BIN_EXE_azure-double-example"))
        .args([
            "status",
            "--portal",
            portal.as_str().expect("a portal origin"),
            "--output",
            "json",
        ])
        .env("XDG_STATE_HOME", state.path())
        .stdin(Stdio::null())
        .output()
        .expect("the example executable runs");
    let report: Value = serde_json::from_slice(&status.stdout).expect("JSON status report");
    let checks = report["checks"].as_array().expect("status checks");
    let certificate = checks
        .iter()
        .find(|check| check["name"] == "served certificates")
        .expect("the status command checks served certificates");
    assert_eq!(certificate["state"], "ready", "{certificate}");
    assert!(
        certificate["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains(&format!("{name} on port {port}"))),
        "{certificate}"
    );
    (report, status.status.success())
}

/// A fault rule answers on an HTTPS listener the way it does on a plain one: before the route,
/// over TLS, until its count runs out. The rule names the listener's host, not its transport.
#[test]
fn a_fault_rule_answers_over_https() {
    let state = Scratch::new("fault-rule");
    let Some(server) = Server::start_https_with(
        FAULT_BIN,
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
    ) else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let resource_manager = https_port(&endpoints["resourceManager"], "localhost");
    let portal = endpoints["portal"].as_str().expect("an origin");
    // Microsoft documents IMDS's 410 without a body, so this body is the test's own.
    let body = r#"{"error":"updating","error_description":"IMDS is going through updates."}"#;
    let output = Command::new(FAULT_BIN)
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

/// Explicit certificates for local DNS names take precedence by server name. A client reaching
/// the same listener by IP sends no DNS server name and still sees the installation root's leaf.
#[test]
fn https_listeners_serve_operator_certificates_by_server_name() {
    let state = Scratch::new("operator");
    let operator = OperatorAuthority::new();
    let login = operator.issue_files(&state, "localhost");
    let graph_files = operator.issue_files(&state, GRAPH);
    let Some(server) = Server::start_https(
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
            "https://graph.azure-double.localhost:0",
            "--key-vault-port",
            "0",
            "--host-certificate",
            &login,
            "--host-certificate",
            &graph_files,
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let authority = https_port(&endpoints["authority"], "localhost");
    let graph = https_port(&endpoints["graph"], GRAPH);
    let trusts_operator = client(&[operator.certificate()]);
    let trusts_root = client(&[&export_root(&state)]);

    let host = format!("localhost:{authority}");
    let (status, head, body) = https_request(
        &trusts_operator,
        authority,
        "localhost",
        &host,
        "/example/v1.0/authority/host",
    )
    .expect("the authority listener presents the operator's localhost certificate");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());

    let host = format!("127.0.0.1:{authority}");
    let (status, head, _) = https_request(
        &trusts_root,
        authority,
        "127.0.0.1",
        &host,
        "/example/v1.0/authority/host",
    )
    .expect("the authority listener still presents the built-in leaf without a DNS server name");
    assert_eq!(status, 200, "{head}");
    let refused = https_request(
        &trusts_operator,
        authority,
        "127.0.0.1",
        &host,
        "/example/v1.0/authority/host",
    );
    assert!(
        refused.is_err(),
        "the loopback IP gets the installation root's leaf, not the operator's certificate"
    );

    let host = format!("{GRAPH}:{graph}");
    let (status, head, body) = https_request(
        &trusts_operator,
        graph,
        GRAPH,
        &host,
        "/example/v1.0/graph/host",
    )
    .expect("the Microsoft Graph listener answers for graph.azure-double.localhost");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());
}

/// An operator's certificate for the wildcard `*.vault.azure-double.localhost` covers every name
/// under the wildcard Key Vault origin, in place of the installation root's leaf, which also lists
/// that wildcard.
#[test]
fn a_wildcard_host_certificate_serves_each_vault_under_a_wildcard_origin() {
    let state = Scratch::new("wildcard-host-certificate");
    let operator = OperatorAuthority::new();
    let vaults = operator.issue_files(&state, "*.vault.azure-double.localhost");
    let Some(server) = Server::start_https(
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
            "https://*.vault.azure-double.localhost:0",
            "--host-certificate",
            &vaults,
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let port = https_port(
        &server.ready["endpoints"]["keyVault"],
        "*.vault.azure-double.localhost",
    );
    let trusts_operator = client(&[operator.certificate()]);
    let trusts_installation = client(&[&export_root(&state)]);

    for vault in ["contoso", "fabrikam"] {
        let name = format!("{vault}.vault.azure-double.localhost");
        let host = format!("{name}:{port}");
        let (status, head, body) =
            https_request(&trusts_operator, port, &name, &host, "/example/v1.0/host")
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(status, 200, "{name}: {head}");
        assert_eq!(body, host.as_bytes());
        assert!(
            https_request(
                &trusts_installation,
                port,
                &name,
                &host,
                "/example/v1.0/host"
            )
            .is_err(),
            "{name} gets the operator's wildcard certificate, not the installation leaf"
        );
    }
}

#[test]
fn a_localhost_certificate_overrides_sni_but_not_the_ip_fallback() {
    let state = Scratch::new("localhost-certificate");
    let operator = OperatorAuthority::new();
    let certificate = operator.issue_files(&state, "localhost");
    let Some(server) = Server::start_https(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--graph-origin",
            "https://localhost:0",
            "--key-vault-port",
            "0",
            "--host-certificate",
            &certificate,
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let port = https_port(&server.ready["endpoints"]["graph"], "localhost");
    let trusts_operator = client(&[operator.certificate()]);
    let trusts_installation = client(&[&export_root(&state)]);
    let path = "/example/v1.0/graph/host";

    for (name, trusted, untrusted) in [
        ("localhost", &trusts_operator, &trusts_installation),
        ("127.0.0.1", &trusts_installation, &trusts_operator),
    ] {
        let host = format!("{name}:{port}");
        let (status, head, body) = https_request(trusted, port, name, &host, path)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(status, 200, "{head}");
        assert_eq!(body, host.as_bytes());
        assert!(
            https_request(untrusted, port, name, &host, path).is_err(),
            "{name} must not serve a certificate from the other root"
        );
    }
}

/// A client that connects and never sends a `ClientHello` doesn't hold up another client, and the
/// server closes its connection once the 10-second handshake limit passes. The checks use read
/// timeouts: the connection is still open 9 seconds after it was made, and closed by 16 seconds.
#[test]
fn a_stalled_handshake_blocks_no_other_client_and_is_closed_after_the_limit() {
    let state = Scratch::new("stalled-handshake");
    let Some(server) = Server::start_https(&state, &one_https_listener()) else {
        return;
    };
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
    let Some(server) = Server::start_https(&state, &one_https_listener()) else {
        return;
    };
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
