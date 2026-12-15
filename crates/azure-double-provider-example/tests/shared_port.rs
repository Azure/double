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
    https_send, manage,
};

#[path = "support/ports.rs"]
mod ports;

use ports::{free_ports, start_on_free_ports, strings};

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

fn start_shared(test: &str) -> Shared {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let certificates = [GRAPH, VAULTS, LOGIN].map(|name| operator.issue_files(&state, name));
    let (server, [port]) = start_on_free_ports(&state, |[port]| {
        let mut args = strings(&[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://localhost:0",
        ]);
        for (option, host) in [
            ("--authority-origin", LOGIN),
            ("--graph-origin", GRAPH),
            ("--key-vault-origin", VAULTS),
        ] {
            args.extend([option.to_owned(), format!("https://{host}:{port}")]);
        }
        for file in &certificates {
            args.extend(strings(&["--host-certificate", file]));
        }
        args.extend(strings(&["--output", "json"]));
        args
    });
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
        assert_eq!(entry["bind"], json!(["127.0.0.1"]), "{entry}");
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

/// A person who sees a 421 in a client finds it in the request log, with the listener's service
/// that the handshake named and what answered it.
#[test]
fn the_request_log_records_a_misdirected_request() {
    let Shared {
        server,
        port,
        client,
        _state,
        ..
    } = start_shared("shared-port-misdirected-log");

    let vault = "contoso-kv.vault.azure.net";
    let (status, head, _) = https_request(&client, port, GRAPH, vault, "/example/v1.0/host")
        .expect("the listener answers");
    assert_eq!(status, 421, "{head}");

    let portal = plain_port(&server.ready["endpoints"]["portal"]);
    let (status, head, body) = http_get(portal, "/api/management/requests?status=421");
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the entries are JSON");
    let entries = entries.as_array().expect("an array");
    assert_eq!(entries.len(), 1, "{entries:?}");
    let entry = &entries[0];
    assert_eq!(entry["host"], "graph", "{entry}");
    assert_eq!(entry["method"], "GET", "{entry}");
    assert_eq!(entry["path"], "/example/v1.0/host", "{entry}");
    assert_eq!(entry["status"], 421, "{entry}");
    assert_eq!(entry["answeredBy"], "misdirected", "{entry}");
}

/// A write that the listener answers with 421 is in the request log, under the service the
/// handshake named, and is no Activity Log event: nothing changed.
#[test]
fn a_misdirected_resource_manager_write_is_no_activity_log_event() {
    const MANAGEMENT: &str = "management.azure.com";
    let state = Scratch::new("shared-port-misdirected-write");
    let operator = OperatorAuthority::new();
    let certificates = [MANAGEMENT, GRAPH].map(|name| operator.issue_files(&state, name));
    let (server, [port]) = start_on_free_ports(&state, |[port]| {
        let mut args = strings(&[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            &format!("https://{MANAGEMENT}:{port}"),
            "--graph-origin",
            &format!("https://{GRAPH}:{port}"),
        ]);
        for file in &certificates {
            args.extend(strings(&["--host-certificate", file]));
        }
        args.extend(strings(&["--output", "json"]));
        args
    });
    let client = client(&[operator.certificate()]);

    let path = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1";
    let (status, head, _) =
        https_send(&client, port, MANAGEMENT, GRAPH, "PUT", path).expect("the listener answers");
    assert_eq!(status, 421, "{head}");

    let portal = plain_port(&server.ready["endpoints"]["portal"]);
    let (status, head, body) = http_get(portal, "/api/management/requests?status=421");
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the entries are JSON");
    assert_eq!(entries[0]["host"], "resourceManager", "{entries}");
    assert_eq!(entries[0]["method"], "PUT", "{entries}");
    assert_eq!(entries[0]["answeredBy"], "misdirected", "{entries}");

    let (status, head, body) = http_get(portal, "/api/management/monitor/activity-log");
    assert_eq!(status, 200, "{head}");
    let events: Value = serde_json::from_slice(&body).expect("the events are JSON");
    assert_eq!(events, json!([]), "{events}");
}

/// The port of an endpoint written `http://127.0.0.1:<port>/`.
fn plain_port(endpoint: &Value) -> u16 {
    endpoint
        .as_str()
        .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{endpoint} is http://127.0.0.1:<port>/"))
}

/// Sends one plain-HTTP GET to the listener on `port` and returns the status code, the lowercase
/// header block, and the body.
fn http_get(port: u16, path: &str) -> (u16, String, Vec<u8>) {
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
    stream
        .read_to_end(&mut response)
        .expect("the listener answers");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the response has a header block");
    let head = String::from_utf8_lossy(&response[..end]).to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    (status, head, response[end + 4..].to_vec())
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

/// Starts a server with the arguments `args` makes from `N` free ports after `start`, certificates
/// from an operator's root for the sign-in authority, Microsoft Graph, and every vault, and the
/// other listeners on ports the operating system picks. Returns it with the ports and a client
/// that trusts the operator's root and the installation root.
fn start_with<const N: usize>(
    test: &str,
    args: impl Fn([u16; N]) -> Vec<String>,
) -> (Server, [u16; N], Arc<ClientConfig>, Scratch) {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let files = [GRAPH, VAULTS, LOGIN].map(|name| operator.issue_files(&state, name));
    let (server, ports) = start_on_free_ports(&state, |ports| {
        let mut all = strings(&[
            "start",
            "--portal-port",
            "0",
            "--resource-manager-port",
            "0",
        ]);
        all.extend(args(ports));
        for file in &files {
            all.extend(strings(&["--host-certificate", file]));
        }
        all.extend(strings(&["--output", "json"]));
        all
    });
    // The client trusts the installation root only when `start` made one, which it doesn't when
    // the operator's certificates cover every name an HTTPS listener serves.
    let installation_root = state
        .path()
        .join("azure-double")
        .join("installation-root.pem")
        .exists()
        .then(|| export_root(&state));
    let mut roots = vec![operator.certificate()];
    roots.extend(installation_root.as_ref());
    let client = client(&roots);
    (server, ports, client, state)
}

/// Checks that the client refused the handshake because the certificate the listener presented
/// doesn't cover the name the client asked for.
fn assert_wrong_name(result: io::Result<(u16, String, Vec<u8>)>, case: &str) {
    assert_refused(result, "not valid for name", case);
}

/// Checks that the client refused the handshake with an error that contains `expected`.
fn assert_refused(result: io::Result<(u16, String, Vec<u8>)>, expected: &str, case: &str) {
    match result {
        Err(error) => assert!(error.to_string().contains(expected), "{case}: {error}"),
        Ok((status, head, body)) => panic!(
            "{case}: the handshake succeeded and the listener answered {status}: {head}\n{}",
            String::from_utf8_lossy(&body)
        ),
    }
}

/// A listener presents an operator's certificate only for a name that one of its services has.
/// Otherwise a Microsoft Graph client that reaches the port that only Key Vault has would complete
/// the handshake with Graph's certificate, and Key Vault would answer its request. The operator's
/// certificates cover every name these listeners serve, so `start` makes no installation root,
/// and the certificate a listener presents for another name comes from a root that only that
/// process holds. The client refuses its issuer.
#[test]
fn a_listener_presents_no_certificate_for_another_listeners_host() {
    let (_server, [vaults, graph], client, state) =
        start_with("foreign-name", |[vaults, graph]| {
            strings(&[
                "--authority-port",
                "0",
                "--graph-origin",
                &format!("https://{GRAPH}:{graph}"),
                "--key-vault-origin",
                &format!("https://{VAULTS}:{vaults}"),
            ])
        });
    let root = state
        .path()
        .join("azure-double")
        .join("installation-root.pem");
    assert!(!root.exists(), "{} exists", root.display());

    let refused = https_request(&client, vaults, GRAPH, GRAPH, "/v1.0/me");
    assert_refused(
        refused,
        "UnknownIssuer",
        "graph.microsoft.com on the Key Vault port",
    );
    let refused = https_request(
        &client,
        graph,
        "contoso.vault.azure.net",
        "contoso.vault.azure.net",
        "/",
    );
    assert_refused(
        refused,
        "UnknownIssuer",
        "a vault on the Microsoft Graph port",
    );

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
        let (server, [port], client, _state) = start_with(case, |[port]| {
            let mut args = strings(&[
                "--authority-origin",
                "https://localhost:0",
                "--graph-origin",
                &format!("https://{GRAPH}:{port}"),
            ]);
            if shared {
                args.extend(strings(&[
                    "--key-vault-origin",
                    &format!("https://{VAULTS}:{port}"),
                ]));
            } else {
                args.extend(strings(&["--key-vault-port", "0"]));
            }
            args
        });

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

/// The sign-in authority has `login.microsoftonline.com` whatever its origin, because MSAL.NET
/// sends instance discovery for an authority whose host isn't a Microsoft cloud's to that host
/// (`NetworkMetadataProvider.ComputeHttpEndpoint`). Microsoft Graph at that host on the
/// authority's port would print an origin whose requests reach the authority, so `start` refuses
/// it and names both options.
#[test]
fn graph_at_the_authoritys_discovery_host_on_its_port_is_refused() {
    let state = Scratch::new("discovery-host-taken");
    let operator = OperatorAuthority::new();
    let login = operator.issue_files(&state, LOGIN);
    let [port] = free_ports();
    let authority = format!("https://localhost:{port}");
    let graph = format!("https://{LOGIN}:{port}");
    let args = [
        "start",
        "--portal-port",
        "0",
        "--resource-manager-port",
        "0",
        "--key-vault-port",
        "0",
        "--authority-origin",
        &authority,
        "--graph-origin",
        &graph,
        "--host-certificate",
        &login,
        "--output",
        "json",
    ];
    match Server::try_start(&state, &args) {
        Ok(server) => {
            let graph = https_port(&server.ready["endpoints"]["graph"], LOGIN);
            let client = client(&[operator.certificate()]);
            let host = format!("{LOGIN}:{graph}");
            let answer = https_request(&client, graph, LOGIN, &host, "/example/v1.0/graph/host");
            panic!(
                "start served Microsoft Graph at {}, and its graph route answered {answer:?}",
                server.ready["endpoints"]["graph"]
            );
        }
        Err(error) => {
            assert!(
                error.contains(&format!(
                    "--authority-origin and --graph-origin both serve {LOGIN} on port \"{port}\""
                )),
                "{error}"
            );
        }
    }
}

/// When another program has a shared port, the message names every option that chose it, since
/// none of the services on that port can start.
#[test]
fn a_shared_port_in_use_names_every_service_on_it() {
    let state = Scratch::new("shared-port-in-use");
    let operator = OperatorAuthority::new();
    let files = [GRAPH, VAULTS].map(|name| operator.issue_files(&state, name));
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = taken.local_addr().expect("an address").port();
    let graph = format!("https://{GRAPH}:{port}");
    let vaults = format!("https://{VAULTS}:{port}");
    let args = [
        "start",
        "--portal-port",
        "0",
        "--resource-manager-port",
        "0",
        "--authority-port",
        "0",
        "--graph-origin",
        &graph,
        "--key-vault-origin",
        &vaults,
        "--host-certificate",
        &files[0],
        "--host-certificate",
        &files[1],
        "--output",
        "json",
    ];
    let error = match Server::try_start(&state, &args) {
        Ok(server) => panic!("start bound a port in use: {}", server.ready),
        Err(error) => error,
    };
    assert!(
        error.contains(&format!("Port {port} is already in use")),
        "{error}"
    );
    assert!(error.contains("--graph-origin"), "{error}");
    assert!(error.contains("--key-vault-origin"), "{error}");
    drop(taken);
}

/// The sign-in authority has `login.microsoftonline.com` whatever its origin, so on a port that it
/// shares with Microsoft Graph it answers that name even at `https://localhost`.
#[test]
fn the_authority_has_login_microsoftonline_com_on_a_shared_port() {
    let (_server, [port], client, _state) = start_with("login-alias", |[port]| {
        strings(&[
            "--authority-origin",
            &format!("https://localhost:{port}"),
            "--graph-origin",
            &format!("https://{GRAPH}:{port}"),
            "--key-vault-port",
            "0",
        ])
    });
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

/// A hosts file can't hold the wildcard `*.vault.azure.net`, so `host name list` names each vault
/// on the shared port, from the provider's data, after the sign-in authority and Microsoft Graph.
/// Each name's address is one that the readiness `hosts` entry for its service lists in `bind`,
/// so the entries `hosts apply` writes lead to the listener that serves the name.
#[test]
fn host_names_on_the_shared_port_name_each_vault() {
    let Shared {
        server,
        _state: state,
        ..
    } = start_shared("shared-port-host-names");
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("an origin");
    manage(
        &state,
        portal,
        &[
            "example", "item", "set", "--name", "contoso", "--value", "blue",
        ],
    );

    let listed = manage(&state, portal, &["host", "name", "list"]);
    let port = |service: &str| host_entry(&server.ready, service)["port"].clone();
    assert_eq!(port("authority"), port("keyVault"), "one shared port");
    assert_eq!(
        listed,
        json!([
            { "name": LOGIN, "address": "127.0.0.1", "port": port("authority"), "host": "authority" },
            { "name": GRAPH, "address": "127.0.0.1", "port": port("graph"), "host": "graph" },
            { "name": "contoso.vault.azure.net", "address": "127.0.0.1", "port": port("keyVault"), "host": "keyVault" },
        ])
    );
    for entry in listed.as_array().expect("a list") {
        let service = entry["host"].as_str().expect("a service");
        let bind = &host_entry(&server.ready, service)["bind"];
        assert!(
            bind.as_array()
                .expect("a bind list")
                .contains(&entry["address"]),
            "{entry} against {bind}"
        );
    }
}
