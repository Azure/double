//! Who may use the search service with a Microsoft Entra token, through a running
//! `azure-double start`: a caller of the service's tenant whose roles hold the request's action.
//! Tokens come from the product's own authority.

use crate::support::instance;
use instance::{Answer, Instance, send};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_TENANT: &str = "99999999-9999-4999-8999-999999999999";
const PRINCIPAL: &str = "3333cccc-3333-4333-8333-33333333cccc";
const GROUP: &str = "77777777-7777-4777-8777-777777777777";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const SECRET: &str = "synthetic-client-secret";
const SERVICE: &str = "/api/management/ai-search/service";
const MANAGER: &str = "Search Service Contributor";
const WRITER: &str = "Search Index Data Contributor";
const READER: &str = "Search Index Data Reader";

/// Starts an instance with two tenants. Each holds the same application, its service principal in
/// a group, and the Azure AI Search resource.
fn start(options: &[&str]) -> Instance {
    let server = Instance::start(BIN, &[&["--ai-search-port", "0"], options].concat());
    for tenant in [TENANT, OTHER_TENANT] {
        let member = format!("https://graph.microsoft.com/v1.0/servicePrincipals/{PRINCIPAL}");
        let document = json!({"document": {
            "organization": {"id": tenant, "displayName": "Synthetic Tenant"},
            "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                {"id": "55555555-5555-4555-8555-555555555555",
                    "appId": "56565656-5656-4656-8656-565656565656",
                    "servicePrincipalNames": ["https://search.azure.com"]}],
            "groups": [{"id": GROUP, "displayName": "Searchers", "members@odata.bind": [member]}]
        }});
        let imported = server.call(
            "POST",
            "/api/management/tenants",
            None,
            Some(&document.to_string()),
        );
        assert_eq!(imported.status, 200, "{}", imported.text());
    }
    server
}

fn create(server: &Instance, service: &Value) -> Answer {
    server.call("POST", SERVICE, None, Some(&service.to_string()))
}

/// Redeems the application's client secret in `tenant` for an Azure AI Search token.
fn token(server: &Instance, tenant: &str) -> String {
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope=https%3A%2F%2Fsearch.azure.com%2F.default"
    );
    let answer = send(
        server.port("authority"),
        "POST",
        &format!("/{tenant}/oauth2/v2.0/token"),
        &[("Content-Type", "application/x-www-form-urlencoded")],
        body.as_bytes(),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned()
}

/// Sends one request of each operation with the token of `tenant`, and returns their statuses:
/// creating, reading, and listing an index, changing, reading, counting, and searching its
/// documents, and deleting it.
fn statuses(server: &Instance, tenant: &str) -> [u16; 8] {
    let authorization = format!("Bearer {}", token(server, tenant));
    let index = json!({"name": "hotels", "fields": [
        {"name": "HotelId", "type": "Edm.String", "key": true}
    ]})
    .to_string();
    [
        ("POST", "/indexes", index.as_str()),
        ("GET", "/indexes('hotels')", ""),
        ("GET", "/indexes", ""),
        (
            "POST",
            "/indexes('hotels')/docs/search.index",
            r#"{"value":[{"HotelId":"1"}]}"#,
        ),
        ("GET", "/indexes('hotels')/docs('1')", ""),
        ("GET", "/indexes('hotels')/docs/$count", ""),
        ("POST", "/indexes('hotels')/docs/search.post.search", "{}"),
        ("DELETE", "/indexes('hotels')", ""),
    ]
    .map(|(method, path, body)| {
        send(
            server.port("aiSearch"),
            method,
            &format!("{path}?api-version=2026-10-01"),
            &[("Authorization", authorization.as_str())],
            body.as_bytes(),
        )
        .status
    })
}

