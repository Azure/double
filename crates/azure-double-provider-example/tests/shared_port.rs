//! Runs `start` with the sign-in authority, Microsoft Graph, and every vault under
//! `vault.azure.net` on one HTTPS port, in an executable that adds the example provider.
//! Released clients reach Microsoft Graph and every vault on port 443, and MSAL.NET sends instance
//! discovery to `login.microsoftonline.com` on the authority's port or on port 443, so they have to
//! share it. The tests check that the one listener presents each host's certificate, sends each
//! request to the provider of the host it names, and refuses requests for names it doesn't serve.
//! They also check that no listener presents a certificate for a name only another listener has.
//!
//! The operator's own root certifies the Microsoft names, as the acceptance harness's does.

use std::io::{self, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use serde_json::{Value, json};

#[path = "support/https.rs"]
mod support;

use support::{
    HANG_LIMIT, OperatorAuthority, Scratch, Server, client, export_root, https_port, https_request,
};

const GRAPH: &str = "graph.microsoft.com";
const VAULTS: &str = "*.vault.azure.net";
const LOGIN: &str = "login.microsoftonline.com";
/// The query of the instance discovery request that MSAL.NET 4.90.1 sent for an authority at
/// `https://localhost:18443`, with a made-up tenant.
const DISCOVERY_QUERY: &str = "api-version=1.1&authorization_endpoint=https%3A%2F%2Flocalhost%3A18443%2F\
                               aaaabbbb-0000-cccc-1111-dddd2222eeee%2Foauth2%2Fv2.0%2Fauthorize";

/// A server with the sign-in authority, Microsoft Graph, and Key Vault sharing one port, a client
/// that trusts the operator's root and the installation root, and a client that trusts only the
/// operator's root.
struct Shared {
    server: Server,
    port: u16,
    client: Arc<ClientConfig>,
    operator: Arc<ClientConfig>,
    _state: Scratch,
}

/// Ports no listener uses right now, each a different one. Port 0 can't be shared, since the
/// operating system picks a different port for each listener given it.
fn free_ports<const N: usize>() -> [u16; N] {
    let listeners = [(); N].map(|()| TcpListener::bind(("127.0.0.1", 0)).expect("a free port"));
    listeners.map(|listener| listener.local_addr().expect("an address").port())
}

fn start_shared(test: &str) -> Shared {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let graph = operator.issue_files(&state, GRAPH);
    let vaults = operator.issue_files(&state, VAULTS);
    let login = operator.issue_files(&state, LOGIN);
    let [port] = free_ports();
    let authority_origin = format!("https://{LOGIN}:{port}");
    let graph_origin = format!("https://{GRAPH}:{port}");
    let vault_origin = format!("https://{VAULTS}:{port}");
    let server = Server::start(
        &state,
        &[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
            "--authority-origin",
            &authority_origin,
            "--graph-origin",
            &graph_origin,
            "--key-vault-origin",
            &vault_origin,
            "--host-certificate",
            &graph,
            "--host-certificate",
            &vaults,
            "--host-certificate",
            &login,
            "--output",
            "json",
        ],
    );
    let client = client(&[operator.certificate(), &export_root(&state)]);
    let operator = support::client(&[operator.certificate()]);
    Shared {
        server,
        port,
        client,
        operator,
        _state: state,
    }
}

/// The `hosts` entry `start` reports for a service.
fn host_entry<'a>(ready: &'a Value, service: &str) -> &'a Value {
    ready["hosts"]
        .as_array()
        .and_then(|hosts| hosts.iter().find(|host| host["service"] == service))
        .unwrap_or_else(|| panic!("no {service} entry in {ready}"))
}

