//! Runs `azure-double start` with the wildcard Key Vault origin
//! `https://*.vault.azure-double.localhost`, as the public cloud serves each vault at
//! `<vault-name>.vault.azure.net`, and checks that a client that trusts only the installation root
//! sets and gets a secret through the configured vault's name, and that every other name under the
//! wildcard gets `421`. Tokens come from the product's own authority.

use crate::support::child;
use crate::support::unseeded;
use std::io::{ErrorKind, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::{fs, process};

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Value, json};

use child::{Child, HANG_LIMIT};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const PRINCIPAL: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const SECRET: &str = "synthetic-client-secret";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const RESOURCE_MANAGER_APPLICATION: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
/// The public cloud's Resource Manager audience, which every Resource Manager route accepts.
const RESOURCE_MANAGER_AUDIENCE: &str = "https://management.azure.com/";
const SUBSCRIPTION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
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
    let configured = format!("{VAULT}.vault.azure-double.localhost");
    let (status, set) = request(
        &configured,
        "PUT",
        "/secrets/sample?api-version=2026-04-01",
        &json!({ "value": "synthetic-one" }),
    );
    assert_eq!(status, 200, "{configured}: {set}");
    let (status, got) = request(
        &configured,
        "GET",
        "/secrets/sample?api-version=2026-04-01",
        &json!({}),
    );
    assert_eq!(status, 200, "{configured}: {got}");
    let id = got["id"].as_str().expect("a secret identifier");
    assert!(
        id.starts_with(&format!("https://{configured}:{port}/secrets/sample/")),
        "the identifier names the configured vault: {id}"
    );

    for other in [
        "fabrikam.vault.azure-double.localhost",
        "contoso-2.vault.azure-double.localhost",
    ] {
        let (status, body) = request(
            other,
            "PUT",
            "/secrets/other-vault?api-version=2026-04-01",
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
        let (status, body) = request(
            other,
            "GET",
            "/secrets/sample?api-version=2026-04-01",
            &json!({}),
        );
        assert_eq!(status, 421, "{other}: {body}");
        // This listener serves the whole wildcard, so the request is routed to Key Vault, and a
        // method the route doesn't allow gets 405 before Key Vault checks the configured vault
        // name, as the start guide says. A host the connection can't serve would get 421 first.
        let (status, body) = request(
            other,
            "POST",
            "/secrets/sample?api-version=2026-04-01",
            &json!({ "value": "never-stored" }),
        );
        assert_eq!(status, 405, "{other}: {body}");
    }
    let (status, kept) = request(
        &configured,
        "GET",
        "/secrets/sample?api-version=2026-04-01",
        &json!({}),
    );
    assert_eq!(status, 200, "{kept}");
    assert_eq!(
        kept["value"], "synthetic-one",
        "no request at another host changed the secret"
    );
    let (status, missing) = request(
        &configured,
        "GET",
        "/secrets/other-vault?api-version=2026-04-01",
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

/// A client that registers the cloud by discovery reaches a vault at its name followed by the
/// published Key Vault DNS suffix, so the suffix names the wildcard origin's host and port.
#[test]
fn the_cloud_metadata_publishes_the_wildcard_origin_as_the_key_vault_suffix() {
    let (port, trusts_root, token, server, _state) = wildcard_vault("metadata-suffix");
    let (status, metadata) = plain_json(
        &plain_address(&server.ready["endpoints"]["resourceManager"]),
        "GET",
        "/metadata/endpoints?api-version=2022-09-01",
        &json!({}),
    );
    assert_eq!(status, 200, "{metadata}");
    let suffix = metadata["suffixes"]["keyVaultDns"]
        .as_str()
        .unwrap_or_else(|| panic!("a Key Vault DNS suffix in {metadata}"));
    assert_eq!(suffix, format!("vault.azure-double.localhost:{port}"));
    let (host, _) = suffix.split_once(':').expect("the suffix names the port");
    let name = format!("contoso.{host}");
    let (status, set) = https_json(
        &trusts_root,
        (port, &name, &format!("contoso.{suffix}")),
        "PUT",
        "/secrets/sample?api-version=2026-04-01",
        &json!({ "value": "synthetic-value" }),
        &token,
    );
    assert_eq!(status, 200, "{name}: {set}");
}

#[test]
fn a_terminal_dns_dot_in_the_authority_still_produces_a_concrete_id() {
    let (port, trusts_root, token, _server, _state) = wildcard_vault("terminal-dot");
    let name = "contoso.vault.azure-double.localhost";
    for authority in [format!("{name}.:{port}"), format!("{name}.")] {
        let (status, set) = https_json(
            &trusts_root,
            (port, name, &authority),
            "PUT",
            "/secrets/sample?api-version=2026-04-01",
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
        "/secrets/sample?api-version=2026-04-01",
        &json!({ "value": "synthetic-value" }),
        &token,
    );
    assert_eq!(status, 421, "{body}");
    assert_eq!(
        body,
        json!("Misdirected request: this listener doesn't serve localhost.\n"),
        "the listener answers before the vault, so the body names no served vault"
    );
}

/// Before a configuration names the vault, no name under the wildcard reaches an operation: the
/// vault answers 421 naming only the requested host, because it serves no vault host yet.
#[test]
fn a_wildcard_origin_serves_no_vault_name_before_the_configuration_names_one() {
    let started = start_wildcard("unconfigured-vault-name");
    import_tenant(&started.portal);
    let token = token(&plain_address(&json!(started.authority)), VAULT_APPLICATION);
    let trusts_root = client(&export_root(&started.state));
    let name = format!("{VAULT}.vault.azure-double.localhost");
    let (status, body) = https_json(
        &trusts_root,
        (started.port, &name, &format!("{name}:{}", started.port)),
        "PUT",
        "/secrets/sample?api-version=2026-04-01",
        &json!({ "value": "never-stored" }),
        &token,
    );
    assert_eq!(status, 421, "{body}");
    assert_eq!(
        body,
        json!(format!(
            "Misdirected request: this listener doesn't serve {name}.\n"
        ))
    );
}

// covers: key-vault GetDeletedSecrets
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
    let name = "contoso.vault.azure-double.localhost";
    let secret = "/secrets/sample?api-version=2026-04-01";
    let (status, set) = request(name, "PUT", secret, &json!({ "value": "synthetic-value" }));
    assert_eq!(status, 200, "{set}");
    let (status, deleted) = request(name, "DELETE", secret, &json!({}));
    assert_eq!(status, 200, "{deleted}");
    let origin = format!("https://{name}:{port}");
    assert_deleted_links(&deleted, &origin, true);

    let (status, got) = request(
        name,
        "GET",
        "/deletedsecrets/sample?api-version=2026-04-01",
        &json!({}),
    );
    assert_eq!(status, 200, "{got}");
    let (status, listed) = request(
        name,
        "GET",
        "/deletedsecrets?api-version=2026-04-01",
        &json!({}),
    );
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

/// Creating a vault through the Resource Manager with the configured vault's name is refused with
/// the conflict Azure gives for a vault name in use, so the configured vault's endpoint keeps
/// serving its own secrets under its own grants.
#[test]
fn a_vault_named_for_the_configured_vault_is_refused_and_the_endpoint_keeps_its_vault() {
    let started = start_wildcard("created-after-configured");
    import_tenant(&started.portal);
    let (status, body) = put_configuration(&started.portal, &started.authority, Some(json!(VAULT)));
    assert_eq!(status, 200, "{body}");
    let authority = plain_address(&json!(started.authority));
    let vault_token = token(&authority, VAULT_APPLICATION);
    let arm_token = token(&authority, RESOURCE_MANAGER_AUDIENCE);
    let trusts_root = client(&export_root(&started.state));
    let configured = format!("{VAULT}.vault.azure-double.localhost");
    let port = started.port;
    let request = |method, path: &str, body: &Value| {
        https_json(
            &trusts_root,
            (port, &configured, &format!("{configured}:{port}")),
            method,
            &format!("{path}?api-version=2026-04-01"),
            body,
            &vault_token,
        )
    };
    let (status, set) = request(
        "PUT",
        "/secrets/sample",
        &json!({"value": "configured-value"}),
    );
    assert_eq!(status, 200, "{set}");

    // An empty policy list would deny every request at the endpoint if the created vault took it.
    for name in [VAULT, "Contoso"] {
        let (status, body) = create_vault(&started, &arm_token, name, &json!([]));
        assert_eq!(status, 409, "{name}: {body}");
        assert_eq!(
            body["error"]["code"], "VaultAlreadyExists",
            "{name}: {body}"
        );
    }
    let (status, body) = plain_request(
        &started.resource_manager,
        "GET",
        &vault_path(VAULT),
        &Value::Null,
        Some(&arm_token),
    );
    assert_eq!(status, 404, "a refused create leaves no vault: {body}");

    let (status, kept) = request("GET", "/secrets/sample", &json!({}));
    assert_eq!(status, 200, "the configured grants still apply: {kept}");
    assert_eq!(
        kept["value"], "configured-value",
        "the configured store still serves: {kept}"
    );
    let (status, body) = request("DELETE", "/secrets/sample", &json!({}));
    assert_eq!(
        status, 200,
        "the configured grant to delete still applies: {body}"
    );
}

/// Configuring `vaultName` as the name of a vault created through the Resource Manager is refused,
/// so the created vault's endpoint keeps serving its own secrets under its own access policy.
#[test]
fn a_configured_vault_name_held_by_a_created_vault_is_refused_and_the_endpoint_keeps_its_vault() {
    let started = start_wildcard("configured-after-created");
    import_tenant(&started.portal);
    let authority = plain_address(&json!(started.authority));
    let vault_token = token(&authority, VAULT_APPLICATION);
    let arm_token = token(&authority, RESOURCE_MANAGER_AUDIENCE);
    let policies = json!([{"tenantId": TENANT, "objectId": PRINCIPAL,
        "permissions": {"secrets": ["get", "set"]}}]);
    let (status, body) = create_vault(&started, &arm_token, VAULT, &policies);
    assert_eq!(status, 201, "{body}");
    let trusts_root = client(&export_root(&started.state));
    let created = format!("{VAULT}.vault.azure-double.localhost");
    let port = started.port;
    let request = |method, path: &str, body: &Value| {
        https_json(
            &trusts_root,
            (port, &created, &format!("{created}:{port}")),
            method,
            &format!("{path}?api-version=2026-04-01"),
            body,
            &vault_token,
        )
    };
    let (status, set) = request("PUT", "/secrets/sample", &json!({"value": "created-value"}));
    assert_eq!(status, 200, "{set}");

    // The configuration's grants allow delete; the created vault's policy doesn't.
    for name in [VAULT, "Contoso"] {
        let (status, body) =
            put_configuration(&started.portal, &started.authority, Some(json!(name)));
        assert_eq!(status, 400, "{name}: {body}");
        assert_eq!(body["error"]["code"], "InvalidInput", "{name}: {body}");
    }
    let (status, body) =
        put_configuration(&started.portal, &started.authority, Some(json!("fabrikam")));
    assert_eq!(status, 200, "another name is accepted: {body}");

    let (status, kept) = request("GET", "/secrets/sample", &json!({}));
    assert_eq!(status, 200, "{kept}");
    assert_eq!(
        kept["value"], "created-value",
        "the created store still serves: {kept}"
    );
    let (status, body) = request("DELETE", "/secrets/sample", &json!({}));
    assert_eq!(
        status, 403,
        "the created vault's policy still applies: {body}"
    );
}

/// The Resource Manager path of vault `name` in the subscription, at the vault api-version.
fn vault_path(name: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/{name}?api-version=2026-05-15"
    )
}

/// Creates vault `name` through the Resource Manager with access policies `policies`, in
/// `sample-group`, which it creates first.
fn create_vault(started: &Started, arm_token: &str, name: &str, policies: &Value) -> (u16, Value) {
    let (status, body) = plain_request(
        &started.resource_manager,
        "PUT",
        &format!(
            "/subscriptions/{SUBSCRIPTION}/resourcegroups/sample-group?api-version=2024-11-01"
        ),
        &json!({"location": "westus"}),
        Some(arm_token),
    );
    assert!(status == 200 || status == 201, "{body}");
    plain_request(
        &started.resource_manager,
        "PUT",
        &vault_path(name),
        &json!({
            "location": "eastus",
            "properties": {
                "tenantId": TENANT,
                "sku": {"family": "A", "name": "standard"},
                "enableRbacAuthorization": false,
                "accessPolicies": policies
            }
        }),
        Some(arm_token),
    )
}

/// A server started with the wildcard origin and its configured vault, with the port, a client
/// that trusts only the installation root, and a token.
fn wildcard_vault(scenario: &str) -> (u16, Arc<ClientConfig>, String, Server, Scratch) {
    let started = start_wildcard(scenario);
    import_tenant(&started.portal);
    let (status, body) = put_configuration(&started.portal, &started.authority, Some(json!(VAULT)));
    assert_eq!(status, 200, "{body}");
    let token = token(&plain_address(&json!(started.authority)), VAULT_APPLICATION);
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
    resource_manager: String,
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
            "https://*.vault.azure-double.localhost:0",
            "--output",
            "json",
        ],
    );
    let endpoints = &server.ready["endpoints"];
    let port = endpoints["keyVault"]
        .as_str()
        .and_then(|url| url.strip_prefix("https://*.vault.azure-double.localhost:"))
        .and_then(|rest| rest.strip_suffix('/'))
        .and_then(|port| port.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .unwrap_or_else(|| panic!("{endpoints} reports the wildcard origin with its bound port"));
    let portal = plain_address(&endpoints["portal"]);
    let resource_manager = plain_address(&endpoints["resourceManager"]);
    let authority = endpoints["authority"]
        .as_str()
        .expect("an authority origin")
        .to_owned();
    Started {
        port,
        portal,
        resource_manager,
        authority,
        server,
        state,
    }
}

/// Imports a tenant that owns one subscription, whose application holds a client secret, with the
/// Key Vault and Resource Manager service principals.
fn import_tenant(portal: &str) {
    let (status, body) = plain_json(
        portal,
        "POST",
        "/api/management/tenants",
        &json!({
            "document": {
                "organization": {"id": TENANT, "displayName": "Synthetic Tenant"},
                "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "Synthetic Subscription"}],
                "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                    "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                        "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                        "endDateTime": "2099-01-01T00:00:00Z"}]}],
                "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                    {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION},
                    {"id": "77777777-7777-4777-8777-777777777777", "appId": RESOURCE_MANAGER_APPLICATION,
                    "servicePrincipalNames": [RESOURCE_MANAGER_APPLICATION, RESOURCE_MANAGER_AUDIENCE]}]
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

/// Redeems the application's client secret at the product's authority for a token to `resource`.
fn token(authority: &str, resource: &str) -> String {
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope={resource}%2F.default"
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
    plain_request(address, method, path, body, None)
}

/// Sends one JSON request over plain HTTP, with `token` as its bearer token when it is given.
fn plain_request(
    address: &str,
    method: &str,
    path: &str,
    body: &Value,
    token: Option<&str>,
) -> (u16, Value) {
    let mut stream = TcpStream::connect(address).expect("connect to the product");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("bounded response read");
    let body = body.to_string();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\n{}Content-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        token.map_or_else(String::new, |token| format!(
            "Authorization: Bearer {token}\r\n"
        )),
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

// Not `Instance`: these tests pass the exact `start` arguments, with no free port added.
/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    _child: Child,
    ready: Value,
}

impl Server {
    fn start(state: &Scratch, args: &[&str]) -> Self {
        let mut child = Child::spawn(
            unseeded::command(BIN)
                .args(args)
                .env("XDG_STATE_HOME", &state.0),
        );
        let ready = child.ready();
        Self {
            _child: child,
            ready,
        }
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
