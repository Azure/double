//! Runs `azure-double start` with `--managed-identity-origin` and checks the managed identity
//! listener: the address and origin it runs at, the readiness it reports, the App Service secret
//! it checks, and the problems that stop it before it's ready. It also checks, over HTTP, the
//! host configuration the management API accepts and the identity each token request selects.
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

use crate::support::authority::{decode, encode};
use crate::support::child;
use crate::support::instance;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::thread;

use serde_json::{Value, json};

use child::{Child, HANG_LIMIT};
use instance::{Answer, Instance, run_start, start_command};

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
            // Each endpoint names its error in its own field.
            assert!(
                body["error"].is_string() || body["message"].is_string(),
                "{body}"
            );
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
/// configures. The listener answers an App Service token request that lacks it with 403 before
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
        assert_eq!(status, 403, "{headers:?}: {head}");
        assert!(body.is_empty(), "{headers:?}: {body:?}");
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
/// diagnosing a client's 403 sees that its `IDENTITY_HEADER` is wrong, not that a route refused it.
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
    assert_eq!(status, 403, "{head}");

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
    assert_eq!(entries[0]["status"], 403);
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
    assert_eq!(status, 403, "{head}");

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

/// The tenant the token tests import: three user-assigned managed identities, two of which the host
/// is assigned, the host's system-assigned identity, and the Key Vault service principal that the
/// token requests name as their resource. Every ID is fictional.
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const SYSTEM: &str = "22222222-2222-4222-8222-222222222222";
const SYSTEM_APP: &str = "33333333-3333-4333-8333-333333333333";
const USER: &str = "55555555-5555-4555-8555-555555555555";
const USER_APP: &str = "66666666-6666-4666-8666-666666666666";
const OTHER: &str = "77777777-7777-4777-8777-777777777777";
const OTHER_APP: &str = "88888888-8888-4888-8888-888888888888";
const UNASSIGNED: &str = "99999999-9999-4999-8999-999999999999";
const UNASSIGNED_APP: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const VAULT: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const VAULT_APP: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
/// The management API path of the host configuration.
const CONFIGURATION: &str = "/api/management/managed-identity/configuration";

/// An IMDS `client_id` picks the user-assigned identity it names
/// (<https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http>),
/// whatever its case, and a request with no selector gets the system-assigned identity on both
/// endpoints.
// covers: managed-identity Identity_GetToken
#[test]
fn a_client_id_picks_the_user_assigned_identity_it_names() {
    let host = AssignedHost::start();
    let cases = [
        (IMDS_TOKEN, String::new(), SYSTEM),
        (IMDS_TOKEN, format!("client_id={USER_APP}"), USER),
        (
            IMDS_TOKEN,
            format!("client_id={}", OTHER_APP.to_uppercase()),
            OTHER,
        ),
        (APP_SERVICE_TOKEN, String::new(), SYSTEM),
    ];
    for (path, selector, expected) in cases {
        let answer = host.token(path, &selector);
        assert_eq!(answer.status, 200, "{path} {selector}: {}", answer.text());
        assert_eq!(object_id(&answer), expected, "{path} {selector}");
    }
}

/// An IMDS `client_id` that names no identity assigned to the host gets no token, and never the
/// system-assigned identity's. The body is the one released clients log for it, such as in
/// <https://github.com/Azure/azure-sdk-for-net/issues/46308>. MSAL.NET treats any IMDS `400` as an
/// identity that isn't available
/// (<https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/main/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs>).
#[test]
fn a_client_id_that_names_no_assigned_identity_gets_no_token() {
    let host = AssignedHost::start();
    let answer = host.token(IMDS_TOKEN, &format!("client_id={UNASSIGNED_APP}"));
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(
        answer.json(),
        json!({"error": "invalid_request", "error_description": "Identity not found"})
    );
}

