//! The Key Vault data plane answers a request as its own checks conclude, through a running
//! `azure-double start`. A request with no valid token gets `401` and the vault's challenge, one
//! whose caller holds no grant gets `403`, and one whose caller holds the grant is served. These
//! tests pin what the vault does when it asks the core's authorization point and the point's
//! authorizer is the standard one, which returns the vault's own verdict. The key tests send each
//! key operation with a caller that holds its `keys/` permission.
//!
//! Tokens come from the product's own authority.

use crate::support::instance;
use instance::{Answer, Instance, send, send_on};
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::net::{Ipv4Addr, TcpStream};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
pub(crate) const PRINCIPAL: &str = "3333cccc-3333-4333-8333-33333333cccc";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const SECRET: &str = "synthetic-client-secret";

/// Starts an instance whose tenant holds an application with a client secret and the Key Vault
/// service principal, and whose vault grants `grants`. It returns the instance and a Key Vault
/// token for the application.
pub(crate) fn start(grants: &Value) -> (Instance, String) {
    start_with(grants, &[])
}

/// Configures the vault of `server` with `grants` and with or without purge protection. `if_match`
/// is the version of the configuration to replace, or `None` for the first one.
pub(crate) fn configure(
    server: &Instance,
    if_match: Option<&str>,
    grants: &Value,
    purge_protection: bool,
) {
    let configuration = json!({
        "document": {"tenant": TENANT, "authority": server.endpoint("authority"),
            "purgeProtection": purge_protection, "grants": grants}
    });
    let configured = server.call(
        "PUT",
        "/api/management/key-vault/configuration",
        if_match,
        Some(&configuration.to_string()),
    );
    assert_eq!(configured.status, 200, "{}", configured.text());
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
    configure(&server, None, grants, false);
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

/// Every key permission a vault grant can name, as the pinned Keys specification names the
/// permission each operation requires.
pub(crate) const KEY_PERMISSIONS: [&str; 14] = [
    "keys/create",
    "keys/import",
    "keys/get",
    "keys/list",
    "keys/update",
    "keys/delete",
    "keys/recover",
    "keys/purge",
    "keys/sign",
    "keys/verify",
    "keys/wrapKey",
    "keys/unwrapKey",
    "keys/encrypt",
    "keys/decrypt",
];

pub(crate) fn encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn decode(value: &Value) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(value.as_str().expect("base64url text"))
        .expect("base64url")
}

/// The path of `url`, a link the vault returned, without its origin.
fn path_of(url: &str) -> String {
    let rest = url.split_once("://").expect("an absolute URL").1;
    rest.find('/')
        .map_or_else(|| "/".to_owned(), |slash| rest[slash..].to_owned())
}

/// The version segment of the key ID `kid`.
fn version_of(kid: &Value) -> String {
    kid.as_str()
        .and_then(|kid| kid.rsplit('/').next())
        .expect("a key ID")
        .to_owned()
}

