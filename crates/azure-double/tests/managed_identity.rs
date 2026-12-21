//! Runs `azure-double start` with `--managed-identity-origin` and checks the managed identity
//! listener: the address and origin it runs at, the readiness it reports, the App Service secret
//! it checks, and the problems that stop it before it's ready.
//!
//! Released clients reach the Azure Instance Metadata Service (IMDS) at `http://169.254.169.254`,
//! the address Microsoft documents:
//! <https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http>.
//! They reach the App Service token endpoint at the URL in `IDENTITY_ENDPOINT`, with the secret in
//! `IDENTITY_HEADER` sent as the `X-IDENTITY-HEADER` header:
//! <https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference>.
//! The tests can't give this machine the address 169.254.169.254, so they run the listener on
//! loopback addresses, and check that it refuses 169.254.169.254 clearly when the address is
//! missing.

use crate::support::child;
use crate::support::instance;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::thread;

use serde_json::{Value, json};

use child::{Child, HANG_LIMIT};
use instance::{run_start, start_command};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// An IMDS token request's path and query.
const IMDS_TOKEN: &str =
    "/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https%3A%2F%2Fvault.azure.net";
/// An App Service token request's path and query.
const APP_SERVICE_TOKEN: &str =
    "/MSI/token?api-version=2019-08-01&resource=https%3A%2F%2Fvault.azure.net";
/// The other listeners, which run whether or not the managed identity listener does.
const OTHERS: [&str; 5] = [
    "portal",
    "resourceManager",
    "authority",
    "graph",
    "keyVault",
];

#[test]
fn the_listener_runs_at_its_origin_and_readiness_lists_it() {
    let mut server = start_server(&["--managed-identity-origin", "http://127.0.0.1:0"]);
    let ready = server.ready();

    assert_eq!(
        keys(&ready),
        ["endpoints", "hosts", "managedIdentity", "ready"],
        "{ready}"
    );
    let origin = endpoint(&ready);
    let port = port_of("127.0.0.1", &origin);
    let mut expected: Vec<&str> = OTHERS.to_vec();
    expected.push("managedIdentity");
    expected.sort_unstable();
    assert_eq!(keys(&ready["endpoints"]), expected, "{ready}");
    assert_eq!(
        host_entry(&ready),
        json!({
            "service": "managedIdentity",
            "scheme": "http",
            "host": "127.0.0.1",
            "port": port,
            "bind": ["127.0.0.1"],
        }),
        "{ready}"
    );
    for name in OTHERS {
        let other = ready["endpoints"][name].as_str().expect("an endpoint");
        let host = if name == "portal" {
            "127.0.0.1"
        } else {
            "localhost"
        };
        assert_ne!(port_of(host, other), port, "{name}: {ready}");
    }

    let header = identity_header(&ready);
    for path in [IMDS_TOKEN, APP_SERVICE_TOKEN, "/", "/api/status"] {
        let (status, head, body) = request(
            "127.0.0.1",
            port,
            path,
            &[("Metadata", "true"), ("X-IDENTITY-HEADER", &header)],
        );
        assert!(head.contains("content-type: application/json"), "{head}");
        let body: Value = serde_json::from_slice(&body).expect("a JSON body");
        if [IMDS_TOKEN, APP_SERVICE_TOKEN].contains(&path) {
            assert_eq!(status, 400, "{path}: {head}");
            assert!(body["error"].is_string(), "{body}");
            assert!(body["error_description"].is_string(), "{body}");
            continue;
        }
        assert_eq!(status, 501, "{path}: {head}");
        let named = path.split('?').next().unwrap_or(path);
        assert_eq!(
            body,
            json!({"error": {
                "code": "NotImplemented",
                "message": format!("Azure Double doesn't emulate GET {named}."),
            }}),
            "{path}"
        );
    }
}

/// The listener listens on the address its origin names, and only there, so a client reaches it
/// at that origin as it reaches the real endpoint.
#[test]
fn the_listener_listens_on_the_address_its_origin_names() {
    let mut server = start_server(&["--managed-identity-origin", "http://127.0.0.2:0/"]);
    let ready = server.ready();
    let origin = endpoint(&ready);
    let port = port_of("127.0.0.2", &origin);
    assert_eq!(host_entry(&ready)["bind"], json!(["127.0.0.2"]), "{ready}");
    assert_eq!(host_entry(&ready)["host"], "127.0.0.2", "{ready}");

    let (status, head, _) = request("127.0.0.2", port, IMDS_TOKEN, &[("Metadata", "true")]);
    assert_eq!(status, 400, "{head}");
    assert!(
        !answers_at(&ready, "127.0.0.1", port),
        "the listener doesn't answer at 127.0.0.1:{port}"
    );
}

