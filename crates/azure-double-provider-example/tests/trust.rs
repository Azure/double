//! A provider's own HTTPS client, built on `Origins::tls_client_config`, trusts what Azure Double
//! trusts with no setting of its own: the installation root that issues the listeners'
//! certificates, each certificate an operator gave with `--host-certificate`, and each root an
//! operator named with `--trust-root`. A certificate that follows the first in a
//! `--host-certificate` file, such as an intermediate, is only part of the listener's chain. The
//! client refuses any other server before it sends a request.
//! Over plain HTTP Azure Double records nothing to trust, so the client refuses every HTTPS
//! server. What it trusts changes at the next start, with the listeners' certificates.
//!
//! The sign-in authority, Microsoft Graph, and every vault share one HTTPS port, as a run on port
//! 443 has them. The servers outside Azure Double stand in for a test issuer that an override
//! names.

use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::sync::Arc;

use rustls::ClientConfig;
use serde_json::{Value, json};

#[path = "support/https.rs"]
#[expect(
    dead_code,
    reason = "these tests need the server and an operator's certificates, not management"
)]
mod support;

#[path = "support/ports.rs"]
mod ports;

#[path = "support/outside.rs"]
mod outside;

use outside::{DOCUMENT, Outside};
use ports::{start_on_free_ports, strings};
use support::{
    HANG_LIMIT, OperatorAuthority, Scratch, Server, client, export_root, https_port, https_request,
};

const GRAPH: &str = "graph.microsoft.com";
const VAULTS: &str = "*.vault.azure.net";

/// A server whose sign-in authority, Microsoft Graph, and vaults share one HTTPS port.
struct Shared {
    _server: Server,
    port: u16,
    resource_manager: u16,
    /// A client that trusts the installation root.
    client: Arc<ClientConfig>,
    /// The authority that issued the operator's certificates.
    operator: OperatorAuthority,
    /// The intermediate the operator's authority issued, which issued the vaults' certificate
    /// and follows it in its file.
    intermediate: OperatorAuthority,
    /// The files of the certificate for Microsoft Graph, which also names `localhost`.
    graph: (std::path::PathBuf, std::path::PathBuf),
    state: Scratch,
}

/// Starts the server, with `trust_root` given to `--trust-root` when it's set. Microsoft Graph's
/// file holds only the certificate the operator's root issued; the vaults' file holds the
/// certificate the intermediate issued and then the intermediate.
fn start_shared(test: &str, trust_root: bool) -> Option<Shared> {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let intermediate = operator.intermediate();
    let graph = operator.issue(&state, &[GRAPH, "localhost"], false);
    let vaults = intermediate.issue(&state, &[VAULTS], true);
    let root = operator.write_certificate(&state, "operator-root.pem");
    let files = [(GRAPH, &graph), (VAULTS, &vaults)].map(|(name, (certificate, key))| {
        format!("{name}={},{}", certificate.display(), key.display())
    });
    let (server, [port]) = start_on_free_ports(&state, |[port]| {
        let mut args = strings(&[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
        ]);
        for (option, host) in [
            ("--authority-origin", "localhost"),
            ("--graph-origin", GRAPH),
            ("--key-vault-origin", VAULTS),
        ] {
            args.extend([option.to_owned(), format!("https://{host}:{port}")]);
        }
        for file in &files {
            args.extend(strings(&["--host-certificate", file]));
        }
        if trust_root {
            args.extend(["--trust-root".to_owned(), root.display().to_string()]);
        }
        args.extend(strings(&["--output", "json"]));
        args
    })?;
    let resource_manager = https_port(&server.ready["endpoints"]["resourceManager"], "localhost");
    let client = client(&[&export_root(&state)]);
    Some(Shared {
        _server: server,
        port,
        resource_manager,
        client,
        operator,
        intermediate,
        graph,
        state,
    })
}