#[test]
fn readiness_lists_every_host_on_the_shared_port() {
    let Shared {
        server,
        port,
        _state,
        ..
    } = start_shared("shared-port-readiness");
    let ready = &server.ready;
    for (service, host) in [("authority", LOGIN), ("graph", GRAPH), ("keyVault", VAULTS)] {
        assert_eq!(
            ready["endpoints"][service],
            format!("https://{host}:{port}/"),
            "{ready}"
        );
        let entry = host_entry(ready, service);
        assert_eq!(entry["scheme"], "https", "{entry}");
        assert_eq!(entry["host"], host, "{entry}");
        assert_eq!(entry["port"], port, "{entry}");
    }
    // An HTTPS origin with another port keeps its own listener.
    let resource_manager = https_port(&ready["endpoints"]["resourceManager"], "localhost");
    assert_ne!(resource_manager, port, "{ready}");
    let entry = host_entry(ready, "resourceManager");
    assert_eq!(entry["host"], "localhost", "{entry}");
    assert_eq!(entry["port"], resource_manager, "{entry}");
}

#[test]
fn each_name_on_the_shared_port_reaches_its_own_provider() {
    let Shared {
        server: _server,
        port,
        client,
        _state,
        ..
    } = start_shared("shared-port-routes");

    let host = format!("{LOGIN}:{port}");
    let (status, head, body) =
        https_request(&client, port, LOGIN, &host, "/example/v1.0/authority/host")
            .expect("the sign-in authority answers");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());

    // A client leaves the default port out of Host, and names any other port.
    for host in [GRAPH.to_owned(), format!("{GRAPH}:{port}")] {
        let (status, head, body) =
            https_request(&client, port, GRAPH, &host, "/example/v1.0/graph/host")
                .unwrap_or_else(|error| panic!("{host}: {error}"));
        assert_eq!(status, 200, "{host}: {head}");
        assert_eq!(body, host.as_bytes());
    }

    // The wildcard covers every vault, whatever the case of its name.
    for vault in ["contoso-kv", "Fabrikam"] {
        let name = format!("{vault}.vault.azure.net");
        let host = format!("{name}:{port}");
        let (status, head, body) = https_request(&client, port, &name, &host, "/example/v1.0/host")
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(status, 200, "{name}: {head}");
        assert_eq!(body, host.as_bytes());
    }

    // Each request reaches only its own host's routes. Another host's path is unrouted there, so
    // it gets the `501` answer with an Azure error body.
    let vault = "contoso-kv.vault.azure.net";
    for (name, path) in [
        (GRAPH, "/example/v1.0/host"),
        (vault, "/example/v1.0/graph/host"),
        (LOGIN, "/example/v1.0/graph/host"),
    ] {
        let (status, head, body) =
            https_request(&client, port, name, name, path).expect("the listener answers");
        assert_eq!(status, 501, "{name}{path}: {head}");
        let error: Value = serde_json::from_slice(&body).expect("the body is an Azure error");
        assert_eq!(error["error"]["code"], "NotImplemented", "{name}{path}");
    }
}

/// MSAL.NET 4.90.1 sends instance discovery for an authority whose host isn't a Microsoft cloud's,
/// such as `localhost:18443`, to `login.microsoftonline.com` on port 443, with no port in `Host`
/// (`NetworkMetadataProvider.ComputeHttpEndpoint`). Microsoft Graph serves port 443 too, so the
/// shared listener has to send that request to the authority, not to Graph.
#[test]
fn msal_instance_discovery_reaches_the_authority_not_graph() {
    let Shared {
        server: _server,
        port,
        operator,
        _state,
        ..
    } = start_shared("shared-port-discovery");
    let path = discovery_path();

    // The client trusts only the operator's root, which certifies `login.microsoftonline.com`.
    let (status, head, body) =
        https_request(&operator, port, LOGIN, LOGIN, &path).expect("the authority answers");
    assert_eq!(status, 200, "{head}");
    let received: Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        received,
        json!({"service": "authority", "host": LOGIN, "tenant": "common", "query": DISCOVERY_QUERY})
    );

    // Microsoft Graph serves the same path, and gets the request only when it names Graph.
    let (status, head, body) =
        https_request(&operator, port, GRAPH, GRAPH, &path).expect("Microsoft Graph answers");
    assert_eq!(status, 200, "{head}");
    let received: Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(received["service"], "graph", "{received}");
}

