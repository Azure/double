//! Runs `start` with HTTPS origins in an executable that adds the example provider. It checks
//! that each HTTPS listener reports the origin it's bound to, completes a TLS handshake with the
//! certificate chosen by the server name the client sends, serves the same routes it serves over
//! plain HTTP, and answers with a fault rule the way a plain listener does.
//!
//! The clients are rustls clients that trust only the root a test names: the installation root
//! that `azure-double certificate export` prints, or an operator's own root, as the acceptance
//! harness creates for the Microsoft host names. Azure Double never issues certificates for those
//! names.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use std::{env, fs, process, thread};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyUsagePurpose, PKCS_ECDSA_P256_SHA256, PublicKeyData, SerialNumber,
    SignatureAlgorithm, SigningKey,
};
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
const LOGIN: &str = "login.microsoftonline.com";
const GRAPH: &str = "graph.microsoft.com";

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
            "https://localhost:0",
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
    let Some(server) = Server::start_https(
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
    ) else {
        return;
    };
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

/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    child: Child,
    ready: Value,
}

impl Server {
    /// Starts a server whose options ask for HTTPS, as [`Server::start`] does, on a system where
    /// Azure Double serves HTTPS. Elsewhere it checks the documented refusal with
    /// [`refuses_https`] and returns `None`, so the test ends having checked what `start` does
    /// there.
    fn start_https(state: &Scratch, args: &[&str]) -> Option<Self> {
        if refuses_https(state, args) {
            None
        } else {
            Some(Self::start(state, args))
        }
    }

    fn start(state: &Scratch, args: &[&str]) -> Self {
        let mut child = Command::new(BIN)
            .args(args)
            .env("XDG_STATE_HOME", state.path())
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

/// Whether `start` with `args`, which ask for HTTPS, refuses to serve it. Azure Double keeps an
/// installation root only on Unix systems, where it can check that no other user can read or
/// change it, so it serves HTTPS only there: on other systems, `start` "names the problem on
/// standard error before any listener binds, and exits with status `1`" (docs/cli.md, "Serve a
/// listener over HTTPS" and "Manage the installation root"; docs/design/certificates.md). On a
/// Unix system this returns `false` without running anything. Elsewhere it runs `start`, checks
/// that refusal, that standard output is empty, and that the state directory is as it was, then
/// returns `true`.
fn refuses_https(state: &Scratch, args: &[&str]) -> bool {
    if cfg!(unix) {
        return false;
    }
    let root = state.path().join("azure-double");
    let root_existed = root.exists();
    let mut child = Command::new(BIN)
        .args(args)
        .env("XDG_STATE_HOME", state.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("azure-double-example starts");
    let mut stdout = child.stdout.take().expect("standard output is piped");
    let mut stderr = child.stderr.take().expect("standard error is piped");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let mut err = String::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = stderr.read_to_string(&mut err);
        let _ = sender.send((out, err));
    });
    let Ok((stdout, stderr)) = receiver.recv_timeout(HANG_LIMIT) else {
        let _ = child.kill();
        let _ = child.wait();
        panic!("start kept running instead of refusing HTTPS on a system that keeps no root");
    };
    let status = child.wait().expect("the server's status");
    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(
        stderr.starts_with(
            "Azure Double can't serve HTTPS: Azure Double keeps an installation root only on Unix \
             systems"
        ),
        "{stderr}"
    );
    assert!(stdout.is_empty(), "{stdout:?}");
    assert_eq!(root.exists(), root_existed, "{}", root.display());
    true
}

/// The port of an endpoint written `https://<name>:<port>/`. Port 0 means the server reported
/// the port it was asked for, not the one it's bound to.
fn https_port(endpoint: &Value, name: &str) -> u16 {
    endpoint
        .as_str()
        .and_then(|url| url.strip_prefix(&format!("https://{name}:")))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .filter(|port| *port != 0)
        .unwrap_or_else(|| panic!("{endpoint} is https://{name}:<bound port>/"))
}

/// The installation root, as `azure-double certificate export` prints it.
fn export_root(state: &Scratch) -> CertificateDer<'static> {
    let output = Command::new(BIN)
        .args(["certificate", "export"])
        .env("XDG_STATE_HOME", state.path())
        .output()
        .expect("azure-double-example runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    CertificateDer::from_pem_slice(&output.stdout).expect("the export is one PEM certificate")
}

/// A TLS client configuration that trusts only `roots`.
fn client(roots: &[&CertificateDer<'static>]) -> Arc<ClientConfig> {
    let mut store = RootCertStore::empty();
    for root in roots {
        store.add((*root).clone()).expect("a usable root");
    }
    let config = ClientConfig::builder_with_provider(Arc::new(ring_provider()))
        .with_safe_default_protocol_versions()
        .expect("the default protocol versions")
        .with_root_certificates(store)
        .with_no_client_auth();
    Arc::new(config)
}

fn ring_provider() -> rustls::crypto::CryptoProvider {
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 deprecates the ring provider, which Azure Double's listeners use"
    )]
    rustls::crypto::ring::default_provider()
}