/// A caller with the key grants creates an RSA key and an elliptic curve key, reads each back
/// with only its public parameters, creates a second version, reads the latest and the earlier
/// version, lists the key's versions and the vault's keys in pages, and updates a version's
/// enabled flag, expiry and tags.
#[expect(
    clippy::too_many_lines,
    reason = "one key's life is read after each step"
)]
// covers: key-vault CreateKey
// covers: key-vault GetKey
// covers: key-vault GetKeyVersions
// covers: key-vault GetKeys
// covers: key-vault UpdateKey
#[test]
fn a_caller_with_the_key_grants_creates_reads_lists_and_updates_keys() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let authorization = format!("Bearer {token}");
    let token = Some(token.as_str());
    let operations = json!([
        "sign",
        "verify",
        "wrapKey",
        "unwrapKey",
        "encrypt",
        "decrypt"
    ]);

    let rsa = vault(
        &server,
        "POST",
        "/keys/rsa-key/create",
        token,
        Some(&json!({"kty": "RSA", "key_size": 2048, "key_ops": operations})),
    );
    assert_eq!(rsa.status, 200, "{}", rsa.text());
    let rsa = rsa.json();
    assert_eq!(rsa["key"]["kty"], "RSA");
    assert_eq!(decode(&rsa["key"]["n"]).len(), 256);
    assert_eq!(decode(&rsa["key"]["e"]), [1, 0, 1]);
    assert_eq!(rsa["key"]["key_ops"], operations);
    assert_eq!(rsa["attributes"]["enabled"], true);
    for private in ["d", "p", "q", "dp", "dq", "qi"] {
        assert!(rsa["key"].get(private).is_none(), "no {private}: {rsa}");
    }
    let first = version_of(&rsa["key"]["kid"]);
    assert!(
        rsa["key"]["kid"]
            .as_str()
            .is_some_and(|kid| kid.ends_with(&format!("/keys/rsa-key/{first}"))),
        "{rsa}"
    );

    let ec = vault(
        &server,
        "POST",
        "/keys/ec-key/create",
        token,
        Some(&json!({"kty": "EC", "crv": "P-256", "key_ops": ["sign", "verify"]})),
    );
    assert_eq!(ec.status, 200, "{}", ec.text());
    let ec = ec.json();
    assert_eq!(ec["key"]["kty"], "EC");
    assert_eq!(ec["key"]["crv"], "P-256");
    assert_eq!(decode(&ec["key"]["x"]).len(), 32);
    assert_eq!(decode(&ec["key"]["y"]).len(), 32);
    assert!(ec["key"].get("d").is_none(), "{ec}");

    let second = vault(
        &server,
        "POST",
        "/keys/rsa-key/create",
        token,
        Some(&json!({"kty": "RSA"})),
    )
    .json();
    assert_ne!(version_of(&second["key"]["kid"]), first);
    assert_ne!(second["key"]["n"], rsa["key"]["n"]);

    let latest = vault(&server, "GET", "/keys/rsa-key/", token, None);
    assert_eq!(latest.status, 200, "{}", latest.text());
    assert_eq!(latest.json()["key"]["kid"], second["key"]["kid"]);
    let earlier = vault(
        &server,
        "GET",
        &format!("/keys/rsa-key/{first}"),
        token,
        None,
    );
    assert_eq!(earlier.status, 200, "{}", earlier.text());
    assert_eq!(earlier.json()["key"]["n"], rsa["key"]["n"]);

    let versions = vault(&server, "GET", "/keys/rsa-key/versions", token, None);
    assert_eq!(versions.status, 200, "{}", versions.text());
    let mut listed: Vec<String> = versions.json()["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .map(|item| item["kid"].to_string())
        .collect();
    listed.sort();
    let mut expected = vec![
        rsa["key"]["kid"].to_string(),
        second["key"]["kid"].to_string(),
    ];
    expected.sort();
    assert_eq!(listed, expected);

    for index in 0..24 {
        let created = vault(
            &server,
            "POST",
            &format!("/keys/paged-{index:02}/create"),
            token,
            Some(&json!({"kty": "EC"})),
        );
        assert_eq!(created.status, 200, "{}", created.text());
    }
    let mut kids = Vec::new();
    let mut page = vault(&server, "GET", "/keys", token, None);
    let mut pages = 0;
    loop {
        assert_eq!(page.status, 200, "{}", page.text());
        pages += 1;
        let body = page.json();
        let items = body["value"].as_array().expect("a value array");
        assert!(items.len() <= 25, "{body}");
        kids.extend(
            items
                .iter()
                .map(|item| item["kid"].as_str().unwrap_or_default().to_owned()),
        );
        let Some(next) = body["nextLink"].as_str() else {
            break;
        };
        page = send(
            server.port("keyVault"),
            "GET",
            &path_of(next),
            &[("Authorization", authorization.as_str())],
            b"",
        );
    }
    assert_eq!(pages, 2);
    assert_eq!(kids.len(), 26, "{kids:?}");
    assert!(
        kids.iter().all(|kid| kid
            .split_once("/keys/")
            .is_some_and(|(_, name)| !name.is_empty() && !name.contains('/'))),
        "{kids:?}"
    );

    let updated = vault(
        &server,
        "PATCH",
        &format!("/keys/rsa-key/{first}"),
        token,
        Some(&json!({
            "key_ops": ["verify"],
            "attributes": {"enabled": false, "nbf": 1_577_836_800, "exp": 1_893_456_000},
            "tags": {"purpose": "scenario"}
        })),
    );
    assert_eq!(updated.status, 200, "{}", updated.text());
    let read = vault(
        &server,
        "GET",
        &format!("/keys/rsa-key/{first}"),
        token,
        None,
    )
    .json();
    assert_eq!(read["attributes"]["enabled"], false);
    assert_eq!(read["attributes"]["nbf"], 1_577_836_800);
    assert_eq!(read["attributes"]["exp"], 1_893_456_000);
    assert_eq!(read["key"]["key_ops"], json!(["verify"]));
    assert_eq!(read["key"]["n"], rsa["key"]["n"]);
    assert_eq!(read["key"]["e"], rsa["key"]["e"]);
    assert_eq!(read["tags"], json!({"purpose": "scenario"}));
    assert_eq!(read["key"]["kid"], rsa["key"]["kid"]);
    let untouched = vault(&server, "GET", "/keys/rsa-key/", token, None).json();
    assert_eq!(untouched["attributes"]["enabled"], true);

    let missing = vault(&server, "GET", "/keys/missing-key/", token, None);
    assert_eq!(missing.status, 404, "{}", missing.text());
    assert_eq!(missing.json()["error"]["code"], "KeyNotFound");
}

