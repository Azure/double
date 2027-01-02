//! Public HTTP tests for the Key Vault provider's secret state and its local backup codec. Tokens
//! come from the product's own authority.

use crate::support::instance;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

use instance::Instance;

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const PRINCIPAL: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";

struct Server {
    _instance: Instance,
    address: String,
    portal: String,
    authority: String,
    secret: String,
    token: String,
}

static SERVER_NUMBER: AtomicUsize = AtomicUsize::new(0);

impl Server {
    fn start() -> Self {
        Self::start_with(false)
    }

    fn start_with(purge_protection: bool) -> Self {
        let instance = Instance::start(env!("CARGO_BIN_EXE_azure-double"), &[]);
        let ready = instance.ready.clone();
        let origin = ready["endpoints"]["keyVault"]
            .as_str()
            .expect("Key Vault endpoint");
        let authority = ready["endpoints"]["authority"]
            .as_str()
            .expect("authority origin");
        let portal = ready["endpoints"]["portal"]
            .as_str()
            .expect("portal origin")
            .strip_prefix("http://")
            .expect("HTTP portal")
            .trim_end_matches('/');
        let secret = format!(
            "synthetic-{}-{}",
            std::process::id(),
            SERVER_NUMBER.fetch_add(1, Ordering::Relaxed)
        );
        configure(portal, authority, &secret, purge_protection);
        Self {
            _instance: instance,
            address: origin
                .strip_prefix("http://")
                .expect("HTTP test endpoint")
                .trim_end_matches('/')
                .to_owned(),
            portal: portal.to_owned(),
            authority: authority.to_owned(),
            secret: secret.clone(),
            token: token(authority, &secret),
        }
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        request_at(
            &self.address,
            method,
            &format!("{path}?api-version=2026-04-01"),
            body,
            Some(&self.token),
        )
    }

    /// Like [`Server::request`], but takes extra query parameters to append after
    /// `api-version`, for requests that need them (for example `maxresults`).
    fn request_with_query(
        &self,
        method: &str,
        path: &str,
        extra_query: &str,
        body: &Value,
    ) -> (u16, Value) {
        request_at(
            &self.address,
            method,
            &format!("{path}?api-version=2026-04-01&{extra_query}"),
            body,
            Some(&self.token),
        )
    }

    /// Like [`Server::request`], but also returns the response headers, lowercased, one per
    /// line, for assertions that need a header (for example `x-ms-request-id` or
    /// `WWW-Authenticate`) rather than only the status and body.
    fn request_with_headers(&self, method: &str, path: &str, body: &Value) -> (u16, String, Value) {
        request_at_with_headers(
            &self.address,
            method,
            &format!("{path}?api-version=2026-04-01"),
            body,
            Some(&self.token),
        )
    }

    /// Issues a request with no bearer token, returning the response headers alongside the
    /// status and body, for assertions about the unauthenticated challenge.
    fn unauthenticated_request(&self, method: &str, path: &str) -> (u16, String, Value) {
        request_at_with_headers(
            &self.address,
            method,
            &format!("{path}?api-version=2026-04-01"),
            &json!({}),
            None,
        )
    }

    /// Pins the instance's one shared service clock to `instant`, written `YYYY-MM-DDTHH:MM:SSZ`,
    /// the only way to control what the Key Vault provider's timestamps read: it has no clock of
    /// its own. The authority shares the same clock the vault checks a token's `exp`/`nbf` claims
    /// against, so this also mints a fresh token dated after the pin, rather than leaving the one
    /// from `start_with` (whose claims predate the pin) looking expired.
    fn pin_clock(&mut self, instant: &str) {
        assert_eq!(
            self.portal_request("POST", "/api/management/time/stop", &json!({}))
                .0,
            200
        );
        let (status, body) = self.portal_request(
            "PUT",
            "/api/management/time",
            &json!({ "instant": instant }),
        );
        assert_eq!(status, 200, "{body}");
        self.token = token(&self.authority, &self.secret);
    }

    fn portal_request(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        request_at(&self.portal, method, path, body, None)
    }
}

#[test]
fn vault_rejects_ipv6_authority_and_keeps_ipv4_authentication() {
    let server = Server::start();
    let (status, _, body) = request_at_with_extra_header(
        &server.portal,
        "PUT",
        "/api/management/key-vault/configuration",
        &json!({
            "document": {
                "tenant": TENANT,
                "authority": "http://[::1]:7402/",
                "grants": {PRINCIPAL: ["list"]}
            }
        }),
        None,
        "If-Match: \"1\"\r\n",
    );
    assert_eq!(status, 400, "{body}");

    let (status, body) = server.request("GET", "/secrets", &json!({}));
    assert_eq!(status, 200, "{body}");
}

/// Imports a tenant whose application holds a client secret and whose Key Vault service principal
/// carries the public Key Vault application identifier, then points the vault at the product's own
/// authority.
fn configure(portal: &str, authority: &str, secret: &str, purge_protection: bool) {
    assert_eq!(
        request_at(
            portal,
            "POST",
            "/api/management/tenants",
            &json!({
                "document": {
                    "organization": {"id": TENANT, "displayName": "Synthetic Tenant"},
                    "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                        "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                            "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                            "endDateTime": "2099-01-01T00:00:00Z"}]}],
                    "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                        {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION}]
                }
            }),
            None
        )
        .0,
        200
    );
    assert_eq!(request_at(portal, "PUT", "/api/management/key-vault/configuration", &json!({
            "document": {
                "tenant": TENANT, "authority": authority, "purgeProtection": purge_protection,
                "grants": {PRINCIPAL: ["set", "get", "list", "delete", "recover", "purge", "backup", "restore"]}
            }
        }), None).0, 200);
}

/// Redeems the application's client secret at the product's authority for a Key Vault token. The
/// scope names the Key Vault application by its identifier, which the vault accepts as an audience.
fn token(authority: &str, secret: &str) -> String {
    let address = authority
        .strip_prefix("http://")
        .expect("HTTP authority")
        .trim_end_matches('/');
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={secret}&scope={VAULT_APPLICATION}%2F.default"
    );
    let mut stream = TcpStream::connect(address).expect("connect to the authority");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("bounded response read");
    write!(
        stream,
        "POST /{TENANT}/oauth2/v2.0/token HTTP/1.1\r\nHost: {address}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("send token request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("read token response");
    let (headers, body) = response
        .split_once("\r\n\r\n")
        .expect("HTTP token response");
    assert!(headers.starts_with("HTTP/1.1 200"), "{headers}\n{body}");
    let response: Value = serde_json::from_str(body).expect("token JSON");
    response["access_token"]
        .as_str()
        .expect("access token")
        .to_owned()
}

fn request_at(
    address: &str,
    method: &str,
    path: &str,
    body: &Value,
    token: Option<&str>,
) -> (u16, Value) {
    let (status, _headers, body) = request_at_with_headers(address, method, path, body, token);
    (status, body)
}

/// Like [`request_at`], but keeps the raw response headers (one per line, as the server sent
/// them) so a caller can assert on a specific header such as `x-ms-request-id` or
/// `WWW-Authenticate`.
fn request_at_with_headers(
    address: &str,
    method: &str,
    path: &str,
    body: &Value,
    token: Option<&str>,
) -> (u16, String, Value) {
    request_at_with_extra_header(address, method, path, body, token, "")
}

fn request_at_with_extra_header(
    address: &str,
    method: &str,
    path: &str,
    body: &Value,
    token: Option<&str>,
    extra_header: &str,
) -> (u16, String, Value) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(address).expect("connect to the product");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("bounded response read");
    write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\n\
             {extra_header}{}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            token.map_or_else(String::new, |token| format!("Authorization: Bearer {token}\r\n")),
            body.len()
        )
        .expect("send HTTP request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("read HTTP response");
    let (headers, body) = response.split_once("\r\n\r\n").expect("HTTP response");
    let status = headers
        .split_whitespace()
        .nth(1)
        .expect("HTTP status")
        .parse()
        .expect("numeric HTTP status");
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body).unwrap_or_else(|error| {
            panic!("JSON response body: {error}\nheaders: {headers}\nbody: {body:?}")
        })
    };
    (status, headers.to_owned(), body)
}