impl Shared {
    /// What the provider's own client answers for `url`: the status and the body.
    fn own_client(&self, url: &str) -> (u16, String) {
        let host = format!("localhost:{}", self.resource_manager);
        let (status, head, body) = https_request(
            &self.client,
            self.resource_manager,
            "localhost",
            &host,
            &own_client_path(url),
        )
        .expect("the Resource Manager listener answers over TLS");
        let body = String::from_utf8(body).expect("a text body");
        assert!(!head.is_empty(), "{body}");
        (status, body)
    }
}

/// The example provider's route that reads the URL in its `url` query parameter with its own
/// client.
fn own_client_path(url: &str) -> String {
    let encoded: String = url
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("/example/v1.0/own-client?url={encoded}")
}

/// With no trust setting, the provider's own client reads the sign-in authority's discovery
/// document over HTTPS from the shared port, whose certificate for `localhost` the installation
/// root issued.
#[test]
fn a_providers_own_client_trusts_the_installation_root_with_no_setting() {
    let Some(shared) = start_shared("trust-installation", false) else {
        return;
    };
    let url = format!(
        "https://localhost:{}/contoso/discovery/instance",
        shared.port
    );
    let (status, body) = shared.own_client(&url);
    assert_eq!(status, 200, "{body}");
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");
    assert_eq!(
        document,
        json!({
            "service": "authority",
            "host": format!("localhost:{}", shared.port),
            "tenant": "contoso",
            "query": null,
        })
    );
}

/// The provider's own client trusts the certificate an operator gave with `--host-certificate`
/// when a server outside Azure Double presents it for a name it lists, as a test issuer does that
/// presents Microsoft Graph's certificate at `localhost`. It trusts that certificate itself and
/// not its issuer, which no one named with `--trust-root`: it refuses the same certificate for a
/// name the certificate doesn't list, and another certificate the same root issued for
/// `localhost`, and sends neither server a request.
#[test]
fn a_providers_own_client_trusts_an_operators_certificate() {
    let Some(shared) = start_shared("trust-operator-certificate", false) else {
        return;
    };
    let (certificate, key) = &shared.graph;
    let outside = Outside::start(certificate, key);
    let (status, body) = shared.own_client(&format!("https://localhost:{}/keys", outside.port));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, DOCUMENT);
    assert_eq!(outside.answered(), 1);

    let unlisted = Outside::start(certificate, key);
    let url = format!("https://127.0.0.1:{}/keys", unlisted.port);
    let (status, body) = shared.own_client(&url);
    assert_eq!(status, 502, "{body}");
    assert!(
        body.starts_with(&format!("can't read {url}: invalid peer certificate: ")),
        "{body}"
    );
    assert_eq!(unlisted.answered(), 0);

    let (sibling, sibling_key) = shared.operator.issue(&shared.state, &["localhost"], false);
    let sibling = Outside::start(&sibling, &sibling_key);
    let url = format!("https://localhost:{}/keys", sibling.port);
    let (status, body) = shared.own_client(&url);
    assert_eq!(status, 502, "{body}");
    assert_eq!(
        body,
        format!("can't read {url}: invalid peer certificate: UnknownIssuer")
    );
    assert_eq!(sibling.answered(), 0);
}

/// The provider's own client trusts a root an operator named with `--trust-root`, so it trusts a
/// server certificate that root issued and Azure Double never saw.
#[test]
fn a_providers_own_client_trusts_a_root_an_operator_names() {
    let Some(shared) = start_shared("trust-operator-root", true) else {
        return;
    };
    let (certificate, key) = shared.operator.issue(&shared.state, &["localhost"], false);
    let outside = Outside::start(&certificate, &key);
    let (status, body) = shared.own_client(&format!("https://localhost:{}/keys", outside.port));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body, DOCUMENT);
    assert_eq!(outside.answered(), 1);
}