/// Reads one DER value from the front of `input` and moves `input` past it.
fn read_der<'a>(input: &mut &'a [u8]) -> &'a [u8] {
    let first = input[1];
    let (length, header) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let count = usize::from(first & 0x7f);
        let length = input[2..2 + count]
            .iter()
            .fold(0, |total, byte| (total << 8) | usize::from(*byte));
        (length, 2 + count)
    };
    let value = &input[header..header + length];
    *input = &input[header + length..];
    value
}

/// Reads the RSA private key in the PKCS #8 document `pkcs8` as a JSON Web Key with its private
/// parameters, as a client imports it.
fn private_jwk(pkcs8: &[u8]) -> Value {
    let mut document = pkcs8;
    let mut info = read_der(&mut document);
    read_der(&mut info);
    read_der(&mut info);
    let mut octets = read_der(&mut info);
    let mut key = read_der(&mut octets);
    read_der(&mut key);
    let mut parts = Vec::new();
    for _ in 0..8 {
        let value = read_der(&mut key);
        parts.push(encode(value.strip_prefix(&[0]).unwrap_or(value)));
    }
    json!({
        "kty": "RSA", "n": parts[0], "e": parts[1], "d": parts[2], "p": parts[3],
        "q": parts[4], "dp": parts[5], "dq": parts[6], "qi": parts[7],
        "key_ops": ["sign", "verify"]
    })
}

