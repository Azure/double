//! Runs `start` in an executable that adds the example provider, and checks that each listener
//! serves the routes declared on its host, and that a provider receives the origin of every host.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "../../azure-double/tests/support/child.rs"]
mod child;
#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

#[path = "support/http_endpoint.rs"]
mod http_endpoint;

use child::{Child, HANG_LIMIT};
use http_endpoint::port_of;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
/// A service instant no host running these tests is set to, and its seconds since 1970.
const ISSUED_AT: &str = "2030-01-02T03:04:05Z";
const ISSUED: u64 = 1_893_553_445;

#[test]
fn start_help_lists_only_the_listeners_the_executable_declares() {
    let output = unseeded::command(BIN)
        .args(["start", "--help"])
        .output()
        .expect("the example executable runs");
    assert!(output.status.success(), "{output:?}");
    let help = String::from_utf8(output.stdout).expect("UTF-8 help");
    for option in ["--example-port", "--example-origin"] {
        assert!(help.contains(option), "{help}");
    }
    for option in ["--queue-port", "--queue-origin"] {
        assert!(!help.contains(option), "{help}");
    }
}

#[test]
fn the_banner_reports_the_declared_listener_on_its_bound_port() {
    let mut child = Child::spawn(unseeded::command(BIN).args([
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
        "--example-port",
        "0",
    ]));
    let line = (0..40)
        .map(|_| child.line())
        .find(|line| line.contains("http://localhost:") && line.contains("Example"))
        .expect("the banner lists the example listener");
    let origin = line.split_whitespace().last().expect("an origin");
    let port = port_of(&Value::from(origin));
    let (status, _, body) = request(port, "GET", "/example/v1.0/listener");
    assert_eq!(status, 200, "{body:?}");
}

#[test]
fn a_provider_declares_an_opt_in_listener_without_shared_wiring() {
    let server = Server::start(&[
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
        "--example-port",
        "0",
        "--output",
        "json",
    ]);
    let endpoints = &server.ready["endpoints"];
    let portal = port_of(&endpoints["portal"]);
    let example = port_of(&endpoints["example"]);
    let path = "/example/v1.0/listener";

    assert!(
        server.ready["hosts"]
            .as_array()
            .expect("readiness hosts")
            .iter()
            .any(|host| { host["service"] == "example" && host["port"] == example })
    );
    let (status, head, body) = request(example, "GET", path);
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, b"example");
    assert_eq!(request(portal, "GET", path).0, 404);

    let (status, head, body) = request(portal, "GET", "/api/status");
    assert_eq!(status, 200, "{head}");
    let status: Value = serde_json::from_slice(&body).expect("JSON status");
    assert_eq!(&status["endpoints"], endpoints);

    let output = unseeded::command(BIN)
        .args([
            "status",
            "--portal",
            endpoints["portal"].as_str().expect("a portal origin"),
            "--output",
            "json",
        ])
        .output()
        .expect("the example executable runs");
    let report: Value = serde_json::from_slice(&output.stdout).expect("JSON status report");
    let checks = report["checks"].as_array().expect("status checks");
    assert_eq!(checks[0]["name"], "instance", "{report}");
    assert_eq!(checks[0]["state"], "ready", "{report}");
    assert!(
        checks.iter().all(|check| check["name"] != "example"),
        "the loopback example listener needs no address check: {report}"
    );
}