/// Another program can listen on 127.0.0.1 at the port number the listener has on 127.0.0.2, as
/// another test's server can while the tests run in parallel. A connection there then succeeds,
/// and the answer can match this listener's byte for byte, so only the instance's own request log
/// tells the two apart.
#[test]
fn another_listener_at_the_same_port_on_another_address_isnt_this_one() {
    let other = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = other.local_addr().expect("a bound address").port();
    let origin = format!("http://127.0.0.2:{port}/");
    let mut server = start_server(&["--managed-identity-origin", &origin]);
    let ready = server.ready();
    assert_eq!(endpoint(&ready), origin, "{ready}");

    let (status, head, body) = request("127.0.0.2", port, IMDS_TOKEN, &[("Metadata", "true")]);
    assert_eq!(status, 400, "{head}");
    let mut answer = format!("{head}\r\n\r\n").into_bytes();
    answer.extend(&body);
    // Three connections: the bare connection, the IMDS request, and the probe.
    let imitator = thread::spawn(move || {
        for _ in 0..3 {
            let (mut stream, _) = other.accept().expect("the other listener accepts");
            stream
                .set_read_timeout(Some(HANG_LIMIT))
                .expect("the timeout is valid");
            let mut received = Vec::<u8>::new();
            let mut chunk = [0; 1024];
            while !received.windows(4).any(|window| window == b"\r\n\r\n") {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => received.extend(&chunk[..read]),
                }
            }
            // The bare connection is closed before this answer arrives.
            let _ = stream.write_all(&answer);
        }
    });

    // A bare connection succeeds here, so it can't say what listens.
    TcpStream::connect(("127.0.0.1", port)).expect("the other listener accepts");
    let (other_status, _, other_body) =
        request("127.0.0.1", port, IMDS_TOKEN, &[("Metadata", "true")]);
    assert_eq!((other_status, other_body), (status, body));
    assert!(
        !answers_at(&ready, "127.0.0.1", port),
        "the listener doesn't answer at 127.0.0.1:{port}"
    );
    imitator.join().expect("the other listener answers");
    assert!(
        answers_at(&ready, "127.0.0.2", port),
        "the listener answers at 127.0.0.2:{port}"
    );
}

/// Readiness gives the App Service settings: `IDENTITY_ENDPOINT`, whose path is `/MSI/token` as
/// App Service documents it, and `IDENTITY_HEADER`. App Service rotates the secret, so each start
/// generates its own.
#[test]
fn readiness_gives_the_app_service_settings() {
    let mut first = start_server(&["--managed-identity-origin", "http://127.0.0.1:0"]);
    let ready = first.ready();
    let origin = endpoint(&ready);
    assert_eq!(keys(&ready["managedIdentity"]), ["appService"], "{ready}");
    let app_service = &ready["managedIdentity"]["appService"];
    assert_eq!(
        keys(app_service),
        ["IDENTITY_ENDPOINT", "IDENTITY_HEADER"],
        "{ready}"
    );
    assert_eq!(
        app_service["IDENTITY_ENDPOINT"],
        format!("{origin}MSI/token"),
        "{ready}"
    );
    let header = identity_header(&ready);
    assert_eq!(header.len(), 32, "{header}");
    assert!(
        header
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{header}"
    );

    let mut second = start_server(&["--managed-identity-origin", "http://127.0.0.1:0"]);
    assert_ne!(
        identity_header(&second.ready()),
        header,
        "each start has its own"
    );
}

