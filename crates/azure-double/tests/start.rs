//! Runs `azure-double start` as a person or script does and checks the endpoints it reports, the
//! Azure CLI registration it prints, what each listener serves, and the problems that stop it
//! before it's ready.
//!
//! Every test sets each port option to 0, so the operating system picks free ports and the tests
//! never collide with each other or with an Azure Double someone is running.

#[path = "support/unseeded.rs"]
mod unseeded;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use serde_json::Value;

#[cfg(target_os = "linux")]
#[path = "start/listeners.rs"]
mod listeners;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
/// The server drains open connections for at most 1 s after a stop request, so it exits well
/// within this limit.
#[cfg(unix)]
const STOP_LIMIT: Duration = Duration::from_secs(3);
/// How often a test checks whether a child process has exited.
const POLL: Duration = Duration::from_millis(10);
/// The endpoint names in `--output json`, in the order the tests list them.
const ENDPOINTS: [&str; 5] = [
    "portal",
    "resourceManager",
    "authority",
    "graph",
    "keyVault",
];

#[test]
fn start_reports_every_endpoint_as_json() {
    let mut server = Server::start(&["--output", "json"]);
    let ready: Value = serde_json::from_str(&server.next_line())
        .unwrap_or_else(|error| panic!("the first line is JSON: {error}"));

    assert_eq!(ready["ready"], true, "{ready}");
    assert_eq!(keys(&ready), ["endpoints", "hosts", "ready"], "{ready}");
    assert_eq!(
        keys(&ready["endpoints"]),
        [
            "authority",
            "graph",
            "keyVault",
            "portal",
            "resourceManager"
        ],
        "{ready}"
    );
    let ports: Vec<u16> = ENDPOINTS
        .iter()
        .map(|name| {
            let endpoint = &ready["endpoints"][name];
            let port = port_of(endpoint);
            let host = if *name == "portal" {
                "127.0.0.1"
            } else {
                "localhost"
            };
            assert_eq!(endpoint, &format!("http://{host}:{port}/"));
            port
        })
        .collect();
    for (index, port) in ports.iter().enumerate() {
        assert!(
            !ports[..index].contains(port),
            "each listener has its own port: {ready}"
        );
    }
}

#[test]
fn service_origins_use_native_localhost_without_a_vault_dns_suffix() {
    let mut server = Server::start(&[]);
    let mut lines = Vec::new();
    loop {
        let line = server.next_line();
        let done = line.trim() == "Press Ctrl+C to stop.";
        lines.push(line);
        if done {
            break;
        }
    }

    for label in [
        "Resource Manager",
        "Sign-in authority",
        "Microsoft Graph",
        "Key Vault",
    ] {
        let endpoint = lines
            .iter()
            .find_map(|line| line.trim_start().strip_prefix(label))
            .unwrap_or_else(|| panic!("no endpoint for {label}"))
            .trim();
        let port = endpoint
            .strip_prefix("http://localhost:")
            .and_then(|value| value.strip_suffix('/'))
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or_else(|| {
                panic!("{label} must report its actual localhost HTTP port: {endpoint}")
            });
        let mut stream = TcpStream::connect(("localhost", port))
            .expect("native localhost resolves and connects");
        stream
            .set_read_timeout(Some(HANG_LIMIT))
            .expect("a finite read timeout");
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
        )
        .expect("the request is sent");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .expect("the listener answers");
        assert!(
            response.starts_with("HTTP/1.1 501 "),
            "{endpoint}: {response}"
        );
    }

    let registration = lines
        .iter()
        .find(|line| line.trim_start().starts_with("az cloud register "))
        .expect("start prints the cloud registration");
    assert!(
        !registration.contains("--suffix-keyvault-dns"),
        "{registration}"
    );
}

