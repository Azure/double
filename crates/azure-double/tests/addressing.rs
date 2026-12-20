//! Runs `azure-double start` and `azure-double certificate names` with each `--addressing` and
//! checks the names each serves: the default, where each service is at `https://localhost:<port>`
//! with the public cloud's identities, and Azure Double's own cloud, where each service is at
//! `https://<service>.<name-suffix>:<port>` with identities derived from the suffix. Every name
//! is certified by a leaf from the installation root, so a client that trusts only that root
//! reaches each one.
//!
//! The test that runs each addressing's defaults binds the documented ports 7401 to 7404, so it
//! runs them one after another in one test.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "support/unseeded.rs"]
mod unseeded;

#[path = "support/tls_client.rs"]
mod tls_client;

use std::io::{BufRead as _, BufReader, Read as _};
use std::net::TcpStream;
use std::process::{Child, Output, Stdio};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{CertificateError, ClientConfig, ClientConnection};
use serde_json::{Value, json};
use tls_client::{StateHome, client, exchange_at, export_root, get, get_at};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
const METADATA: &str = "/metadata/endpoints?api-version=2022-09-01";
const TENANT: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn each_addressing_serves_its_names_over_https_with_its_profile() {
    let state = StateHome::new("addressing-defaults");

    let server = Server::start(&state, &["--portal-port", "0", "--key-vault-port", "0"]);
    let endpoints = &server.ready["endpoints"];
    assert_eq!(endpoints["resourceManager"], "https://localhost:7401/");
    assert_eq!(endpoints["authority"], "https://localhost:7402/");
    assert_eq!(endpoints["graph"], "https://localhost:7403/");
    let trusts_root = client(&export_root(BIN, &state));
    let metadata = published(get(&trusts_root, 7401, METADATA));
    assert_eq!(metadata["name"], "AzureDouble", "{metadata}");
    assert_eq!(
        metadata["authentication"]["audiences"][0], "https://management.core.windows.net/",
        "{metadata}"
    );
    drop(server);

    for suffix in ["azure-double.localhost", "other.localhost"] {
        let mut args = vec!["--addressing", "named", "--portal-port", "0"];
        if suffix != "azure-double.localhost" {
            args.extend(["--name-suffix", suffix]);
        }
        let server = Server::start(&state, &args);
        let endpoints = &server.ready["endpoints"];
        for (endpoint, service, port) in [
            ("resourceManager", "management", 7401),
            ("authority", "login", 7402),
            ("graph", "graph", 7403),
            ("keyVault", "*.vault", 7404),
        ] {
            assert_eq!(
                endpoints[endpoint],
                format!("https://{service}.{suffix}:{port}/"),
                "{endpoints}"
            );
        }
        let management = format!("management.{suffix}");
        let metadata = published(get_at(&trusts_root, &management, 7401, METADATA));
        assert_eq!(metadata["name"], suffix, "{metadata}");
        assert_eq!(
            metadata["authentication"]["audiences"],
            json!([format!("https://{management}/")]),
            "{metadata}"
        );
        assert_eq!(
            metadata["suffixes"]["keyVaultDns"],
            format!("vault.{suffix}:7404"),
            "{metadata}"
        );
        for (name, port) in [
            (format!("login.{suffix}"), 7402),
            (format!("graph.{suffix}"), 7403),
            (format!("contoso.vault.{suffix}"), 7404),
        ] {
            reaches(&trusts_root, &name, port);
        }
        name_the_vault(&server, "contoso");
        let (status, head, _) = exchange_at(
            &trusts_root,
            &format!("contoso.vault.{suffix}"),
            7404,
            "/secrets/greeting?api-version=7.5",
        );
        assert_eq!(status, 401, "{head}");
        assert!(
            head.contains(&format!(
                r#"resource="https://vault.{suffix}:7404", scope="https://vault.{suffix}:7404/.default""#
            )),
            "a vault under {suffix} challenges for vault.{suffix}: {head}"
        );
    }
}