#[test]
fn each_listener_serves_the_routes_on_its_host() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    assert!(endpoints.get("example").is_none());
    let port = |name: &str| port_of(&endpoints[name]);

    let (status, head, body) = request(port("portal"), "GET", "/example/v1.0/echo/hi");
    assert_eq!(status, 200, "{head}");
    assert_eq!(body, b"hi");

    // The origins route is declared on the Resource Manager host only.
    let (status, head, body) = request(port("resourceManager"), "GET", "/example/v1.0/origins");
    assert_eq!(status, 200, "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    let origins: Value = serde_json::from_slice(&body).expect("the origins are JSON");
    assert_eq!(
        &origins, endpoints,
        "a provider sees the origins start reports"
    );

    let (status, head, _) = request(port("resourceManager"), "DELETE", "/example/v1.0/origins");
    assert_eq!(status, 405, "{head}");
    assert!(head.lines().any(|line| line == "allow: get"), "{head}");

    let (status, head, _) = request(port("portal"), "GET", "/example/v1.0/origins");
    assert_eq!(status, 404, "{head}");
    for name in ["authority", "graph", "keyVault"] {
        let (status, head, _) = request(port(name), "GET", "/example/v1.0/origins");
        assert_eq!(status, 501, "{name}: {head}");
    }
    for name in ["resourceManager", "authority", "graph", "keyVault"] {
        let (status, head, _) = request(port(name), "GET", "/example/v1.0/echo/hi");
        assert_eq!(status, 501, "{name}: {head}");
        let (status, head, _) = request(port(name), "GET", "/");
        assert_eq!(
            status, 501,
            "only the portal serves its pages: {name}: {head}"
        );
    }
    let (status, head, _) = request(port("portal"), "GET", "/");
    assert_eq!(status, 200, "{head}");
}

/// The request log names the provider route that answered a request by the route's ID, and a
/// path served only with other methods as unrouted.
#[test]
fn the_request_log_names_the_route_that_answered() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    let portal = port_of(&endpoints["portal"]);
    let resource_manager = port_of(&endpoints["resourceManager"]);

    let (status, head, _) = request(resource_manager, "GET", "/example/v1.0/origins");
    assert_eq!(status, 200, "{head}");
    let (status, head, _) = request(resource_manager, "DELETE", "/example/v1.0/origins");
    assert_eq!(status, 405, "{head}");
    let (status, head, _) = request(portal, "GET", "/example/v1.0/echo/hi?api-version=1&word=x");
    assert_eq!(status, 200, "{head}");

    let (status, head, body) = request(portal, "GET", "/api/management/requests");
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the entries are JSON");
    let summary: Vec<(String, String, String, u64)> = entries
        .as_array()
        .expect("an array")
        .iter()
        .filter(|entry| {
            entry["path"]
                .as_str()
                .is_some_and(|path| path.starts_with("/example/"))
        })
        .map(|entry| {
            (
                entry["host"].as_str().expect("a host").to_owned(),
                entry["query"].as_str().expect("a query").to_owned(),
                entry["answeredBy"].as_str().expect("answeredBy").to_owned(),
                entry["status"].as_u64().expect("a status"),
            )
        })
        .collect();
    let expected = [
        ("resourceManager", "", "route:origins", 200),
        ("resourceManager", "", "unrouted", 405),
        (
            "portal",
            "api-version=1&word=REDACTED",
            "route:echo-word",
            200,
        ),
    ]
    .map(|(host, query, by, status)| (host.to_owned(), query.to_owned(), by.to_owned(), status));
    assert_eq!(summary, expected);
}

/// The Key Vault provider receives the original `Host` header for the advertised service
/// address and the literal loopback address.
#[test]
fn a_provider_on_the_key_vault_host_receives_the_vault_host_name() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    let key_vault = port_of(&endpoints["keyVault"]);

    for name in ["localhost", "127.0.0.1"] {
        let (status, head, body) = request_to(key_vault, name, "GET", "/example/v1.0/host");
        assert_eq!(status, 200, "{name}: {head}");
        assert_eq!(body, format!("{name}:{key_vault}").as_bytes(), "{name}");
    }
    for name in ["portal", "resourceManager", "authority", "graph"] {
        let (status, head, _) = request(port_of(&endpoints[name]), "GET", "/example/v1.0/host");
        let unrouted = if name == "portal" { 404 } else { 501 };
        assert_eq!(status, unrouted, "{name}: {head}");
    }
}

