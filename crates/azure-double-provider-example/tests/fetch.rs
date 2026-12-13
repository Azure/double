//! A provider fetches a JSON document from another of Azure Double's listeners with
//! `Origins::fetch`, as a provider fetches the sign-in authority's signing keys to check a token.
//! Over HTTPS the listener's certificate chains to the installation root, and the provider reaches
//! it with no environment variable and no setting of its own: Azure Double hands every provider
//! the roots it serves with. Over plain HTTP the provider reaches it the same way.

use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::{Value, json};

#[path = "support/https.rs"]
#[expect(
    dead_code,
    reason = "these tests need the server, its roots, and an operator's certificate, not management"
)]
mod support;

use support::{
    HANG_LIMIT, OperatorAuthority, Scratch, Server, client, export_root, https_port, https_request,
};

/// The example provider's route that fetches the URL in its `url` query parameter.
fn fetch_path(url: &str) -> String {
    let encoded: String = url
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("/example/v1.0/fetch?url={encoded}")
}

/// Over HTTPS, a provider on the Resource Manager listener fetches the sign-in authority's
/// instance discovery document, and its own listener's origins, each from a listener whose
/// certificate the installation root issued. The client of the Resource Manager listener trusts
/// the exported root; the provider trusts it because Azure Double handed it over.
#[test]
fn a_provider_fetches_json_over_https_from_a_listener_the_installation_root_signs() {
    let state = Scratch::new("fetch-https");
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
    let authority = https_port(&endpoints["authority"], "localhost");
    let trusts_root = client(&[&export_root(&state)]);
    let get = |path: &str| {
        let host = format!("localhost:{resource_manager}");
        let (status, head, body) =
            https_request(&trusts_root, resource_manager, "localhost", &host, path)
                .expect("the Resource Manager listener answers over TLS");
        (status, head, String::from_utf8(body).expect("a text body"))
    };

    let url = format!("https://localhost:{authority}/contoso/discovery/instance?api-version=1.1");
    let (status, head, body) = get(&fetch_path(&url));
    assert_eq!(status, 200, "{head}\n{body}");
    assert!(head.contains("content-type: application/json"), "{head}");
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");
    assert_eq!(
        document,
        json!({
            "service": "authority",
            "host": format!("localhost:{authority}"),
            "tenant": "contoso",
            "query": "api-version=1.1",
        })
    );

    // A call that fetches from its own listener gets its answer too.
    let url = format!("https://localhost:{resource_manager}/example/v1.0/origins");
    let (status, head, body) = get(&fetch_path(&url));
    assert_eq!(status, 200, "{head}\n{body}");
    let origins: Value = serde_json::from_str(&body).expect("the origins are JSON");
    assert_eq!(&origins, endpoints);
}

/// Over HTTPS, a provider fetches from a listener that serves an operator's certificate, given
/// with `--host-certificate`, for the name in its origin. The provider trusts the certificate the
/// operator gave for that name, as it trusts the installation root, with no setting of its own.
#[test]
fn a_provider_fetches_over_https_from_a_name_with_an_operators_certificate() {
    const GRAPH: &str = "graph.microsoft.com";
    let state = Scratch::new("fetch-operator");
    let operator = OperatorAuthority::new();
    let graph_files = operator.issue_files(&state, GRAPH);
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
            "--graph-origin",
            "https://graph.microsoft.com:0",
            "--key-vault-port",
            "0",
            "--host-certificate",
            &graph_files,
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let resource_manager = https_port(&endpoints["resourceManager"], "localhost");
    let graph = https_port(&endpoints["graph"], GRAPH);
    let trusts_root = client(&[&export_root(&state)]);

    let url = format!("https://{GRAPH}:{graph}/contoso/discovery/instance");
    let host = format!("localhost:{resource_manager}");
    let (status, head, body) = https_request(
        &trusts_root,
        resource_manager,
        "localhost",
        &host,
        &fetch_path(&url),
    )
    .expect("the Resource Manager listener answers over TLS");
    let body = String::from_utf8(body).expect("a text body");
    assert_eq!(status, 200, "{head}\n{body}");
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");
    assert_eq!(
        document,
        json!({
            "service": "graph",
            "host": format!("{GRAPH}:{graph}"),
            "tenant": "contoso",
            "query": null,
        })
    );
}