/// Keys sign, verify, wrap, unwrap, encrypt and decrypt with their private key: an RSA and an
/// elliptic curve signature verify through the vault and locally against the public key it
/// returned, a wrapped key and a ciphertext come back whole, and an imported key's signature is
/// the one its own private key gives.
#[expect(
    clippy::too_many_lines,
    reason = "each cryptographic operation is one step"
)]
// covers: key-vault ImportKey
// covers: key-vault sign
// covers: key-vault verify
// covers: key-vault wrapKey
// covers: key-vault unwrapKey
// covers: key-vault encrypt
// covers: key-vault decrypt
#[test]
fn keys_sign_verify_wrap_and_encrypt_with_their_private_key() {
    use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
    use ring::signature::{self, RsaPublicKeyComponents, UnparsedPublicKey};

    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    let message = b"azure-double signs this message";
    let digest = ring::digest::digest(&ring::digest::SHA256, message);
    let other = ring::digest::digest(&ring::digest::SHA256, b"another message");

    for (name, body, algorithm) in [
        (
            "signing-rsa",
            json!({"kty": "RSA", "key_ops": ["sign", "verify"]}),
            "RS256",
        ),
        (
            "signing-ec",
            json!({"kty": "EC", "crv": "P-256", "key_ops": ["sign", "verify"]}),
            "ES256",
        ),
    ] {
        let created = vault(
            &server,
            "POST",
            &format!("/keys/{name}/create"),
            token,
            Some(&body),
        )
        .json();
        let kid = created["key"]["kid"].clone();
        let version = version_of(&kid);
        let signed = vault(
            &server,
            "POST",
            &format!("/keys/{name}/{version}/sign"),
            token,
            Some(&json!({"alg": algorithm, "value": encode(digest.as_ref())})),
        );
        assert_eq!(signed.status, 200, "{}", signed.text());
        let signed = signed.json();
        assert_eq!(signed["kid"], kid);
        let signature_bytes = decode(&signed["value"]);
        for (checked, valid) in [(digest.as_ref(), true), (other.as_ref(), false)] {
            let verified = vault(
                &server,
                "POST",
                &format!("/keys/{name}/{version}/verify"),
                token,
                Some(&json!({
                    "alg": algorithm,
                    "digest": encode(checked),
                    "value": signed["value"]
                })),
            );
            assert_eq!(verified.status, 200, "{}", verified.text());
            assert_eq!(verified.json()["value"], valid, "{algorithm}");
        }
        let locally = if algorithm == "RS256" {
            RsaPublicKeyComponents {
                n: decode(&created["key"]["n"]),
                e: decode(&created["key"]["e"]),
            }
            .verify(
                &signature::RSA_PKCS1_2048_8192_SHA256,
                message,
                &signature_bytes,
            )
        } else {
            let mut point = vec![4];
            point.extend(decode(&created["key"]["x"]));
            point.extend(decode(&created["key"]["y"]));
            UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, &point)
                .verify(message, &signature_bytes)
        };
        assert!(locally.is_ok(), "{algorithm} verifies locally");
    }

    let created = vault(
        &server,
        "POST",
        "/keys/wrapping-key/create",
        token,
        Some(&json!({"kty": "RSA", "key_ops": ["wrapKey", "unwrapKey", "encrypt", "decrypt"]})),
    )
    .json();
    let version = version_of(&created["key"]["kid"]);
    let symmetric: Vec<u8> = (0_u8..32).collect();
    for (forward, back, input) in [
        ("wrapkey", "unwrapkey", symmetric),
        ("encrypt", "decrypt", b"azure-double".to_vec()),
    ] {
        let sealed = vault(
            &server,
            "POST",
            &format!("/keys/wrapping-key/{version}/{forward}"),
            token,
            Some(&json!({"alg": "RSA-OAEP", "value": encode(&input)})),
        );
        assert_eq!(sealed.status, 200, "{}", sealed.text());
        let sealed = sealed.json();
        assert_eq!(decode(&sealed["value"]).len(), 256);
        let opened = vault(
            &server,
            "POST",
            &format!("/keys/wrapping-key/{version}/{back}"),
            token,
            Some(&json!({"alg": "RSA-OAEP", "value": sealed["value"]})),
        );
        assert_eq!(opened.status, 200, "{}", opened.text());
        assert_eq!(decode(&opened.json()["value"]), input, "{forward}");
    }

    let pair =
        aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).expect("a key pair");
    let pkcs8 = AsDer::<Pkcs8V1Der<'_>>::as_der(&pair).expect("a PKCS #8 document");
    let jwk = private_jwk(pkcs8.as_ref());
    let imported = vault(
        &server,
        "PUT",
        "/keys/imported-key",
        token,
        Some(&json!({"key": jwk})),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    let imported = imported.json();
    assert_eq!(imported["key"]["n"], jwk["n"]);
    assert_eq!(imported["key"]["e"], jwk["e"]);
    assert!(imported["key"].get("d").is_none(), "{imported}");
    let version = version_of(&imported["key"]["kid"]);
    let signed = vault(
        &server,
        "POST",
        &format!("/keys/imported-key/{version}/sign"),
        token,
        Some(&json!({"alg": "RS256", "value": encode(digest.as_ref())})),
    );
    assert_eq!(signed.status, 200, "{}", signed.text());
    let mut expected = vec![0; pair.public_modulus_len()];
    pair.sign_digest(
        &aws_lc_rs::signature::RSA_PKCS1_SHA256,
        &aws_lc_rs::digest::Digest::import_less_safe(digest.as_ref(), &aws_lc_rs::digest::SHA256)
            .expect("a SHA-256 digest"),
        &mut expected,
    )
    .expect("a signature");
    assert_eq!(decode(&signed.json()["value"]), expected);
}

/// A deleted key is read as deleted, recovered with its kid, deleted again and purged, after which
/// it is gone.
// covers: key-vault DeleteKey
// covers: key-vault GetDeletedKey
// covers: key-vault RecoverDeletedKey
// covers: key-vault PurgeDeletedKey
#[test]
fn a_deleted_key_is_read_recovered_and_purged() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    let created = vault(
        &server,
        "POST",
        "/keys/lifecycle-key/create",
        token,
        Some(&json!({"kty": "EC"})),
    )
    .json();

    let deleted = vault(&server, "DELETE", "/keys/lifecycle-key", token, None);
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    let deleted = deleted.json();
    assert_eq!(deleted["key"]["kid"], created["key"]["kid"]);
    assert!(
        deleted["recoveryId"]
            .as_str()
            .is_some_and(|id| id.ends_with("/deletedkeys/lifecycle-key")),
        "{deleted}"
    );
    assert!(deleted["scheduledPurgeDate"].as_i64() > deleted["deletedDate"].as_i64());
    let gone = vault(&server, "GET", "/keys/lifecycle-key/", token, None);
    assert_eq!(gone.status, 404, "{}", gone.text());

    let read = vault(&server, "GET", "/deletedkeys/lifecycle-key", token, None);
    assert_eq!(read.status, 200, "{}", read.text());
    assert_eq!(read.json()["recoveryId"], deleted["recoveryId"]);

    let recovered = vault(
        &server,
        "POST",
        "/deletedkeys/lifecycle-key/recover",
        token,
        None,
    );
    assert_eq!(recovered.status, 200, "{}", recovered.text());
    assert_eq!(recovered.json()["key"]["kid"], created["key"]["kid"]);
    let polled = vault(&server, "GET", "/keys/lifecycle-key", token, None);
    assert_eq!(polled.status, 200, "{}", polled.text());

    let again = vault(&server, "DELETE", "/keys/lifecycle-key", token, None);
    assert_eq!(again.status, 200, "{}", again.text());
    let purged = vault(&server, "DELETE", "/deletedkeys/lifecycle-key", token, None);
    assert_eq!(purged.status, 204, "{}", purged.text());
    let after = vault(&server, "GET", "/deletedkeys/lifecycle-key", token, None);
    assert_eq!(after.status, 404, "{}", after.text());
    assert_eq!(after.json()["error"]["code"], "KeyNotFound");
}