/// A host with no assigned identity gets no token, whether it was never configured or its
/// configuration assigns it none. Each endpoint answers as it does for an identity that isn't
/// there. The bodies come from public client reports
/// (<https://github.com/Azure/azure-sdk-for-net/issues/46308>,
/// <https://github.com/Azure/logicapps/issues/1497>) and aren't verified against Azure
/// (<https://github.com/Azure/double/issues/1321>).
#[test]
fn a_host_with_no_assigned_identity_gets_no_token() {
    let instance = Instance::start(BIN, &["--managed-identity-origin", "http://127.0.0.1:0"]);
    let refused_everywhere = || {
        for path in [
            IMDS_TOKEN.to_owned(),
            format!("{IMDS_TOKEN}&client_id={USER_APP}"),
        ] {
            let answer = token_request(&instance, &path);
            assert_eq!(answer.status, 400, "{path}: {}", answer.text());
            assert_eq!(
                answer.json(),
                json!({"error": "invalid_request", "error_description": "Identity not found"}),
                "{path}"
            );
        }
        let answer = token_request(&instance, APP_SERVICE_TOKEN);
        assert_eq!(answer.status, 400, "{}", answer.text());
        assert_eq!(
            answer.json(),
            json!({"statusCode": 400, "message": "Unable to load the proper Managed Identity."})
        );
    };
    refused_everywhere();

    import_tenant(&instance);
    let none = json!({"tenant": TENANT, "systemAssigned": null, "userAssigned": []});
    let configured = configure(&instance, None, &none);
    assert_eq!(configured.status, 200, "{}", configured.text());
    refused_everywhere();
}

/// Microsoft documents selecting an identity by object ID or resource ID, and by any of these on
/// App Service
/// (<https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference>).
/// Azure Double doesn't serve these yet, so it refuses them by name, even for an assigned identity.
#[test]
fn a_selector_not_yet_served_gets_no_token() {
    let host = AssignedHost::start();
    let resource = encode(&resource_id("identity-1"));
    let cases = [
        (IMDS_TOKEN, "object_id", USER),
        (IMDS_TOKEN, "msi_res_id", resource.as_str()),
        (APP_SERVICE_TOKEN, "client_id", USER_APP),
        (APP_SERVICE_TOKEN, "principal_id", USER),
        (APP_SERVICE_TOKEN, "object_id", USER),
        (APP_SERVICE_TOKEN, "mi_res_id", resource.as_str()),
    ];
    for (path, name, value) in cases {
        let selector = format!("{name}={value}");
        refused(
            &host.token(path, &selector),
            &format!("{path}&{selector}"),
            &[name, "doesn't yet support"],
        );
    }
}

/// A token request names the `api-version` its endpoint documents, once: `2018-02-01` for IMDS,
/// the version released clients send, and `2019-08-01` for App Service. Any other request gets
/// `400 invalid_request` naming `api-version` and no token. Microsoft documents `invalid_request`
/// for a missing parameter, an invalid value, and a parameter sent more than once
/// (<https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#error-handling>).
#[test]
fn a_token_request_names_the_api_version_its_endpoint_documents() {
    let host = AssignedHost::start();
    let resource = "resource=https%3A%2F%2Fvault.azure.net";
    let imds = "/metadata/identity/oauth2/token";
    for path in [
        format!("{imds}?{resource}"),
        format!("{imds}?api-version=2017-09-01&{resource}"),
        format!("{imds}?api-version=2019-08-01&{resource}"),
        format!("{imds}?api-version=2018-02-01&api-version=2018-02-01&{resource}"),
        format!("/MSI/token?{resource}"),
        format!("/MSI/token?api-version=2017-09-01&{resource}"),
        format!("/MSI/token?api-version=2018-02-01&{resource}"),
    ] {
        refused(&host.send(&path), &path, &["api-version"]);
    }
}

/// A token request sends only selectors from the names its own endpoint documents, and each
/// parameter once. Any other request gets `400 invalid_request` naming the parameter, and no
/// token, so a client never gets the system-assigned identity's token for a selector Azure Double
/// didn't apply.
#[test]
fn a_token_request_with_a_selector_its_endpoint_does_not_take_gets_no_token() {
    let host = AssignedHost::start();
    let resource = encode(&resource_id("identity-1"));
    let cases: [(&str, String, &[&str]); 5] = [
        (
            IMDS_TOKEN,
            format!("principal_id={USER}"),
            &["principal_id"],
        ),
        (IMDS_TOKEN, format!("mi_res_id={resource}"), &["mi_res_id"]),
        (
            APP_SERVICE_TOKEN,
            format!("msi_res_id={resource}"),
            &["msi_res_id"],
        ),
        (
            IMDS_TOKEN,
            format!("client_id={USER_APP}&client_id={USER_APP}"),
            &["client_id"],
        ),
        (
            APP_SERVICE_TOKEN,
            "resource=https%3A%2F%2Fvault.azure.net".to_owned(),
            &["resource"],
        ),
    ];
    for (path, selector, named) in cases {
        refused(
            &host.token(path, &selector),
            &format!("{path}&{selector}"),
            named,
        );
    }
}