/// `--managed-identity-header` sets the secret, so a test can give a client the value it
/// configures. The listener answers an App Service token request that lacks it with 401 before
/// any provider sees the request, and lets one that carries it through.
#[test]
fn the_listener_checks_the_app_service_secret() {
    let mut server = start_server(&[
        "--managed-identity-origin",
        "http://127.0.0.1:0",
        "--managed-identity-header",
        "synthetic-secret",
    ]);
    let ready = server.ready();
    assert_eq!(identity_header(&ready), "synthetic-secret", "{ready}");
    let port = port_of("127.0.0.1", &endpoint(&ready));

    for headers in [
        &[][..],
        &[("X-IDENTITY-HEADER", "synthetic-secre")][..],
        &[("X-IDENTITY-HEADER", "synthetic-secret2")][..],
        &[("X-IDENTITY-HEADER", "SYNTHETIC-SECRET")][..],
    ] {
        let (status, head, body) = request("127.0.0.1", port, APP_SERVICE_TOKEN, headers);
        assert_eq!(status, 401, "{headers:?}: {head}");
        assert!(head.contains("content-type: application/json"), "{head}");
        let body: Value = serde_json::from_slice(&body).expect("the 401 body is JSON");
        assert_eq!(body, identity_header_error());
    }
    let (status, head, _) = request(
        "127.0.0.1",
        port,
        APP_SERVICE_TOKEN,
        &[("X-IDENTITY-HEADER", "synthetic-secret")],
    );
    assert_eq!(status, 400, "{head}");
    // The secret guards only the App Service path; IMDS has none.
    let (status, head, _) = request("127.0.0.1", port, IMDS_TOKEN, &[("Metadata", "true")]);
    assert_eq!(status, 400, "{head}");
}

/// The request log says the secret check answered a refused App Service request, so a person
/// diagnosing a client's 401 sees that its `IDENTITY_HEADER` is wrong, not that a route refused it.
#[test]
fn the_request_log_names_the_secret_check() {
    let mut server = start_server(&[
        "--managed-identity-origin",
        "http://127.0.0.1:0",
        "--managed-identity-header",
        "synthetic-secret",
    ]);
    let ready = server.ready();
    let port = port_of("127.0.0.1", &endpoint(&ready));
    let (status, head, _) = request(
        "127.0.0.1",
        port,
        APP_SERVICE_TOKEN,
        &[("X-IDENTITY-HEADER", "wrong")],
    );
    assert_eq!(status, 401, "{head}");

    let portal = ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal endpoint");
    let portal_port = port_of("127.0.0.1", portal);
    let (status, head, body) = request(
        "127.0.0.1",
        portal_port,
        "/api/management/requests?host=managedIdentity",
        &[],
    );
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the log is JSON");
    let entries = entries.as_array().expect("the log is a list");
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0]["host"], "managedIdentity");
    assert_eq!(entries[0]["path"], "/MSI/token");
    assert_eq!(entries[0]["status"], 401);
    assert_eq!(entries[0]["answeredBy"], "identity-header");
}

/// A fault rule answers an App Service token request before the secret check does, so a test can
/// make the endpoint fail for a client whatever `IDENTITY_HEADER` it sends. Once the rule's count
/// runs out, the secret check answers again. The `410` and its body are the test's own.
#[test]
fn a_fault_rule_answers_before_the_secret_check() {
    let mut server = start_server(&[
        "--managed-identity-origin",
        "http://127.0.0.1:0",
        "--managed-identity-header",
        "synthetic-secret",
    ]);
    let ready = server.ready();
    let port = port_of("127.0.0.1", &endpoint(&ready));
    let portal = ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal endpoint");
    let portal_port = port_of("127.0.0.1", portal);
    let rule = r#"{"host":"managedIdentity","path":"/MSI/token","status":410,"body":{"error":"gone"},"count":1}"#;
    let (status, head) = put("127.0.0.1", portal_port, "/api/management/faults/msi", rule);
    assert_eq!(status, 200, "{head}");

    let (status, head, body) = request("127.0.0.1", port, APP_SERVICE_TOKEN, &[]);
    assert_eq!(status, 410, "{head}");
    let body: Value = serde_json::from_slice(&body).expect("the fault body is JSON");
    assert_eq!(body["error"], "gone");
    let (status, head, _) = request("127.0.0.1", port, APP_SERVICE_TOKEN, &[]);
    assert_eq!(status, 401, "{head}");

    let (status, head, body) = request(
        "127.0.0.1",
        portal_port,
        "/api/management/requests?host=managedIdentity",
        &[],
    );
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the log is JSON");
    let answered: Vec<&str> = entries
        .as_array()
        .expect("the log is a list")
        .iter()
        .map(|entry| entry["answeredBy"].as_str().expect("a text answerer"))
        .collect();
    assert_eq!(answered, ["fault:msi", "identity-header"]);
}