/// A caller whose grants leave out `keys/get` gets `403` for the key, and still signs with it,
/// because each key operation needs its own permission.
#[test]
fn a_caller_without_keys_get_gets_403_and_signs_with_the_sign_grant() {
    let (server, token) = start(&json!({PRINCIPAL: ["keys/create", "keys/sign"]}));
    let token = Some(token.as_str());
    let created = vault(
        &server,
        "POST",
        "/keys/forbidden-key/create",
        token,
        Some(&json!({"kty": "RSA"})),
    );
    assert_eq!(created.status, 200, "{}", created.text());
    let version = version_of(&created.json()["key"]["kid"]);

    let read = vault(&server, "GET", "/keys/forbidden-key/", token, None);
    assert_eq!(read.status, 403, "{}", read.text());
    assert_eq!(read.json()["error"]["code"], "Forbidden");

    let signed = vault(
        &server,
        "POST",
        &format!("/keys/forbidden-key/{version}/sign"),
        token,
        Some(&json!({"alg": "RS256", "value": encode(&[7; 32])})),
    );
    assert_eq!(signed.status, 200, "{}", signed.text());
}

/// A key's answer has the members, in the order, of the answers that Azure gave the pinned .NET
/// client's recorded tests, and a key created without `key_ops` permits the operations that Azure's
/// does (`KeyClientLiveTests` in Azure/azure-sdk-assets at commit
/// `cc9d54ed836f9129df63e6c73f02aedac8c20d61`).
#[test]
fn a_key_has_the_form_and_the_default_operations_of_azures_recorded_answer() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    for (name, asked, start_of_key, attributes) in [
        (
            "formed-rsa",
            json!({"kty": "RSA", "tags": {"purpose": "form"}}),
            r#""kty":"RSA","key_ops":["encrypt","decrypt","sign","verify","wrapKey","unwrapKey"],"n":""#,
            r#""},"attributes":{"enabled":true,"key_size":2048,"created":"#,
        ),
        (
            "formed-ec",
            json!({"kty": "EC", "key_ops": [], "tags": {"purpose": "form"}}),
            r#""kty":"EC","key_ops":["sign","verify"],"crv":"P-256","x":""#,
            r#""},"attributes":{"enabled":true,"created":"#,
        ),
    ] {
        let path = format!("/keys/{name}/create");
        let created = vault(&server, "POST", &path, token, Some(&asked));
        assert_eq!(created.status, 200, "{}", created.text());
        let text = body(&created);
        assert!(text.starts_with(r#"{"key":{"kid":""#), "{text}");
        assert!(text.contains(start_of_key), "{text}");
        assert!(text.contains(attributes), "{text}");
        assert!(
            text.ends_with(
                r#","recoveryLevel":"Recoverable+Purgeable","recoverableDays":90,"exportable":false,"hsmPlatform":"0"},"tags":{"purpose":"form"}}"#
            ),
            "{text}"
        );
    }
    let malformed = vault(
        &server,
        "POST",
        "/keys/malformed/create",
        token,
        Some(&json!({"kty": "RSA", "key_ops": "sign"})),
    );
    assert_eq!(malformed.status, 400, "{}", malformed.text());
    assert_eq!(malformed.json()["error"]["code"], "BadParameter");
}

/// A read of a key or a version that the vault doesn't have gets Azure's message, which names what
/// was asked for.
#[test]
fn a_missing_key_has_the_message_of_azures_recorded_refusal() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    let created = vault(
        &server,
        "POST",
        "/keys/present/create",
        token,
        Some(&json!({"kty": "EC"})),
    );
    assert_eq!(created.status, 200, "{}", created.text());
    for identifier in ["absent", "present/0123456789abcdef0123456789abcdef"] {
        let read = vault(&server, "GET", &format!("/keys/{identifier}"), token, None);
        assert_eq!(read.status, 404, "{}", read.text());
        let error = &read.json()["error"];
        assert_eq!(error["code"], "KeyNotFound");
        assert!(
            error["message"].as_str().is_some_and(|message| message
                .starts_with(&format!("A key with (name/id) {identifier} was not found"))),
            "{error}"
        );
    }
}