/// A selector sent without a value, such as `?client_id`, is refused by name on both endpoints. It
/// never counts as no selection, which would give the system-assigned identity's token.
#[test]
fn a_selector_without_a_value_gets_no_token() {
    let host = AssignedHost::start();
    for path in [IMDS_TOKEN, APP_SERVICE_TOKEN] {
        for name in [
            "client_id",
            "object_id",
            "principal_id",
            "msi_res_id",
            "mi_res_id",
        ] {
            for selector in [name.to_owned(), format!("{name}=")] {
                refused(
                    &host.token(path, &selector),
                    &format!("{path}&{selector}"),
                    &[name, "needs a value"],
                );
            }
        }
        refused(&host.token(path, "client%5Fid"), path, &["client_id"]);
    }
}

/// IMDS answers a `resource` that names no service principal in the tenant with the
/// `invalid_resource` error its
/// [HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)
/// documents. The App Service reference documents no error for it.
#[test]
fn an_unknown_resource_gets_invalid_resource_from_imds() {
    let host = AssignedHost::start();
    let query = "resource=https%3A%2F%2Funknown.fictional.example";

    let answer = host.send(&format!(
        "/metadata/identity/oauth2/token?api-version=2018-02-01&{query}"
    ));
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(
        answer.json(),
        json!({
            "error": "invalid_resource",
            "error_description": format!(
                "AADSTS50001: The application named https://unknown.fictional.example wasn't \
                 found in the tenant named {TENANT}. This message shows if the tenant \
                 administrator hasn't installed the application or no tenant user consented to \
                 it. You might have sent your authentication request to the wrong tenant."
            ),
        })
    );

    let answer = host.send(&format!("/MSI/token?api-version=2019-08-01&{query}"));
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(answer.json()["error"], "invalid_request");
    assert!(
        answer.json().get("access_token").is_none(),
        "{}",
        answer.text()
    );
}

/// A token request with no `resource`, or an empty one, gets `400 invalid_request` and no token,
/// on both endpoints.
#[test]
fn a_token_request_without_a_resource_gets_no_token() {
    let host = AssignedHost::start();
    for path in [
        "/metadata/identity/oauth2/token?api-version=2018-02-01",
        "/metadata/identity/oauth2/token?api-version=2018-02-01&resource=",
        "/MSI/token?api-version=2019-08-01",
        "/MSI/token?api-version=2019-08-01&resource=",
    ] {
        let answer = host.send(path);
        assert_eq!(answer.status, 400, "{path}: {}", answer.text());
        assert_eq!(
            answer.json(),
            json!({
                "error": "invalid_request",
                "error_description": "The resource query parameter is required.",
            }),
            "{path}"
        );
    }
}

