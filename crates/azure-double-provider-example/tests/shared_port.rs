//! Runs `start` with the sign-in authority, Microsoft Graph, and every vault under
//! `vault.azure.net` on one HTTPS port, in an executable that adds the example provider.
//! Released clients reach Microsoft Graph and every vault on port 443, and MSAL.NET sends instance
//! discovery to `login.microsoftonline.com` on the authority's port or on port 443, so they have to
//! share it. The tests check that the one listener presents each host's certificate, sends each
//! request to the provider of the host it names, and refuses requests for names it doesn't serve.
//!
//! The operator's own root certifies the Microsoft names, as the acceptance harness's does.

use std::net::TcpListener;
use std::sync::Arc;

use rustls::ClientConfig;
use serde_json::{Value, json};

#[path = "support/https.rs"]
mod support;

use support::{OperatorAuthority, Scratch, Server, client, export_root, https_port, https_request};

const GRAPH: &str = "graph.microsoft.com";
const VAULTS: &str = "*.vault.azure.net";
const LOGIN: &str = "login.microsoftonline.com";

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

/// A port no listener uses right now. Port 0 can't be shared, since the operating system picks a
/// different port for each listener given it.
fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .expect("a free port")
        .port()
}

fn start_shared(test: &str) -> Shared {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let graph = operator.issue_files(&state, GRAPH);
    let vaults = operator.issue_files(&state, VAULTS);
    let login = operator.issue_files(&state, LOGIN);
    let port = free_port();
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
    let query = "api-version=1.1&authorization_endpoint=https%3A%2F%2Flocalhost%3A18443%2F\
                 aaaabbbb-0000-cccc-1111-dddd2222eeee%2Foauth2%2Fv2.0%2Fauthorize";
    let path = format!("/common/discovery/instance?{query}");

    // The client trusts only the operator's root, which certifies `login.microsoftonline.com`.
    let (status, head, body) =
        https_request(&operator, port, LOGIN, LOGIN, &path).expect("the authority answers");
    assert_eq!(status, 200, "{head}");
    let received: Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(
        received,
        json!({"service": "authority", "host": LOGIN, "tenant": "common", "query": query})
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