/// A certificate that follows the first in a `--host-certificate` file, here the intermediate that
/// issued the vaults' certificate, is part of the listener's chain and not something to trust.
/// The provider's own client refuses a server certificate that intermediate issued, and sends it
/// no request.
#[test]
fn a_providers_own_client_doesnt_trust_an_intermediate_in_a_certificate_file() {
    let Some(shared) = start_shared("trust-intermediate", false) else {
        return;
    };
    let (certificate, key) = shared
        .intermediate
        .issue(&shared.state, &["localhost"], false);
    let outside = Outside::start(&certificate, &key);
    let url = format!("https://localhost:{}/keys", outside.port);
    let (status, body) = shared.own_client(&url);
    assert_eq!(status, 502, "{body}");
    assert_eq!(
        body,
        format!("can't read {url}: invalid peer certificate: UnknownIssuer")
    );
    assert_eq!(outside.answered(), 0);
}

/// The provider's own client refuses a server whose certificate chains to a root that is neither
/// the installation root nor one an operator named, and sends it no request. The other root has
/// the same name as the operator's root, so only its key tells them apart.
#[test]
fn a_providers_own_client_refuses_any_other_root() {
    let Some(shared) = start_shared("trust-refuses", false) else {
        return;
    };
    let foreign = OperatorAuthority::new();
    let (certificate, key) = foreign.issue(&shared.state, &["localhost"], true);
    let outside = Outside::start(&certificate, &key);
    let url = format!("https://localhost:{}/keys", outside.port);
    let (status, body) = shared.own_client(&url);
    assert_eq!(status, 502, "{body}");
    assert!(
        body.starts_with(&format!("can't read {url}: invalid peer certificate: ")),
        "{body}"
    );
    assert_eq!(outside.answered(), 0);
}

/// Over plain HTTP the provider's own client reads the sign-in authority the same way, and refuses
/// every HTTPS server without connecting to it, since Azure Double recorded nothing to trust.
#[test]
fn a_providers_own_client_over_plain_http_trusts_nothing() {
    let state = Scratch::new("trust-http");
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
            "--key-vault-port",
            "0",
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let port = |name: &str| -> u16 {
        endpoints[name]
            .as_str()
            .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{} is http://127.0.0.1:<port>/", endpoints[name]))
    };
    let resource_manager = port("resourceManager");
    let authority = port("authority");

    let url = format!("http://127.0.0.1:{authority}/contoso/discovery/instance");
    let (status, body) = plain_get(resource_manager, &own_client_path(&url));
    assert_eq!(status, 200, "{body}");
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");
    assert_eq!(document["service"], "authority", "{body}");

    let operator = OperatorAuthority::new();
    let (certificate, key) = operator.issue(&state, &["localhost"], false);
    let outside = Outside::start(&certificate, &key);
    let url = format!("https://localhost:{}/keys", outside.port);
    let (status, body) = plain_get(resource_manager, &own_client_path(&url));
    assert_eq!(status, 502, "{body}");
    assert_eq!(
        body,
        format!("can't read {url}: Azure Double recorded no root or certificate to trust")
    );
    assert_eq!(outside.connections(), 0, "the client connected");
}

/// The provider's own client reaches only this machine: it connects to `localhost`, a name under
/// it, or a loopback address, and refuses any other host without resolving it.
#[test]
fn a_providers_own_client_refuses_a_host_that_isnt_local_without_resolving_it() {
    let state = Scratch::new("trust-local-only");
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
            "--key-vault-port",
            "0",
            "--output",
            "json",
        ],
    );
    let resource_manager = server.ready["endpoints"]["resourceManager"]
        .as_str()
        .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .expect("the Resource Manager endpoint is http://127.0.0.1:<port>/");
    for url in [
        "http://example.invalid:1/keys",
        "http://192.0.2.1:1/keys",
        "https://example.invalid/keys",
    ] {
        let (status, body) = plain_get(resource_manager, &own_client_path(url));
        assert_eq!(status, 502, "{body}");
        assert_eq!(
            body,
            format!(
                "can't read {url}: its host isn't localhost, a name under localhost, or a \
                 loopback address"
            )
        );
    }
}