/// `managed identity configure` refuses a document it can't serve, with `400 InvalidInput` and the
/// reason, and keeps nothing: the configuration stays absent, and token requests still find no
/// host.
#[test]
fn configure_refuses_a_document_it_cannot_serve_and_keeps_nothing() {
    let instance = Instance::start(BIN, &["--managed-identity-origin", "http://127.0.0.1:0"]);
    import_tenant(&instance);
    let cases = [
        (
            json!({"tenant": TENANT, "systemAssigned": SYSTEM, "userAssigned": [], "extra": true}),
            "The managed identity configuration contains an unknown field.",
        ),
        (
            json!({"systemAssigned": SYSTEM, "userAssigned": []}),
            "The tenant is required.",
        ),
        (
            json!({"tenant": TENANT, "userAssigned": []}),
            "systemAssigned is required.",
        ),
        (
            json!({"tenant": TENANT, "systemAssigned": null, "userAssigned": [USER]}),
            "systemAssigned can be null only when userAssigned is empty.",
        ),
        (
            json!({"tenant": TENANT, "systemAssigned": SYSTEM}),
            "userAssigned is required and must be an array.",
        ),
        (
            json!({"tenant": TENANT, "systemAssigned": SYSTEM, "userAssigned": USER}),
            "userAssigned is required and must be an array.",
        ),
        (
            json!({"tenant": TENANT, "systemAssigned": SYSTEM, "userAssigned": [5]}),
            "userAssigned must contain object IDs.",
        ),
        (
            json!({
                "tenant": "12121212-1212-4212-8212-121212121212",
                "systemAssigned": SYSTEM,
                "userAssigned": [],
            }),
            "The configured tenant does not exist.",
        ),
        (
            json!({
                "tenant": TENANT,
                "systemAssigned": "13131313-1313-4313-8313-131313131313",
                "userAssigned": [],
            }),
            "Every assigned identity must be a service principal in the configured tenant.",
        ),
        (
            json!({"tenant": TENANT, "systemAssigned": SYSTEM, "userAssigned": [VAULT]}),
            "Every assigned identity must be a managed identity service principal.",
        ),
    ];
    for (document, message) in cases {
        let answer = configure(&instance, None, &document);
        assert_eq!(answer.status, 400, "{document}: {}", answer.text());
        assert_eq!(
            answer.json(),
            json!({"error": {"code": "InvalidInput", "message": message}}),
            "{document}"
        );
    }
    let shown = instance.call("GET", CONFIGURATION, None, None);
    assert_eq!(shown.status, 404, "{}", shown.text());
    let token = token_request(&instance, IMDS_TOKEN);
    assert_eq!(token.status, 400, "{}", token.text());
    assert_eq!(token.json()["error_description"], "Identity not found");
}

/// `managed identity configure` creates the configuration without `If-Match`, then replaces it only
/// when `If-Match` names the current version: a missing header gets `428 VersionRequired`, and a
/// version that isn't current gets `412 PreconditionFailed`. A refused replacement changes nothing,
/// and token requests follow the replacement once it's made.
#[test]
fn configure_replaces_the_assignment_only_at_the_version_it_names() {
    let instance = Instance::start(BIN, &["--managed-identity-origin", "http://127.0.0.1:0"]);
    import_tenant(&instance);
    let first = json!({"tenant": TENANT, "systemAssigned": SYSTEM, "userAssigned": [USER]});
    let second = json!({"tenant": TENANT, "systemAssigned": SYSTEM, "userAssigned": [USER, OTHER]});
    let other = format!("{IMDS_TOKEN}&client_id={OTHER_APP}");

    let early = configure(&instance, Some("\"1\""), &first);
    assert_eq!(error_code(&early), (412, "PreconditionFailed".to_owned()));

    let created = configure(&instance, None, &first);
    assert_eq!(created.status, 200, "{}", created.text());
    assert_eq!(created.header("etag"), Some("\"1\""));
    assert_eq!(created.json(), json!({"document": first, "etag": "\"1\""}));
    assert_eq!(token_request(&instance, &other).status, 400);

    let missing = configure(&instance, None, &second);
    assert_eq!(error_code(&missing), (428, "VersionRequired".to_owned()));
    let mismatched = configure(&instance, Some("\"7\""), &second);
    assert_eq!(
        error_code(&mismatched),
        (412, "PreconditionFailed".to_owned())
    );
    let shown = instance.call("GET", CONFIGURATION, None, None);
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.json(), json!({"document": first, "etag": "\"1\""}));
    assert_eq!(token_request(&instance, &other).status, 400);

    let replaced = configure(&instance, Some("\"1\""), &second);
    assert_eq!(replaced.status, 200, "{}", replaced.text());
    assert_eq!(replaced.header("etag"), Some("\"2\""));
    assert_eq!(
        replaced.json(),
        json!({"document": second, "etag": "\"2\""})
    );
    let token = token_request(&instance, &other);
    assert_eq!(token.status, 200, "{}", token.text());
    assert_eq!(object_id(&token), OTHER);
}

/// An instance whose managed identity host is assigned the system-assigned identity and two of the
/// tenant's user-assigned identities.
struct AssignedHost {
    instance: Instance,
}

impl AssignedHost {
    fn start() -> Self {
        let instance = Instance::start(BIN, &["--managed-identity-origin", "http://127.0.0.1:0"]);
        import_tenant(&instance);
        let assigned = configure(
            &instance,
            None,
            &json!({"tenant": TENANT, "systemAssigned": SYSTEM, "userAssigned": [USER, OTHER]}),
        );
        assert_eq!(assigned.status, 200, "{}", assigned.text());
        Self { instance }
    }