/// A disabled key and a key whose `key_ops` leave out the operation refuse every operation, each
/// with Azure's own cause, and a disabled key is still read.
#[test]
fn a_disabled_key_and_an_operation_outside_key_ops_are_refused_as_azure_refuses_them() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    let create = |name: &str, asked: &Value| {
        let path = format!("/keys/{name}/create");
        let created = vault(&server, "POST", &path, token, Some(asked));
        assert_eq!(created.status, 200, "{}", created.text());
        version_of(&created.json()["key"]["kid"])
    };
    let disabled = create(
        "disabled",
        &json!({"kty": "RSA", "attributes": {"enabled": false}}),
    );
    let verifying = create("verifying", &json!({"kty": "RSA", "key_ops": ["verify"]}));
    let signing = create("signing", &json!({"kty": "RSA", "key_ops": ["sign"]}));
    for (segment, operation) in [
        ("sign", "sign"),
        ("verify", "verify"),
        ("wrapkey", "wrapKey"),
        ("unwrapkey", "unwrapKey"),
        ("encrypt", "encrypt"),
        ("decrypt", "decrypt"),
    ] {
        let (other, version) = if operation == "verify" {
            ("signing", &signing)
        } else {
            ("verifying", &verifying)
        };
        for (path, message, cause) in [
            (
                format!("/keys/disabled/{disabled}/{segment}"),
                format!("Operation {operation} is not allowed on a disabled key."),
                "KeyDisabled",
            ),
            (
                format!("/keys/{other}/{version}/{segment}"),
                format!("Operation {operation} is not permitted on this key."),
                "KeyOperationForbidden",
            ),
        ] {
            let asked =
                json!({"alg": "RS256", "value": encode(&[7; 32]), "digest": encode(&[7; 32])});
            let refused = vault(&server, "POST", &path, token, Some(&asked));
            assert_eq!(refused.status, 403, "{path}: {}", refused.text());
            assert_eq!(
                refused.json(),
                json!({"error": {
                    "code": "Forbidden", "message": message, "innererror": {"code": cause}
                }})
            );
        }
    }
    let read = vault(&server, "GET", "/keys/disabled", token, None);
    assert_eq!(read.status, 200, "{}", read.text());
}