// covers: key-vault BackupSecret
// covers: key-vault GetSecret
// covers: key-vault RestoreSecret
// covers: key-vault PurgeDeletedSecret
#[test]
fn backup_restores_each_version_and_its_optional_properties() {
    let mut server = Server::start();
    for (name, values) in [
        ("sample-secret", ["synthetic-first", "synthetic-second"]),
        ("other-secret", ["synthetic-third", "synthetic-fourth"]),
    ] {
        server.pin_clock("2026-01-01T00:00:00Z");
        let mut originals = Vec::new();
        for (index, value) in values.iter().enumerate() {
            let input = if index == 0 {
                json!({"value": value})
            } else {
                json!({
                    "value": value,
                    "contentType": "text/plain",
                    "tags": {"purpose": "roundtrip", "name": name},
                    "attributes": {"enabled": false, "nbf": 1_700_000_000, "exp": 1_800_000_000}
                })
            };
            let (status, original) = server.request("PUT", &format!("/secrets/{name}"), &input);
            assert_eq!(status, 200);
            originals.push(original);
        }
        let (status, backup) =
            server.request("POST", &format!("/secrets/{name}/backup"), &json!({}));
        assert_eq!(status, 200);
        let decoded = URL_SAFE_NO_PAD
            .decode(backup["value"].as_str().expect("base64url backup"))
            .expect("valid base64url");
        assert_ne!(decoded.len(), 0);
        assert_eq!(
            server
                .request("DELETE", &format!("/secrets/{name}"), &json!({}))
                .0,
            200
        );
        assert_eq!(
            server
                .request("DELETE", &format!("/deletedsecrets/{name}"), &json!({}))
                .0,
            204
        );
        assert_eq!(
            server
                .request("GET", &format!("/secrets/{name}"), &json!({}))
                .0,
            404
        );
        server.pin_clock("2026-01-01T00:00:01Z");
        let (status, restored_item) = server.request("POST", "/secrets/restore", &backup);
        assert_eq!(status, 200, "{restored_item}");
        // RestoreSecret-example.json in the pinned 2026-04-01 contract returns metadata,
        // not the saved secret value.
        assert!(restored_item.get("value").is_none(), "{restored_item}");
        let (status, restored_backup) =
            server.request("POST", &format!("/secrets/{name}/backup"), &json!({}));
        assert_eq!(status, 200);
        assert_eq!(
            restored_backup, backup,
            "restore preserves every saved version and property across the clock boundary"
        );
        for mut original in originals {
            let path = original["id"]
                .as_str()
                .expect("version identifier")
                .strip_prefix(&format!("http://{}", server.address))
                .expect("local identifier")
                .to_owned();
            if original["attributes"]["enabled"] == false {
                assert_eq!(server.request("GET", &path, &json!({})).0, 403);
                server.pin_clock("2026-01-01T00:00:02Z");
                let (status, patched) =
                    server.request("PATCH", &path, &json!({"attributes":{"enabled":true}}));
                assert_eq!(status, 200);
                let mut expected = original["attributes"].clone();
                expected["enabled"] = json!(true);
                expected["updated"] = json!(1_767_225_602_i64);
                assert_eq!(
                    patched["attributes"], expected,
                    "enabling changes only enabled and updated, not the restored optional properties"
                );
                original["attributes"] = patched["attributes"].clone();
            }
            let (status, restored) = server.request("GET", &path, &json!({}));
            assert_eq!(status, 200);
            assert_eq!(restored, original);
        }
    }
}

#[test]
fn malformed_backup_does_not_create_a_secret() {
    let server = Server::start();
    for document in [
        json!({"name": "sample-secret", "versions": [{"version": "1", "value": "synthetic"}]}),
        json!({"name": "sample-secret", "versions": [{
            "version": "1", "value": "synthetic", "content_type": null, "enabled": true,
            "not_before": null, "expires": null, "tags": {"purpose": 42}
        }]}),
    ] {
        let encoded = URL_SAFE_NO_PAD.encode(document.to_string());
        let (status, error) =
            server.request("POST", "/secrets/restore", &json!({"value": encoded}));
        assert_eq!(status, 400);
        // Item 8: the real service's malformed-backup error code is "Malformed backup blob" (with
        // spaces, not a conventional PascalCase code), confirmed by a recorded live-service
        // response in the Azure SDK's own test assets:
        // https://github.com/Azure/azure-sdk-assets/blob/6828ad1b463f21f2da8509c00d0ec19a05eea9f9/net/sdk/keyvault/Azure.Security.KeyVault.Secrets/tests/SessionRecords/SecretClientLiveTests/RestoreMalformedBackup.json
        assert_eq!(error["error"]["code"], "Malformed backup blob");
        assert_eq!(error["error"]["message"], "Backup blob is corrupt.");
        let (status, collection) = server.request("GET", "/secrets", &json!({}));
        assert_eq!(status, 200);
        assert_eq!(collection["value"], json!([]));
    }
}

fn version_of(item: &Value) -> String {
    item["id"]
        .as_str()
        .expect("version identifier")
        .rsplit('/')
        .next()
        .expect("version segment")
        .to_owned()
}

#[test]
fn version_identifiers_are_32_lowercase_hex_digits() {
    let server = Server::start();
    let (status, first) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-first"}),
    );
    assert_eq!(status, 200, "{first}");
    let (status, second) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-second"}),
    );
    assert_eq!(status, 200, "{second}");
    let (first, second) = (version_of(&first), version_of(&second));
    for id in [&first, &second] {
        assert_eq!(id.len(), 32, "{id}");
        assert!(
            id.bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "{id}"
        );
    }
    assert_ne!(first, second);
}

#[test]
fn set_conflicts_with_a_recoverable_deleted_secret() {
    let server = Server::start();
    assert_eq!(
        server
            .request(
                "PUT",
                "/secrets/sample-secret",
                &json!({"value": "synthetic-first"})
            )
            .0,
        200
    );
    assert_eq!(
        server
            .request("DELETE", "/secrets/sample-secret", &json!({}))
            .0,
        200
    );

    let (status, error) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-second"}),
    );
    assert_eq!(status, 409, "{error}");
    assert_eq!(error["error"]["code"], "Conflict");
    assert_eq!(
        error["error"]["innererror"]["code"],
        "ObjectIsDeletedButRecoverable"
    );
    assert_eq!(
        server
            .request("GET", "/deletedsecrets/sample-secret", &json!({}))
            .0,
        200
    );
    assert_eq!(
        server
            .request("GET", "/secrets/sample-secret", &json!({}))
            .0,
        404
    );
}

#[test]
fn restore_conflicts_with_a_recoverable_deleted_secret() {
    let server = Server::start();
    assert_eq!(
        server
            .request(
                "PUT",
                "/secrets/sample-secret",
                &json!({"value": "synthetic-first"})
            )
            .0,
        200
    );
    let (status, backup) = server.request("POST", "/secrets/sample-secret/backup", &json!({}));
    assert_eq!(status, 200, "{backup}");
    assert_eq!(
        server
            .request("DELETE", "/secrets/sample-secret", &json!({}))
            .0,
        200
    );

    let (status, error) = server.request("POST", "/secrets/restore", &backup);
    assert_eq!(status, 409, "{error}");
    assert_eq!(error["error"]["code"], "Conflict");
    assert_eq!(
        error["error"]["innererror"]["code"],
        "ObjectIsDeletedButRecoverable"
    );
    assert_eq!(
        server
            .request("GET", "/deletedsecrets/sample-secret", &json!({}))
            .0,
        200
    );
}