#[test]
fn only_the_portal_listener_serves_the_portal() {
    let mut server = Server::start(&["--output", "json"]);
    let ready: Value = serde_json::from_str(&server.next_line()).expect("the first line is JSON");
    let endpoints = &ready["endpoints"];
    let portal = port_of(&endpoints["portal"]);

    let (status, head, _) = request(portal, "GET", "/");
    assert_eq!(status, 200, "{head}");
    assert!(head.contains("content-type: text/html"), "{head}");

    let (status, head, body) = request(portal, "GET", "/api/status");
    assert_eq!(status, 200, "{head}");
    let report: Value = serde_json::from_slice(&body).expect("the status is JSON");
    assert_eq!(report["portal"]["address"], endpoints["portal"], "{report}");

    let (status, head, body) = request(portal, "GET", "/missing");
    assert_eq!(status, 404, "the portal keeps its own answer: {head}");
    assert_eq!(body, b"Not found.\n");
}

/// A service listener answers a path that no route serves with `501` and an error in the Azure
/// error format that names the request, so a client never reads the answer as a resource that
/// doesn't exist, and azure-core doesn't retry it.
#[test]
fn an_unrouted_path_on_a_service_listener_answers_501_naming_the_request() {
    let mut server = Server::start(&["--output", "json"]);
    let ready: Value = serde_json::from_str(&server.next_line()).expect("the first line is JSON");
    let endpoints = &ready["endpoints"];

    for name in ["resourceManager", "authority", "graph", "keyVault"] {
        let port = port_of(&endpoints[name]);
        for (method, path, named) in [
            ("GET", "/", "GET /"),
            ("GET", "/api/status", "GET /api/status"),
            (
                "HEAD",
                "/azure-double-test/unrouted/group-7c1",
                "HEAD /azure-double-test/unrouted/group-7c1",
            ),
            (
                "DELETE",
                "/azure-double-test/unrouted/a%22b?$select=id",
                "DELETE /azure-double-test/unrouted/a%22b",
            ),
        ] {
            let (status, head, body) = request(port, method, path);
            assert_eq!(status, 501, "{name} {method} {path}: {head}");
            assert!(
                head.lines()
                    .any(|line| line == "content-type: application/json"),
                "{name} {method} {path}: {head}"
            );
            if method == "HEAD" {
                assert!(body.is_empty(), "{name}: HEAD gets no body");
                continue;
            }
            let error: Value = serde_json::from_slice(&body).expect("the error is JSON");
            assert_eq!(
                error,
                serde_json::json!({"error": {
                    "code": "NotImplemented",
                    "message": format!("Azure Double doesn't emulate {named}."),
                }}),
                "{name} {method} {path}"
            );
        }
    }
}

