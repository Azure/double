//! The Key Vault data plane answers a request as its own checks conclude, through a running
//! `azure-double start`. A request with no valid token gets `401` and the vault's challenge, one
//! whose caller holds no grant gets `403`, and one whose caller holds the grant is served. These
//! tests pin what the vault does when it asks the core's authorization point and the point's
//! authorizer is the standard one, which returns the vault's own verdict.
//!
//! Tokens come from the product's own authority.

use crate::support::instance;
use instance::{Answer, Instance, send, send_on};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::net::{Ipv4Addr, TcpStream};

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
    start_with(grants, &[])
}

/// Starts an instance as [`start`] does, with the environment variables `variables` set.
fn start_with(grants: &Value, variables: &[(&str, &OsStr)]) -> (Instance, String) {
    let server = Instance::start_with(BIN, &[], variables);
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
        r#"Bearer authorization="{}/{TENANT}", resource="http://localhost""#,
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

/// The body of `answer`, as the text the vault wrote.
fn body(answer: &Answer) -> String {
    String::from_utf8(answer.body.clone()).expect("a text body")
}

/// `AZURE_DOUBLE_NETWORK_ADDRESS` sets the caller's address that the vault reports. The request
/// still comes from the loopback address, and the vault answers it there.
#[test]
fn an_answer_reports_the_network_address_that_start_is_given() {
    let (server, token) = start_with(
        &json!({PRINCIPAL: ["list"]}),
        &[("AZURE_DOUBLE_NETWORK_ADDRESS", OsStr::new("198.51.100.7"))],
    );
    let port = server.port("keyVault");
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the listener accepts");
    for address in [stream.local_addr(), stream.peer_addr()] {
        assert_eq!(address.expect("an address").ip(), Ipv4Addr::LOCALHOST);
    }

    let answer = send_on(
        stream,
        &format!("127.0.0.1:{port}"),
        "GET",
        "/secrets?api-version=2026-04-01",
        &[("Authorization", &format!("Bearer {token}"))],
        b"",
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(
        answer.header("x-ms-keyvault-network-info"),
        Some("conn_type=Ipv4;addr=198.51.100.7;act_addr_fam=InterNetwork;")
    );
}

/// An answer has the members, the headers and the error messages of Azure's answer to the same
/// request, as the Key Vault acceptance suite's recording of Azure holds them.
#[test]
fn an_answer_has_the_form_of_azures_recorded_answer() {
    let (server, token) = start(&json!({PRINCIPAL: ["set", "get", "list", "delete"]}));
    let secret =
        json!({"value": "synthetic", "contentType": "text/plain", "tags": {"purpose": "form"}});

    let set = vault(
        &server,
        "PUT",
        "/secrets/formed",
        Some(&token),
        Some(&secret),
    );
    assert_eq!(set.status, 200, "{}", set.text());
    let text = body(&set);
    assert!(
        text.starts_with(r#"{"value":"synthetic","contentType":"text/plain","id":""#),
        "{text}"
    );
    assert!(
        text.contains(r#"","attributes":{"enabled":true,"created":"#),
        "{text}"
    );
    assert!(
        text.ends_with(
            r#","recoveryLevel":"Recoverable+Purgeable","recoverableDays":90},"tags":{"purpose":"form"}}"#
        ),
        "{text}"
    );
    for (name, value) in [
        ("content-type", "application/json; charset=utf-8"),
        ("cache-control", "no-cache"),
        ("pragma", "no-cache"),
        ("expires", "-1"),
        (
            "strict-transport-security",
            "max-age=31536000;includeSubDomains",
        ),
        ("x-content-type-options", "nosniff"),
        ("x-ms-keyvault-region", "eastus"),
        ("x-ms-keyvault-service-version", "1.9.4024.1"),
        (
            "x-ms-keyvault-network-info",
            "conn_type=Ipv4;addr=127.0.0.1;act_addr_fam=InterNetwork;",
        ),
        (
            "x-ms-keyvault-rbac-assignment-id",
            &PRINCIPAL.replace('-', ""),
        ),
    ] {
        assert_eq!(set.header(name), Some(value), "{name}");
    }
    assert_eq!(set.header("x-ms-client-request-id"), None);

    let authorization = format!("Bearer {token}");
    let asked = send(
        server.port("keyVault"),
        "GET",
        "/secrets?api-version=2026-04-01",
        &[
            ("Authorization", &authorization),
            ("x-ms-client-request-id", "a-client-request"),
        ],
        b"",
    );
    assert_eq!(
        asked.header("x-ms-client-request-id"),
        Some("a-client-request")
    );
    // The .NET client also asks for it back, and gets the same answer.
    let asked_back = send(
        server.port("keyVault"),
        "GET",
        "/secrets?api-version=2026-04-01",
        &[
            ("Authorization", &authorization),
            ("x-ms-client-request-id", "another-request"),
            ("x-ms-return-client-request-id", "true"),
        ],
        b"",
    );
    assert_eq!(
        asked_back.header("x-ms-client-request-id"),
        Some("another-request")
    );
    let text = body(&asked);
    assert!(
        text.starts_with(r#"{"value":[{"contentType":"text/plain","id":""#),
        "{text}"
    );
    assert!(text.ends_with(r#"],"nextLink":null}"#), "{text}");

    let removed = vault(&server, "DELETE", "/secrets/formed", Some(&token), None);
    let text = body(&removed);
    assert!(text.starts_with(r#"{"recoveryId":""#), "{text}");
    let recovery = text.find(r#","deletedDate":"#).expect("a deleted date");
    let purge = text
        .find(r#","scheduledPurgeDate":"#)
        .expect("a purge date");
    let kind = text
        .find(r#","contentType":"text/plain","id":""#)
        .expect("the secret");
    assert!(recovery < purge && purge < kind, "{text}");
}

/// A request without a token, and a read of a secret or a deleted secret that the vault doesn't
/// have, get Azure's messages.
#[test]
fn a_refusal_has_the_message_of_azures_recorded_refusal() {
    let (server, token) = start(&json!({PRINCIPAL: ["set", "get"]}));
    let secret = json!({"value": "synthetic"});
    let set = vault(
        &server,
        "PUT",
        "/secrets/formed",
        Some(&token),
        Some(&secret),
    );
    assert_eq!(set.status, 200, "{}", set.text());

    let refused = vault(&server, "GET", "/secrets/formed", None, None);
    assert_eq!(
        refused.json()["error"]["message"],
        "AKV10000: Request is missing a Bearer, PoP, or MTLS_POP token."
    );
    assert_eq!(refused.header("x-ms-keyvault-rbac-assignment-id"), None);
    assert_eq!(refused.header("x-ms-keyvault-region"), Some("eastus"));

    let missing = |identifier: &str| {
        format!(
            "A secret with (name/id) {identifier} was not found in this key vault. If you \
             recently deleted this secret you may be able to recover it using the correct \
             recovery command. For help resolving this issue, please see \
             https://go.microsoft.com/fwlink/?linkid=2125182"
        )
    };
    let version = "0123456789abcdef0123456789abcdef";
    for identifier in ["absent".to_owned(), format!("formed/{version}")] {
        let read = vault(
            &server,
            "GET",
            &format!("/secrets/{identifier}"),
            Some(&token),
            None,
        );
        assert_eq!(read.status, 404, "{}", read.text());
        assert_eq!(read.json()["error"]["message"], missing(&identifier));
    }
    let deleted = vault(&server, "GET", "/deletedsecrets/absent", Some(&token), None);
    assert_eq!(
        body(&deleted),
        r#"{"error":{"code":"SecretNotFound","message":"Deleted Secret not found: absent"}}"#
    );
}

/// A disabled secret's refusal names its cause as Azure's does.
#[test]
fn a_disabled_version_is_refused_as_azure_refuses_it() {
    let (server, token) = start(&json!({PRINCIPAL: ["set", "get"]}));
    let secret = json!({"value": "synthetic"});
    let set = vault(
        &server,
        "PUT",
        "/secrets/versioned",
        Some(&token),
        Some(&secret),
    );
    assert_eq!(set.status, 200, "{}", set.text());
    let id = set.json()["id"].as_str().expect("an id").to_owned();
    let version = id.rsplit('/').next().expect("a version");
    let path = format!("/secrets/versioned/{version}");
    let disabled = json!({"attributes": {"enabled": false}});
    let updated = vault(&server, "PATCH", &path, Some(&token), Some(&disabled));
    assert_eq!(updated.status, 200, "{}", updated.text());
    let read = vault(&server, "GET", &path, Some(&token), None);
    assert_eq!(read.status, 403);
    assert_eq!(
        body(&read),
        r#"{"error":{"code":"Forbidden","message":"Operation get is not allowed on a disabled secret.","innererror":{"code":"SecretDisabled"}}}"#
    );
}