/// The managed identity listener runs only with `--managed-identity-origin`. A provider's routes
/// on its host are served there, and the provider learns the listener's origin. The listener
/// checks the `X-IDENTITY-HEADER` secret of an App Service token request before the provider sees
/// it, so the provider answers only requests that carry the secret. Here the provider is a test
/// issuer, which answers an App Service token request in the shape App Service documents.
#[test]
fn a_provider_on_the_managed_identity_host_issues_tokens_for_checked_requests() {
    let server = start_with_managed_identity();
    let endpoints = &server.ready["endpoints"];
    let managed_identity = port_of(&endpoints["managedIdentity"]);
    let app_service = &server.ready["managedIdentity"]["appService"];
    let path = app_service["IDENTITY_ENDPOINT"]
        .as_str()
        .and_then(|url| url.strip_prefix(&format!("http://127.0.0.1:{managed_identity}")))
        .expect("the IDENTITY_ENDPOINT is on the managed identity listener")
        .to_owned();
    let query = format!("{path}?api-version=2019-08-01&resource=https%3A%2F%2Fvault.azure.net");

    server.stop_clock_at(ISSUED_AT);
    let (status, head, body) = request_with(
        managed_identity,
        &query,
        &[("X-IDENTITY-HEADER", "synthetic-secret")],
    );
    assert_app_service_token(status, &head, &body, ISSUED);
    let (status, head, body) =
        request_with(managed_identity, &query, &[("X-IDENTITY-HEADER", "guess")]);
    assert_eq!(status, 403, "{head}");
    assert!(body.is_empty(), "{body:?}");
    for name in [
        "portal",
        "resourceManager",
        "authority",
        "graph",
        "keyVault",
    ] {
        let port = port_of(&endpoints[name]);
        let (status, head, _) =
            request_with(port, &query, &[("X-IDENTITY-HEADER", "synthetic-secret")]);
        let unrouted = if name == "portal" { 404 } else { 501 };
        assert_eq!(status, unrouted, "{name}: {head}");
    }

    let (status, head, body) = request(
        port_of(&endpoints["resourceManager"]),
        "GET",
        "/example/v1.0/origins",
    );
    assert_eq!(status, 200, "{head}");
    let origins: Value = serde_json::from_slice(&body).expect("the origins are JSON");
    assert_eq!(
        &origins, endpoints,
        "a provider sees the origins start reports"
    );
}

/// The test issuer answers an IMDS token request in the shape the virtual machine page documents.
#[test]
fn the_test_issuer_answers_imds_in_the_documented_shape() {
    let server = start_with_managed_identity();
    let managed_identity = port_of(&server.ready["endpoints"]["managedIdentity"]);
    let imds_query = "/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https%3A%2F%2Fvault.azure.net";
    let (status, head, body) = request_with(managed_identity, imds_query, &[("Metadata", "true")]);
    assert_imds_token(status, &head, &body);
}

/// The managed identity listener refuses an App Service token request whose `X-IDENTITY-HEADER`
/// isn't the secret before the provider sees it. The request still matched the provider's route,
/// so its entry names the provider's service beside the refusal.
#[test]
fn an_app_service_request_refused_for_its_secret_names_the_service() {
    let server = start_with_managed_identity();
    let managed_identity = port_of(&server.ready["endpoints"]["managedIdentity"]);
    let query = "/MSI/token?api-version=2019-08-01&resource=https%3A%2F%2Fvault.azure.net";
    let (status, head, _) =
        request_with(managed_identity, query, &[("X-IDENTITY-HEADER", "guess")]);
    assert_eq!(status, 403, "{head}");

    let entry = only_entry(&server, "/MSI/token");
    assert_eq!(entry["status"], 403, "{entry}");
    assert_eq!(entry["answeredBy"], "identity-header", "{entry}");
    assert_eq!(entry["service"], "example", "{entry}");
}

/// The managed identity listener refuses an IMDS token request without `Metadata: true` before the
/// provider sees it. The request still matched the provider's route, so its entry names the
/// provider's service beside the refusal.
#[test]
fn an_imds_request_refused_for_its_metadata_header_names_the_service() {
    let server = start_with_managed_identity();
    let managed_identity = port_of(&server.ready["endpoints"]["managedIdentity"]);
    let query = "/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https%3A%2F%2Fvault.azure.net";
    let (status, head, _) = request_with(managed_identity, query, &[]);
    assert_eq!(status, 400, "{head}");

    let entry = only_entry(&server, "/metadata/identity/oauth2/token");
    assert_eq!(entry["status"], 400, "{entry}");
    assert_eq!(entry["answeredBy"], "metadata-header", "{entry}");
    assert_eq!(entry["service"], "example", "{entry}");
}