/// A client that sends its body after the headers still gets the `501`, because the server reads
/// the body before it answers instead of resetting the connection.
#[test]
fn a_late_body_to_an_unrouted_path_gets_the_501() {
    let mut server = Server::start(&["--output", "json"]);
    let ready: Value = serde_json::from_str(&server.next_line()).expect("the first line is JSON");
    let port = port_of(&ready["endpoints"]["resourceManager"]);

    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let body = b"{\"location\":\"westus\"}";
    let head = format!(
        "PUT /azure-double-test/unrouted/late-3e HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("the head is sent");
    thread::sleep(Duration::from_millis(300));
    stream.write_all(body).expect("the body is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the listener answers without a reset");
    let response = String::from_utf8(response).expect("the answer is text");
    assert!(
        response.starts_with("HTTP/1.1 501 Not Implemented\r\n"),
        "{response}"
    );
    assert!(
        response.ends_with(
            "{\"error\":{\"code\":\"NotImplemented\",\"message\":\"Azure Double doesn't emulate \
             PUT /azure-double-test/unrouted/late-3e.\"}}"
        ),
        "{response}"
    );
}

#[test]
fn start_prints_the_endpoints_and_the_azure_cli_registration() {
    let mut server = Server::start(&[]);
    let mut lines = Vec::new();
    loop {
        let line = server.next_line();
        let done = line.trim() == "Press Ctrl+C to stop.";
        lines.push(line);
        if done {
            break;
        }
    }
    let text = lines.concat();
    assert!(lines[0].starts_with("Azure Double is running"), "{text}");

    let endpoint = |label: &str| -> String {
        let line = lines
            .iter()
            .find(|line| line.trim_start().starts_with(label))
            .unwrap_or_else(|| panic!("no {label} line in:\n{text}"));
        let url = line
            .split_whitespace()
            .last()
            .expect("the line ends with a URL");
        let host = if label == "Portal" {
            "127.0.0.1"
        } else {
            "localhost"
        };
        assert!(
            url.starts_with(&format!("http://{host}:")),
            "{label}: {url}"
        );
        url.to_owned()
    };
    let portal = endpoint("Portal");
    let resource_manager = endpoint("Resource Manager");
    let authority = endpoint("Sign-in authority");
    let graph = endpoint("Microsoft Graph");
    assert_ne!(port_of(&Value::from(endpoint("Key Vault"))), 0);

    // The Azure CLI writes the public cloud's sign-in authority without a trailing slash, and
    // the other endpoints with one. The Resource Manager token audience is not a request target.
    let register = format!(
        "az cloud register --name AzureDouble --endpoint-resource-manager {resource_manager} \
         --endpoint-active-directory {} --endpoint-active-directory-resource-id \
         https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id {graph} \
         --skip-endpoint-discovery",
        authority.trim_end_matches('/')
    );
    assert!(
        lines.iter().any(|line| line.trim() == register),
        "{register}\n{text}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.trim() == "az cloud set --name AzureDouble"),
        "{text}"
    );

    // The banner appears once the listeners accept connections.
    let (status, head, _) = request(port_of(&Value::from(portal)), "GET", "/");
    assert_eq!(status, 200, "{head}");

    // A client that registers by discovery reads the same cloud name and Resource Manager
    // audience from the cloud metadata as the printed command gives.
    let (status, head, body) = request(
        port_of(&Value::from(resource_manager)),
        "GET",
        "/metadata/endpoints?api-version=2022-09-01",
    );
    assert_eq!(status, 200, "{head}");
    let metadata: Value = serde_json::from_slice(&body).expect("the metadata is JSON");
    assert_eq!(metadata["name"], "AzureDouble", "{metadata}");
    assert_eq!(
        metadata["authentication"]["audiences"][0], "https://management.core.windows.net/",
        "{metadata}"
    );
}

#[test]
fn a_port_in_use_is_explained_with_the_option_that_changes_it() {
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = taken
        .local_addr()
        .expect("a bound address")
        .port()
        .to_string();
    let child = unseeded::command(BIN)
        .args([
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
        ])
        .args(["--authority-port", "0", "--graph-port", "0"])
        .args(["--key-vault-port", &port])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("azure-double starts");
    let (status, stdout, stderr) = finish(child, HANG_LIMIT);

    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    assert_eq!(
        stderr,
        format!(
            "Port {port} is already in use, so the Key Vault listener can't start. Stop the \
             program that uses it, or choose another port with --key-vault-port.\n"
        )
    );
}

/// An HTTPS origin is `https://`, a host, and an optional port, with nothing else.
#[test]
fn an_origin_that_isnt_https_or_has_more_than_a_host_and_port_is_refused() {
    for origin in [
        "http://localhost:8443",
        "localhost:8443",
        "https://localhost:8443/path",
        "https://localhost:8443/?query",
        "https://user@localhost:8443",
        "https://localhost:port",
        "https://[::1]:8443",
    ] {
        let (status, stdout, stderr) = run_start(&["--authority-origin", origin]);
        assert_eq!(status.code(), Some(2), "{origin}: {stderr}");
        assert_eq!(stdout, "", "{origin}");
        assert_eq!(
            stderr,
            format!(
                "Invalid HTTPS origin \"{origin}\". Run 'azure-double start --help' for usage.\n"
            ),
            "{origin}"
        );
    }
}

#[test]
fn a_listener_takes_a_port_or_an_origin_but_not_both() {
    let (status, stdout, stderr) = run_start(&[
        "--authority-port",
        "0",
        "--authority-origin",
        "https://localhost:0",
    ]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "--authority-port and --authority-origin both set the sign-in authority listener. Use one \
         of them. Run 'azure-double start --help' for usage.\n"
    );
}

/// The management commands reach the portal only over plain HTTP, so the portal has no origin
/// option.
#[test]
fn the_portal_has_no_origin_option() {
    let (status, stdout, stderr) = run_start(&["--portal-origin", "https://localhost:0"]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "Unexpected argument \"--portal-origin\". Run 'azure-double start --help' for usage.\n"
    );
}

/// A certificate never makes an external name eligible to become an advertised endpoint.
#[cfg(unix)]
#[test]
fn a_non_local_origin_is_refused_before_tls_setup_even_with_a_certificate_option() {
    let state = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("non-local-origin");
    if state.exists() {
        std::fs::remove_dir_all(&state).expect("the old test directory is removable");
    }
    for (option, host) in [
        ("--graph-origin", "graph.microsoft.com"),
        ("--authority-origin", "login.microsoftonline.com"),
        ("--resource-manager-origin", "192.0.2.1"),
        ("--key-vault-origin", "localhost.example.invalid"),
        ("--key-vault-origin", "*.vault.azure.net"),
    ] {
        let origin = format!("https://{host}:0");
        let certificate = format!("{host}=missing.pem,missing-key.pem");
        let (status, stdout, stderr) = run_start_in(
            &state,
            &[
                option,
                &origin,
                "--host-certificate",
                &certificate,
                "--output",
                "json",
            ],
        );
        assert_eq!(status.code(), Some(2), "{stderr}");
        assert_eq!(stdout, "", "nothing is reported ready");
        assert!(stderr.contains("must use localhost"), "{stderr}");
        assert!(!state.exists(), "TLS setup must not create state");
    }
}

#[test]
fn devops_refuses_wildcard_and_nonlocal_https_origins() {
    for (origin, mapping) in [
        (
            "https://*.devops.azure-double.localhost:0",
            "*.devops.azure-double.localhost=missing.pem,missing-key.pem",
        ),
        (
            "https://devops.example.invalid:0",
            "devops.example.invalid=missing.pem,missing-key.pem",
        ),
    ] {
        let (status, stdout, stderr) =
            run_start(&["--devops-origin", origin, "--host-certificate", mapping]);
        assert_eq!(status.code(), Some(2), "{stderr}");
        assert!(stdout.is_empty(), "nothing is reported ready");
        assert!(stderr.contains("must use localhost"), "{stderr}");
    }
}

/// Only the Key Vault origin may be a wildcard, as the public cloud serves each vault at its own
/// name, and only as one leading `*.` label before a concrete name under `localhost`.
#[test]
fn a_wildcard_origin_is_one_leading_label_under_a_concrete_local_name_for_key_vault_only() {
    for (option, origin, listener) in [
        (
            "--key-vault-origin",
            "https://*.vault.azure.net:0",
            "Key Vault",
        ),
        ("--key-vault-origin", "https://*.localhost:0", "Key Vault"),
        (
            "--graph-origin",
            "https://*.graph.azure-double.localhost:0",
            "Microsoft Graph",
        ),
    ] {
        let (status, stdout, stderr) = run_start(&[option, origin]);
        assert_eq!(status.code(), Some(2), "{origin}: {stderr}");
        assert_eq!(stdout, "", "{origin}");
        assert_eq!(
            stderr,
            format!(
                "The {listener} origin {origin} must use localhost, a concrete .localhost \
                 subdomain, or 127.0.0.1. Run 'azure-double start --help' for usage.\n"
            ),
            "{origin}"
        );
    }
    for origin in [
        "https://*:0",
        "https://contoso*.vault.azure-double.localhost:0",
        "https://*.*.localhost:0",
        "https://contoso.*.localhost:0",
    ] {
        let (status, stdout, stderr) = run_start(&["--key-vault-origin", origin]);
        assert_eq!(status.code(), Some(2), "{origin}: {stderr}");
        assert_eq!(stdout, "", "{origin}");
        assert_eq!(
            stderr,
            format!(
                "Invalid HTTPS origin \"{origin}\". Run 'azure-double start --help' for usage.\n"
            ),
            "{origin}"
        );
    }
}

/// A wildcard `--host-certificate` name follows the same rule as a wildcard origin.
#[test]
fn a_wildcard_host_certificate_name_is_one_leading_label_under_a_concrete_local_name() {
    for name in [
        "*.vault.azure.net",
        "*.localhost",
        "*",
        "contoso*.vault.azure-double.localhost",
        "*.*.vault.azure-double.localhost",
    ] {
        let mapping = format!("{name}=missing.pem,missing-key.pem");
        let (status, stdout, stderr) = run_start(&[
            "--key-vault-origin",
            "https://*.vault.azure-double.localhost:0",
            "--host-certificate",
            &mapping,
        ]);
        assert_eq!(status.code(), Some(2), "{name}: {stderr}");
        assert_eq!(stdout, "", "{name}");
        assert_eq!(
            stderr,
            format!(
                "--host-certificate name {name} must use localhost or a concrete .localhost \
                 subdomain. Run 'azure-double start --help' for usage.\n"
            ),
            "{name}"
        );
    }
}

/// A wildcard Key Vault origin outside the installation leaf's `*.vault.azure-double.localhost` needs a
/// certificate that lists the same wildcard; one for a single vault doesn't serve every vault.
#[test]
fn a_wildcard_origin_outside_the_default_leaf_needs_a_wildcard_certificate() {
    let origin = "https://*.keys.azure-double.localhost:0";
    let (status, stdout, stderr) = run_start(&[
        "--key-vault-origin",
        origin,
        "--host-certificate",
        "contoso.keys.azure-double.localhost=missing.pem,missing-key.pem",
    ]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with(&format!(
            "The Key Vault origin {origin} names a host Azure Double has no certificate for."
        )),
        "{stderr}"
    );
}

#[test]
fn a_host_certificate_needs_an_https_listener() {
    let (status, stdout, stderr) =
        run_start(&["--host-certificate", "localhost=local.pem,local-key.pem"]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "--host-certificate needs an HTTPS listener to serve it on. Choose one with an origin \
         option, such as --graph-origin. Run 'azure-double start --help' for usage.\n"
    );
}

#[test]
fn a_local_origin_outside_the_default_leaf_needs_an_explicit_certificate() {
    let (status, stdout, stderr) =
        run_start(&["--graph-origin", "https://graph.azure-double.localhost:0"]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("no certificate for"), "{stderr}");
}

#[test]
fn a_public_certificate_mapping_is_refused_even_on_a_local_listener() {
    let (status, stdout, stderr) = run_start(&[
        "--graph-origin",
        "https://localhost:0",
        "--host-certificate",
        "graph.microsoft.com=missing.pem,missing-key.pem",
    ]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert!(stderr.contains("must use localhost"), "{stderr}");
}

/// Azure Double records the roots to trust only for its HTTPS listeners, so a root needs one.
#[test]
fn a_trust_root_needs_an_https_listener() {
    let (status, stdout, stderr) = run_start(&["--trust-root", "run-root.pem"]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "--trust-root needs an HTTPS listener, since Azure Double records what to trust only \
         when it serves HTTPS. Choose one with an origin option, such as --graph-origin. Run \
         'azure-double start --help' for usage.\n"
    );
}

/// A file `--trust-root` names is read when `start` sets up HTTPS, before any listener binds, so
/// a file that can't be read stops `start` with the file named.
#[cfg(unix)]
#[test]
fn a_trust_root_that_cant_be_read_stops_start() {
    let state = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unreadable-root");
    if state.exists() {
        std::fs::remove_dir_all(&state).expect("the old test directory is removable");
    }
    std::fs::create_dir_all(&state).expect("the test directory is created");
    let root = state.join("missing-root.pem");
    let (status, stdout, stderr) = run_start_in(
        &state,
        &[
            "--authority-origin",
            "https://localhost:0",
            "--trust-root",
            &root.display().to_string(),
        ],
    );
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    let expected = format!(
        "Azure Double can't serve HTTPS: trust root {}: cannot read it: ",
        root.display()
    );
    assert!(stderr.starts_with(&expected), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
}

/// `start` checks that each certificate in a file `--trust-root` names can be a root before any
/// listener binds, so a certificate that can't stops `start` with the file and its position named,
/// instead of failing a provider's first HTTPS call.
#[cfg(unix)]
#[test]
fn a_trust_root_that_cant_be_a_root_stops_start() {
    let state = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unusable-root");
    if state.exists() {
        std::fs::remove_dir_all(&state).expect("the old test directory is removable");
    }
    std::fs::create_dir_all(&state).expect("the test directory is created");
    let root = state.join("unusable-root.pem");
    // A PEM block labeled as a certificate whose contents aren't one: "not a certificate".
    std::fs::write(
        &root,
        "-----BEGIN CERTIFICATE-----\nbm90IGEgY2VydGlmaWNhdGU=\n-----END CERTIFICATE-----\n",
    )
    .expect("the file is written");
    let (status, stdout, stderr) = run_start_in(
        &state,
        &[
            "--authority-origin",
            "https://localhost:0",
            "--trust-root",
            &root.display().to_string(),
        ],
    );
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    let expected = format!(
        "Azure Double can't serve HTTPS: trust root {}: certificate 1 in the file can't be a \
         root: ",
        root.display()
    );
    assert!(stderr.starts_with(&expected), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
}

/// A host certificate is read when `start` sets up HTTPS, before any listener binds, so a file
/// that can't be read stops `start` with the file named.
#[test]
fn a_host_certificate_that_cant_be_read_stops_start() {
    let state = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unreadable-host");
    if state.exists() {
        std::fs::remove_dir_all(&state).expect("the old test directory is removable");
    }
    std::fs::create_dir_all(&state).expect("the test directory is created");
    let certificate = state.join("missing.pem");
    let key = state.join("missing-key.pem");
    let files = format!(
        "graph.azure-double.localhost={},{}",
        certificate.display(),
        key.display()
    );
    let (status, stdout, stderr) = run_start_in(
        &state,
        &[
            "--graph-origin",
            "https://graph.azure-double.localhost:0",
            "--host-certificate",
            &files,
        ],
    );
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    let expected = format!(
        "Azure Double can't serve HTTPS: host certificate for graph.azure-double.localhost: cannot read {}: ",
        certificate.display()
    );
    assert!(stderr.starts_with(&expected), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
}

/// Runs `start` with `args` and every listener's port option that `args` doesn't replace set to
/// 0, for a command that's expected to stop before it's ready.
fn run_start(args: &[&str]) -> (ExitStatus, String, String) {
    finish(
        start_command(args).spawn().expect("azure-double starts"),
        HANG_LIMIT,
    )
}

/// [`run_start`], with `state` as the state directory that holds the installation root.
fn run_start_in(state: &std::path::Path, args: &[&str]) -> (ExitStatus, String, String) {
    let child = start_command(args)
        .env("XDG_STATE_HOME", state)
        .spawn()
        .expect("azure-double starts");
    finish(child, HANG_LIMIT)
}

fn start_command(args: &[&str]) -> Command {
    let mut command = unseeded::command(BIN);
    command.arg("start");
    if !args.contains(&"--portal-port") {
        command.args(["--portal-port", "0"]);
    }
    for (port, origin) in [
        ("--resource-manager-port", "--resource-manager-origin"),
        ("--authority-port", "--authority-origin"),
        ("--graph-port", "--graph-origin"),
        ("--key-vault-port", "--key-vault-origin"),
    ] {
        if !args.contains(&port) && !args.contains(&origin) {
            command.args([port, "0"]);
        }
    }
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// SIGINT stops the server within its drain limit, even while a client holds a connection open,
/// and releases every port.
#[cfg(unix)]
#[test]
fn interrupt_stops_start_and_releases_every_port() {
    let mut server = Server::start(&["--output", "json"]);
    let ready: Value = serde_json::from_str(&server.next_line()).expect("the first line is JSON");
    let ports: Vec<u16> = ENDPOINTS
        .iter()
        .map(|name| port_of(&ready["endpoints"][name]))
        .collect();
    #[cfg(target_os = "linux")]
    let listeners = listeners::owned_by(server.id(), &ports);
    let idle = TcpStream::connect(("127.0.0.1", ports[0])).expect("the portal accepts");

    let sent = Command::new("sh")
        .args(["-c", "kill -INT \"$0\""])
        .arg(server.id().to_string())
        .status()
        .expect("sh runs");
    assert!(sent.success());
    let (status, _, stderr) = finish(server.take(), STOP_LIMIT);
    assert_eq!(status.code(), Some(0), "{stderr}");
    drop(idle);
    #[cfg(target_os = "linux")]
    listeners::assert_released(&listeners);
    #[cfg(not(target_os = "linux"))]
    for port in ports {
        TcpListener::bind(("127.0.0.1", port))
            .unwrap_or_else(|error| panic!("port {port} is free again: {error}"));
    }
}

/// A server started by a test. Dropping it kills and reaps the process.
struct Server {
    child: Option<Child>,
    lines: Receiver<String>,
}

impl Server {
    fn start(output: &[&str]) -> Self {
        let mut child = unseeded::command(BIN)
            .args([
                "start",
                "--portal-port",
                "0",
                "--resource-manager-port",
                "0",
            ])
            .args(["--authority-port", "0", "--graph-port", "0"])
            .args(["--key-vault-port", "0"])
            .args(output)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Self {
            child: Some(child),
            lines,
        }
    }

    /// The next line of standard output. Panics with standard error if none arrives in time.
    fn next_line(&mut self) -> String {
        if let Ok(line) = self.lines.recv_timeout(HANG_LIMIT) {
            return line;
        }
        let mut child = self.take();
        let _ = child.kill();
        let (_, _, stderr) = finish(child, HANG_LIMIT);
        panic!("azure-double printed no line in time; standard error: {stderr}");
    }

    fn take(&mut self) -> Child {
        self.child.take().expect("the server is still running")
    }

    #[cfg(unix)]
    fn id(&self) -> u32 {
        self.child
            .as_ref()
            .expect("the server is still running")
            .id()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Waits up to `limit` for `child` to exit and returns its status, standard output, and standard
/// error. Kills it and panics if it doesn't exit in time.
fn finish(mut child: Child, limit: Duration) -> (ExitStatus, String, String) {
    let polls = limit.as_millis() / POLL.as_millis();
    for _ in 0..polls {
        if let Some(status) = child.try_wait().expect("the exit status is readable") {
            let mut stdout = String::new();
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stdout.take() {
                pipe.read_to_string(&mut stdout)
                    .expect("standard output is UTF-8");
            }
            if let Some(mut pipe) = child.stderr.take() {
                pipe.read_to_string(&mut stderr)
                    .expect("standard error is UTF-8");
            }
            return (status, stdout, stderr);
        }
        thread::sleep(POLL);
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("azure-double did not exit within {limit:?}");
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap_or_else(|| panic!("{value} is an object"))
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

/// The port of a literal loopback or localhost HTTP endpoint.
fn port_of(endpoint: &Value) -> u16 {
    endpoint
        .as_str()
        .and_then(|url| {
            url.strip_prefix("http://127.0.0.1:")
                .or_else(|| url.strip_prefix("http://localhost:"))
        })
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{endpoint} is a local HTTP endpoint with a port"))
}

/// Sends one HTTP/1.1 request and returns the status code, the lowercase header block, and the
/// body.
fn request(port: u16, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\n\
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