/// A create, import or update that asks for a key Azure Double doesn't serve is refused and changes
/// nothing, and so is a `key_ops` that names an operation it doesn't serve.
#[test]
fn a_key_option_that_is_not_served_is_refused_and_changes_nothing() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    let refused = |method: &str, path: &str, asked: &Value| {
        let answer = vault(&server, method, path, token, Some(asked));
        assert_eq!(answer.status, 400, "{path} {asked}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "BadParameter");
    };
    let policy = json!({"data": "e30"});
    for asked in [
        json!({}),
        json!({"kty": "RSA-HSM"}),
        json!({"kty": "oct"}),
        json!({"kty": "RSA", "key_size": 1024}),
        json!({"kty": "RSA", "key_size": "2048"}),
        json!({"kty": "RSA", "public_exponent": 3}),
        json!({"kty": "RSA", "public_exponent": "65537"}),
        json!({"kty": "EC", "crv": "P-384"}),
        json!({"kty": "EC", "crv": 256}),
        json!({"kty": "EC", "key_size": 384}),
        json!({"kty": "RSA", "crv": "P-256"}),
        json!({"kty": "EC", "attributes": {"exportable": true}}),
        json!({"kty": "EC", "attributes": {"external_key": {"id": "synthetic"}}}),
        json!({"kty": "EC", "release_policy": policy}),
        json!({"kty": "EC", "key_ops": ["sgin"]}),
        json!({"kty": "EC", "key_ops": ["sign", "export"]}),
        json!({"kty": "EC", "key_ops": [1]}),
    ] {
        refused("POST", "/keys/refused/create", &asked);
    }

    let pkcs8 = {
        use aws_lc_rs::{
            encoding::{AsDer, Pkcs8V1Der},
            rsa::{KeyPair, KeySize},
        };
        let pair = KeyPair::generate(KeySize::Rsa2048).expect("an RSA key");
        AsDer::<Pkcs8V1Der<'_>>::as_der(&pair)
            .expect("a PKCS #8 document")
            .as_ref()
            .to_vec()
    };
    let jwk = private_jwk(&pkcs8);
    let with = |field: &str, value: Value| {
        let mut changed = jwk.clone();
        changed[field] = value;
        json!({"key": changed})
    };
    for asked in [
        json!({"key": jwk, "Hsm": true}),
        json!({"key": jwk, "hsm": true}),
        json!({"key": jwk, "release_policy": policy}),
        json!({"key": jwk, "attributes": {"exportable": true}}),
        json!({"key": {"kty": "RSA", "n": jwk["n"], "e": jwk["e"]}}),
        with("key_hsm", json!("c3ludGhldGlj")),
        with("key_ops", json!(["sgin"])),
        json!({"key": {"kty": "EC", "crv": "P-256"}}),
    ] {
        refused("PUT", "/keys/refused", &asked);
    }
    let other_exponent = with("e", json!("AQAD"));
    let answer = vault(
        &server,
        "PUT",
        "/keys/refused",
        token,
        Some(&other_exponent),
    );
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(
        answer.json()["error"]["message"],
        "Azure Double imports RSA keys with the public exponent 65537."
    );
    let listed = vault(&server, "GET", "/keys", token, None);
    assert_eq!(listed.json()["value"], json!([]));

    // The values that ask for what a key already is are served.
    let imported = vault(
        &server,
        "PUT",
        "/keys/imported",
        token,
        Some(&json!({"key": jwk, "Hsm": false, "attributes": {"exportable": false}})),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    let asked = json!({"kty": "RSA", "key_size": null, "public_exponent": 65537});
    let created = vault(&server, "POST", "/keys/kept/create", token, Some(&asked));
    assert_eq!(created.status, 200, "{}", created.text());
    for asked in [
        json!({"key_ops": [], "tags": {"changed": "yes"}}),
        json!({"key_ops": ["sgin"], "tags": {"changed": "yes"}}),
        json!({"release_policy": policy, "tags": {"changed": "yes"}}),
        json!({"attributes": {"exportable": true}, "tags": {"changed": "yes"}}),
    ] {
        refused("PATCH", "/keys/kept/", &asked);
    }
    let kept = vault(&server, "GET", "/keys/kept/", token, None);
    assert_eq!(kept.json(), created.json());
}

/// An update keeps the tags, dates and enabled flag that it sends as `null` or with the wrong JSON
/// type, and an empty object removes the tags.
#[test]
fn an_update_ignores_null_and_wrongly_typed_attributes_and_tags() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    let asked = json!({"kty": "EC", "tags": {"purpose": "scenario"},
        "attributes": {"enabled": false, "nbf": 1_577_836_800, "exp": 1_893_456_000}});
    let created = vault(&server, "POST", "/keys/kept/create", token, Some(&asked));
    assert_eq!(created.status, 200, "{}", created.text());
    for value in [json!(null), json!("x")] {
        let asked = json!({"tags": value,
            "attributes": {"enabled": value, "nbf": value, "exp": value}});
        let updated = vault(&server, "PATCH", "/keys/kept/", token, Some(&asked));
        assert_eq!(updated.status, 200, "{}", updated.text());
        let updated = updated.json();
        assert_eq!(updated["tags"], json!({"purpose": "scenario"}));
        assert_eq!(updated["attributes"]["enabled"], false);
        assert_eq!(updated["attributes"]["nbf"], 1_577_836_800);
        assert_eq!(updated["attributes"]["exp"], 1_893_456_000);
    }
    let asked = json!({"tags": {}});
    let cleared = vault(&server, "PATCH", "/keys/kept/", token, Some(&asked));
    assert_eq!(cleared.status, 200, "{}", cleared.text());
    let tags = &cleared.json()["tags"];
    assert!(tags.is_null() || *tags == json!({}), "{tags}");
}