// covers: key-vault GetDeletedSecret
#[test]
fn recovery_level_and_recoverable_days_follow_purge_protection() {
    for (purge_protection, level) in [(false, "Recoverable+Purgeable"), (true, "Recoverable")] {
        let server = Server::start_with(purge_protection);
        let (status, set) = server.request(
            "PUT",
            "/secrets/sample-secret",
            &json!({"value": "synthetic"}),
        );
        assert_eq!(status, 200, "{set}");
        assert_eq!(set["attributes"]["recoveryLevel"], level);
        assert_eq!(set["attributes"]["recoverableDays"], 90);

        assert_eq!(
            server
                .request("DELETE", "/secrets/sample-secret", &json!({}))
                .0,
            200
        );
        let (status, deleted) = server.request("GET", "/deletedsecrets/sample-secret", &json!({}));
        assert_eq!(status, 200, "{deleted}");
        assert_eq!(deleted["attributes"]["recoveryLevel"], level);
        assert_eq!(deleted["attributes"]["recoverableDays"], 90);
    }
}

#[test]
fn configuration_rejects_a_per_vault_time_override() {
    let server = Server::start();
    let (status, error) = server.portal_request(
        "PUT",
        "/api/management/key-vault/configuration",
        &json!({
            "document": {
                "tenant": TENANT, "authority": "http://127.0.0.1/", "time": 1_700_000_000,
                "grants": {}
            }
        }),
    );
    assert_eq!(status, 400, "{error}");
    assert_eq!(error["error"]["code"], "InvalidInput");
}

#[test]
fn secret_timestamps_follow_the_shared_service_clock_only() {
    let mut server = Server::start();
    server.pin_clock("2030-01-02T03:04:05Z");
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    assert_eq!(set["attributes"]["created"], 1_893_553_445_i64);
    assert_eq!(set["attributes"]["updated"], 1_893_553_445_i64);

    assert_eq!(
        server
            .request("DELETE", "/secrets/sample-secret", &json!({}))
            .0,
        200
    );
    let (status, deleted) = server.request("GET", "/deletedsecrets/sample-secret", &json!({}));
    assert_eq!(status, 200, "{deleted}");
    assert_eq!(deleted["deletedDate"], 1_893_553_445_i64);
    assert_eq!(
        deleted["scheduledPurgeDate"],
        1_893_553_445_i64 + 90 * 86_400
    );
}

/// Item 1: list responses use the REST spec's example shapes. `GetSecrets` returns unversioned
/// `id`s (no version segment), `GetSecretVersions` returns versioned `id`s, matching
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetSecrets-example.json>
/// (an unversioned `id`) and
/// .../examples/GetSecretVersions-example.json (versioned `id`s).
// covers: key-vault GetSecrets
// covers: key-vault GetSecretVersions
#[test]
fn list_secrets_is_unversioned_and_list_versions_is_versioned() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    let versioned_id = set["id"].as_str().expect("versioned id").to_owned();
    assert!(
        versioned_id.rsplit('/').next().expect("segment").len() == 32,
        "SetSecret's id should carry the new version: {versioned_id}"
    );

    let (status, list) = server.request("GET", "/secrets", &json!({}));
    assert_eq!(status, 200, "{list}");
    let items = list["value"].as_array().expect("list of secrets");
    assert_eq!(items.len(), 1);
    let listed_id = items[0]["id"].as_str().expect("listed id");
    assert_eq!(
        listed_id.rsplit('/').next().expect("segment"),
        "sample-secret",
        "GetSecrets must return an unversioned id, not {listed_id}"
    );

    let (status, versions) = server.request("GET", "/secrets/sample-secret/versions", &json!({}));
    assert_eq!(status, 200, "{versions}");
    let items = versions["value"].as_array().expect("list of versions");
    assert_eq!(items.len(), 1);
    let version_listed_id = items[0]["id"].as_str().expect("version-listed id");
    assert_eq!(
        version_listed_id, versioned_id,
        "GetSecretVersions must return a versioned id"
    );
}

/// Item 2: omitted properties are absent from the response body, not emitted as explicit
/// `null`s, matching the published `GetSecret` example at
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetSecret-example.json>
/// which has no `contentType`, `tags`, `attributes.nbf` or `attributes.exp` key at all.
#[test]
fn unset_fields_are_omitted_rather_than_null() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    let object = set.as_object().expect("response object");
    assert!(
        !object.contains_key("contentType"),
        "contentType should be omitted, not null: {set}"
    );
    assert!(
        !object.contains_key("tags"),
        "tags should be omitted when empty, not null: {set}"
    );
    let attributes = set["attributes"].as_object().expect("attributes object");
    assert!(
        !attributes.contains_key("nbf"),
        "attributes.nbf should be omitted, not null: {set}"
    );
    assert!(
        !attributes.contains_key("exp"),
        "attributes.exp should be omitted, not null: {set}"
    );
}

/// Item 3: the published secret-name pattern is `^[0-9a-zA-Z-]+$`, and the real service rejects
/// a name outside it with `BadParameter`, as the generic Key Vault error-code family documents
/// (see the `BadParameter` family cited in this crate's `lib.rs`); no exact message for this
/// specific case is independently sourced, so only `code` is asserted.
#[test]
fn set_secret_rejects_a_name_outside_the_published_pattern() {
    let server = Server::start();
    let (status, error) = server.request(
        "PUT",
        "/secrets/not_a_valid_name",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 400, "{error}");
    assert_eq!(error["error"]["code"], "BadParameter");
}

/// Item 5: Delete and Recover responses omit `value`, since the published spec examples for
/// those operations never include it:
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/DeleteSecret-example.json>
/// and .../examples/RecoverDeletedSecret-example.json both omit `value`.
// covers: key-vault DeleteSecret
// covers: key-vault RecoverDeletedSecret
#[test]
fn delete_and_recover_responses_omit_value() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");

    let (status, deleted) = server.request("DELETE", "/secrets/sample-secret", &json!({}));
    assert_eq!(status, 200, "{deleted}");
    assert!(
        !deleted.as_object().expect("object").contains_key("value"),
        "DeleteSecret must omit value: {deleted}"
    );

    let (status, recovered) =
        server.request("POST", "/deletedsecrets/sample-secret/recover", &json!({}));
    assert_eq!(status, 200, "{recovered}");
    assert!(
        !recovered.as_object().expect("object").contains_key("value"),
        "RecoverDeletedSecret must omit value: {recovered}"
    );
}

/// Item 6: `x-ms-request-id` is a real GUID, not the previous `local-N` counter format, seeded
/// deterministically like the rest of this codebase's identifier generation.
#[test]
fn request_id_header_is_a_guid() {
    let server = Server::start();
    let (status, headers, body) = server.request_with_headers(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{body}");
    let header_line = headers
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("x-ms-request-id:"))
        .unwrap_or_else(|| panic!("missing x-ms-request-id header: {headers}"));
    let value = header_line.split_once(':').expect("header value").1.trim();
    let segments: Vec<&str> = value.split('-').collect();
    assert_eq!(
        segments.iter().map(|s| s.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12],
        "x-ms-request-id should be a GUID, got {value}"
    );
    assert!(
        value.chars().all(|c| c.is_ascii_hexdigit() || c == '-'),
        "x-ms-request-id should be lowercase hex and hyphens, got {value}"
    );
    assert_eq!(value, value.to_ascii_lowercase());
}

