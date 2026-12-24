//! Exercises shared HTTPS with loopback-only names and a local instance-discovery request.

use std::io::{self, Read as _, Write as _};
use std::net::{Ipv6Addr, TcpListener, TcpStream};
use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use serde_json::{Value, json};

#[path = "support/https.rs"]
#[expect(
    dead_code,
    reason = "these tests need no intermediate authority and no root file for --trust-root"
)]
mod support;

use support::{
    HANG_LIMIT, OperatorAuthority, Scratch, Server, client, export_root, https_port, https_request,
    https_send, refuses_https,
};

#[path = "support/ports.rs"]
mod ports;

use ports::{free_ports, start_on_free_ports, strings};

const GRAPH: &str = "graph.azure-double.localhost";
const VAULT: &str = "vault.azure-double.localhost";
const LOGIN: &str = "authority.azure-double.localhost";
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

fn start_shared(test: &str) -> Option<Shared> {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let certificates = [GRAPH, VAULT, LOGIN].map(|name| operator.issue_files(&state, name));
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
            ("--key-vault-origin", VAULT),
        ] {
            args.extend([option.to_owned(), format!("https://{host}:{port}")]);
        }
        for file in &certificates {
            args.extend(strings(&["--host-certificate", file]));
        }
        args.extend(strings(&["--output", "json"]));
        args
    })?;
    let client = client(&[operator.certificate(), &export_root(&state)]);
    let operator = support::client(&[operator.certificate()]);
    Some(Shared {
        server,
        port,
        client,
        operator,
        _state: state,
    })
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
    let Some(Shared {
        server,
        port,
        _state,
        ..
    }) = start_shared("shared-port-readiness")
    else {
        return;
    };
    let ready = &server.ready;
    let expected_bind = if TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_ok() {
        json!(["127.0.0.1", "::1"])
    } else {
        json!(["127.0.0.1"])
    };
    for (service, host) in [("authority", LOGIN), ("graph", GRAPH), ("keyVault", VAULT)] {
        assert_eq!(
            ready["endpoints"][service],
            format!("https://{host}:{port}/"),
            "{ready}"
        );
        let entry = host_entry(ready, service);
        assert_eq!(entry["scheme"], "https", "{entry}");
        assert_eq!(entry["host"], host, "{entry}");
        assert_eq!(entry["bind"], expected_bind, "{entry}");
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
    let Some(Shared {
        server: _server,
        port,
        client,
        _state,
        ..
    }) = start_shared("shared-port-routes")
    else {
        return;
    };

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

    let host = format!("{VAULT}:{port}");
    let (status, head, body) = https_request(&client, port, VAULT, &host, "/example/v1.0/host")
        .expect("the configured vault host answers");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, host.as_bytes());

    // Each request reaches only its own host's routes. Another host's path is unrouted there, so
    // it gets the `501` answer with an Azure error body.
    let vault = "vault.azure-double.localhost";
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

/// A request using the captured discovery path and query routes to the local authority.
#[test]
fn local_discovery_shape_reaches_the_authority_not_graph() {
    let Some(Shared {
        server: _server,
        port,
        operator,
        _state,
        ..
    }) = start_shared("shared-port-discovery")
    else {
        return;
    };
    let path = discovery_path();

    // The client trusts only the operator's root, which certifies
    // `authority.azure-double.localhost`.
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
    let Some(Shared {
        server: _server,
        port,
        client,
        _state,
        ..
    }) = start_shared("shared-port-misdirected")
    else {
        return;
    };

    // The connection's certificate covers Microsoft Graph, not the vault the request names.
    let vault = "vault.azure-double.localhost";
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
        assert_eq!(
            String::from_utf8_lossy(&body),
            format!("Misdirected request: this listener doesn't serve {host}.\n"),
            "{server_name} {host}: the answer names the requested host"
        );
    }

    // Neither unconfigured name is covered by this listener.
    for name in [
        "other.keys.azure-double.localhost",
        "keys.azure-double.localhost",
    ] {
        let refused = https_request(&client, port, name, name, "/example/v1.0/host");
        assert!(refused.is_err(), "{name}: {refused:?}");
    }
}