/// Sends one HTTP/1.1 request over TLS, with `server_name` as the server name and `host` as the
/// `Host` header, to the listener on `port`. Returns the status code, the lowercase header block,
/// and the body, or the error that stopped the handshake or the exchange.
fn https_request(
    config: &Arc<ClientConfig>,
    port: u16,
    server_name: &str,
    host: &str,
    path: &str,
) -> std::io::Result<(u16, String, Vec<u8>)> {
    let name = ServerName::try_from(server_name.to_owned()).expect("a server name");
    let connection = ClientConnection::new(Arc::clone(config), name).expect("a client connection");
    let socket = TcpStream::connect(("127.0.0.1", port))?;
    socket.set_read_timeout(Some(HANG_LIMIT))?;
    let mut stream = StreamOwned::new(connection, socket);
    let head = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    let mut response = Vec::new();
    match stream.read_to_end(&mut response) {
        // A server may close the connection without a TLS close_notify once it has answered.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof && !response.is_empty() => {}
        other => {
            other?;
        }
    }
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
    Ok((status, head, response[end + 4..].to_vec()))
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

/// An operator's own certificate authority, with no name constraints, as the acceptance harness
/// creates for the Microsoft host names.
struct OperatorAuthority {
    key: EcdsaKey,
    params: CertificateParams,
    certificate: CertificateDer<'static>,
}

impl OperatorAuthority {
    fn new() -> Self {
        let key = EcdsaKey::generate();
        let mut params = CertificateParams::default();
        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, "Operator Test Root");
        params.distinguished_name = name;
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        params.serial_number = Some(key.serial_number());
        let certificate = params.self_signed(&key).expect("a root").der().clone();
        Self {
            key,
            params,
            certificate,
        }
    }

    fn certificate(&self) -> &CertificateDer<'static> {
        &self.certificate
    }

    /// Issues a server certificate for `name`, writes it and its key to PEM files in `scratch`,
    /// and returns the `--host-certificate` value that names them.
    fn issue_files(&self, scratch: &Scratch, name: &str) -> String {
        let key = EcdsaKey::generate();
        let mut params = CertificateParams::new(vec![name.to_owned()]).expect("a valid name");
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.serial_number = Some(key.serial_number());
        let issuer = Issuer::from_params(&self.params, &self.key);
        let certificate = params.signed_by(&key, &issuer).expect("a leaf");
        let certificate_file = scratch.write(
            &format!("{name}.pem"),
            &pem::encode(&pem::Pem::new("CERTIFICATE", certificate.der().to_vec())),
        );
        let key_file = scratch.write(
            &format!("{name}-key.pem"),
            &pem::encode(&pem::Pem::new("PRIVATE KEY", key.pkcs8.clone())),
        );
        format!(
            "{name}={},{}",
            certificate_file.display(),
            key_file.display()
        )
    }
}

/// An ECDSA P-256 key that signs certificates through ring.
struct EcdsaKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
    random: SystemRandom,
}

impl EcdsaKey {
    fn generate() -> Self {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random)
            .expect("a new key")
            .as_ref()
            .to_vec();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &pkcs8, &random)
            .expect("a usable key");
        Self {
            pair,
            pkcs8,
            random,
        }
    }

    /// A random, positive 16-byte certificate serial number. rcgen needs one to sign without its
    /// own random source.
    fn serial_number(&self) -> SerialNumber {
        let mut serial = [0; 16];
        self.random.fill(&mut serial).expect("random bytes");
        serial[0] = (serial[0] & 0x7f) | 0x01;
        SerialNumber::from_slice(&serial)
    }
}

impl PublicKeyData for EcdsaKey {
    fn der_bytes(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &PKCS_ECDSA_P256_SHA256
    }
}

impl SigningKey for EcdsaKey {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        let signature = self
            .pair
            .sign(&self.random, msg)
            .map_err(|ring::error::Unspecified| rcgen::Error::RingUnspecified)?;
        Ok(signature.as_ref().to_vec())
    }
}

/// A directory under the system's temporary directory, removed when dropped. It holds the
/// state directory and the operator's files.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let path = env::temp_dir().join(format!("azure-double-https-{}-{test}", process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).expect("a removable directory");
        }
        fs::create_dir_all(&path).expect("a new directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, contents).expect("a writable file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A leftover directory under the temporary directory does no harm.
        drop(fs::remove_dir_all(&self.0));
    }
}
