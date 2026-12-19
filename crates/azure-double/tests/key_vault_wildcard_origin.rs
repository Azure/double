//! Runs `azure-double start` with the wildcard Key Vault origin `https://*.vault.localhost`, as
//! the public cloud serves each vault at `<vault-name>.vault.azure.net`, and checks that a client
//! that trusts only the installation root sets and gets a secret through the configured vault's
//! name, and that every other name under the wildcard gets `421`. Tokens come from the product's
//! own authority.

use std::io::{BufRead as _, BufReader, ErrorKind, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use std::{fs, process};

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const PRINCIPAL: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const SECRET: &str = "synthetic-client-secret";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
/// The vault name the scenarios configure under the wildcard origin.
const VAULT: &str = "contoso";

#[test]
fn a_wildcard_key_vault_origin_serves_only_the_configured_vault_name() {
    let (port, trusts_root, token, _server, _state) = wildcard_vault("wildcard-vault");
    let request = |name: &str, method, path, body: &Value| {
        https_json(
            &trusts_root,
            (port, name, &format!("{name}:{port}")),
            method,
            path,
            body,
            &token,
        )
    };
    let configured = format!("{VAULT}.vault.localhost");
    let (status, set) = request(
        &configured,
        "PUT",
        "/secrets/sample?api-version=7.5",
        &json!({ "value": "synthetic-one" }),
    );
    assert_eq!(status, 200, "{configured}: {set}");
    let (status, got) = request(
        &configured,
        "GET",
        "/secrets/sample?api-version=7.5",
        &json!({}),
    );
    assert_eq!(status, 200, "{configured}: {got}");
    let id = got["id"].as_str().expect("a secret identifier");
    assert!(
        id.starts_with(&format!("https://{configured}:{port}/secrets/sample/")),
        "the identifier names the configured vault: {id}"
    );

    for other in ["fabrikam.vault.localhost", "contoso-2.vault.localhost"] {
        let (status, body) = request(
            other,
            "PUT",
            "/secrets/other-vault?api-version=7.5",
            &json!({ "value": "never-stored" }),
        );
        assert_eq!(status, 421, "{other}: {body}");
        assert_eq!(
            body,
            json!(format!(
                "Misdirected request: this listener doesn't serve {other}. It serves {configured}.\n"
            )),
            "the answer names the requested host and the configured vault's host"
        );
        let (status, body) = request(other, "GET", "/secrets/sample?api-version=7.5", &json!({}));
        assert_eq!(status, 421, "{other}: {body}");
    }
    let (status, missing) = request(
        &configured,
        "GET",
        "/secrets/other-vault?api-version=7.5",
        &json!({}),
    );
    assert_eq!(status, 404, "a rejected write stores nothing: {missing}");
}

/// Under a wildcard origin the configuration names the one vault, so a document without
/// `vaultName`, or with a name that Azure's vault naming rules refuse, is invalid.
#[test]
fn a_wildcard_origin_needs_a_valid_vault_name() {
    let started = start_wildcard("vault-name-rules");
    import_tenant(&started.portal);
    for name in [
        None,
        Some(json!("ab")),
        Some(json!("a".repeat(25))),
        Some(json!("1contoso")),
        Some(json!("contoso-")),
        Some(json!("con--toso")),
        Some(json!("con.toso")),
        Some(json!(7)),
    ] {
        let (status, body) = put_configuration(&started.portal, &started.authority, name.clone());
        assert_eq!(status, 400, "{name:?}: {body}");
        assert_eq!(body["error"]["code"], "InvalidInput", "{name:?}: {body}");
    }
    let (status, body) = put_configuration(
        &started.portal,
        &started.authority,
        Some(json!("Contoso-1")),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["document"]["vaultName"], "Contoso-1", "{body}");
}

#[test]
fn a_terminal_dns_dot_in_the_authority_still_produces_a_concrete_id() {
    let (port, trusts_root, token, _server, _state) = wildcard_vault("terminal-dot");
    let name = "contoso.vault.localhost";
    for authority in [format!("{name}.:{port}"), format!("{name}.")] {
        let (status, set) = https_json(
            &trusts_root,
            (port, name, &authority),
            "PUT",
            "/secrets/sample?api-version=7.5",
            &json!({ "value": "synthetic-value" }),
            &token,
        );
        assert_eq!(status, 200, "{authority}: {set}");
        assert!(
            set["id"]
                .as_str()
                .expect("a secret identifier")
                .starts_with(&format!("https://{name}:{port}/secrets/sample/")),
            "{authority}: {set}"
        );
    }
}

#[test]
fn a_dedicated_wildcard_listener_refuses_an_unmatched_local_target() {
    let (port, trusts_root, token, _server, _state) = wildcard_vault("unmatched-local");
    let (status, body) = https_json(
        &trusts_root,
        (port, "localhost", &format!("localhost:{port}")),
        "PUT",
        "/secrets/sample?api-version=7.5",
        &json!({ "value": "synthetic-value" }),
        &token,
    );
    assert_eq!(status, 421, "{body}");
}

#[test]
fn deleted_secret_links_use_the_current_named_origin() {
    let (port, trusts_root, token, _server, _state) = wildcard_vault("deleted-links");
    let request = |name, method, path, body: &Value| {
        https_json(
            &trusts_root,
            (port, name, &format!("{name}:{port}")),
            method,
            path,
            body,
            &token,
        )
    };
    let name = "contoso.vault.localhost";
    let secret = "/secrets/sample?api-version=7.5";
    let (status, set) = request(name, "PUT", secret, &json!({ "value": "synthetic-value" }));
    assert_eq!(status, 200, "{set}");
    let (status, deleted) = request(name, "DELETE", secret, &json!({}));
    assert_eq!(status, 200, "{deleted}");
    let origin = format!("https://{name}:{port}");
    assert_deleted_links(&deleted, &origin, true);

    let (status, got) = request(
        name,
        "GET",
        "/deletedsecrets/sample?api-version=7.5",
        &json!({}),
    );
    assert_eq!(status, 200, "{got}");
    let (status, listed) = request(name, "GET", "/deletedsecrets?api-version=7.5", &json!({}));
    assert_eq!(status, 200, "{listed}");
    let items = listed["value"]
        .as_array()
        .expect("a list of deleted secrets");
    assert_eq!(items.len(), 1, "{listed}");
    assert_deleted_links(&got, &origin, true);
    assert_deleted_links(&items[0], &origin, false);
}

fn assert_deleted_links(item: &Value, origin: &str, versioned: bool) {
    let id = item["id"].as_str().expect("a secret identifier");
    let base = format!("{origin}/secrets/sample");
    if versioned {
        assert!(id.starts_with(&format!("{base}/")), "{item}");
        assert!(!id.contains('*'), "{item}");
    } else {
        assert_eq!(id, base, "{item}");
    }
    assert_eq!(
        item["recoveryId"],
        format!("{origin}/deletedsecrets/sample"),
        "{item}"
    );
}

/// A server started with the wildcard origin and its configured vault, with the port, a client
/// that trusts only the installation root, and a token.
fn wildcard_vault(scenario: &str) -> (u16, Arc<ClientConfig>, String, Server, Scratch) {
    let started = start_wildcard(scenario);
    import_tenant(&started.portal);
    let (status, body) = put_configuration(&started.portal, &started.authority, Some(json!(VAULT)));
    assert_eq!(status, 200, "{body}");
    let token = token(&plain_address(&json!(started.authority)));
    let trusts_root = client(&export_root(&started.state));
    (
        started.port,
        trusts_root,
        token,
        started.server,
        started.state,
    )
}

/// A server started with the wildcard origin and no Key Vault configuration.
struct Started {
    port: u16,
    portal: String,
    authority: String,
    server: Server,
    state: Scratch,
}

fn start_wildcard(scenario: &str) -> Started {
    let state = Scratch::new(scenario);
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
            "https://*.vault.localhost:0",
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let port = endpoints["keyVault"]
        .as_str()
        .and_then(|url| url.strip_prefix("https://*.vault.localhost:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .unwrap_or_else(|| panic!("{endpoints} reports the wildcard origin with its bound port"));
    let portal = plain_address(&endpoints["portal"]);
    let authority = endpoints["authority"]
        .as_str()
        .expect("an authority origin")
        .to_owned();
    Started {
        port,
        portal,
        authority,
        server,
        state,
    }
}

/// Imports a tenant whose application holds a client secret.
fn import_tenant(portal: &str) {
    let (status, body) = plain_json(
        portal,
        "POST",
        "/api/management/tenants",
        &json!({
            "document": {
                "organization": {"id": TENANT, "displayName": "Synthetic Tenant"},
                "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                    "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                        "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                        "endDateTime": "2099-01-01T00:00:00Z"}]}],
                "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                    {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION}]
            }
        }),
    );
    assert_eq!(status, 200, "{body}");
}

/// Points the vault at the product's own authority with the grants the scenarios need, naming
/// the vault `vault_name` when it is given.
fn put_configuration(portal: &str, authority: &str, vault_name: Option<Value>) -> (u16, Value) {
    let mut document = json!({
        "tenant": TENANT,
        "authority": authority,
        "grants": {PRINCIPAL: ["set", "get", "delete", "list"]}
    });
    if let Some(name) = vault_name {
        document["vaultName"] = name;
    }
    plain_json(
        portal,
        "PUT",
        "/api/management/key-vault/configuration",
        &json!({ "document": document }),
    )
}

/// Redeems the application's client secret at the product's authority for a Key Vault token.
fn token(authority: &str) -> String {
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope={VAULT_APPLICATION}%2F.default"
    );
    let mut stream = TcpStream::connect(authority).expect("connect to the authority");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("bounded response read");
    write!(
        stream,
        "POST /{TENANT}/oauth2/v2.0/token HTTP/1.1\r\nHost: {authority}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("send the token request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("read the token response");
    let (head, body) = response.split_once("\r\n\r\n").expect("an HTTP response");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
    let response: Value = serde_json::from_str(body).expect("token JSON");
    response["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned()
}

/// The `<host>:<port>` of a plain HTTP endpoint such as `http://127.0.0.1:7400/`.
fn plain_address(endpoint: &Value) -> String {
    endpoint
        .as_str()
        .and_then(|url| url.strip_prefix("http://"))
        .map_or_else(
            || panic!("{endpoint} is a plain HTTP endpoint"),
            |rest| rest.trim_end_matches('/').to_owned(),
        )
}

fn plain_json(address: &str, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let mut stream = TcpStream::connect(address).expect("connect to the product");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("bounded response read");
    let body = body.to_string();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("send the request");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("read the response");
    parse_response(&response)
}

/// Sends one JSON request with a TLS server name and an HTTP authority.
fn https_json(
    config: &Arc<ClientConfig>,
    (port, name, authority): (u16, &str, &str),
    method: &str,
    path: &str,
    body: &Value,
    token: &str,
) -> (u16, Value) {
    let server_name = ServerName::try_from(name.to_owned()).expect("a server name");
    let connection =
        ClientConnection::new(Arc::clone(config), server_name).expect("a client connection");
    let socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    socket
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("bounded response read");
    let mut stream = StreamOwned::new(connection, socket);
    let body = body.to_string();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap_or_else(|error| panic!("{name}: the TLS request is sent: {error}"));
    let mut response = Vec::new();
    match stream.read_to_end(&mut response) {
        // A server may close the connection without a TLS close_notify once it has answered.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof && !response.is_empty() => {}
        Err(error) => panic!("{name}: the TLS response is read: {error}"),
        Ok(_) => {}
    }
    parse_response(&response)
}

fn parse_response(response: &[u8]) -> (u16, Value) {
    let text = String::from_utf8_lossy(response);
    let (head, body) = text.split_once("\r\n\r\n").expect("an HTTP response");
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("an HTTP status");
    let body = if body.is_empty() {
        Value::Null
    } else if head
        .lines()
        .any(|line| line.starts_with("content-type: application/json"))
    {
        serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {head}\n{body}"))
    } else {
        json!(body)
    };
    (status, body)
}

/// A TLS client configuration that trusts only `root`.
fn client(root: &CertificateDer<'static>) -> Arc<ClientConfig> {
    let mut store = RootCertStore::empty();
    store.add(root.clone()).expect("a usable root");
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("the default protocol versions")
        .with_root_certificates(store)
        .with_no_client_auth();
    Arc::new(config)
}

/// The installation root, as `azure-double certificate export` prints it.
fn export_root(state: &Scratch) -> CertificateDer<'static> {
    let output = Command::new(BIN)
        .args(["certificate", "export"])
        .env("XDG_STATE_HOME", &state.0)
        .output()
        .expect("azure-double runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    CertificateDer::from_pem_slice(&output.stdout).expect("the export is one PEM certificate")
}

/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    child: Child,
    ready: Value,
}

impl Server {
    fn start(state: &Scratch, args: &[&str]) -> Self {
        let mut child = Command::new(BIN)
            .args(args)
            .env("XDG_STATE_HOME", &state.0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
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

/// A state directory of this test's own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("key-vault-wildcard-{name}-{}", process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).expect("the old test directory is removable");
        }
        fs::create_dir_all(&path).expect("the test directory is created");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
