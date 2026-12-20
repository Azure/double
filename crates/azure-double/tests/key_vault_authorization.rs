//! The Key Vault data plane answers a request as its own checks conclude, through a running
//! `azure-double start`. A request with no valid token gets `401` and the vault's challenge, one
//! whose caller holds no grant gets `403`, and one whose caller holds the grant is served. These
//! tests pin what the vault does when it asks the core's authorization point and the point's
//! authorizer is the standard one, which returns the vault's own verdict.
//!
//! Tokens come from the product's own authority.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process, its management routes, and a listener's routes"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use instance::{Answer, Instance, send};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const PRINCIPAL: &str = "3333cccc-3333-4333-8333-33333333cccc";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const SECRET: &str = "synthetic-client-secret";

/// Starts an instance whose tenant holds an application with a client secret and the Key Vault
/// service principal, and whose vault grants `grants`. It returns the instance and a Key Vault
/// token for the application.
fn start(grants: &Value) -> (Instance, String) {
    let server = Instance::start(BIN, &[]);
    let tenant = json!({
        "document": {
            "organization": {"id": TENANT, "displayName": "Synthetic Tenant"},
            "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION}]
        }
    });
    let imported = server.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&tenant.to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    let configuration = json!({
        "document": {"tenant": TENANT, "authority": server.endpoint("authority"), "grants": grants}
    });
    let configured = server.call(
        "PUT",
        "/api/management/key-vault/configuration",
        None,
        Some(&configuration.to_string()),
    );
    assert_eq!(configured.status, 200, "{}", configured.text());
    let token = token(&server);
    (server, token)
}

/// Redeems the application's client secret at the product's authority for a Key Vault token.
fn token(server: &Instance) -> String {
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope={VAULT_APPLICATION}%2F.default"
    );
    let answer = send(
        server.port("authority"),
        "POST",
        &format!("/{TENANT}/oauth2/v2.0/token"),
        &[("Content-Type", "application/x-www-form-urlencoded")],
        body.as_bytes(),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["access_token"]
        .as_str()
        .expect("an access token")
        .to_owned()
}

/// Calls the vault's `path` with `method`, as the caller `token` names or with no token. A `body`
/// is sent as JSON.
fn vault(
    server: &Instance,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Answer {
    let authorization = token.map(|token| format!("Bearer {token}"));
    let mut headers = vec![("Content-Type", "application/json")];
    if let Some(authorization) = authorization.as_deref() {
        headers.push(("Authorization", authorization));
    }
    let body = body.map(Value::to_string).unwrap_or_default();
    send(
        server.port("keyVault"),
        method,
        &format!("{path}?api-version=2026-04-01"),
        &headers,
        body.as_bytes(),
    )
}

/// A request with no token, or a token that is not one, gets the vault's `401` and its challenge,
/// and stores nothing.
#[test]
fn a_request_without_a_valid_token_gets_the_documented_401_and_challenge() {
    let (server, token) = start(&json!({PRINCIPAL: ["set", "get"]}));
    let expected = format!(
        r#"Bearer authorization="{}/{TENANT}", resource="http://localhost", scope="http://localhost/.default""#,
        server.endpoint("authority").trim_end_matches('/')
    );

    for presented in [None, Some("not.a.token"), Some("a.b.c")] {
        let answer = vault(
            &server,
            "PUT",
            "/secrets/refused",
            presented,
            Some(&json!({"value": "synthetic"})),
        );
        assert_eq!(answer.status, 401, "{presented:?}: {}", answer.text());
        let challenge = answer.header("www-authenticate").expect("a challenge");
        assert_eq!(challenge, expected);
        assert_eq!(answer.json()["error"]["code"], "Unauthorized");
    }

    let read = vault(&server, "GET", "/secrets/refused", Some(&token), None);
    assert_eq!(read.status, 404, "nothing was stored: {}", read.text());
}

/// A valid token whose caller holds no grant for the operation gets the documented `403`.
#[test]
fn a_caller_without_the_grant_gets_the_documented_403() {
    let (server, token) = start(&json!({}));

    let answer = vault(
        &server,
        "PUT",
        "/secrets/refused",
        Some(&token),
        Some(&json!({"value": "synthetic"})),
    );

    assert_eq!(answer.status, 403, "{}", answer.text());
    let body = answer.json();
    assert_eq!(body["error"]["code"], "Forbidden");
    assert_eq!(
        body["error"]["message"],
        "The caller lacks the operation permission."
    );
    assert!(answer.header("www-authenticate").is_none());
}

/// The vault checks the token and the caller's permission before the API version: a caller without
/// the grant gets `403` at an unsupported or omitted `api-version`, and only a caller with the
/// grant gets the version's `400`, which stores nothing.
#[test]
fn the_permission_check_comes_before_the_api_version_check() {
    for (grants, status, code) in [
        (json!({}), 403, "Forbidden"),
        (json!({PRINCIPAL: ["set", "get"]}), 400, "BadParameter"),
    ] {
        let (server, token) = start(&grants);
        let authorization = format!("Bearer {token}");
        let headers = [
            ("Content-Type", "application/json"),
            ("Authorization", authorization.as_str()),
        ];
        for query in ["?api-version=7.1", ""] {
            let answer = send(
                server.port("keyVault"),
                "PUT",
                &format!("/secrets/ordered{query}"),
                &headers,
                br#"{"value":"synthetic"}"#,
            );
            assert_eq!(answer.status, status, "{grants} {query}: {}", answer.text());
            assert_eq!(answer.json()["error"]["code"], code, "{grants} {query}");
        }
        if status == 400 {
            let read = vault(&server, "GET", "/secrets/ordered", Some(&token), None);
            assert_eq!(read.status, 404, "nothing was stored: {}", read.text());
        }
    }
}

/// A caller that holds the grants sets a secret and gets it back. Object IDs are GUIDs, so a grant
/// keyed by the caller's ID in capitals holds for the caller the directory spells in lowercase.
// covers: key-vault SetSecret
#[test]
fn a_caller_with_the_grants_sets_and_gets_a_secret() {
    let upper = PRINCIPAL.to_ascii_uppercase();
    assert_ne!(upper, PRINCIPAL, "the fixture ID has hex letters");
    let (server, token) = start(&json!({upper: ["set", "get"]}));

    let set = vault(
        &server,
        "PUT",
        "/secrets/served",
        Some(&token),
        Some(&json!({"value": "synthetic"})),
    );
    assert_eq!(set.status, 200, "{}", set.text());

    let got = vault(&server, "GET", "/secrets/served", Some(&token), None);
    assert_eq!(got.status, 200, "{}", got.text());
    assert_eq!(got.json()["value"], "synthetic");
}