/// RFC 9110, section 7.4: a server rejects a request for an origin the connection can't serve,
/// and 421 (Misdirected Request) tells the client to retry on a new connection.
#[test]
fn the_shared_port_refuses_names_it_doesnt_serve() {
    let Shared {
        server: _server,
        port,
        client,
        _state,
        ..
    } = start_shared("shared-port-misdirected");

    // The connection's certificate covers Microsoft Graph, not the vault the request names.
    let vault = "contoso-kv.vault.azure.net";
    let misdirected = [
        (GRAPH, vault),
        (vault, GRAPH),
        (LOGIN, GRAPH),
        // The installation root's leaf covers these names, but no service here has them.
        ("localhost", "localhost"),
        // A client that connects to an IP address sends no server name.
        ("127.0.0.1", "127.0.0.1"),
    ];
    for (server_name, host) in misdirected {
        let (status, head, body) =
            https_request(&client, port, server_name, host, "/example/v1.0/host")
                .unwrap_or_else(|error| panic!("{server_name} {host}: {error}"));
        assert_eq!(status, 421, "{server_name} {host}: {head}");
        assert_eq!(body, b"Misdirected request.\n");
    }

    // A wildcard covers exactly one label, so neither name gets a certificate that covers it.
    for name in ["a.b.vault.azure.net", "vault.azure.net"] {
        let refused = https_request(&client, port, name, name, "/example/v1.0/host");
        assert!(refused.is_err(), "{name}: {refused:?}");
    }
}

/// A client that waits for `100 Continue` before it sends a body gets the 421 instead, so it never
/// sends a body that no service reads.
#[test]
fn a_misdirected_request_gets_421_before_its_body_is_sent() {
    let Shared {
        server: _server,
        port,
        client,
        _state,
        ..
    } = start_shared("shared-port-misdirected-continue");

    let name = ServerName::try_from(GRAPH).expect("a server name");
    let connection = ClientConnection::new(client, name).expect("a client connection");
    let socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    socket
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut stream = StreamOwned::new(connection, socket);
    // The certificate covers Microsoft Graph, not the vault the request names.
    let head = "PUT /example/v1.0/echo HTTP/1.1\r\nHost: contoso-kv.vault.azure.net\r\n\
                Content-Length: 1024\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n";
    stream.write_all(head.as_bytes()).expect("the head is sent");
    let mut status_line = [0; 12];
    stream
        .read_exact(&mut status_line)
        .expect("the listener answers before the body");
    assert_eq!(
        String::from_utf8_lossy(&status_line),
        "HTTP/1.1 421",
        "the listener asked for the body of a request it refuses"
    );
}

/// The path and query of MSAL.NET's instance discovery request.
fn discovery_path() -> String {
    format!("/common/discovery/instance?{DISCOVERY_QUERY}")
}

/// Starts a server with `args` after `start`, certificates from an operator's root for the sign-in
/// authority, Microsoft Graph, and every vault, and the other listeners on ports the operating
/// system picks. Returns it with a client that trusts the operator's root and the installation
/// root.
fn start_with(test: &str, args: &[&str]) -> (Server, Arc<ClientConfig>, Scratch) {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let files = [GRAPH, VAULTS, LOGIN].map(|name| operator.issue_files(&state, name));
    let mut all = vec![
        "start",
        "--portal-port",
        "0",
        "--resource-manager-port",
        "0",
    ];
    all.extend_from_slice(args);
    for file in &files {
        all.extend(["--host-certificate", file.as_str()]);
    }
    all.extend(["--output", "json"]);
    let server = Server::start(&state, &all);
    let client = client(&[operator.certificate(), &export_root(&state)]);
    (server, client, state)
}

/// Checks that the client refused the handshake because the certificate the listener presented
/// doesn't cover the name the client asked for.
fn assert_wrong_name(result: io::Result<(u16, String, Vec<u8>)>, case: &str) {
    match result {
        Err(error) => assert!(
            error.to_string().contains("not valid for name"),
            "{case}: {error}"
        ),
        Ok((status, head, body)) => panic!(
            "{case}: the handshake succeeded and the listener answered {status}: {head}\n{}",
            String::from_utf8_lossy(&body)
        ),
    }
}