#[test]
fn the_banner_lists_the_listener_and_the_app_service_settings() {
    let mut server = start_banner(&[
        "--managed-identity-origin",
        "http://127.0.0.1:0",
        "--managed-identity-header",
        "synthetic-secret",
    ]);
    let mut lines = Vec::new();
    loop {
        let line = server.line();
        let done = line.trim() == "Press Ctrl+C to stop.";
        lines.push(line);
        if done {
            break;
        }
    }
    let text = lines.concat();
    let line = lines
        .iter()
        .find(|line| line.trim_start().starts_with("Managed identity "))
        .unwrap_or_else(|| panic!("no managed identity line in:\n{text}"));
    let origin = line.split_whitespace().last().expect("a URL");
    let port = port_of("127.0.0.1", origin);
    for setting in [
        format!("IDENTITY_ENDPOINT={origin}MSI/token"),
        "IDENTITY_HEADER=synthetic-secret".to_owned(),
    ] {
        assert!(
            lines.iter().any(|line| line.trim() == setting),
            "{setting}\n{text}"
        );
    }
    assert!(
        text.contains("AZURE_POD_IDENTITY_AUTHORITY_HOST"),
        "MSAL sends IMDS requests to the address in AZURE_POD_IDENTITY_AUTHORITY_HOST, so the \
         banner says to leave it unset:\n{text}"
    );

    let (status, head, body) = request("127.0.0.1", port, IMDS_TOKEN, &[("Metadata", "true")]);
    assert_eq!(status, 400, "{head}");
    let body: Value = serde_json::from_slice(&body).expect("the 400 body is JSON");
    assert!(body["error"].is_string(), "{body}");
    assert!(body["error_description"].is_string(), "{body}");
}

/// The listener answers an IMDS token request whose `Metadata` header isn't `true`, in lowercase,
/// with the `400` and `bad_request_102` error that IMDS documents, before any provider sees it:
/// <https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference>.
/// The request log names the check, and a request that carries the header passes it.
#[test]
fn an_imds_request_without_the_metadata_header_gets_bad_request_102() {
    let mut server = start_server(&["--managed-identity-origin", "http://127.0.0.1:0"]);
    let ready = server.ready();
    let port = port_of("127.0.0.1", &endpoint(&ready));

    for headers in [
        &[][..],
        &[("Metadata", "True")][..],
        &[("Metadata", "false")][..],
    ] {
        let (status, head, body) = request("127.0.0.1", port, IMDS_TOKEN, headers);
        assert_eq!(status, 400, "{headers:?}: {head}");
        assert!(head.contains("content-type: application/json"), "{head}");
        let body: Value = serde_json::from_slice(&body).expect("the 400 body is JSON");
        assert_eq!(
            body,
            json!({
                "error": "bad_request_102",
                "error_description": "Required metadata header not specified",
            })
        );
    }
    let (status, head, body) = request("127.0.0.1", port, IMDS_TOKEN, &[("Metadata", "true")]);
    assert_eq!(status, 400, "{head}");
    let body: Value = serde_json::from_slice(&body).expect("the 400 body is JSON");
    assert!(body["error"].is_string(), "{body}");
    assert!(body["error_description"].is_string(), "{body}");

    let portal_port = port_of(
        "127.0.0.1",
        ready["endpoints"]["portal"]
            .as_str()
            .expect("a portal endpoint"),
    );
    let (status, head, body) = request(
        "127.0.0.1",
        portal_port,
        "/api/management/requests?host=managedIdentity",
        &[],
    );
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the log is JSON");
    let answered: Vec<&str> = entries
        .as_array()
        .expect("the log is a list")
        .iter()
        .map(|entry| entry["answeredBy"].as_str().expect("a text answerer"))
        .collect();
    assert_eq!(
        answered,
        [
            "metadata-header",
            "metadata-header",
            "metadata-header",
            "route:imds-token"
        ]
    );
}

/// Without `--managed-identity-origin`, no managed identity listener runs and nothing about one is
/// reported.
#[test]
fn start_without_the_origin_runs_no_managed_identity_listener() {
    let mut server = start_server(&[]);
    let ready = server.ready();
    assert_eq!(keys(&ready), ["endpoints", "hosts", "ready"], "{ready}");
    assert!(
        ready["endpoints"].get("managedIdentity").is_none(),
        "{ready}"
    );
    let services: Vec<&Value> = ready["hosts"]
        .as_array()
        .expect("a hosts list")
        .iter()
        .map(|entry| &entry["service"])
        .collect();
    assert_eq!(services, OTHERS, "{ready}");

    let mut banner = start_banner(&[]);
    loop {
        let line = banner.line();
        assert!(!line.contains("Managed identity"), "{line}");
        assert!(!line.contains("IDENTITY_"), "{line}");
        if line.trim() == "Press Ctrl+C to stop." {
            break;
        }
    }
}