/// Update Secret omits `value`, since the published spec example never includes it:
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/UpdateSecret-example.json>
/// (the `200` body there has `id`, `contentType`, `attributes` and `tags`, but no `value`).
// covers: key-vault UpdateSecret
#[test]
fn update_secret_response_omits_value() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    let version = version_of(&set);

    let (status, updated) = server.request(
        "PATCH",
        &format!("/secrets/sample-secret/{version}"),
        &json!({"contentType": "text/plain"}),
    );
    assert_eq!(status, 200, "{updated}");
    assert!(
        !updated.as_object().expect("object").contains_key("value"),
        "UpdateSecret must omit value: {updated}"
    );
}

#[test]
fn trailing_slash_get_and_patch_target_only_the_latest_version() {
    let server = Server::start();
    let name = "/secrets/sample-secret";
    let (status, first) = server.request("PUT", name, &json!({"value": "first"}));
    assert_eq!(status, 200, "{first}");
    let (status, latest) = server.request("PUT", name, &json!({"value": "latest"}));
    assert_eq!(status, 200, "{latest}");
    assert_ne!(first["id"], latest["id"]);

    let (status, read) = server.request("GET", &format!("{name}/"), &json!({}));
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["id"], latest["id"]);
    assert_eq!(read["value"], "latest");

    let (status, updated) = server.request(
        "PATCH",
        &format!("{name}/"),
        &json!({"contentType": "text/plain"}),
    );
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["id"], latest["id"]);
    assert_eq!(updated["contentType"], "text/plain");
    assert!(updated.get("value").is_none(), "{updated}");

    let (status, read) = server.request("GET", &format!("{name}/"), &json!({}));
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["id"], latest["id"]);
    assert_eq!(read["value"], "latest");
    assert_eq!(read["contentType"], "text/plain");

    let (status, read) =
        server.request("GET", &format!("{name}/{}", version_of(&first)), &json!({}));
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["id"], first["id"]);
    assert_eq!(read["value"], "first");
    assert!(read.get("contentType").is_none(), "{read}");
}

/// Update Secret leaves attributes that a request doesn't name unchanged, as its published
/// description says:
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json>
#[test]
fn updating_one_validity_date_keeps_the_other_attributes_and_the_other_version() {
    let server = Server::start();
    let name = "/secrets/sample-secret";
    // Secrets are enabled by default, so only a disabled version shows that an update keeps it.
    let (status, first) = server.request(
        "PUT",
        name,
        &json!({
            "value": "first",
            "attributes": {"enabled": false, "nbf": 1_700_000_000, "exp": 1_800_000_000}
        }),
    );
    assert_eq!(status, 200, "{first}");
    let (status, latest) = server.request(
        "PUT",
        name,
        &json!({
            "value": "latest",
            "attributes": {"nbf": 1_700_000_000, "exp": 1_800_000_000}
        }),
    );
    assert_eq!(status, 200, "{latest}");
    let path = format!("{name}/{}", version_of(&first));

    for (change, enabled, not_before, expires) in [
        (
            json!({"exp": 1_900_000_000}),
            false,
            1_700_000_000,
            1_900_000_000,
        ),
        (
            json!({"nbf": 1_750_000_000}),
            false,
            1_750_000_000,
            1_900_000_000,
        ),
        (json!({"enabled": true}), true, 1_750_000_000, 1_900_000_000),
    ] {
        let (status, updated) = server.request("PATCH", &path, &json!({"attributes": change}));
        assert_eq!(status, 200, "{updated}");
        let attributes = &updated["attributes"];
        assert_eq!(attributes["enabled"], enabled, "{change}: {updated}");
        assert_eq!(attributes["nbf"], not_before, "{change}: {updated}");
        assert_eq!(attributes["exp"], expires, "{change}: {updated}");
    }

    let (status, read) = server.request("GET", &path, &json!({}));
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["value"], "first");
    assert_eq!(read["attributes"]["nbf"], 1_750_000_000, "{read}");
    assert_eq!(read["attributes"]["exp"], 1_900_000_000, "{read}");
    let (status, read) = server.request("GET", name, &json!({}));
    assert_eq!(status, 200, "{read}");
    assert_eq!(read, latest);
}

#[test]
fn a_missing_version_and_a_repeated_delete_are_not_found() {
    let server = Server::start();
    let name = "/secrets/sample-secret";
    let (status, set) = server.request("PUT", name, &json!({"value": "synthetic"}));
    assert_eq!(status, 200, "{set}");

    let (status, error) = server.request(
        "GET",
        &format!("{name}/00000000000000000000000000000000"),
        &json!({}),
    );
    assert_eq!(status, 404, "{error}");
    assert_eq!(error["error"]["code"], "SecretNotFound", "{error}");

    let (status, deleted) = server.request("DELETE", name, &json!({}));
    assert_eq!(status, 200, "{deleted}");
    let (status, error) = server.request("DELETE", name, &json!({}));
    assert_eq!(status, 404, "{error}");
    assert_eq!(error["error"]["code"], "SecretNotFound", "{error}");

    let (status, recovered) =
        server.request("POST", "/deletedsecrets/sample-secret/recover", &json!({}));
    assert_eq!(status, 200, "{recovered}");
    let (status, read) = server.request("GET", name, &json!({}));
    assert_eq!(status, 200, "{read}");
    assert_eq!(read["id"], set["id"]);
    assert_eq!(read["value"], "synthetic");
}

#[test]
fn purging_a_deleted_secret_removes_it_and_releases_the_name() {
    let server = Server::start();
    let name = "/secrets/sample-secret";
    let deleted_name = "/deletedsecrets/sample-secret";
    let (status, set) = server.request("PUT", name, &json!({"value": "before-purge"}));
    assert_eq!(status, 200, "{set}");
    let (status, deleted) = server.request("DELETE", name, &json!({}));
    assert_eq!(status, 200, "{deleted}");
    assert_eq!(deleted["id"], set["id"]);

    let (status, purged) = server.request("DELETE", deleted_name, &json!({}));
    assert_eq!(status, 204, "{purged}");
    assert!(purged.is_null(), "{purged}");

    let (status, missing) = server.request("GET", deleted_name, &json!({}));
    assert_eq!(status, 404, "{missing}");
    assert_eq!(missing["error"]["code"], "SecretNotFound");
    let (status, recreated) = server.request("PUT", name, &json!({"value": "after-purge"}));
    assert_eq!(status, 200, "{recreated}");
    assert_ne!(recreated["id"], set["id"]);
    assert_eq!(recreated["value"], "after-purge");
}

/// Item 8: the disabled-secret error carries the real, sourced Key Vault service text (`Code:
/// Forbidden`, `Message: "Operation get is not allowed on a disabled secret."`), confirmed via
/// production reports of the real service's behavior, not an invented message.
#[test]
fn disabled_secret_get_returns_the_sourced_forbidden_error() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    let version = version_of(&set);
    let (status, patched) = server.request(
        "PATCH",
        &format!("/secrets/sample-secret/{version}"),
        &json!({"attributes": {"enabled": false}}),
    );
    assert_eq!(status, 200, "{patched}");

    let (status, error) = server.request("GET", "/secrets/sample-secret", &json!({}));
    assert_eq!(status, 403, "{error}");
    assert_eq!(error["error"]["code"], "Forbidden");
    assert_eq!(
        error["error"]["message"],
        "Operation get is not allowed on a disabled secret."
    );
}

/// Request properties of a type the pinned contract doesn't give them, each with the name the
/// refusal has to give.
fn wrong_typed_properties() -> Vec<(Value, &'static str)> {
    vec![
        (json!({"contentType": 7}), "contentType"),
        (json!({"contentType": {}}), "contentType"),
        (json!({"attributes": "enabled"}), "attributes"),
        (json!({"attributes": []}), "attributes"),
        (
            json!({"attributes": {"enabled": "false"}}),
            "attributes.enabled",
        ),
        (json!({"attributes": {"enabled": 0}}), "attributes.enabled"),
        (json!({"attributes": {"nbf": "1"}}), "attributes.nbf"),
        (json!({"attributes": {"nbf": 1.5}}), "attributes.nbf"),
        (
            json!({"attributes": {"exp": "2030-01-01T00:00:00Z"}}),
            "attributes.exp",
        ),
        (json!({"attributes": {"exp": u64::MAX}}), "attributes.exp"),
        (json!({"tags": "owner"}), "tags"),
        (json!({"tags": ["owner"]}), "tags"),
        (json!({"tags": {"kept": "yes", "count": 1}}), "tags"),
        (json!({"tags": {"owner": null}}), "tags"),
    ]
}