/// A method that no route on the path accepts gets `405`. No route matches the request's method,
/// so its entry names no service.
#[test]
fn a_405_for_a_method_the_route_refuses_names_no_service() {
    let server = start_with_managed_identity();
    let resource_manager = port_of(&server.ready["endpoints"]["resourceManager"]);
    let (status, head, _) = request(resource_manager, "DELETE", "/example/v1.0/origins");
    assert_eq!(status, 405, "{head}");

    let entry = only_entry(&server, "/example/v1.0/origins");
    assert_eq!(entry["method"], "DELETE", "{entry}");
    assert_eq!(entry["status"], 405, "{entry}");
    assert_eq!(entry["answeredBy"], "unrouted", "{entry}");
    assert!(entry.get("service").is_none(), "{entry}");
}

/// The one entry that `after=0` lists for `path`.
fn only_entry(server: &Server, path: &str) -> Value {
    let portal = port_of(&server.ready["endpoints"]["portal"]);
    let (status, head, body) = request(portal, "GET", "/api/management/requests?after=0");
    assert_eq!(status, 200, "{head}");
    let entries: Value = serde_json::from_slice(&body).expect("the entries are JSON");
    let mut matching: Vec<Value> = entries
        .as_array()
        .expect("an array")
        .iter()
        .filter(|entry| entry["path"] == path)
        .cloned()
        .collect();
    assert_eq!(matching.len(), 1, "{entries}");
    matching.remove(0)
}

/// Starts every listener on a free port, with the managed identity listener on loopback and the
/// App Service secret `synthetic-secret`.
fn start_with_managed_identity() -> Server {
    Server::start(&[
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
        "--managed-identity-origin",
        "http://127.0.0.1:0",
        "--managed-identity-header",
        "synthetic-secret",
        "--output",
        "json",
    ])
}

/// Checks the test issuer's App Service token answer against the sample response that App Service
/// documents, which has exactly these fields, `expires_on` as a string of seconds:
/// <https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#connect-to-azure-services-in-app-code>.
/// The token was issued at `issued` seconds of service time and lasts 3599 seconds, so its `iat`
/// and `nbf` claims are `issued`, and its `exp` claim and `expires_on` are 3599 seconds later.
fn assert_app_service_token(status: u16, head: &str, body: &[u8], issued: u64) {
    let token = token_fields(status, head, body);
    let claims = jwt_claims(&token);
    assert_eq!(claims["iat"], issued, "{claims}");
    assert_eq!(claims["nbf"], issued, "{claims}");
    assert_eq!(claims["exp"], issued + 3599, "{claims}");
    assert_eq!(token["expires_on"], (issued + 3599).to_string(), "{token}");
    assert_eq!(
        keys(&token),
        [
            "access_token",
            "client_id",
            "expires_on",
            "resource",
            "token_type"
        ],
        "{token}"
    );
    assert_eq!(token["resource"], "https://vault.azure.net", "{token}");
    assert!(token["client_id"].is_string(), "{token}");
}

/// Checks the test issuer's IMDS token answer against the sample response that the virtual
/// machine page documents, which has exactly these fields, the times as strings of seconds:
/// <https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http>.
fn assert_imds_token(status: u16, head: &str, body: &[u8]) {
    let token = token_fields(status, head, body);
    assert_eq!(
        keys(&token),
        [
            "access_token",
            "expires_in",
            "expires_on",
            "not_before",
            "refresh_token",
            "resource",
            "token_type"
        ],
        "{token}"
    );
    assert_eq!(token["resource"], "https://vault.azure.net", "{token}");
    assert_eq!(token["refresh_token"], "", "{token}");
    assert_eq!(token["expires_in"], "3599", "{token}");
    let not_before: u64 = token["not_before"]
        .as_str()
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or_else(|| panic!("not_before is a number of seconds: {token}"));
    let expires_on: u64 = token["expires_on"]
        .as_str()
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or_else(|| panic!("expires_on is a number of seconds: {token}"));
    assert_eq!(expires_on - not_before, 3599, "{token}");
}