/// An origin under the name suffix gets its certificate from the installation root, as each
/// default origin does, so it needs no `--host-certificate`.
#[test]
fn an_origin_under_the_name_suffix_is_certified_by_the_installation_root() {
    let state = StateHome::new("addressing-explicit-origin");
    let server = Server::start(
        &state,
        &[
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--key-vault-port",
            "0",
            "--graph-origin",
            "https://graph.azure-double.localhost:0",
        ],
    );
    let port = server.ready["endpoints"]["graph"]
        .as_str()
        .and_then(|url| url.strip_prefix("https://graph.azure-double.localhost:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or_else(|| panic!("{} reports the Graph origin", server.ready));
    let trusts_root = client(&export_root(BIN, &state));
    reaches(&trusts_root, "graph.azure-double.localhost", port);
}

/// Each HTTPS listener presents a leaf from the installation root for its own names only, so a
/// client that reaches one listener by another listener's name rejects the handshake instead of
/// reaching the wrong service.
#[test]
fn each_listener_presents_a_leaf_only_for_its_own_names() {
    let state = StateHome::new("addressing-listener-leaves");
    let server = Server::start(
        &state,
        &[
            "--addressing",
            "named",
            "--name-suffix",
            "leaves.localhost",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
            "--authority-port",
            "0",
            "--graph-origin",
            "https://graph.leaves.localhost:0",
            "--key-vault-origin",
            "https://*.vault.leaves.localhost:0",
        ],
    );
    let port = |endpoint: &str| {
        let url = server.ready["endpoints"][endpoint].as_str().unwrap_or("");
        url.trim_end_matches('/')
            .rsplit_once(':')
            .and_then(|(_, port)| port.parse::<u16>().ok())
            .unwrap_or_else(|| panic!("{} reports the {endpoint} origin", server.ready))
    };
    let (graph, key_vault) = (port("graph"), port("keyVault"));
    assert_ne!(graph, key_vault, "{}", server.ready);
    let trusts_root = client(&export_root(BIN, &state));
    for (name, port) in [
        ("graph.leaves.localhost", graph),
        ("contoso.vault.leaves.localhost", key_vault),
    ] {
        handshake_at(&trusts_root, name, port)
            .unwrap_or_else(|error| panic!("{name}:{port}: {error}"));
    }
    for (name, port) in [
        ("graph.leaves.localhost", key_vault),
        ("contoso.vault.leaves.localhost", graph),
    ] {
        let refused = handshake_at(&trusts_root, name, port);
        assert!(
            matches!(
                refused,
                Err(rustls::Error::InvalidCertificate(
                    CertificateError::NotValidForName
                        | CertificateError::NotValidForNameContext { .. }
                ))
            ),
            "{name}:{port}: {refused:?}"
        );
    }
}

#[test]
fn certificate_names_lists_the_names_each_addressing_serves() {
    let output = run(&["certificate", "names"]);
    assert_eq!(stdout(&output), "localhost\n127.0.0.1\n::1\n");

    let output = run(&["certificate", "names", "--addressing", "named"]);
    assert_eq!(
        stdout(&output),
        "localhost\n127.0.0.1\n::1\nmanagement.azure-double.localhost\n\
         login.azure-double.localhost\ngraph.azure-double.localhost\n\
         *.vault.azure-double.localhost\n"
    );

    let output = run(&[
        "certificate",
        "names",
        "--addressing",
        "named",
        "--name-suffix",
        "other.localhost",
        "--output",
        "json",
    ]);
    let names: Value = serde_json::from_str(&stdout(&output)).expect("the names are JSON");
    assert_eq!(
        names,
        json!([
            "localhost",
            "127.0.0.1",
            "::1",
            "management.other.localhost",
            "login.other.localhost",
            "graph.other.localhost",
            "*.vault.other.localhost"
        ])
    );
}

#[test]
fn an_addressing_or_name_suffix_that_cant_be_served_is_refused() {
    let ports = [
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
    ];
    for (args, message) in [
        (
            vec!["--addressing", "nowhere"],
            "Invalid addressing \"nowhere\". Run 'azure-double start --help' for usage.\n",
        ),
        (
            vec!["--name-suffix", "other.localhost"],
            "--name-suffix needs --addressing named, since only Azure Double's own cloud names \
             its services under a suffix. Run 'azure-double start --help' for usage.\n",
        ),
        (
            vec!["--addressing", "named", "--name-suffix", "example.com"],
            "The name suffix 'example.com' must be a lowercase DNS name that ends in .localhost, \
             such as azure-double.localhost. Run 'azure-double start --help' for usage.\n",
        ),
    ] {
        let mut start = vec!["start"];
        start.extend(ports);
        start.extend(&args);
        let output = run(&start);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), message, "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
    let output = run(&["certificate", "names", "--name-suffix", "other.localhost"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .starts_with("--name-suffix needs --addressing named"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Azure Double names every service it serves under the name suffix, or at `localhost`, so it
/// refuses an origin or a certificate name under `.localhost` but outside the suffix, and names
/// the one under the suffix to use instead.
#[test]
fn a_name_under_localhost_outside_the_name_suffix_is_refused() {
    for (args, message) in [
        (
            vec!["--graph-origin", "https://graph.localhost:0"],
            "The Microsoft Graph origin https://graph.localhost:0 must use localhost, 127.0.0.1, \
             or a name under azure-double.localhost, the name suffix. Use \
             https://graph.azure-double.localhost:0 instead.",
        ),
        (
            vec!["--key-vault-origin", "https://*.vault.localhost:0"],
            "The Key Vault origin https://*.vault.localhost:0 must use localhost, 127.0.0.1, or a \
             name under azure-double.localhost, the name suffix. Use \
             https://*.vault.azure-double.localhost:0 instead.",
        ),
        (
            vec![
                "--addressing",
                "named",
                "--name-suffix",
                "other.localhost",
                "--graph-origin",
                "https://graph.azure-double.localhost:0",
            ],
            "The Microsoft Graph origin https://graph.azure-double.localhost:0 must use \
             localhost, 127.0.0.1, or a name under other.localhost, the name suffix. Use \
             https://graph.other.localhost:0 instead.",
        ),
        (
            vec![
                "--graph-origin",
                "https://localhost:0",
                "--host-certificate",
                "contoso.localhost=missing.pem,missing-key.pem",
            ],
            "--host-certificate name contoso.localhost must be localhost or a name under \
             azure-double.localhost, the name suffix. Use contoso.azure-double.localhost instead.",
        ),
        (
            vec![
                "--key-vault-origin",
                "https://*.vault.azure-double.localhost:0",
                "--host-certificate",
                "*.vault.localhost=missing.pem,missing-key.pem",
            ],
            "--host-certificate name *.vault.localhost must be localhost or a name under \
             azure-double.localhost, the name suffix. Use *.vault.azure-double.localhost instead.",
        ),
    ] {
        let mut start = vec!["start", "--portal-port", "0"];
        for (port, origin) in [
            ("--resource-manager-port", "--resource-manager-origin"),
            ("--authority-port", "--authority-origin"),
            ("--graph-port", "--graph-origin"),
            ("--key-vault-port", "--key-vault-origin"),
        ] {
            if !args.contains(&origin) {
                start.extend([port, "0"]);
            }
        }
        start.extend(&args);
        let output = run(&start);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("{message} Run 'azure-double start --help' for usage.\n"),
            "{args:?}"
        );
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}

/// A TLS client that trusts only the installation root reaches `name` on `port`: the listener
/// presents a certificate for that name and answers over HTTP.
fn reaches(trusts_root: &Arc<ClientConfig>, name: &str, port: u16) {
    let (status, body) = get_at(trusts_root, name, port, "/");
    assert!(
        (200..600).contains(&status),
        "{name}:{port} answers: {status} {}",
        String::from_utf8_lossy(&body)
    );
}

/// Completes a TLS handshake for `name` with the listener on `port` of 127.0.0.1, as a client that
/// resolves `name` to loopback does, and returns the client's verdict on the listener's
/// certificate.
fn handshake_at(
    trusts_root: &Arc<ClientConfig>,
    name: &str,
    port: u16,
) -> Result<(), rustls::Error> {
    let server_name = ServerName::try_from(name.to_owned()).expect("a server name");
    let mut connection =
        ClientConnection::new(Arc::clone(trusts_root), server_name).expect("a client connection");
    let mut socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    socket
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    while connection.is_handshaking() {
        if let Err(error) = connection.complete_io(&mut socket) {
            return Err(error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<rustls::Error>())
                .cloned()
                .unwrap_or_else(|| panic!("{name}:{port}: the handshake failed in I/O: {error}")));
        }
    }
    Ok(())
}

/// Imports a tenant and configures the vault through `server`'s portal with the management
/// commands, naming it `vault_name`, the one name the vault answers under its wildcard origin.
/// The vault's authority must be at `localhost` or `127.0.0.1`, so it's the authority listener's
/// port at `localhost`; a request without a token never reaches it.
fn name_the_vault(server: &Server, vault_name: &str) {
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal address");
    let authority = "https://localhost:7402/";
    let tenant = json!({"organization": {"id": TENANT}}).to_string();
    stdout(&run(&[
        "tenant",
        "import",
        "--document",
        &tenant,
        "--portal",
        portal,
    ]));
    let vault = json!({
        "tenant": TENANT,
        "authority": authority,
        "vaultName": vault_name,
        "grants": {},
    })
    .to_string();
    stdout(&run(&[
        "key",
        "vault",
        "configure",
        "--document",
        &vault,
        "--portal",
        portal,
    ]));
}

fn published((status, body): (u16, Vec<u8>)) -> Value {
    let body = String::from_utf8_lossy(&body);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap_or_else(|error| panic!("{error}: {body}"))
}

fn run(args: &[&str]) -> Output {
    unseeded::command(BIN)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double runs")
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).expect("standard output is UTF-8")
}

/// A server started by a test with `--output json`, with the JSON object from its first line.
/// Dropping it kills and reaps the process, which frees its ports.
struct Server {
    child: Child,
    ready: Value,
}

impl Server {
    fn start(state: &StateHome, args: &[&str]) -> Self {
        let (name, value) = state.variable();
        let mut child = unseeded::command(BIN)
            .arg("start")
            .args(args)
            .args(["--output", "json"])
            .env(name, value)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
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
                panic!("{args:?}: the server printed no first line ({other:?}): {stderr}");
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