fn assert_refused(status: u16, error: &Value, property: &str) {
    assert_eq!(status, 400, "{property}: {error}");
    assert_eq!(error["error"]["code"], "BadParameter", "{error}");
    let message = error["error"]["message"].as_str().expect("a message");
    assert!(
        message.starts_with(&format!("Property {property} has invalid value.")),
        "{message}"
    );
}

#[test]
fn set_secret_refuses_a_wrong_typed_property_and_stores_nothing() {
    let server = Server::start();
    for (mut body, property) in wrong_typed_properties() {
        body["value"] = json!("synthetic");
        let (status, error) = server.request("PUT", "/secrets/sample-secret", &body);
        assert_refused(status, &error, property);
        let (status, read) = server.request("GET", "/secrets/sample-secret", &json!({}));
        assert_eq!(status, 404, "{body}: {read}");
    }
}

#[test]
fn update_secret_refuses_a_wrong_typed_property_and_changes_nothing() {
    let mut server = Server::start();
    server.pin_clock("2026-01-01T00:00:00Z");
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic", "contentType": "text/plain", "tags": {"owner": "test"}}),
    );
    assert_eq!(status, 200, "{set}");
    // A later instant, so that a refused update that stamped `updated` would show.
    server.pin_clock("2026-01-01T00:00:01Z");
    let versioned = format!("/secrets/sample-secret/{}", version_of(&set));
    for path in [versioned.as_str(), "/secrets/sample-secret/"] {
        for (mut body, property) in wrong_typed_properties() {
            // A valid change beside the invalid one must not be applied either.
            if property == "contentType" {
                body["tags"] = json!({"owner": "changed"});
            } else {
                body["contentType"] = json!("application/json");
            }
            let (status, error) = server.request("PATCH", path, &body);
            assert_refused(status, &error, property);
        }
        for body in [json!([]), json!("enabled"), json!(null)] {
            let (status, error) = server.request("PATCH", path, &body);
            assert_eq!(status, 400, "{body}: {error}");
            assert_eq!(error["error"]["code"], "BadParameter", "{error}");
        }
    }
    let (status, read) = server.request("GET", "/secrets/sample-secret", &json!({}));
    assert_eq!(status, 200, "{read}");
    for member in ["id", "attributes", "contentType", "tags"] {
        assert_eq!(read[member], set[member], "{member}");
    }
}

#[test]
fn malformed_update_of_a_missing_secret_is_not_found() {
    let server = Server::start();
    for (body, property) in wrong_typed_properties() {
        let (status, error) = server.request("PATCH", "/secrets/absent-secret/", &body);
        assert_eq!(status, 404, "{property}: {error}");
        assert_eq!(error["error"]["code"], "SecretNotFound", "{error}");
    }
}

#[test]
fn malformed_update_of_a_missing_version_is_not_found() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    for (body, property) in wrong_typed_properties() {
        let (status, error) = server.request(
            "PATCH",
            "/secrets/sample-secret/00000000000000000000000000000000",
            &body,
        );
        assert_eq!(status, 404, "{property}: {error}");
        assert_eq!(error["error"]["code"], "SecretNotFound", "{error}");
    }
}

#[test]
fn malformed_set_of_a_deleted_name_conflicts() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    let (status, deleted) = server.request("DELETE", "/secrets/sample-secret", &json!({}));
    assert_eq!(status, 200, "{deleted}");
    for (mut body, property) in wrong_typed_properties() {
        body["value"] = json!("synthetic");
        let (status, error) = server.request("PUT", "/secrets/sample-secret", &body);
        assert_eq!(status, 409, "{property}: {error}");
        assert_eq!(error["error"]["code"], "Conflict", "{error}");
    }
}

#[test]
fn null_secret_properties_are_read_as_omitted() {
    let server = Server::start();
    let nulls = json!({"enabled": null, "nbf": null, "exp": null});
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic", "contentType": null, "attributes": nulls, "tags": null}),
    );
    assert_eq!(status, 200, "{set}");
    assert_eq!(set["attributes"]["enabled"], true);
    let path = format!("/secrets/sample-secret/{}", version_of(&set));
    let (status, before) = server.request(
        "PATCH",
        &path,
        &json!({
            "contentType": "text/plain",
            "attributes": {"enabled": false, "nbf": 1, "exp": 2},
            "tags": {"owner": "test"}
        }),
    );
    assert_eq!(status, 200, "{before}");
    let (status, updated) = server.request(
        "PATCH",
        &path,
        &json!({"contentType": null, "attributes": null}),
    );
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["contentType"], before["contentType"]);
    // Every update stamps `updated`, so it can differ between the two responses.
    let mut attributes = updated["attributes"].clone();
    attributes["updated"] = before["attributes"]["updated"].clone();
    assert_eq!(attributes, before["attributes"]);
    assert_eq!(updated["tags"], before["tags"]);
    let (status, untagged) = server.request("PATCH", &path, &json!({"tags": null}));
    assert_eq!(status, 200, "{untagged}");
    assert!(untagged.get("tags").is_none(), "{untagged}");
}

/// The maxresults standing decision: the real service rejects an out-of-range `maxresults`
/// rather than silently clamping it (confirmed via azure-sdk-for-net#19802, a customer report
/// that the service itself throws for values outside 1-25), so this provider does the same.
#[test]
fn maxresults_outside_one_to_twenty_five_is_rejected() {
    let server = Server::start();
    for out_of_range in [0, 26, 1000] {
        let (status, error) = server.request_with_query(
            "GET",
            "/secrets",
            &format!("maxresults={out_of_range}"),
            &json!({}),
        );
        assert_eq!(status, 400, "maxresults={out_of_range}: {error}");
        assert_eq!(error["error"]["code"], "BadParameter");
    }
    for in_range in [1, 25] {
        let (status, list) = server.request_with_query(
            "GET",
            "/secrets",
            &format!("maxresults={in_range}"),
            &json!({}),
        );
        assert_eq!(status, 200, "maxresults={in_range}: {list}");
    }
}