/// What `azure-double start` trusts changes at the next start, for the listeners and for every
/// provider together. Between two starts on one state directory, the installation root is
/// replaced, as `azure-double certificate rotate` replaces it, and the file `--trust-root` names
/// gets another root. The first server keeps running with what it read. The second presents a
/// certificate only the new installation root issued, and its provider's own client trusts the new
/// installation root and the new named root, and refuses the first server and a server certificate
/// the old named root issued, without sending either a request.
#[test]
fn what_azure_double_trusts_changes_at_the_next_start() {
    let state = Scratch::new("trust-next-start");
    let old_named = OperatorAuthority::new();
    let new_named = OperatorAuthority::new().intermediate();
    let named_file = old_named.write_certificate(&state, "run-root.pem");
    let named_path = named_file.display().to_string();
    let args = [
        "start",
        "--portal-port",
        "0",
        "--resource-manager-origin",
        "https://localhost:0",
        "--authority-origin",
        "https://localhost:0",
        "--graph-port",
        "0",
        "--key-vault-port",
        "0",
        "--trust-root",
        named_path.as_str(),
        "--output",
        "json",
    ];
    let Some(first) = Server::start_https(&state, &args) else {
        return;
    };
    let old_root = export_root(&state);
    let first_authority = https_port(&first.ready["endpoints"]["authority"], "localhost");
    let first_url = format!("https://localhost:{first_authority}/contoso/discovery/instance");
    let (from_old, old_key) = old_named.issue(&state, &["localhost"], false);
    let (from_new, new_key) = new_named.issue(&state, &["localhost"], false);
    let old_outside = Outside::start(&from_old, &old_key);
    let old_url = format!("https://localhost:{}/keys", old_outside.port);
    let new_outside = Outside::start(&from_new, &new_key);
    let new_url = format!("https://localhost:{}/keys", new_outside.port);

    // Before the change, the first server's provider trusts the old roots.
    let first_resource_manager =
        https_port(&first.ready["endpoints"]["resourceManager"], "localhost");
    let trusts_old = client(&[&old_root]);
    let (status, body) = own_client(&trusts_old, first_resource_manager, &old_url);
    assert_eq!((status, body.as_str()), (200, DOCUMENT));

    std::fs::remove_file(
        state
            .path()
            .join("azure-double")
            .join("installation-root.pem"),
    )
    .expect("the installation root is in the state directory");
    std::fs::write(
        &named_file,
        pem::encode(&pem::Pem::new(
            "CERTIFICATE",
            new_named.certificate().to_vec(),
        )),
    )
    .expect("the named root is replaced");
    let second = Server::start_https(&state, &args).expect("HTTPS ran the first time");
    let new_root = export_root(&state);
    assert_ne!(
        new_root, old_root,
        "the next start made a new installation root"
    );
    let second_resource_manager =
        https_port(&second.ready["endpoints"]["resourceManager"], "localhost");
    let second_authority = https_port(&second.ready["endpoints"]["authority"], "localhost");

    // The listener presents a certificate the new installation root issued, and only that.
    let host = format!("localhost:{second_resource_manager}");
    assert!(
        https_request(
            &trusts_old,
            second_resource_manager,
            "localhost",
            &host,
            "/example/v1.0/origins"
        )
        .is_err(),
        "a client that trusts only the old installation root refuses the second server"
    );
    let trusts_new = client(&[&new_root]);

    // The provider trusts the new roots and refuses the old ones.
    let second_url = format!("https://localhost:{second_authority}/contoso/discovery/instance");
    let (status, body) = own_client(&trusts_new, second_resource_manager, &second_url);
    assert_eq!(status, 200, "{body}");
    let (status, body) = own_client(&trusts_new, second_resource_manager, &new_url);
    assert_eq!((status, body.as_str()), (200, DOCUMENT));
    for (url, refused) in [(&first_url, None), (&old_url, Some(&old_outside))] {
        let (status, body) = own_client(&trusts_new, second_resource_manager, url);
        assert_eq!(status, 502, "{url}: {body}");
        assert_eq!(
            body,
            format!("can't read {url}: invalid peer certificate: UnknownIssuer")
        );
        if let Some(outside) = refused {
            assert_eq!(outside.answered(), 1, "only the request before the change");
        }
    }
    drop(first);
}