/// The fields both token answers share: a JSON bearer token and when it expires.
fn token_fields(status: u16, head: &str, body: &[u8]) -> Value {
    assert_eq!(status, 200, "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    let token: Value = serde_json::from_slice(body).expect("the answer is JSON");
    let access = token["access_token"].as_str().unwrap_or_default();
    assert_eq!(access.split('.').count(), 3, "a JWT: {token}");
    assert_eq!(token["token_type"], "Bearer", "{token}");
    let expires_on: u64 = token["expires_on"]
        .as_str()
        .and_then(|seconds| seconds.parse().ok())
        .unwrap_or_else(|| panic!("expires_on is a number of seconds: {token}"));
    assert!(expires_on > 1_700_000_000, "{token}");
    token
}

/// The claims of the JWT in a token answer's `access_token`.
fn jwt_claims(token: &Value) -> Value {
    let access = token["access_token"].as_str().unwrap_or_default();
    let payload = access
        .split('.')
        .nth(1)
        .unwrap_or_else(|| panic!("a JWT has a payload: {token}"));
    let json = URL_SAFE_NO_PAD
        .decode(payload)
        .unwrap_or_else(|error| panic!("{error}: {token}"));
    serde_json::from_slice(&json).unwrap_or_else(|error| panic!("{error}: {token}"))
}

/// The names of a JSON object's fields, sorted.
fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap_or_else(|| panic!("an object: {value}"))
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

/// `portal start` runs only the portal listener, so a route on another host isn't served there.
#[test]
fn portal_start_serves_only_the_portal_host() {
    let server = Server::start(&["portal", "start", "--port", "0", "--output", "json"]);
    let port = port_of(&server.ready["url"]);

    let (status, head, _) = request(port, "GET", "/example/v1.0/origins");
    assert_eq!(status, 404, "{head}");
    let (status, head, _) = request(port, "GET", "/example/v1.0/echo/hi");
    assert_eq!(status, 200, "{head}");
}

/// A Resource Manager route answers its path in any case, and the name it captures keeps the case
/// the client sent. A route on another host still matches only its own case.
/// [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes) gives the reasons.
#[test]
fn a_resource_manager_route_answers_its_path_in_any_case() {
    let server = Server::start(&[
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
    ]);
    let endpoints = &server.ready["endpoints"];
    let resource_manager = port_of(&endpoints["resourceManager"]);
    let subscription = "/subscriptions/00000000-0000-0000-0000-000000000000";

    for path in [
        format!("{subscription}/resourceGroups/MyGroup"),
        format!("{subscription}/resourcegroups/MyGroup"),
        format!("{subscription}/RESOURCEGROUPS/MyGroup?api-version=2024-11-01"),
    ] {
        let (status, head, body) = request(resource_manager, "GET", &path);
        assert_eq!(status, 200, "{path}: {head}");
        assert_eq!(body, b"MyGroup", "{path}");
    }

    let (status, head, _) = request(
        port_of(&endpoints["portal"]),
        "GET",
        "/EXAMPLE/v1.0/echo/hi",
    );
    assert_eq!(status, 404, "{head}");
}

/// The portal lists what the installed providers add to it and serves their files with the
/// extension host's: the example provider's header action, its module, and the host that mounts
/// it, each as the build wrote it. A path that leaves a provider's folder, a provider that isn't
/// installed, and a file no provider lists get 404.
#[test]
fn the_portal_lists_and_serves_the_example_header_action() {
    let server = Server::start(&[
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
    ]);
    let portal = port_of(&server.ready["endpoints"]["portal"]);

    let (status, head, page) = request(portal, "GET", "/");
    assert_eq!(status, 200, "{head}");
    let page = String::from_utf8(page).expect("the shell is UTF-8");
    assert_eq!(
        page.matches(r#"<script src="./extensions/host.js" defer></script>"#)
            .count(),
        1,
        "the shell loads the extension host once: {page}"
    );

    let (status, head, body) = request(portal, "GET", "/api/portal/extensions");
    assert_eq!(status, 200, "{head}");
    assert!(head.contains("content-type: application/json"), "{head}");
    assert!(head.contains("cache-control: no-store"), "{head}");
    let listing: Value = serde_json::from_slice(&body).expect("the descriptor is JSON");
    assert_eq!(listing["refused"], serde_json::json!([]), "{listing}");
    let extensions = listing["extensions"].as_array().expect("a list");
    assert_eq!(extensions.len(), 2, "{listing}");
    let example = extensions
        .iter()
        .find(|extension| extension["provider"] == "example")
        .expect("the example's additions are listed");
    assert_eq!(
        example["headerAction"],
        serde_json::json!({
            "id": "about",
            "label": "Example provider",
            "module": "./extensions/example/header.js"
        }),
        "{listing}"
    );

    let built = |path: &str| {
        let file = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&file).unwrap_or_else(|error| panic!("{file}: {error}"))
    };
    for (path, file, script) in [
        (
            "/extensions/host.js",
            "portal/extensions/dist/host.js",
            true,
        ),
        (
            "/extensions/host.css",
            "portal/extensions/dist/host.css",
            false,
        ),
        (
            "/extensions/example/header.js",
            "crates/azure-double-provider-example/portal/header.js",
            true,
        ),
    ] {
        let (status, head, body) = request(portal, "GET", path);
        assert_eq!(status, 200, "{path}: {head}");
        assert!(head.contains("x-content-type-options: nosniff"), "{head}");
        assert_eq!(
            head.contains("content-type: text/javascript; charset=utf-8"),
            script,
            "{path}: {head}"
        );
        assert_eq!(body, built(file), "{path} is the built file");
    }
    for path in [
        "/extensions/example/../host.js",
        "/extensions/example/%2e%2e/host.js",
        "/extensions/example/missing.js",
        "/extensions/sample/inbox.js",
        "/extensions/",
    ] {
        let (status, head, _) = request(portal, "GET", path);
        assert_eq!(status, 404, "{path}: {head}");
    }
}

/// A server started by a test, with the JSON object from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    _child: Child,
    ready: Value,
}