/// `maxresults` and `continuation` are read percent-decoded like every query parameter, so
/// `maxresults=%31` asks for one item a page and `continuation=%31` starts after the first item,
/// and following the `nextLink` from an encoded first request lists every secret once.
#[test]
fn percent_encoded_paging_parameters_are_read_decoded() {
    let server = Server::start();
    for name in ["paged-a", "paged-b", "paged-c"] {
        let (status, body) =
            server.request("PUT", &format!("/secrets/{name}"), &json!({"value": name}));
        assert_eq!(status, 200, "{name}: {body}");
    }
    let ids = |page: &Value| -> Vec<String> {
        page["value"]
            .as_array()
            .expect("a value array")
            .iter()
            .map(|item| item["id"].as_str().expect("an id").to_owned())
            .collect()
    };
    let (status, all) = server.request("GET", "/secrets", &json!({}));
    assert_eq!(status, 200, "{all}");
    let all = ids(&all);
    assert_eq!(all.len(), 3, "{all:?}");

    let (status, skipped) = server.request_with_query(
        "GET",
        "/secrets",
        "maxresults=%32&continuation=%31",
        &json!({}),
    );
    assert_eq!(status, 200, "{skipped}");
    assert_eq!(
        ids(&skipped),
        all[1..],
        "continuation=%31 starts after the first item"
    );

    let (status, mut page) =
        server.request_with_query("GET", "/secrets", "maxresults=%31", &json!({}));
    let mut listed = Vec::new();
    loop {
        assert_eq!(status, 200, "{page}");
        let items = ids(&page);
        assert_eq!(
            items.len(),
            1,
            "maxresults=%31 gives one item a page: {page}"
        );
        listed.extend(items);
        let Some(next) = page["nextLink"].as_str() else {
            break;
        };
        let path = next
            .split_once(&server.address)
            .map(|(_, path)| path.to_owned())
            .expect("a nextLink on the vault's origin");
        let (next_status, next_page) = request_at(
            &server.address,
            "GET",
            &path,
            &json!({}),
            Some(&server.token),
        );
        assert_eq!(next_status, 200, "{path}: {next_page}");
        page = next_page;
        assert!(
            listed.len() < all.len(),
            "the nextLink chain ends after the last item"
        );
    }
    assert_eq!(listed, all, "the pages list every secret once, in order");
}
/// The vault serves only the API versions its docs list. It answers any other version with its
/// own `400` error, which names the requested version and the versions it serves, and an
/// unsupported write changes nothing.
#[test]
fn unsupported_api_version_is_rejected_and_changes_nothing() {
    let server = Server::start();
    for unsupported in ["7.1", "7.6-preview.1", "2016-10-01"] {
        let (status, error) = request_at(
            &server.address,
            "PUT",
            &format!("/secrets/unsupported-write?api-version={unsupported}"),
            &json!({"value": "never-stored"}),
            Some(&server.token),
        );
        assert_eq!(status, 400, "api-version={unsupported}: {error}");
        assert_eq!(error["error"]["code"], "BadParameter");
        assert_eq!(
            error["error"]["message"],
            format!(
                "Azure Double doesn't serve api-version {unsupported}. It serves 7.4, 7.5 and 2026-04-01, the newest."
            )
        );
    }
    let (status, missing) = server.request("GET", "/secrets/unsupported-write", &json!({}));
    assert_eq!(status, 404, "{missing}");
    for supported in ["7.4", "7.5", "2026-04-01"] {
        let (status, secret) = request_at(
            &server.address,
            "PUT",
            &format!("/secrets/supported-write?api-version={supported}"),
            &json!({"value": supported}),
            Some(&server.token),
        );
        assert_eq!(status, 200, "api-version={supported}: {secret}");
        assert_eq!(secret["value"], supported);
    }
}

/// The parameter's name and its version are read percent-decoded, as RFC 3986, section 6.2.2.2,
/// makes `%2D` and `-` equivalent, so a client that encodes the period of a served version or the
/// hyphen of `api-version` reaches the operation, and an encoded unsupported version is still refused.
#[test]
fn percent_encoded_api_version_is_read_decoded() {
    let server = Server::start();
    for (encoded, served) in [
        ("api-version=7%2E5", "7.5"),
        ("api-version=2026%2D04%2D01", "2026-04-01"),
        ("api%2Dversion=7.5", "7.5"),
        ("api%2dversion=2026%2D04%2D01", "2026-04-01"),
    ] {
        let (status, secret) = request_at(
            &server.address,
            "PUT",
            &format!("/secrets/encoded-write?{encoded}"),
            &json!({"value": served}),
            Some(&server.token),
        );
        assert_eq!(status, 200, "{encoded}: {secret}");
        assert_eq!(secret["value"], served);
        let (status, stored) = server.request("GET", "/secrets/encoded-write", &json!({}));
        assert_eq!(status, 200, "{stored}");
        assert_eq!(stored["value"], served);
    }
    let (status, error) = request_at(
        &server.address,
        "PUT",
        "/secrets/encoded-unsupported?api-version=7%2E1",
        &json!({"value": "never-stored"}),
        Some(&server.token),
    );
    assert_eq!(status, 400, "{error}");
    assert_eq!(
        error["error"]["message"],
        "Azure Double doesn't serve api-version 7.1. It serves 7.4, 7.5 and 2026-04-01, the newest."
    );
}

/// The pinned Secrets specification marks `api-version` required, so the vault answers a request
/// without one, or with an empty one, with its own `400` error before the operation runs.
#[test]
fn omitted_api_version_is_rejected_and_changes_nothing() {
    let server = Server::start();
    for path in [
        "/secrets/omitted-write",
        "/secrets/omitted-write?api-version=",
    ] {
        let (status, error) = request_at(
            &server.address,
            "PUT",
            path,
            &json!({"value": "never-stored"}),
            Some(&server.token),
        );
        assert_eq!(status, 400, "{path}: {error}");
        assert_eq!(error["error"]["code"], "BadParameter", "{path}");
        assert_eq!(
            error["error"]["message"],
            "The request has no api-version. Azure Double serves 7.4, 7.5 and 2026-04-01, the newest.",
            "{path}"
        );
    }
    let (status, missing) = server.request("GET", "/secrets/omitted-write", &json!({}));
    assert_eq!(status, 404, "{missing}");
}

/// Item 12: the vault's 401 bearer challenge carries a `resource` whose host equals the
/// request's own host, derived from the request rather than hardcoded, so released clients with
/// default challenge-resource verification accept it. It names no `scope`, as Azure's doesn't.
#[test]
fn bearer_challenge_resource_matches_the_requests_own_host() {
    let server = Server::start();
    let (status, headers, body) = server.unauthenticated_request("GET", "/secrets/sample-secret");
    assert_eq!(status, 401, "{body}");
    let challenge = headers
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("www-authenticate:"))
        .unwrap_or_else(|| panic!("missing WWW-Authenticate header: {headers}"));
    let host = server.address.split(':').next().expect("host without port");
    let expected_resource = format!("resource=\"http://{host}\"");
    assert!(
        challenge.contains(&expected_resource),
        "challenge should carry a host-derived resource: {challenge}"
    );
    assert!(
        !challenge.contains("scope="),
        "Azure's challenge names no scope: {challenge}"
    );
}

/// `GetDeletedSecret` (singular) returns a versioned `id`, matching the published example
/// (`.../secrets/GetDeletedSecretTest/b595353d9c39413d80626575b3b5d865`), while `GetDeletedSecrets`
/// (the list) returns an unversioned `id` (`.../secrets/listdeletedsecrettest0`):
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetDeletedSecret-example.json>
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetDeletedSecrets-example.json>
#[test]
fn deleted_list_id_is_unversioned_and_deleted_get_is_versioned() {
    let server = Server::start();
    let (status, set) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic"}),
    );
    assert_eq!(status, 200, "{set}");
    assert_eq!(
        server
            .request("DELETE", "/secrets/sample-secret", &json!({}))
            .0,
        200
    );

    let (status, got) = server.request("GET", "/deletedsecrets/sample-secret", &json!({}));
    assert_eq!(status, 200, "{got}");
    assert!(got.get("value").is_none(), "{got}");
    let got_id = got["id"].as_str().expect("a deleted-get id");
    assert_eq!(
        got_id.rsplit('/').next().expect("segment").len(),
        32,
        "GetDeletedSecret must return a versioned id: {got_id}"
    );

    let (status, list) = server.request("GET", "/deletedsecrets", &json!({}));
    assert_eq!(status, 200, "{list}");
    let items = list["value"].as_array().expect("list of deleted secrets");
    assert_eq!(items.len(), 1);
    let listed_id = items[0]["id"].as_str().expect("a deleted-list id");
    assert_eq!(
        listed_id.rsplit('/').next().expect("segment"),
        "sample-secret",
        "GetDeletedSecrets must return an unversioned id, not {listed_id}"
    );
}

