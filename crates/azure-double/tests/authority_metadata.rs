//! Microsoft Graph and Key Vault each check a bearer token against the sign-in authority's
//! discovery document and signing keys. Both read that metadata through the one transport the
//! instance gives every provider, so over HTTPS both trust what the instance trusts: the
//! installation root and each root an operator names with `--trust-root`. Neither has a trust
//! setting of its own, and each keeps its own rules for the token it accepts.
//!
//! Azure Double serves HTTPS only on Unix and Windows, so these tests run only there.
#![cfg(any(unix, windows))]

use std::io::{BufRead as _, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use std::{fs, thread};

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const LIMIT: Duration = Duration::from_secs(30);
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const CLIENT_SP: &str = "33333333-3333-4333-8333-333333333333";
const USER: &str = "44444444-4444-4444-8444-444444444444";
/// Microsoft Graph's application ID and its `User.Read.All` application permission.
const GRAPH: &str = "00000003-0000-0000-c000-000000000000";
const GRAPH_SP: &str = "55555555-5555-4555-8555-555555555555";
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
/// The public Azure Key Vault application ID, which the vault accepts as an audience.
const VAULT: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const VAULT_SP: &str = "66666666-6666-4666-8666-666666666666";
const SECRET: &str = "synthetic-client-secret";

/// A directory that holds one instance's state, so each instance has its own installation root.
/// It is created new for this run, named with the process ID and claimed atomically, so test
/// binaries sharing a target directory never use or remove each other's state.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(root).expect("the test harness's directory");
        for attempt in 0..1000 {
            let path = root.join(format!(
                "authority-metadata-{name}-{}-{attempt}",
                process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("a new directory at {}: {error}", path.display()),
            }
        }
        panic!("no free scratch directory for {name}");
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A running instance whose authority serves HTTPS on `localhost`, and whose portal, Microsoft
/// Graph and Key Vault listeners serve plain HTTP.
struct Instance {
    child: Child,
    portal: String,
    authority: String,
    graph: String,
    key_vault: String,
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Instance {
    /// Starts an instance with `extra` options, and Microsoft Graph pointed at `graph_authority`
    /// when it's given, then imports the tenant.
    fn start(state: &Scratch, extra: &[&str], graph_authority: Option<&str>) -> Self {
        let mut command = Command::new(BIN);
        command
            .args([
                "start",
                "--portal-port",
                "0",
                "--resource-manager-port",
                "0",
                "--authority-origin",
                "https://localhost:0",
                "--graph-port",
                "0",
                "--key-vault-port",
                "0",
                "--output",
                "json",
            ])
            .args(extra)
            .env("XDG_STATE_HOME", state.path())
            .env_remove("AZURE_DOUBLE_GRAPH_AUTHORITY")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(authority) = graph_authority {
            command.env("AZURE_DOUBLE_GRAPH_AUTHORITY", authority);
        }
        let mut child = command.spawn().expect("azure-double starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the instance printed no first line: {other:?}");
            }
        };
        let ready: Value = serde_json::from_str(&line).expect("JSON readiness");
        let endpoint = |name: &str| {
            ready["endpoints"][name]
                .as_str()
                .unwrap_or_else(|| panic!("a {name} endpoint: {ready}"))
                .to_owned()
        };
        let instance = Self {
            portal: http_address(&endpoint("portal")),
            authority: endpoint("authority"),
            graph: http_address(&endpoint("graph")),
            key_vault: http_address(&endpoint("keyVault")),
            child,
        };
        let (status, body) = http(
            &instance.portal,
            "POST",
            "/api/management/tenants",
            &json!({"document": tenant()}).to_string(),
            None,
        );
        assert_eq!(status, 200, "{body}");
        instance
    }

    /// Points the vault at `authority`, with `extra` added to the configuration document.
    fn configure_vault(&self, authority: &str, extra: &Value) -> (u16, String) {
        let mut document = json!({
            "tenant": TENANT,
            "authority": authority,
            "grants": {CLIENT_SP: ["set", "get"]},
        });
        for (key, value) in extra.as_object().expect("an object") {
            document[key] = value.clone();
        }
        http(
            &self.portal,
            "PUT",
            "/api/management/key-vault/configuration",
            &json!({ "document": document }).to_string(),
            None,
        )
    }

    /// Key Vault's status for setting a secret with `token`.
    fn set_secret(&self, token: &str) -> (u16, String) {
        http(
            &self.key_vault,
            "PUT",
            "/secrets/sample?api-version=7.5",
            r#"{"value":"synthetic-value"}"#,
            Some(token),
        )
    }

    /// Microsoft Graph's status for reading the user with `token`.
    fn read_user(&self, token: &str) -> (u16, String) {
        http(
            &self.graph,
            "GET",
            &format!("/v1.0/users/{USER}"),
            "",
            Some(token),
        )
    }
}

/// One tenant whose client holds Microsoft Graph's `User.Read.All` application role and a Key
/// Vault grant, imported into every instance.
fn tenant() -> Value {
    json!({
        "organization": {"id": TENANT, "verifiedDomains": [{"name": "tenant.example"}]},
        "users": [{"id": USER, "accountEnabled": true, "userType": "Member",
            "displayName": "Synthetic Member", "userPrincipalName": "member@tenant.example"}],
        "applications": [{"id": CLIENT, "appId": CLIENT, "passwordCredentials": [{
            "keyId": "77777777-7777-4777-8777-777777777777", "secretText": SECRET,
            "startDateTime": "2020-01-01T00:00:00Z", "endDateTime": "2099-01-01T00:00:00Z"}]}],
        "servicePrincipals": [
            {"id": CLIENT_SP, "appId": CLIENT},
            {"id": VAULT_SP, "appId": VAULT},
            {"id": GRAPH_SP, "appId": GRAPH, "servicePrincipalNames":
                [GRAPH, "https://graph.microsoft.com", "https://graph.microsoft.com/"],
                "appRoles": [{"id": USER_READ_ALL, "value": "User.Read.All", "isEnabled": true,
                    "allowedMemberTypes": ["Application"]}]}],
        "appRoleAssignments": [{"id": "graph-reader", "principalId": CLIENT_SP,
            "resourceId": GRAPH_SP, "appRoleId": USER_READ_ALL}]
    })
}

/// `http://127.0.0.1:7401/` becomes `127.0.0.1:7401`.
fn http_address(endpoint: &str) -> String {
    endpoint
        .strip_prefix("http://")
        .unwrap_or_else(|| panic!("{endpoint} is plain HTTP"))
        .trim_end_matches('/')
        .to_owned()
}

/// The installation root of the instance whose state is in `state`, as
/// `azure-double certificate export` prints it, and the file it's written to.
fn export_root(state: &Scratch) -> (CertificateDer<'static>, PathBuf) {
    let output = Command::new(BIN)
        .args(["certificate", "export"])
        .env("XDG_STATE_HOME", state.path())
        .output()
        .expect("azure-double runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let file = state.path().join("exported-root.pem");
    fs::write(&file, &output.stdout).expect("a writable file");
    let root =
        CertificateDer::from_pem_slice(&output.stdout).expect("the export is one PEM certificate");
    (root, file)
}

/// A client-credentials token for `resource` from the HTTPS authority at `authority`, which the
/// client reaches trusting only `root`.
fn token(authority: &str, root: &CertificateDer<'static>, resource: &str) -> String {
    let port: u16 = authority
        .strip_prefix("https://localhost:")
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{authority} is https://localhost:<port>/"));
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope={}%2F.default",
        resource.replace(':', "%3A").replace('/', "%2F")
    );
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
    let name = ServerName::try_from("localhost").expect("a server name");
    let connection = ClientConnection::new(Arc::new(config), name).expect("a client connection");
    let socket = TcpStream::connect(("127.0.0.1", port)).expect("the authority accepts");
    socket
        .set_read_timeout(Some(LIMIT))
        .expect("a bounded read");
    let mut stream = StreamOwned::new(connection, socket);
    write!(
        stream,
        "POST /{TENANT}/oauth2/v2.0/token HTTP/1.1\r\nHost: localhost:{port}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("the token request is sent");
    let (status, body) = read_response(&mut stream);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str::<Value>(&body).expect("token JSON")["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned()
}

/// Sends one plain-HTTP request to `address` and returns the status and the body.
fn http(address: &str, method: &str, path: &str, body: &str, token: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(address).expect("the listener accepts");
    stream
        .set_read_timeout(Some(LIMIT))
        .expect("a bounded read");
    let authorization = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\n{authorization}\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("the request is sent");
    read_response(&mut stream)
}

fn read_response(stream: &mut impl Read) -> (u16, String) {
    let mut response = Vec::new();
    match stream.read_to_end(&mut response) {
        // A server may close the connection without a TLS close_notify once it has answered.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof && !response.is_empty() => {}
        other => {
            other.expect("the response is read");
        }
    }
    let response = String::from_utf8(response).expect("a text response");
    let (head, body) = response.split_once("\r\n\r\n").expect("an HTTP response");
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("a status: {head}"));
    (status, body.to_owned())
}

/// Two scratch directories with one name are distinct, and removing one leaves the other.
#[test]
fn scratch_directories_with_one_name_stay_apart() {
    let first = Scratch::new("apart");
    let second = Scratch::new("apart");
    assert_ne!(first.path(), second.path());
    let state = second.path().join("state");
    fs::write(&state, b"kept").expect("written");
    let removed = first.path().to_path_buf();
    drop(first);
    assert!(!removed.exists(), "a run removes the directory it created");
    assert_eq!(fs::read(&state).expect("still there"), b"kept");
}

/// With the instance's own HTTPS authority, both providers read its metadata with the trust the
/// instance already holds, the installation root, and accept its tokens. Key Vault needs no
/// certificate in its configuration.
#[test]
fn both_providers_check_tokens_from_the_instances_https_authority() {
    let state = Scratch::new("own");
    let instance = Instance::start(&state, &[], None);
    let (root, _) = export_root(&state);
    let (status, body) = instance.configure_vault(&instance.authority, &json!({}));
    assert_eq!(status, 200, "{body}");

    let (status, body) = instance.set_secret(&token(&instance.authority, &root, VAULT));
    assert_eq!(status, 200, "Key Vault: {body}");
    let (status, body) = instance.read_user(&token(
        &instance.authority,
        &root,
        "https://graph.microsoft.com",
    ));
    assert_eq!(status, 200, "Microsoft Graph: {body}");
}

/// An HTTPS issuer outside the instance is trusted only through the instance's trust. Without
/// `--trust-root` naming the issuer's root, both providers refuse its tokens; with it, both
/// accept them.
#[test]
fn both_providers_trust_another_issuer_only_through_the_instances_trust_root() {
    let issuer_state = Scratch::new("issuer");
    let issuer = Instance::start(&issuer_state, &[], None);
    let (issuer_root, issuer_root_file) = export_root(&issuer_state);
    let vault_token = token(&issuer.authority, &issuer_root, VAULT);
    let graph_token = token(
        &issuer.authority,
        &issuer_root,
        "https://graph.microsoft.com",
    );
    let issuer_root_file = issuer_root_file.to_str().expect("a UTF-8 path");

    for (name, extra, expected) in [
        ("untrusted", &[][..], 401),
        ("trusted", &["--trust-root", issuer_root_file][..], 200),
    ] {
        let state = Scratch::new(name);
        let instance = Instance::start(&state, extra, Some(&issuer.authority));
        let (status, body) = instance.configure_vault(&issuer.authority, &json!({}));
        assert_eq!(status, 200, "{body}");
        let (status, body) = instance.set_secret(&vault_token);
        assert_eq!(status, expected, "Key Vault, {name}: {body}");
        let (status, body) = instance.read_user(&graph_token);
        assert_eq!(status, expected, "Microsoft Graph, {name}: {body}");
    }
}

/// A vault configuration that names its own authority certificate is refused, and the error names
/// what to do instead, including the HTTPS listener that --trust-root needs, so no certificate
/// can be trusted by Key Vault alone.
#[test]
fn a_vault_configuration_with_its_own_certificate_is_refused_with_the_fix() {
    let state = Scratch::new("certificate");
    let instance = Instance::start(&state, &[], None);
    let (_, root_file) = export_root(&state);
    let pem = fs::read_to_string(root_file).expect("the exported root");
    let (status, body) =
        instance.configure_vault(&instance.authority, &json!({"authorityCertificate": pem}));
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("authorityCertificate"), "{body}");
    assert!(body.contains("--trust-root"), "{body}");
    // On an instance whose listeners all serve HTTP, start refuses --trust-root alone, so the
    // message also names the HTTPS listener the fix needs.
    assert!(
        body.contains("--trust-root needs at least one HTTPS listener"),
        "{body}"
    );
    assert!(body.contains("--key-vault-origin"), "{body}");

    let (status, body) = http(
        &instance.portal,
        "GET",
        "/api/management/key-vault/configuration",
        "",
        None,
    );
    assert!(!body.contains("authorityCertificate"), "{status}: {body}");
}