/// A cryptographic operation with an algorithm the key doesn't serve, or with a digest that isn't
/// 32 bytes long, is refused.
#[test]
fn an_algorithm_or_digest_that_is_not_served_is_refused() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    for (name, kty, algorithm, others) in [
        ("rsa", "RSA", "RS256", ["PS256", "RS512", "ES256"]),
        ("ec", "EC", "ES256", ["ES384", "ES256K", "RS256"]),
    ] {
        let path = format!("/keys/{name}/create");
        let created = vault(&server, "POST", &path, token, Some(&json!({"kty": kty})));
        assert_eq!(created.status, 200, "{}", created.text());
        let version = version_of(&created.json()["key"]["kid"]);
        let sign = format!("/keys/{name}/{version}/sign");
        for (algorithm, length) in others.into_iter().map(|other| (other, 32)).chain([
            (algorithm, 0),
            (algorithm, 31),
            (algorithm, 33),
        ]) {
            let asked = json!({"alg": algorithm, "value": encode(&vec![7; length])});
            let refused = vault(&server, "POST", &sign, token, Some(&asked));
            assert_eq!(refused.status, 400, "{asked}: {}", refused.text());
            assert_eq!(refused.json()["error"]["code"], "BadParameter");
            let asked = json!({"alg": algorithm, "digest": encode(&vec![7; length]),
                "value": encode(&[7; 64])});
            let verify = format!("/keys/{name}/{version}/verify");
            let refused = vault(&server, "POST", &verify, token, Some(&asked));
            assert_eq!(refused.status, 400, "{asked}: {}", refused.text());
            assert_eq!(refused.json()["error"]["code"], "BadParameter");
        }
        for operation in ["wrapkey", "unwrapkey", "encrypt", "decrypt"] {
            let asked = json!({"alg": "RSA-OAEP-256", "value": encode(&[7; 32])});
            let path = format!("/keys/{name}/{version}/{operation}");
            let refused = vault(&server, "POST", &path, token, Some(&asked));
            // A default elliptic curve key permits only sign and verify.
            let (status, code, inner) = if name == "rsa" {
                (400, "BadParameter", None)
            } else {
                (403, "Forbidden", Some("KeyOperationForbidden"))
            };
            assert_eq!(refused.status, status, "{operation}: {}", refused.text());
            let error = &refused.json()["error"];
            assert_eq!(error["code"], code);
            assert_eq!(error["innererror"]["code"].as_str(), inner);
        }
    }
}

/// A deleted key keeps its name until it is purged, and purge protection refuses the purge.
#[test]
fn a_deleted_key_keeps_its_name_and_purge_protection_keeps_the_key() {
    let grants = json!({PRINCIPAL: KEY_PERMISSIONS});
    let (server, token) = start(&grants);
    configure(&server, Some("1"), &grants, true);
    let token = Some(token.as_str());
    let create = || {
        let asked = json!({"kty": "EC"});
        vault(&server, "POST", "/keys/kept/create", token, Some(&asked))
    };
    let created = create();
    assert_eq!(created.status, 200, "{}", created.text());
    let deleted = vault(&server, "DELETE", "/keys/kept", token, None);
    assert_eq!(deleted.status, 200, "{}", deleted.text());

    let conflict = create();
    assert_eq!(conflict.status, 409, "{}", conflict.text());
    let error = &conflict.json()["error"];
    assert_eq!(error["code"], "Conflict");
    assert_eq!(error["innererror"]["code"], "ObjectIsDeletedButRecoverable");

    let purged = vault(&server, "DELETE", "/deletedkeys/kept", token, None);
    assert_eq!(purged.status, 403, "{}", purged.text());
    let error = &purged.json()["error"];
    assert_eq!(error["code"], "Forbidden");
    assert!(error.get("innererror").is_none(), "{error}");
    let read = vault(&server, "GET", "/deletedkeys/kept", token, None);
    assert_eq!(read.status, 200, "{}", read.text());
}

/// The specification's key operations that Azure Double doesn't serve get `405` where another
/// method of the same path is served, and `501` otherwise. Reading a rotation policy has the shape
/// of reading a key version, so it gets that operation's `404`.
#[test]
fn a_key_operation_that_is_not_served_is_refused() {
    let (server, token) = start(&json!({PRINCIPAL: KEY_PERMISSIONS}));
    let token = Some(token.as_str());
    let asked = json!({"kty": "EC"});
    let created = vault(&server, "POST", "/keys/kept/create", token, Some(&asked));
    assert_eq!(created.status, 200, "{}", created.text());
    for (method, path, status) in [
        ("POST", "/keys/kept/rotate", 405),
        ("PUT", "/keys/kept/rotationpolicy", 405),
        ("POST", "/keys/kept/backup", 405),
        ("POST", "/keys/restore", 405),
        ("GET", "/deletedkeys", 501),
        ("POST", "/keys/kept/version/release", 501),
        ("GET", "/keys/kept/version/attestation", 501),
        ("POST", "/rng", 501),
    ] {
        let body = (method != "GET").then(|| json!({}));
        let answer = vault(&server, method, path, token, body.as_ref());
        assert_eq!(answer.status, status, "{method} {path}: {}", answer.text());
    }
    let policy = vault(&server, "GET", "/keys/kept/rotationpolicy", token, None);
    assert_eq!(policy.status, 404, "{}", policy.text());
    assert_eq!(policy.json()["error"]["code"], "KeyNotFound");
}
