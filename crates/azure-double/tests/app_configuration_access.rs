//! Who may use an Azure App Configuration store with a Microsoft Entra token, through a running
//! `azure-double start`: a caller of the store's tenant whose role holds the request's action.
//! Tokens come from the product's own authority.

use crate::support::instance;
use instance::{Answer, Instance, send};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const VERSION: &str = "api-version=2026-04-01";
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_TENANT: &str = "99999999-9999-4999-8999-999999999999";
const PRINCIPAL: &str = "3333cccc-3333-4333-8333-33333333cccc";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const INNER_GROUP: &str = "77777777-7777-4777-8777-777777777777";
const OUTER_GROUP: &str = "88888888-8888-4888-8888-888888888888";
const SECRET: &str = "synthetic-client-secret";
const OWNER: &str = "App Configuration Data Owner";
const READER: &str = "App Configuration Data Reader";
const STORES: &str = "/api/management/app-configuration/stores";
const WRONG_TENANT: &str = "HMAC-SHA256, Bearer error=\"invalid_token\", error_description=\"The access token is from the wrong issuer. It must match the AD tenant associated with the subscription to which the configuration store belongs. If you just transferred your subscription and see this error message, please try back later.\"";

/// Starts an instance with two tenants. Each holds the same application and service principal, the
/// App Configuration resource, and an inner group, with the principal, inside an outer group.
fn start() -> Instance {
    let server = Instance::start(BIN, &["--app-configuration-port", "0"]);
    let bind = |collection, id| format!("https://graph.microsoft.com/v1.0/{collection}/{id}");
    for tenant in [TENANT, OTHER_TENANT] {
        let document = json!({"document": {
            "organization": {"id": tenant, "displayName": "Synthetic Tenant"},
            "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                {"id": "55555555-5555-4555-8555-555555555555",
                    "appId": "56565656-5656-4656-8656-565656565656",
                    "servicePrincipalNames": ["https://appconfig.azure.com"]}],
            "groups": [
                {"id": INNER_GROUP, "displayName": "Inner", "members@odata.bind": [bind("servicePrincipals", PRINCIPAL)]},
                {"id": OUTER_GROUP, "displayName": "Outer", "members@odata.bind": [bind("groups", INNER_GROUP)]}]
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

/// Redeems the application's client secret in `tenant` for an App Configuration token.
fn token(server: &Instance, tenant: &str) -> String {
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope=https%3A%2F%2Fappconfig.azure.com%2F.default"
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

fn create(server: &Instance, store: &Value) -> Answer {
    server.call("POST", STORES, None, Some(&store.to_string()))
}

/// Creates the store `name` of [`TENANT`] with `grants`.
fn store(server: &Instance, name: &str, grants: &Value) {
    let created = create(
        server,
        &json!({"name": name, "tenant": TENANT, "grants": grants}),
    );
    assert_eq!(created.status, 200, "{}", created.text());
}

/// Sends a request to `path` of the store `name` with the bearer `token`.
fn call(server: &Instance, token: &str, method: &str, name: &str, path: &str) -> Answer {
    let authorization = format!("Bearer {token}");
    let body: &[u8] = if method == "PUT" && path.starts_with("/kv/") {
        br#"{"value":"changed"}"#
    } else {
        &[]
    };
    send(
        server.port("appConfiguration"),
        method,
        &format!("/{name}{path}?{VERSION}"),
        &[("Authorization", authorization.as_str())],
        body,
    )
}

const READS: [(&str, &str); 3] = [("GET", "/kv/color"), ("GET", "/kv"), ("GET", "/revisions")];
const WRITES: [(&str, &str); 4] = [
    ("PUT", "/kv/color"),
    ("PUT", "/locks/color"),
    ("DELETE", "/locks/color"),
    ("DELETE", "/kv/color"),
];

#[test]
fn an_owner_reads_and_writes_and_a_reader_only_reads() {
    let server = start();
    let token = token(&server, TENANT);
    let upper = PRINCIPAL.to_ascii_uppercase();
    store(&server, "owned-store", &json!({upper: OWNER}));
    store(&server, "read-store", &json!({PRINCIPAL: READER}));

    for (method, path) in [WRITES[0]].iter().chain(&READS).chain(&WRITES[1..]) {
        let response = call(&server, &token, method, "owned-store", path);
        assert_eq!(response.status, 200, "{method} {path}: {}", response.text());
    }

    // The store is empty, so the read of its one key-value is a 404 that passed the role check.
    for ((method, path), status) in READS.iter().zip([404, 200, 200]) {
        let response = call(&server, &token, method, "read-store", path);
        assert_eq!(
            response.status,
            status,
            "{method} {path}: {}",
            response.text()
        );
    }
    for (method, path) in WRITES {
        let refused = call(&server, &token, method, "read-store", path);
        assert_eq!(
            (refused.status, refused.body.len()),
            (403, 0),
            "{method} {path}"
        );
        assert!(refused.header("www-authenticate").is_none());
    }
    let read = call(&server, &token, "GET", "read-store", "/kv/color");
    assert_eq!(read.status, 404, "a refused write stored the key-value");
}

#[test]
fn a_caller_without_a_role_reads_and_writes_nothing() {
    let server = start();
    let token = token(&server, TENANT);
    store(&server, "closed-store", &json!({}));
    // A role on one store gives nothing on another.
    store(&server, "owned-store", &json!({PRINCIPAL: OWNER}));
    for (method, path) in READS.iter().chain(&WRITES) {
        let refused = call(&server, &token, method, "closed-store", path);
        assert_eq!(
            (refused.status, refused.body.len()),
            (403, 0),
            "{method} {path}"
        );
    }
}

#[test]
fn a_group_gives_its_role_to_members_of_the_groups_inside_it() {
    let server = start();
    let token = token(&server, TENANT);
    for (name, group) in [("inner-store", INNER_GROUP), ("outer-store", OUTER_GROUP)] {
        store(&server, name, &json!({group: READER}));
        let read = call(&server, &token, "GET", name, "/kv");
        assert_eq!(read.status, 200, "{name}: {}", read.text());
        let refused = call(&server, &token, "PUT", name, "/kv/color");
        assert_eq!(refused.status, 403, "{name}");
    }
    // The role that allows the action counts, whichever grant gives it.
    store(
        &server,
        "both-store",
        &json!({PRINCIPAL: READER, OUTER_GROUP: OWNER}),
    );
    let written = call(&server, &token, "PUT", "both-store", "/kv/color");
    assert_eq!(written.status, 200, "{}", written.text());
}

#[test]
fn a_token_from_another_tenant_is_refused_although_its_caller_has_the_same_id() {
    let server = start();
    store(&server, "owned-store", &json!({PRINCIPAL: OWNER}));
    let created = create(&server, &json!({"name": "keyed-store"}));
    assert_eq!(created.status, 200, "{}", created.text());

    let foreign = token(&server, OTHER_TENANT);
    let own = token(&server, TENANT);
    for (token, name) in [(&foreign, "owned-store"), (&own, "keyed-store")] {
        for (method, path) in [READS[0], WRITES[0]] {
            let refused = call(&server, token, method, name, path);
            assert_eq!((refused.status, refused.body.len()), (401, 0), "{name}");
            assert_eq!(refused.header("www-authenticate"), Some(WRONG_TENANT));
        }
    }
    let read = call(&server, &own, "GET", "owned-store", "/kv/color");
    assert_eq!(read.status, 404, "a refused write stored the key-value");
    let missing = call(&server, &own, "GET", "missing-store", "/kv");
    assert_eq!(missing.status, 404);
}

#[test]
fn a_token_whose_caller_was_deleted_is_refused() {
    let server = start();
    let token = token(&server, TENANT);
    store(&server, "owned-store", &json!({PRINCIPAL: OWNER}));
    // The groups go first, because an object that a group holds can't be deleted.
    for resource in [
        format!("groups/{OUTER_GROUP}"),
        format!("groups/{INNER_GROUP}"),
        format!("servicePrincipals/{PRINCIPAL}"),
    ] {
        let path = format!("/api/management/tenants/{TENANT}/{resource}");
        let shown = server.call("GET", &path, None, None);
        let version = shown.header("etag").expect("a version").to_owned();
        let deleted = server.call("DELETE", &path, Some(&version), Some("{}"));
        assert_eq!(deleted.status, 204, "{resource}: {}", deleted.text());
    }

    let refused = call(&server, &token, "PUT", "owned-store", "/kv/color");
    assert_eq!(refused.status, 401);
    let challenge = refused.header("www-authenticate").expect("a challenge");
    assert!(
        challenge.contains("Authorization token failed validation"),
        "{challenge}"
    );
}

#[test]
fn create_takes_a_tenant_and_grants_and_refuses_ones_it_cannot_use() {
    let server = start();
    let reader_id = "516239f1-63e1-4d78-a4de-a74fb236a071";
    let created = server.run_json(&[
        "app-configuration",
        "store",
        "create",
        "--name",
        "contoso-settings",
        "--tenant",
        TENANT,
        "--grants",
        &format!("{PRINCIPAL}={OWNER}"),
        "--grants",
        &format!("{OUTER_GROUP}={reader_id}"),
    ]);
    assert_eq!(created["tenant"], TENANT);
    assert_eq!(
        created["grants"],
        json!({PRINCIPAL: OWNER, OUTER_GROUP: READER})
    );
    let shown = server.call("GET", &format!("{STORES}/contoso-settings"), None, None);
    assert_eq!(shown.json()["grants"], created["grants"]);
    assert_eq!(shown.json()["tenant"], TENANT);

    let unknown = "12345678-1234-4234-8234-123456789012";
    for (tenant, grants, says) in [
        (None, json!({PRINCIPAL: OWNER}), "Give the tenant's ID"),
        (Some(unknown), json!({}), "No imported tenant has the ID"),
        (
            Some(TENANT),
            json!({unknown: OWNER}),
            "isn't the object ID of a user, group, or service principal",
        ),
        (
            Some(TENANT),
            json!({PRINCIPAL: "Contributor"}),
            "'Contributor' isn't an App Configuration data role. Use App Configuration Data Reader or App Configuration Data Owner.",
        ),
        (
            Some(TENANT),
            json!({PRINCIPAL: OWNER, PRINCIPAL.to_ascii_uppercase(): READER}),
            "more than once. Give each object ID one role.",
        ),
    ] {
        let mut store = json!({"name": "refused-store", "grants": grants});
        if let Some(tenant) = tenant {
            store["tenant"] = json!(tenant);
        }
        let refused = create(&server, &store);
        assert_eq!(refused.status, 400, "{store}: {}", refused.text());
        assert!(refused.text().contains(says), "{}", refused.text());
    }
    let missing = server.call("GET", &format!("{STORES}/refused-store"), None, None);
    assert_eq!(missing.status, 404, "a refused create made the store");
}