/// Every operation uses the pinned secrets contract's KeyVaultError/Error envelope.
/// Error.message is descriptive text, not a prescribed Azure sentence:
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json>
#[test]
fn operation_errors_include_actionable_context() {
    let server = Server::start();
    for (method, path, status, code, context) in [
        (
            "PUT",
            "/secrets/missing-value",
            400,
            "InvalidRequest",
            "value",
        ),
        ("POST", "/secrets/restore", 400, "InvalidRequest", "backup"),
        ("GET", "/secrets/absent", 404, "SecretNotFound", "secret"),
        (
            "PATCH",
            "/secrets/absent/version",
            404,
            "SecretNotFound",
            "absent",
        ),
        ("DELETE", "/secrets/absent", 404, "SecretNotFound", "absent"),
        (
            "GET",
            "/deletedsecrets/absent",
            404,
            "SecretNotFound",
            "absent",
        ),
        (
            "POST",
            "/deletedsecrets/absent/recover",
            404,
            "SecretNotFound",
            "absent",
        ),
        (
            "DELETE",
            "/deletedsecrets/absent",
            404,
            "SecretNotFound",
            "absent",
        ),
        (
            "POST",
            "/secrets/absent/backup",
            404,
            "SecretNotFound",
            "absent",
        ),
    ] {
        let (actual, error) = server.request(method, path, &json!({}));
        assert_eq!(actual, status, "{method} {path}: {error}");
        assert_eq!(error["error"]["code"], code, "{error}");
        let message = error["error"]["message"].as_str().expect("error message");
        assert!(message.contains(context), "{method} {path}: {error}");
    }
    let (status, _) = server.request(
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-do-not-echo"}),
    );
    assert_eq!(status, 200);
    for deleted in [false, true] {
        if deleted {
            assert_eq!(
                server
                    .request("DELETE", "/secrets/sample-secret", &json!({}))
                    .0,
                200
            );
        }
        let (status, error) = server.request(
            "PATCH",
            "/secrets/sample-secret/unknown-version",
            &json!({}),
        );
        assert_eq!(status, 404, "{error}");
        assert_eq!(error["error"]["code"], "SecretNotFound");
        let message = error["error"]["message"].as_str().expect("error message");
        assert!(message.contains("sample-secret"), "{error}");
        assert!(!message.contains("synthetic-do-not-echo"), "{error}");
    }
}

#[test]
fn malformed_json_error_explains_the_input_without_echoing_it() {
    let server = Server::start();
    let mut stream = TcpStream::connect(&server.address).expect("connect to vault");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("bounded response read");
    let body = r#"{"value":"synthetic-do-not-echo""#;
    write!(
        stream,
        "PUT /secrets/sample-secret?api-version=2026-04-01 HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        server.address, server.token, body.len()
    )
    .expect("send malformed JSON");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read error");
    let (headers, body) = response.split_once("\r\n\r\n").expect("HTTP response");
    assert!(headers.starts_with("HTTP/1.1 400"), "{headers}");
    let error: Value = serde_json::from_str(body).expect("JSON error");
    assert_eq!(error["error"]["code"], "InvalidRequest");
    let message = error["error"]["message"].as_str().expect("error message");
    assert!(message.contains("JSON"), "{error}");
    assert!(!message.contains("synthetic-do-not-echo"), "{error}");
}

/// Sends `PUT /secrets/{name}` to the vault's listener with `host` in the `Host` header and
/// returns the raw response status line and body.
fn put_secret_at_host(server: &Server, host: &str, name: &str) -> (String, String) {
    let mut stream = TcpStream::connect(&server.address).expect("connect to vault");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("bounded response read");
    let body = json!({"value": host}).to_string();
    write!(
        stream,
        "PUT /secrets/{name}?api-version=7.5 HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        server.token,
        body.len()
    )
    .expect("send request");
    let mut response = String::new();
    stream.read_to_string(&mut response).expect("read response");
    let (headers, body) = response.split_once("\r\n\r\n").expect("HTTP response");
    let status = headers.lines().next().expect("status line").to_owned();
    (status, body.to_owned())
}

/// The instance serves one vault, named by the Key Vault listener's origin. A request for that
/// name, or for an IP address, reaches it; a request for any other name gets `421` and changes
/// nothing.
#[test]
fn only_the_configured_vault_name_reaches_the_vault() {
    let server = Server::start();
    let (vault_host, port) = server.address.rsplit_once(':').expect("host and port");
    for (other, named) in [
        (
            "fabrikam.vault.azure-double.localhost",
            "fabrikam.vault.azure-double.localhost",
        ),
        (
            "Contoso.Vault.Azure-Double.LocalHost.",
            "contoso.vault.azure-double.localhost",
        ),
        (
            "vault.azure-double.localhost",
            "vault.azure-double.localhost",
        ),
    ] {
        let (status, body) =
            put_secret_at_host(&server, &format!("{other}:{port}"), "other-vault-secret");
        assert!(
            status.starts_with("HTTP/1.1 421"),
            "{other}: {status} {body}"
        );
        assert_eq!(
            body,
            format!(
                "Misdirected request: this listener doesn't serve {named}. It serves {vault_host}.\n"
            ),
            "the answer names the requested host and the vault's host"
        );
    }
    let (status, missing) = server.request("GET", "/secrets/other-vault-secret", &json!({}));
    assert_eq!(status, 404, "{missing}");
    for configured in [
        server.address.clone(),
        format!("LOCALHOST.:{port}"),
        format!("127.0.0.1:{port}"),
    ] {
        let (status, body) = put_secret_at_host(&server, &configured, "configured-vault-secret");
        assert!(
            status.starts_with("HTTP/1.1 200"),
            "{configured}: {status} {body}"
        );
    }
}

/// Under a concrete origin the origin's host names the vault, so a configured `vaultName` must
/// match the host's first label, in any case.
#[test]
fn a_concrete_origin_accepts_only_its_own_vault_name() {
    let server = Server::start();
    let configure = |vault_name: &str| {
        let (status, _, body) = request_at_with_extra_header(
            &server.portal,
            "PUT",
            "/api/management/key-vault/configuration",
            &json!({
                "document": {
                    "tenant": TENANT, "authority": server.authority, "vaultName": vault_name,
                    "grants": {PRINCIPAL: ["set", "get"]}
                }
            }),
            None,
            "If-Match: \"1\"\r\n",
        );
        (status, body)
    };
    let (status, error) = configure("fabrikam");
    assert_eq!(status, 400, "{error}");
    assert_eq!(error["error"]["code"], "InvalidInput", "{error}");
    let (status, body) = configure("LocalHost");
    assert_eq!(status, 200, "{body}");
    let (status, body) = server.request("GET", "/secrets/configured", &json!({}));
    assert_eq!(status, 404, "the vault still answers at its origin: {body}");
}