/// Over HTTPS, with an operator's certificate for a wildcard and another for one name under it,
/// the listener presents the exact name's certificate for that name, and the wildcard's for the
/// others, whichever was given first. A provider's fetch expects the same certificate the listener
/// presents for each name, so both calls succeed.
#[test]
fn a_provider_fetch_expects_the_certificate_the_listener_presents_for_an_exact_name() {
    const VAULTS: &str = "*.vault.azure.net";
    const SPECIAL: &str = "special.vault.azure.net";
    let state = Scratch::new("fetch-exact-before-wildcard");
    let operator = OperatorAuthority::new();
    let vault_files = operator.issue_files(&state, VAULTS);
    let special_files = operator.issue_files(&state, SPECIAL);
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
            "--key-vault-origin",
            "https://*.vault.azure.net:0",
            "--host-certificate",
            &vault_files,
            "--host-certificate",
            &special_files,
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let resource_manager = https_port(&endpoints["resourceManager"], "localhost");
    let vaults = https_port(&endpoints["keyVault"], VAULTS);
    let trusts_root = client(&[&export_root(&state)]);
    for name in [SPECIAL, "contoso.vault.azure.net"] {
        let url = format!("https://{name}:{vaults}/example/v1.0/host");
        let host = format!("localhost:{resource_manager}");
        let (status, head, body) = https_request(
            &trusts_root,
            resource_manager,
            "localhost",
            &host,
            &fetch_path(&url),
        )
        .expect("the Resource Manager listener answers over TLS");
        let body = String::from_utf8(body).expect("a text body");
        assert_eq!(status, 200, "{name}: {head}\n{body}");
        assert!(body.contains(&format!("{name}:{vaults}")), "{name}: {body}");
    }
}

/// Over HTTPS, the sign-in authority's listener also serves `login.microsoftonline.com` on its
/// port, whatever its origin. A provider fetches from that name as it does from the origin, and
/// the authority's endpoint stays the origin `start` printed.
#[test]
fn a_provider_fetches_from_another_name_the_authority_listener_serves() {
    const LOGIN: &str = "login.microsoftonline.com";
    let state = Scratch::new("fetch-authority-alias");
    let operator = OperatorAuthority::new();
    let login_files = operator.issue_files(&state, LOGIN);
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
            "--graph-port",
            "0",
            "--key-vault-port",
            "0",
            "--host-certificate",
            &login_files,
            "--output",
            "json",
        ],
    ) else {
        return;
    };
    let endpoints = &server.ready["endpoints"];
    let resource_manager = https_port(&endpoints["resourceManager"], "localhost");
    let authority = https_port(&endpoints["authority"], "localhost");
    let trusts_root = client(&[&export_root(&state)]);

    let url = format!("https://{LOGIN}:{authority}/contoso/discovery/instance");
    let host = format!("localhost:{resource_manager}");
    let (status, head, body) = https_request(
        &trusts_root,
        resource_manager,
        "localhost",
        &host,
        &fetch_path(&url),
    )
    .expect("the Resource Manager listener answers over TLS");
    let body = String::from_utf8(body).expect("a text body");
    assert_eq!(status, 200, "{head}\n{body}");
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");
    assert_eq!(
        document,
        json!({
            "service": "authority",
            "host": format!("{LOGIN}:{authority}"),
            "tenant": "contoso",
            "query": null,
        })
    );

    // The origins a provider receives still give the authority's origin as `start` printed it.
    let url = format!("https://localhost:{resource_manager}/example/v1.0/origins");
    let (status, head, body) = https_request(
        &trusts_root,
        resource_manager,
        "localhost",
        &host,
        &fetch_path(&url),
    )
    .expect("the Resource Manager listener answers over TLS");
    let body = String::from_utf8(body).expect("a text body");
    assert_eq!(status, 200, "{head}\n{body}");
    let origins: Value = serde_json::from_str(&body).expect("the origins are JSON");
    assert_eq!(&origins, endpoints);
}

/// Over plain HTTP, a provider fetches the sign-in authority's instance discovery document the
/// same way, and gets an error that names the problem for an address that isn't one of Azure
/// Double's listeners, without a connection to it.
#[test]
fn a_provider_fetches_json_over_plain_http_and_only_from_azure_double() {
    let state = Scratch::new("fetch-http");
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
    let (status, body) = plain_get(resource_manager, &fetch_path(&url));
    assert_eq!(status, 200, "{body}");
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");
    assert_eq!(
        document,
        json!({
            "service": "authority",
            "host": format!("127.0.0.1:{authority}"),
            "tenant": "contoso",
            "query": null,
        })
    );

    let (status, body) = plain_get(resource_manager, &fetch_path("https://example.com/keys"));
    assert_eq!(status, 502, "{body}");
    assert_eq!(
        body,
        "can't fetch https://example.com/keys: its scheme, host, and port aren't the origin of a \
         running Azure Double listener"
    );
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