/// What the provider's own client on the Resource Manager listener at `port` answers for `url`,
/// through a client that trusts what `trusts` does: the status and the body.
fn own_client(trusts: &Arc<ClientConfig>, port: u16, url: &str) -> (u16, String) {
    let host = format!("localhost:{port}");
    let (status, _head, body) =
        https_request(trusts, port, "localhost", &host, &own_client_path(url))
            .expect("the Resource Manager listener answers over TLS");
    (status, String::from_utf8(body).expect("a text body"))
}

/// Sends one plain-HTTP `GET` and returns the status code and the body.
fn plain_get(port: u16, path: &str) -> (u16, String) {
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
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("the response is text");
    let (head, body) = response
        .split_once("\r\n\r\n")
        .expect("the response has a header block");
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    (status, body.to_owned())
}

/// The exact-leaf trust path matches a server's certificate byte for byte against one an operator
/// gave with `--host-certificate`, so it never asks `WebPKI` whether the certificate chains to a
/// root; nothing else in the handshake checks the certificate's validity period. The provider's
/// own client refuses a server presenting that exact certificate once it's expired, and sends it
/// no request.
#[test]
fn a_providers_own_client_refuses_an_expired_operators_certificate() {
    refuses_outside_the_validity_period("trust-expired", OperatorAuthority::issue_expired);
}

/// As above, before the certificate's validity period starts.
#[test]
fn a_providers_own_client_refuses_an_operators_certificate_not_yet_valid() {
    refuses_outside_the_validity_period(
        "trust-not-yet-valid",
        OperatorAuthority::issue_not_yet_valid,
    );
}

/// Starts a server whose `--host-certificate` lists both `localhost` and `operator.example`, and
/// is filed under `operator.example` so loading it doesn't refuse it as a local name the
/// installation root alone certifies, and is outside its validity period, as `issue` makes it.
/// Checks that the provider's own client refuses a server that presents that exact certificate
/// for `localhost`, and sends it no request.
fn refuses_outside_the_validity_period(
    test: &str,
    issue: fn(&OperatorAuthority, &Scratch, &[&str]) -> (std::path::PathBuf, std::path::PathBuf),
) {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let (certificate, key) = issue(&operator, &state, &["operator.example", "localhost"]);
    let file = format!(
        "operator.example={},{}",
        certificate.display(),
        key.display()
    );
    let args = [
        "start",
        "--portal-port",
        "0",
        "--resource-manager-origin",
        "https://localhost:0",
        "--authority-origin",
        "https://localhost:0",
        "--graph-port",
        "0",
        "--key-vault-port",
        "0",
        "--host-certificate",
        file.as_str(),
        "--output",
        "json",
    ];
    let Some(server) = Server::start_https(&state, &args) else {
        return;
    };
    let resource_manager = https_port(&server.ready["endpoints"]["resourceManager"], "localhost");
    let trusts = client(&[&export_root(&state)]);
    let outside = Outside::start(&certificate, &key);
    let url = format!("https://localhost:{}/keys", outside.port);
    let (status, body) = own_client(&trusts, resource_manager, &url);
    assert_eq!(status, 502, "{body}");
    assert!(
        body.starts_with(&format!("can't read {url}: invalid peer certificate: ")),
        "{body}"
    );
    assert_eq!(outside.answered(), 0);
}