/// An origin is plain HTTP at an IPv4 address the listener can listen on: a loopback address, or
/// the IMDS address 169.254.169.254. A client reaches an IP address without asking a resolver, so
/// a name such as `localhost` isn't accepted.
#[test]
fn an_origin_that_isnt_http_on_a_listening_address_is_refused() {
    for origin in [
        "https://127.0.0.1:8443",
        "127.0.0.1:8443",
        "http://localhost:8443",
        "http://127.0.0.1:8443/metadata",
        "http://127.0.0.1:8443/?query",
        "http://user@127.0.0.1:8443",
        "http://127.0.0.1:port",
        "http://127.0.0.1:",
        "http://[::1]:8443",
        "http://10.0.0.1:8443",
        "http://0.0.0.0:8443",
        "http://169.254.169.253",
    ] {
        let (status, stdout, stderr) = run_start(BIN, &["--managed-identity-origin", origin]);
        assert_eq!(status.code(), Some(2), "{origin}: {stderr}");
        assert_eq!(stdout, "", "{origin}");
        assert_eq!(
            stderr,
            format!(
                "Invalid HTTP origin \"{origin}\". Run 'azure-double start --help' for usage.\n"
            ),
            "{origin}"
        );
    }
}

/// The listener never adds an address to this machine. When 169.254.169.254 isn't on any of its
/// interfaces, `start` says so and stops before anything is reported ready.
#[test]
fn the_imds_address_is_refused_clearly_when_this_machine_lacks_it() {
    let (status, stdout, stderr) = run_start(
        BIN,
        &["--managed-identity-origin", "http://169.254.169.254:0"],
    );
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    assert_eq!(
        stderr,
        "The managed identity listener can't listen on 169.254.169.254, because no network \
         interface here has that address. Add the address first, as 'azure-double start --help' \
         describes, or choose a loopback origin with --managed-identity-origin.\n"
    );
}

#[test]
fn a_bad_identity_header_is_refused() {
    for value in ["", "two words", "tab\tbetween", "caf\u{e9}"] {
        let (status, stdout, stderr) = run_start(
            BIN,
            &[
                "--managed-identity-origin",
                "http://127.0.0.1:0",
                "--managed-identity-header",
                value,
            ],
        );
        assert_eq!(status.code(), Some(2), "{value:?}: {stderr}");
        assert_eq!(stdout, "", "{value:?}");
        assert_eq!(
            stderr,
            format!(
                "Invalid identity header \"{}\". Run 'azure-double start --help' for usage.\n",
                value.escape_debug()
            ),
            "{value:?}"
        );
    }

    let (status, stdout, stderr) =
        run_start(BIN, &["--managed-identity-header", "synthetic-secret"]);
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "--managed-identity-header needs the managed identity listener. Choose its origin with \
         --managed-identity-origin. Run 'azure-double start --help' for usage.\n"
    );
}

#[test]
fn a_port_in_use_is_explained_with_the_origin_option() {
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = taken.local_addr().expect("a bound address").port();
    let origin = format!("http://127.0.0.1:{port}");
    let (status, stdout, stderr) = run_start(BIN, &["--managed-identity-origin", &origin]);

    assert_eq!(status.code(), Some(1), "{stderr}");
    assert_eq!(stdout, "", "nothing is reported ready");
    assert_eq!(
        stderr,
        format!(
            "Port {port} is already in use, so the managed identity listener can't start. Stop \
             the program that uses it, or choose another port with --managed-identity-origin.\n"
        )
    );
}

#[test]
fn the_origin_port_clashes_with_another_listener_port() {
    let (status, stdout, stderr) = run_start(
        BIN,
        &[
            "--graph-port",
            "7411",
            "--managed-identity-origin",
            "http://127.0.0.1:7411",
        ],
    );
    assert_eq!(status.code(), Some(2), "{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "--graph-port and --managed-identity-origin both choose port \"7411\". Run \
         'azure-double start --help' for usage.\n"
    );
}

#[test]
fn start_help_describes_the_managed_identity_options() {
    let output = Command::new(BIN)
        .args(["start", "--help"])
        .output()
        .expect("azure-double runs");
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("help is UTF-8");
    for option in [
        "--managed-identity-origin <origin>",
        "--managed-identity-header <secret>",
    ] {
        let line = help
            .lines()
            .find(|line| line.trim_start().starts_with(option))
            .unwrap_or_else(|| panic!("no {option} line in:\n{help}"));
        assert!(line.contains("managed identity listener"), "{line}");
    }
    assert!(help.contains("169.254.169.254"), "{help}");
    assert!(!help.contains("--managed-identity-port"), "{help}");
}