    /// Sends the token request `path`, followed by `selector` when there is one.
    fn token(&self, path: &str, selector: &str) -> Answer {
        if selector.is_empty() {
            self.send(path)
        } else {
            self.send(&format!("{path}&{selector}"))
        }
    }

    fn send(&self, path: &str) -> Answer {
        token_request(&self.instance, path)
    }
}

/// Sends a token request to the managed identity listener with the headers both endpoints check.
fn token_request(instance: &Instance, path: &str) -> Answer {
    let header = identity_header(&instance.ready);
    instance.send(
        "managedIdentity",
        "GET",
        path,
        &[("Metadata", "true"), ("X-IDENTITY-HEADER", &header)],
    )
}

/// Imports the token tests' tenant.
fn import_tenant(instance: &Instance) {
    let identity = |id: &str, app: &str, name: &str| {
        json!({
            "id": id, "appId": app, "displayName": name,
            "servicePrincipalType": "ManagedIdentity",
            "alternativeNames": ["isExplicit=True", resource_id(name)],
        })
    };
    let tenant = json!({"document": {
        "organization": {
            "id": TENANT,
            "displayName": "Synthetic managed identity tenant",
            "verifiedDomains": [{"name": "synthetic.example", "isDefault": true}],
        },
        "servicePrincipals": [
            {
                "id": SYSTEM, "appId": SYSTEM_APP, "displayName": "vm-1",
                "servicePrincipalType": "ManagedIdentity",
                "alternativeNames": [
                    "isExplicit=False",
                    "/subscriptions/44444444-4444-4444-8444-444444444444/resourceGroups/demo/providers/Microsoft.Compute/virtualMachines/vm-1",
                ],
            },
            identity(USER, USER_APP, "identity-1"),
            identity(OTHER, OTHER_APP, "identity-2"),
            identity(UNASSIGNED, UNASSIGNED_APP, "unassigned"),
            {
                "id": VAULT, "appId": VAULT_APP, "displayName": "Azure Key Vault",
                "servicePrincipalNames": ["https://vault.azure.net", VAULT_APP],
            },
        ],
    }});
    let imported = instance.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&tenant.to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
}

/// The Azure resource ID of the tenant's user-assigned identity `name`.
fn resource_id(name: &str) -> String {
    format!(
        "/subscriptions/44444444-4444-4444-8444-444444444444/resourceGroups/demo/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{name}"
    )
}

/// Sends `document` to `managed identity configure`, with `If-Match` when `if_match` is set.
fn configure(instance: &Instance, if_match: Option<&str>, document: &Value) -> Answer {
    let body = json!({ "document": document }).to_string();
    instance.call("PUT", CONFIGURATION, if_match, Some(&body))
}

/// The status and error code of a management API error.
fn error_code(answer: &Answer) -> (u16, String) {
    let code = answer.json()["error"]["code"]
        .as_str()
        .unwrap_or_else(|| panic!("an error code in {}", answer.text()))
        .to_owned();
    (answer.status, code)
}

/// The `oid` claim of the access token a `200` token response carries: the object ID of the
/// identity it was issued to.
fn object_id(answer: &Answer) -> String {
    let token = answer.json()["access_token"]
        .as_str()
        .unwrap_or_else(|| panic!("an access token in {}", answer.text()))
        .to_owned();
    let payload = token.split('.').nth(1).expect("a JWT payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("JSON claims");
    claims["oid"]
        .as_str()
        .unwrap_or_else(|| panic!("an oid claim in {claims}"))
        .to_owned()
}

/// Checks that `answer` refuses the token request `path` with `400 invalid_request`, a description
/// that names each parameter in `named`, and no token.
fn refused(answer: &Answer, path: &str, named: &[&str]) {
    assert_eq!(answer.status, 400, "{path}: {}", answer.text());
    let body = answer.json();
    assert_eq!(body["error"], "invalid_request", "{path}: {body}");
    let description = body["error_description"].as_str().unwrap_or_default();
    for name in named {
        assert!(description.contains(name), "{path} names {name}: {body}");
    }
    assert_eq!(body.get("access_token"), None, "{path}: {body}");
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