/// A listener presents an operator's certificate only for a name that one of its services has.
/// Otherwise a Microsoft Graph client that reaches the port that only Key Vault has would complete
/// the handshake with Graph's certificate, and Key Vault would answer its request.
#[test]
fn a_listener_presents_no_certificate_for_another_listeners_host() {
    let [vaults, graph] = free_ports();
    let graph_origin = format!("https://{GRAPH}:{graph}");
    let vault_origin = format!("https://{VAULTS}:{vaults}");
    let (_server, client, _state) = start_with(
        "foreign-name",
        &[
            "--authority-port",
            "0",
            "--graph-origin",
            &graph_origin,
            "--key-vault-origin",
            &vault_origin,
        ],
    );

    let refused = https_request(&client, vaults, GRAPH, GRAPH, "/v1.0/me");
    assert_wrong_name(refused, "graph.microsoft.com on the Key Vault port");
    let refused = https_request(
        &client,
        graph,
        "contoso.vault.azure.net",
        "contoso.vault.azure.net",
        "/",
    );
    assert_wrong_name(refused, "a vault on the Microsoft Graph port");

    // Each service still answers its own name on its own port.
    let host = format!("{GRAPH}:{graph}");
    let (status, head, _) = https_request(&client, graph, GRAPH, &host, "/example/v1.0/graph/host")
        .expect("Microsoft Graph answers");
    assert_eq!(status, 200, "{head}");
    let vault = "contoso.vault.azure.net";
    let host = format!("{vault}:{vaults}");
    let (status, head, _) = https_request(&client, vaults, vault, &host, "/example/v1.0/host")
        .expect("Key Vault answers");
    assert_eq!(status, 200, "{head}");
}

/// MSAL.NET 4.90.1 sends instance discovery for an authority at `localhost` to
/// `login.microsoftonline.com` on port 443, the port of Microsoft Graph and the vaults. When the
/// authority isn't on that port, no listener there has that name, so the client refuses the
/// handshake, whether Microsoft Graph has the port alone or shares it with Key Vault. MSAL.NET
/// 4.90.0 sends the request to the authority's own port, where the authority answers it.
#[test]
fn discovery_for_a_localhost_authority_reaches_only_the_authority() {
    for (case, shared) in [("graph-alone", false), ("graph-and-vaults", true)] {
        let [port] = free_ports();
        let graph_origin = format!("https://{GRAPH}:{port}");
        let vault_origin = format!("https://{VAULTS}:{port}");
        let key_vault = if shared {
            ["--key-vault-origin", vault_origin.as_str()]
        } else {
            ["--key-vault-port", "0"]
        };
        let mut args = vec![
            "--authority-origin",
            "https://localhost:0",
            "--graph-origin",
        ];
        args.push(&graph_origin);
        args.extend(key_vault);
        let (server, client, _state) = start_with(case, &args);

        let refused = https_request(&client, port, LOGIN, LOGIN, &discovery_path());
        assert_wrong_name(refused, case);

        let authority = https_port(&server.ready["endpoints"]["authority"], "localhost");
        let host = format!("{LOGIN}:{authority}");
        let (status, head, body) =
            https_request(&client, authority, LOGIN, &host, &discovery_path())
                .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(status, 200, "{case}: {head}");
        let received: Value = serde_json::from_slice(&body).expect("a JSON body");
        assert_eq!(received["service"], "authority", "{case}: {received}");
    }
}

/// The sign-in authority has `login.microsoftonline.com` whatever its origin, so on a port that it
/// shares with Microsoft Graph it answers that name even at `https://localhost`.
#[test]
fn the_authority_has_login_microsoftonline_com_on_a_shared_port() {
    let [port] = free_ports();
    let authority_origin = format!("https://localhost:{port}");
    let graph_origin = format!("https://{GRAPH}:{port}");
    let (_server, client, _state) = start_with(
        "login-alias",
        &[
            "--authority-origin",
            &authority_origin,
            "--graph-origin",
            &graph_origin,
            "--key-vault-port",
            "0",
        ],
    );
    for (name, service) in [
        (LOGIN, "authority"),
        ("localhost", "authority"),
        (GRAPH, "graph"),
    ] {
        let (status, head, body) = https_request(&client, port, name, name, &discovery_path())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(status, 200, "{name}: {head}");
        let received: Value = serde_json::from_slice(&body).expect("a JSON body");
        assert_eq!(received["service"], service, "{name}: {received}");
    }
}