#[test]
fn each_role_allows_its_own_operations() {
    for (roles, expected) in [
        (MANAGER.to_owned(), [201, 200, 200, 403, 403, 403, 403, 204]),
        // No index exists, so an allowed request finds none.
        (WRITER.to_owned(), [403, 403, 403, 404, 404, 404, 404, 403]),
        (READER.to_owned(), [403, 403, 403, 403, 404, 404, 404, 403]),
        (
            format!("{MANAGER},{WRITER}"),
            [201, 200, 200, 200, 200, 200, 200, 204],
        ),
    ] {
        let server = start(&[]);
        let created = create(
            &server,
            &json!({"tenant": TENANT, "grants": {PRINCIPAL: roles}}),
        );
        assert_eq!(created.status, 200, "{}", created.text());
        assert_eq!(statuses(&server, TENANT), expected, "{roles}");
        // The same principal of another tenant is a stranger.
        assert_eq!(statuses(&server, OTHER_TENANT), [401; 8], "{roles}");
    }
}

#[test]
fn a_grant_to_a_group_covers_its_members() {
    let server = start(&[]);
    let created = create(
        &server,
        &json!({"tenant": TENANT, "grants": {GROUP: MANAGER}}),
    );
    assert_eq!(created.status, 200, "{}", created.text());
    assert_eq!(
        statuses(&server, TENANT),
        [201, 200, 200, 403, 403, 403, 403, 204]
    );
}

#[test]
fn a_service_without_a_tenant_accepts_no_token() {
    let server = start(&[]);
    assert_eq!(statuses(&server, TENANT), [401; 8]);
    let created = create(&server, &json!({}));
    assert_eq!(created.status, 200, "{}", created.text());
    assert_eq!(statuses(&server, TENANT), [401; 8]);
}

#[test]
fn a_service_shows_the_grants_it_was_created_with() {
    let server = start(&[]);
    let upper = PRINCIPAL.to_ascii_uppercase();
    let created = create(
        &server,
        &json!({"tenant": TENANT, "grants": {
            upper: format!("{}, 8ebe5a00-799e-43f5-93ac-243d3dce84a7", MANAGER.to_lowercase())
        }}),
    );
    assert_eq!(created.status, 200, "{}", created.text());
    let shown = server.call("GET", SERVICE, None, None).json();
    assert_eq!(shown, created.json());
    assert_eq!(shown["tenant"], TENANT);
    assert_eq!(
        shown["grants"],
        json!({PRINCIPAL: format!("{MANAGER}, {WRITER}")})
    );
}

#[test]
fn grants_that_name_nothing_are_refused_and_create_nothing() {
    let server = start(&[]);
    let missing = "12121212-1212-4212-8212-121212121212";
    for (service, text) in [
        (
            json!({"grants": {PRINCIPAL: READER}}),
            "Give the tenant's ID",
        ),
        (json!({"tenant": missing}), "No imported tenant"),
        (
            json!({"tenant": TENANT, "grants": {missing: READER}}),
            "isn't the object ID",
        ),
        (
            json!({"tenant": TENANT, "grants": {PRINCIPAL: "Owner"}}),
            "'Owner' isn't",
        ),
        (
            json!({"tenant": TENANT, "grants": {PRINCIPAL: format!("{READER},")}}),
            "'' isn't",
        ),
        (
            json!({"tenant": TENANT, "grants": {PRINCIPAL: READER, PRINCIPAL.to_ascii_uppercase(): WRITER}}),
            "more than once",
        ),
    ] {
        let refused = create(&server, &service);
        assert_eq!(refused.status, 400, "{service}: {}", refused.text());
        assert!(
            refused.text().contains(text),
            "{service}: {}",
            refused.text()
        );
    }
    assert_eq!(server.call("GET", SERVICE, None, None).status, 404);
}

#[test]
fn a_service_needs_the_listener() {
    let server = Instance::start(BIN, &[]);
    let refused = create(&server, &json!({}));
    assert_eq!(refused.status, 409, "{}", refused.text());
    assert!(
        refused.text().contains("--ai-search-port"),
        "{}",
        refused.text()
    );
}