/// Item 4: Restore refuses to overwrite an existing live secret of the same name instead of
/// silently replacing it, matching `Restore-AzKeyVaultSecret`'s documented behavior ("If the key
/// vault already has a secret by the same name, this cmdlet fails instead of overwriting the
/// original secret"):
/// <https://learn.microsoft.com/en-us/powershell/module/az.keyvault/restore-azkeyvaultsecret>
///
/// This is the only reachable live-secret collision: `set()` and `restore()` both already refuse
/// to create a live record while a deleted record of the same name exists, so a secret can never
/// be both live and deleted at once, and `recover()` (which requires a deleted record) can never
/// observe a pre-existing live one - see the doc comment on `recover()` in `store.rs`. The
/// reachable case instead is a backup of a secret that is never deleted at all: the backup names
/// an arbitrary secret, so restoring it later collides with whatever is live under that name now.
#[test]
fn restore_refuses_to_overwrite_an_existing_live_secret() {
    let server = Server::start();
    assert_eq!(
        server
            .request(
                "PUT",
                "/secrets/sample-secret",
                &json!({"value": "synthetic-first"})
            )
            .0,
        200
    );
    let (status, backup) = server.request("POST", "/secrets/sample-secret/backup", &json!({}));
    assert_eq!(status, 200, "{backup}");
    // The live secret is never deleted; it is simply updated, exactly as a real operator would
    // continue using a secret after taking a backup of it.
    assert_eq!(
        server
            .request(
                "PUT",
                "/secrets/sample-secret",
                &json!({"value": "synthetic-second"})
            )
            .0,
        200
    );

    let (status, error) = server.request("POST", "/secrets/restore", &backup);
    assert_eq!(status, 409, "{error}");
    assert_eq!(error["error"]["code"], "Conflict");
    let recovery = "/deletedsecrets/sample-secret/recover";
    let (status, error) = server.request("POST", recovery, &json!({}));
    assert_eq!(status, 409, "{error}");
    assert_eq!(error["error"]["code"], "Conflict");
    let (status, live) = server.request("GET", "/secrets/sample-secret", &json!({}));
    assert_eq!(status, 200, "{live}");
    assert_eq!(
        live["value"], "synthetic-second",
        "a failed restore must not overwrite the live secret"
    );
}

/// Item 5 (concurrency): two Set calls that race against the same secret name must not lose
/// either one's version. The handler reads the current entry and writes it back whole, so an
/// unconditional write (the prior `Precondition::None` behavior) lets the second writer's whole
/// snapshot silently discard the first writer's just-appended version. With the optimistic
/// concurrency fix, a losing writer retries against the newer state instead of overwriting it,
/// so every concurrent version survives.
#[test]
fn concurrent_set_calls_lose_no_version() {
    let server = Server::start();
    assert_eq!(
        server
            .request(
                "PUT",
                "/secrets/sample-secret",
                &json!({"value": "synthetic-base"})
            )
            .0,
        200
    );
    let address = server.address.clone();
    let token = server.token.clone();
    let threads = 16;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(threads));
    let workers: Vec<_> = (0..threads)
        .map(|thread_index| {
            let address = address.clone();
            let token = token.clone();
            let barrier = std::sync::Arc::clone(&barrier);
            thread::spawn(move || {
                // Line every thread up on the barrier so all `threads` PUTs fire as close to
                // simultaneously as possible, maximizing the odds of hitting the read-then-write
                // race window rather than merely hoping thread scheduling happens to collide.
                barrier.wait();
                let (status, body) = request_at(
                    &address,
                    "PUT",
                    "/secrets/sample-secret?api-version=2026-04-01",
                    &json!({"value": format!("synthetic-concurrent-{thread_index}")}),
                    Some(&token),
                );
                assert_eq!(status, 200, "{body}");
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("a worker finishes");
    }

    let (status, versions) = server.request("GET", "/secrets/sample-secret/versions", &json!({}));
    assert_eq!(status, 200, "{versions}");
    let items = versions["value"].as_array().expect("list of versions");
    assert_eq!(
        items.len(),
        1 + threads,
        "every concurrent Set must keep its own version, not overwrite another's: {versions}"
    );
}

#[test]
fn concurrent_lifecycle_transitions_preserve_every_successful_set() {
    let server = Server::start();
    for round in 0..12 {
        let name = format!("race-{round}");
        let path = format!("/secrets/{name}");
        assert_eq!(
            server.request("PUT", &path, &json!({"value":"base"})).0,
            200
        );
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(10));
        let workers: Vec<_> = (0..10)
            .map(|index| {
                let address = server.address.clone();
                let token = server.token.clone();
                let path = path.clone();
                let name = name.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                thread::spawn(move || {
                    barrier.wait();
                    let (method, target) = match index {
                        8 => ("DELETE", path),
                        9 => ("POST", format!("/deletedsecrets/{name}/recover")),
                        _ => ("PUT", path),
                    };
                    let (status, body) = request_at(
                        &address,
                        method,
                        &format!("{target}?api-version=2026-04-01"),
                        &json!({"value":format!("writer-{index}")}),
                        Some(&token),
                    );
                    assert!([200, 404, 409].contains(&status), "{status}: {body}");
                    (index < 8 && status == 200).then(|| version_of(&body))
                })
            })
            .collect();
        let successful: Vec<_> = workers
            .into_iter()
            .filter_map(|worker| worker.join().expect("lifecycle worker finishes"))
            .collect();
        if server.request("GET", &path, &json!({})).0 == 404 {
            assert_eq!(
                server
                    .request(
                        "POST",
                        &format!("/deletedsecrets/{name}/recover"),
                        &json!({})
                    )
                    .0,
                200
            );
        }
        let (status, listed) = server.request("GET", &format!("{path}/versions"), &json!({}));
        assert_eq!(status, 200, "{listed}");
        let items = listed["value"].as_array().expect("version list");
        assert_eq!(items.len(), successful.len() + 1, "{listed}");
        for version in successful {
            let (status, read) = server.request("GET", &format!("{path}/{version}"), &json!({}));
            assert_eq!(
                status, 200,
                "acknowledged version {version} was lost: {read}"
            );
        }
    }
}

#[test]
fn concurrent_restores_have_one_winner_without_overwriting_or_panicking() {
    let server = Server::start();
    assert_eq!(
        server
            .request("PUT", "/secrets/restore-race", &json!({"value":"original"}))
            .0,
        200
    );
    let (status, backup) = server.request("POST", "/secrets/restore-race/backup", &json!({}));
    assert_eq!(status, 200);
    assert_eq!(
        server
            .request("DELETE", "/secrets/restore-race", &json!({}))
            .0,
        200
    );
    assert_eq!(
        server
            .request("DELETE", "/deletedsecrets/restore-race", &json!({}))
            .0,
        204
    );
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let workers: Vec<_> = (0..8)
        .map(|_| {
            let address = server.address.clone();
            let token = server.token.clone();
            let backup = backup.clone();
            let barrier = std::sync::Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                request_at(
                    &address,
                    "POST",
                    "/secrets/restore?api-version=2026-04-01",
                    &backup,
                    Some(&token),
                )
                .0
            })
        })
        .collect();
    let results: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().expect("restore finishes"))
        .collect();
    assert_eq!(
        results.iter().filter(|&&status| status == 200).count(),
        1,
        "{results:?}"
    );
    assert!(
        results.iter().all(|status| [200, 409].contains(status)),
        "{results:?}"
    );
    assert_eq!(
        server.request("GET", "/secrets/restore-race", &json!({})).1["value"],
        "original"
    );
}

#[test]
fn concurrent_updates_preserve_other_versions_properties() {
    let server = Server::start();
    let versions: Vec<_> = (0..8)
        .map(|index| {
            let (status, secret) = server.request(
                "PUT",
                "/secrets/update-race",
                &json!({"value":format!("value-{index}")}),
            );
            assert_eq!(status, 200);
            version_of(&secret)
        })
        .collect();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(versions.len()));
    let workers: Vec<_> = versions
        .iter()
        .enumerate()
        .map(|(index, version)| {
            let address = server.address.clone();
            let token = server.token.clone();
            let version = version.clone();
            let barrier = std::sync::Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                let (status, body) = request_at(
                    &address,
                    "PATCH",
                    &format!("/secrets/update-race/{version}?api-version=2026-04-01"),
                    &json!({"tags":{"writer":index.to_string()}}),
                    Some(&token),
                );
                assert_eq!(status, 200, "{body}");
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("update worker finishes");
    }
    for (index, version) in versions.iter().enumerate() {
        let (status, read) = server.request(
            "GET",
            &format!("/secrets/update-race/{version}"),
            &json!({}),
        );
        assert_eq!(status, 200);
        assert_eq!(read["tags"]["writer"], index.to_string());
        assert_eq!(read["value"], format!("value-{index}"));
    }
}