/// A person who sees a 421 in a client finds it in the request log, with the listener's service
/// that the handshake named and what answered it.
#[test]
fn the_request_log_records_a_misdirected_request() {
    let Some(Shared {
        server,
        port,
        client,
        _state,
        ..
    }) = start_shared("shared-port-misdirected-log")
    else {
        return;
    };

    let vault = "vault.azure-double.localhost";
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

/// A listener that refuses a request with 421 hasn't looked up a route: the request was for a
/// name this listener doesn't serve. So its entry names no service, even for a path that a route
/// on the listener serves.
#[test]
fn a_misdirected_request_names_no_service() {
    let Some(Shared {
        server,
        port,
        client,
        _state,
        ..
    }) = start_shared("shared-port-misdirected-service")
    else {
        return;
    };

    let vault = "vault.azure-double.localhost";
    let (status, head, _) = https_request(&client, port, GRAPH, vault, "/example/v1.0/graph/host")
        .expect("the listener answers");
    assert_eq!(status, 421, "{head}");

    let portal = plain_port(&server.ready["endpoints"]["portal"]);
    let (status, head, body) = http_get(portal, "/api/management/requests?status=421&after=0");
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the entries are JSON");
    let entries = entries.as_array().expect("an array");
    assert_eq!(entries.len(), 1, "{entries:?}");
    let entry = &entries[0];
    assert_eq!(entry["host"], "graph", "{entry}");
    assert_eq!(entry["path"], "/example/v1.0/graph/host", "{entry}");
    assert_eq!(entry["answeredBy"], "misdirected", "{entry}");
    assert!(entry.get("sequence").is_some(), "{entry}");
    assert!(entry.get("service").is_none(), "{entry}");
}

/// A write that the listener answers with 421 is in the request log, under the service the
/// handshake named, and is no Activity Log event: nothing changed.
#[test]
fn a_misdirected_resource_manager_write_is_no_activity_log_event() {
    const MANAGEMENT: &str = "resource-manager.azure-double.localhost";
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
    })
    .expect("the test server serves HTTPS on Azure Linux");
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
    let Some(Shared {
        server: _server,
        port,
        client,
        _state,
        ..
    }) = start_shared("shared-port-misdirected-continue")
    else {
        return;
    };

    let name = ServerName::try_from(GRAPH).expect("a server name");
    let connection = ClientConnection::new(client, name).expect("a client connection");
    let socket = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    socket
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut stream = StreamOwned::new(connection, socket);
    // The certificate covers Microsoft Graph, not the vault the request names.
    let head = "PUT /example/v1.0/echo HTTP/1.1\r\nHost: vault.azure-double.localhost\r\n\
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
/// that trusts the operator's root and the installation root, or `None` where Azure Double serves
/// no HTTPS and `start` refused, as [`start_on_free_ports`] checks.
fn start_with<const N: usize>(
    test: &str,
    args: impl Fn([u16; N]) -> Vec<String>,
) -> Option<(Server, [u16; N], Arc<ClientConfig>, Scratch)> {
    let state = Scratch::new(test);
    let operator = OperatorAuthority::new();
    let files = [GRAPH, VAULT, LOGIN].map(|name| operator.issue_files(&state, name));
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
    })?;
    let client = client(&[operator.certificate(), &export_root(&state)]);
    Some((server, ports, client, state))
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
    let Some((_server, [vaults, graph], client, _state)) =
        start_with("foreign-name", |[vaults, graph]| {
            strings(&[
                "--authority-port",
                "0",
                "--graph-origin",
                &format!("https://{GRAPH}:{graph}"),
                "--key-vault-origin",
                &format!("https://{VAULT}:{vaults}"),
            ])
        })
    else {
        return;
    };

    let refused = https_request(&client, vaults, GRAPH, GRAPH, "/v1.0/me");
    assert_wrong_name(
        refused,
        "graph.azure-double.localhost on the Key Vault port",
    );
    let refused = https_request(
        &client,
        graph,
        "vault.azure-double.localhost",
        "vault.azure-double.localhost",
        "/",
    );
    assert_wrong_name(refused, "a vault on the Microsoft Graph port");

    // Each service still answers its own name on its own port.
    let host = format!("{GRAPH}:{graph}");
    let (status, head, _) = https_request(&client, graph, GRAPH, &host, "/example/v1.0/graph/host")
        .expect("Microsoft Graph answers");
    assert_eq!(status, 200, "{head}");
    let vault = "vault.azure-double.localhost";
    let host = format!("{vault}:{vaults}");
    let (status, head, _) = https_request(&client, vaults, vault, &host, "/example/v1.0/host")
        .expect("Key Vault answers");
    assert_eq!(status, 200, "{head}");
}