impl Server {
    fn start(args: &[&str]) -> Self {
        let mut child = Child::spawn(unseeded::command(BIN).args(args));
        let ready = child.ready();
        Self {
            _child: child,
            ready,
        }
    }

    /// Stops the service clock and sets it to `instant` with `azure-double time`.
    fn stop_clock_at(&self, instant: &str) {
        let portal = self.ready["endpoints"]["portal"]
            .as_str()
            .expect("a portal endpoint");
        for args in [
            &["time", "stop"][..],
            &["time", "set", "--instant", instant],
        ] {
            let output = Command::new(BIN)
                .args(args)
                .args(["--portal", portal])
                .stdin(Stdio::null())
                .output()
                .expect("azure-double-example runs");
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

/// Sends one HTTP/1.1 request and returns the status code, the lowercase header block, and the
/// body.
fn request(port: u16, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    request_to(port, "127.0.0.1", method, path)
}

/// Sends one HTTP/1.1 request to `host` on `port` with the same authority in the `Host` header.
fn request_to(port: u16, host: &str, method: &str, path: &str) -> (u16, String, Vec<u8>) {
    send(port, host, method, path, &[])
}

/// Sends a GET request with these headers to the listener on `port`.
fn request_with(port: u16, path: &str, headers: &[(&str, &str)]) -> (u16, String, Vec<u8>) {
    send(port, "127.0.0.1", "GET", path, headers)
}

/// Sends one HTTP/1.1 request and returns the status code, the lowercase header block, and the
/// body.
fn send(
    port: u16,
    host: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect((host, port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    for (name, value) in headers {
        head.extend([*name, ": ", *value, "\r\n"]);
    }
    head.push_str("Content-Length: 0\r\nConnection: close\r\n\r\n");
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
    let head = String::from_utf8(response[..end].to_vec())
        .expect("the header block is text")
        .to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("the response has a status code");
    (status, head, response[end + 4..].to_vec())
}