/// Starts a server with `args` and `--output json`.
fn start_server(args: &[&str]) -> Child {
    let mut all = args.to_vec();
    all.extend(["--output", "json"]);
    start_banner(&all)
}

/// Starts a server with `args`, which prints the banner unless they ask for JSON.
fn start_banner(args: &[&str]) -> Child {
    Child::spawn(&mut start_command(BIN, args))
}

/// The managed identity listener's endpoint in readiness.
fn endpoint(ready: &Value) -> String {
    ready["endpoints"]["managedIdentity"]
        .as_str()
        .unwrap_or_else(|| panic!("a managedIdentity endpoint in {ready}"))
        .to_owned()
}

/// The managed identity listener's entry in readiness's `hosts` list.
fn host_entry(ready: &Value) -> Value {
    ready["hosts"]
        .as_array()
        .and_then(|hosts| {
            hosts
                .iter()
                .find(|entry| entry["service"] == "managedIdentity")
        })
        .unwrap_or_else(|| panic!("a managedIdentity entry in {ready}"))
        .clone()
}

fn identity_header(ready: &Value) -> String {
    ready["managedIdentity"]["appService"]["IDENTITY_HEADER"]
        .as_str()
        .unwrap_or_else(|| panic!("an IDENTITY_HEADER in {ready}"))
        .to_owned()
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

/// The port of an endpoint written `http://<address>:<port>/`.
fn port_of(address: &str, endpoint: &str) -> u16 {
    endpoint
        .strip_prefix(&format!("http://{address}:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{endpoint} is http://{address}:<port>/"))
}

/// Whether the instance that reported `ready` answers on its managed identity listener at
/// `address:port`. A connection alone doesn't say: the tests run in parallel, and another
/// listener can hold the same port number at another address. So this sends a request whose path
/// names `address` and looks for that path in the instance's request log. The instance records a
/// request before it answers, so once the connection ends the log holds the request if the
/// instance received it.
fn answers_at(ready: &Value, address: &str, port: u16) -> bool {
    let probe = format!("/listener-probe/{address}");
    let Ok(mut stream) = TcpStream::connect((address, port)) else {
        return false;
    };
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let text = format!(
        "GET {probe} HTTP/1.1\r\nHost: {address}:{port}\r\nContent-Length: 0\r\nConnection: \
         close\r\n\r\n"
    );
    // Another listener can refuse the request or never answer; only the log decides.
    if stream.write_all(text.as_bytes()).is_ok() {
        let _ = stream.read_to_end(&mut Vec::new());
    }
    drop(stream);

    let portal = ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal endpoint");
    let (status, head, body) = request(
        "127.0.0.1",
        port_of("127.0.0.1", portal),
        "/api/management/requests?host=managedIdentity",
        &[],
    );
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the log is JSON");
    entries
        .as_array()
        .expect("the log is a list")
        .iter()
        .any(|entry| entry["path"] == probe)
}

/// The `401` for an App Service token request without the secret: the documented managed identity
/// token error `invalid_request`, in the OAuth 2.0 error fields that MSAL.NET reads.
fn identity_header_error() -> Value {
    json!({
        "error": "invalid_request",
        "error_description": "The X-IDENTITY-HEADER header doesn't match IDENTITY_HEADER.",
    })
}

/// Sends one HTTP/1.1 PUT of a JSON body and returns the status code and the lowercase header
/// block.
fn put(address: &str, port: u16, path: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect((address, port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let length = body.len();
    let request = format!(
        "PUT {path} HTTP/1.1\r\nHost: {address}:{port}\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    );
    stream
        .write_all(request.as_bytes())
        .expect("the request is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the listener answers");
    let head = String::from_utf8_lossy(&response).to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    (status, head)
}

/// Sends one HTTP/1.1 GET with these headers and returns the status code, the lowercase header
/// block, and the body.
fn request(
    address: &str,
    port: u16,
    path: &str,
    headers: &[(&str, &str)],
) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect((address, port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut head = format!("GET {path} HTTP/1.1\r\nHost: {address}:{port}\r\n");
    for (name, value) in headers {
        head.extend([*name, ": ", *value, "\r\n"]);
    }
    head.push_str("Content-Length: 0\r\nConnection: close\r\n\r\n");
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