/// A local instance-discovery request reaches only the authority listener.
#[test]
fn discovery_for_the_configured_authority_reaches_only_the_authority() {
    for (case, shared) in [("graph-alone", false), ("graph-and-vaults", true)] {
        let Some((server, [port], client, _state)) = start_with(case, |[port]| {
            let mut args = strings(&[
                "--authority-origin",
                &format!("https://{LOGIN}:0"),
                "--graph-origin",
                &format!("https://{GRAPH}:{port}"),
            ]);
            if shared {
                args.extend(strings(&[
                    "--key-vault-origin",
                    &format!("https://{VAULT}:{port}"),
                ]));
            } else {
                args.extend(strings(&["--key-vault-port", "0"]));
            }
            args
        }) else {
            continue;
        };

        let refused = https_request(&client, port, LOGIN, LOGIN, &discovery_path());
        assert_wrong_name(refused, case);

        let authority = https_port(&server.ready["endpoints"]["authority"], LOGIN);
        let host = format!("{LOGIN}:{authority}");
        let (status, head, body) =
            https_request(&client, authority, LOGIN, &host, &discovery_path())
                .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(status, 200, "{case}: {head}");
        let received: Value = serde_json::from_slice(&body).expect("a JSON body");
        assert_eq!(received["service"], "authority", "{case}: {received}");
    }
}

/// The same concrete name cannot identify two services on one listener.
#[test]
fn a_duplicate_concrete_name_on_a_shared_port_is_refused() {
    let state = Scratch::new("discovery-host-taken");
    let operator = OperatorAuthority::new();
    let login = operator.issue_files(&state, LOGIN);
    let [port] = free_ports();
    let authority = format!("https://{LOGIN}:{port}");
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
    let files = [GRAPH, VAULT].map(|name| operator.issue_files(&state, name));
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = taken.local_addr().expect("an address").port();
    let graph = format!("https://{GRAPH}:{port}");
    let vaults = format!("https://{VAULT}:{port}");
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
    if refuses_https(&state, &args) {
        return;
    }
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

/// An explicit certificate for a different local name does not create an alternate authority origin.
#[test]
fn an_unconfigured_authority_alias_is_not_served() {
    let Some((_server, [port], client, _state)) = start_with("no-alias", |[port]| {
        strings(&[
            "--authority-origin",
            &format!("https://localhost:{port}"),
            "--graph-origin",
            &format!("https://{GRAPH}:{port}"),
            "--key-vault-port",
            "0",
        ])
    }) else {
        return;
    };
    assert_wrong_name(
        https_request(&client, port, LOGIN, LOGIN, &discovery_path()),
        "unconfigured local name",
    );
    let (status, head, body) =
        https_request(&client, port, "localhost", "localhost", &discovery_path())
            .expect("the configured authority answers");
    assert_eq!(status, 200, "{head}");
    let result: Value = serde_json::from_slice(&body).expect("a JSON body");
    assert_eq!(result["service"], "authority", "{result}");
}
