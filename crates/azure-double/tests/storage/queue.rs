use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;

use serde_json::{Value, json};

use super::blob::assert_error;
use super::{BIN, Instance, send};
use crate::support::authority::{form, random, send as post};
use crate::support::instance::Answer;

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const GROUP: &str = "queue-group";
const ARM_VERSION: &str = "2026-09-01";

const ACCOUNT: &str = "fixtureaccount";
const VERSION: &str = "2026-10-06";
const DATE: &str = "Thu, 01 Jan 2026 00:00:00 GMT";

/// Starts Queue Storage with the service clock at the time each request's `x-ms-date` gives.
fn start() -> Instance {
    let server = Instance::start(BIN, &["--queue-port", "0"]);
    assert_eq!(
        server
            .call(
                "PUT",
                "/api/management/time",
                None,
                Some(r#"{"instant":"2026-01-01T00:00:00Z"}"#)
            )
            .status,
        200
    );
    server
}

/// The path of the storage account `name` in [`GROUP`].
fn account_path(group: &str, name: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.Storage/storageAccounts/{name}"
    )
}

/// Resource Manager on an instance, with a tenant that owns [`SUBSCRIPTION`], the resource groups
/// [`GROUP`] and `other-group`, and a token for it from the instance's sign-in authority.
struct Arm<'a> {
    server: &'a Instance,
    token: String,
}

impl<'a> Arm<'a> {
    fn new(server: &'a Instance) -> Self {
        let secret = random();
        let tenant = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "applications": [{"id": CLIENT, "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": "77777777-7777-4777-8777-777777777777", "appId": CLIENT},
                {"id": "88888888-8888-4888-8888-888888888888", "appId": ARM_APP,
                    "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                        "https://management.azure.com"]}],
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First",
                "state": "Enabled"}]
        });
        let imported = server.call(
            "POST",
            "/api/management/tenants",
            None,
            Some(&json!({"document": tenant}).to_string()),
        );
        assert_eq!(imported.status, 200, "{}", imported.text());
        let issued = post(
            server.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &secret),
                ("scope", "https://management.azure.com/.default"),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        let token = issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned();
        let arm = Self { server, token };
        for group in [GROUP, "other-group"] {
            let created = arm.send(
                "PUT",
                &format!(
                    "/subscriptions/{SUBSCRIPTION}/resourcegroups/{group}?api-version=2024-11-01"
                ),
                &json!({"location": "westus"}),
            );
            assert_eq!(created.0, 201, "{}", created.1);
        }
        arm
    }

    /// Sends a request with the token, and returns its status and JSON body.
    fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let bearer = format!("Bearer {}", self.token);
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let answer = post(
            self.server.endpoint("resourceManager"),
            method,
            path,
            &body,
            &[("Authorization", &bearer), ("Accept", "application/json")],
        );
        (
            answer.status,
            serde_json::from_str(&answer.body).unwrap_or_default(),
        )
    }

    fn put(&self, group: &str, name: &str, body: &Value) -> (u16, Value) {
        let path = format!("{}?api-version={ARM_VERSION}", account_path(group, name));
        self.send("PUT", &path, body)
    }

    fn list_keys(&self, group: &str, name: &str) -> (u16, Value) {
        let path = format!(
            "{}/listKeys?api-version={ARM_VERSION}",
            account_path(group, name)
        );
        self.send("POST", &path, &Value::Null)
    }

    /// Creates the storage account `name`, and returns its two keys.
    fn create_account(&self, name: &str) -> Vec<Vec<u8>> {
        let (status, created) = self.put(GROUP, name, &account_body());
        assert_eq!(status, 200, "{created}");
        assert_eq!(created["name"], name);
        assert_eq!(created["properties"]["provisioningState"], "Succeeded");
        let (status, listed) = self.list_keys(GROUP, name);
        assert_eq!(status, 200, "{listed}");
        let keys = listed["keys"].as_array().expect("a list of keys");
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0]["keyName"], "key1");
        assert_eq!(keys[1]["keyName"], "key2");
        keys.iter()
            .map(|key| {
                let bytes = STANDARD
                    .decode(key["value"].as_str().expect("a key value"))
                    .expect("a base64 key");
                assert_eq!(bytes.len(), 64);
                bytes
            })
            .collect()
    }
}

/// Checks the status, code and message of a refusal from Resource Manager.
#[track_caller]
fn assert_arm_refused((status, body): &(u16, Value), expected: u16, code: &str, message: &str) {
    assert_eq!(*status, expected, "{message}: {body}");
    assert_eq!(body["error"]["code"], code, "{body}");
    assert_eq!(body["error"]["message"], message, "{body}");
}

fn account_body() -> Value {
    json!({"location": "westus", "kind": "StorageV2", "sku": {"name": "Standard_LRS"}})
}

#[test]
fn management_changes_only_supported_replication_pairs_at_the_listed_version() {
    let server = start();
    let arm = Arm::new(&server);
    let mut body = account_body();
    body["tags"] = json!({"team": "Blue"});
    assert_eq!(arm.put(GROUP, ACCOUNT, &body).0, 200);
    let path = format!("{}?api-version={ARM_VERSION}", account_path(GROUP, ACCOUNT));
    let list = server.call("GET", "/api/management/storage/accounts", None, None);
    let listed: Value = serde_json::from_slice(&list.body).expect("account list");
    let target = format!("/api/management/storage/accounts/{ACCOUNT}/replication");
    let change = |etag, sku: &str| {
        let input = json!({"sku": sku}).to_string();
        server.call("PUT", &target, etag, Some(&input))
    };
    let version = listed[0]["etag"].as_str();
    assert_eq!(change(version, "Standard_ZRS").status, 400);
    let saved = change(version, "Standard_GRS");
    assert_eq!(saved.status, 200, "{}", saved.text());
    assert_eq!(change(version, "Standard_LRS").status, 412);
    let read = arm.send("GET", &path, &Value::Null).1;
    assert_eq!(read["sku"]["name"], "Standard_GRS");
    assert_eq!(read["tags"], body["tags"]);
    let saved: Value = serde_json::from_slice(&saved.body).expect("saved account");
    let restored = change(saved["etag"].as_str(), "Standard_LRS");
    assert_eq!(restored.status, 200);
    let read = arm.send("GET", &path, &Value::Null).1;
    assert_eq!(read["sku"]["name"], "Standard_LRS");
}

#[test]
fn management_replaces_account_tags_without_replacing_keys_or_losing_edits() {
    let server = start();
    let arm = Arm::new(&server);
    let keys = arm.create_account(ACCOUNT);
    let path = format!("{}?api-version={ARM_VERSION}", account_path(GROUP, ACCOUNT));
    let list = server.call("GET", "/api/management/storage/accounts", None, None);
    let listed: Value = serde_json::from_slice(&list.body).expect("account list");
    let target = format!("/api/management/storage/accounts/{ACCOUNT}/tags");
    let replace = |etag, tags| {
        let body = json!({"tags": tags}).to_string();
        server.call("PUT", &target, etag, Some(&body))
    };
    let version = listed[0]["etag"].as_str();
    assert_eq!(replace(None, json!({})).status, 428);
    assert_eq!(replace(version, json!({"team": 2})).status, 400);
    let tags = json!({"team": "Blue", "environment": "test"});
    let saved = replace(version, tags.clone());
    assert_eq!(saved.status, 200, "{}", saved.text());
    let current: Value = serde_json::from_slice(&saved.body).expect("saved account");
    assert_eq!(replace(version, json!({})).status, 412);
    assert_eq!(arm.send("GET", &path, &Value::Null).1["tags"], tags);
    assert_eq!(replace(current["etag"].as_str(), json!({})).status, 200);
    assert_eq!(arm.send("GET", &path, &Value::Null).1["tags"], json!({}));
    let (_, listed) = arm.list_keys(GROUP, ACCOUNT);
    assert_eq!(listed["keys"][0]["value"], STANDARD.encode(&keys[0]));
}

#[test]
fn management_deletes_only_the_account_version_it_lists() {
    let server = start();
    let arm = Arm::new(&server);
    let collection = "/api/management/storage/accounts";
    let target = format!("{collection}/{ACCOUNT}");
    let list = || {
        let answer = server.call("GET", collection, None, None);
        assert_eq!(answer.status, 200, "{}", answer.text());
        serde_json::from_slice::<Value>(&answer.body).expect("account list")
    };
    let delete = |etag| server.call("DELETE", &target, etag, Some("{}")).status;
    let mut body = account_body();
    body["tags"] = json!({"team": "blue"});
    let (status, account) = arm.put(GROUP, ACCOUNT, &body);
    assert_eq!(status, 200);
    let first = list();
    assert_eq!(first[0]["account"], account);
    assert_eq!(delete(None), 428);
    body["tags"] = json!({"team": "green"});
    assert_eq!(arm.put(GROUP, ACCOUNT, &body).0, 200);
    assert_eq!(delete(first[0]["etag"].as_str()), 412);
    let current = list();
    assert_eq!(current[0]["account"]["tags"], body["tags"]);
    assert_eq!(delete(current[0]["etag"].as_str()), 204);
    assert_eq!(arm.list_keys(GROUP, ACCOUNT).0, 404);
    assert_eq!(list(), json!([]));
}

#[test]
fn account_read_reflects_repeat_put_without_keys() {
    let server = start();
    let arm = Arm::new(&server);
    let path = format!("{}?api-version={ARM_VERSION}", account_path(GROUP, ACCOUNT));
    for tag in ["before", "after"] {
        let mut input = account_body();
        input["tags"] = json!({"purpose": tag});
        let (status, written) = arm.put(GROUP, ACCOUNT, &input);
        assert_eq!(status, 200);
        let (status, read) = arm.send("GET", &path, &Value::Null);
        assert_eq!(status, 200);
        assert_eq!(read, written);
        assert_eq!(read["tags"], input["tags"]);
        assert!(read.get("keys").is_none() && read["properties"].get("keys").is_none());
    }
}

#[test]
fn account_read_refuses_unsupported_expansion() {
    let server = start();
    let arm = Arm::new(&server);
    arm.create_account(ACCOUNT);
    for query in ["$expand=geoReplicationStats", "%24expand=blobRestoreStatus"] {
        let path = format!(
            "{}?api-version={ARM_VERSION}&{query}",
            account_path(GROUP, ACCOUNT)
        );
        let (status, body) = arm.send("GET", &path, &Value::Null);
        assert_eq!(status, 501);
        assert_eq!(body["error"]["code"], "NotImplemented");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("$expand")
        );
    }
}

#[test]
fn account_delete_releases_its_group_and_name() {
    let server = start();
    let arm = Arm::new(&server);
    let keys = arm.create_account(ACCOUNT);
    let path = format!("{}?api-version={ARM_VERSION}", account_path(GROUP, ACCOUNT));
    let group =
        format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}?api-version=2024-11-01");
    assert_eq!(arm.send("DELETE", &group, &Value::Null).0, 501);
    assert_eq!(arm.send("GET", &path, &Value::Null).0, 200);

    assert_eq!(arm.send("DELETE", &path, &Value::Null).0, 200);
    assert_eq!(arm.send("DELETE", &path, &Value::Null).0, 204);
    let (status, missing) = arm.send("GET", &path, &Value::Null);
    assert_eq!(status, 404);
    assert_eq!(missing["error"]["code"], "ResourceNotFound");
    let new_keys = arm.create_account(ACCOUNT);
    assert!(new_keys.iter().all(|key| !keys.contains(key)));
    assert_eq!(arm.send("DELETE", &path, &Value::Null).0, 200);
    assert_eq!(arm.send("DELETE", &group, &Value::Null).0, 202);
}

#[test]
fn account_lists_follow_scope_and_account_lifetime() {
    let server = start();
    let arm = Arm::new(&server);
    let collection = |scope: &str| {
        format!(
            "/subscriptions/{SUBSCRIPTION}{scope}/providers/Microsoft.Storage/storageAccounts?api-version={ARM_VERSION}"
        )
    };
    let subscription = collection("");
    let group = collection("/resourceGroups/QUEUE-GROUP");
    let other_group = collection("/resourceGroups/other-group");
    let account = |group, name| format!("{}?api-version={ARM_VERSION}", account_path(group, name));
    let read = |path: &str| {
        let (status, body) = arm.send("GET", path, &Value::Null);
        assert_eq!(status, 200, "{body}");
        body
    };
    let listed = |path: &str| {
        let body = read(path);
        assert!(body.get("nextLink").is_none());
        let mut items = body["value"].as_array().expect("an array").clone();
        for item in &items {
            assert!(item.get("keys").is_none() && item["properties"].get("keys").is_none());
        }
        items.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
        items
    };
    assert_eq!(listed(&group), Vec::<Value>::new());
    let target_name = "listtarget";
    let control_name = "listcontrol";
    let target_path = account(GROUP, target_name);
    let control_path = account("other-group", control_name);
    assert_eq!(arm.put("other-group", control_name, &account_body()).0, 200);
    let control = read(&control_path);

    for marker in ["before", "updated", "recreated"] {
        let mut input = account_body();
        input["tags"] = json!({"marker": marker});
        assert_eq!(arm.put(GROUP, target_name, &input).0, 200);
        let target = read(&target_path);
        assert_eq!(target["tags"], input["tags"]);
        assert_eq!(listed(&group).as_slice(), std::slice::from_ref(&target));
        assert_eq!(
            listed(&other_group).as_slice(),
            std::slice::from_ref(&control)
        );
        assert_eq!(listed(&subscription), [control.clone(), target]);
        if marker != "before" {
            assert_eq!(arm.send("DELETE", &target_path, &Value::Null).0, 200);
            assert_eq!(listed(&group), Vec::<Value>::new());
            assert_eq!(
                listed(&subscription).as_slice(),
                std::slice::from_ref(&control)
            );
        }
    }
    assert_eq!(arm.send("DELETE", &control_path, &Value::Null).0, 200);
    assert_eq!(listed(&subscription), Vec::<Value>::new());

    for path in [subscription, group] {
        let refused = post(server.endpoint("resourceManager"), "GET", &path, "", &[]);
        assert_eq!(refused.status, 401);
        let body = refused.json();
        assert_eq!(body["error"]["code"], "AuthenticationFailed");
        assert!(
            body["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("'Authorization' header is missing"))
        );
    }
}

#[test]
fn account_patch_keeps_identity_keys_and_omitted_metadata() {
    let server = start();
    let arm = Arm::new(&server);
    let path = format!("{}?api-version={ARM_VERSION}", account_path(GROUP, ACCOUNT));
    let mut body = account_body();
    body["tags"] = json!({"stage": "original", "extra": "original"});
    let (status, mut current) = arm.put(GROUP, ACCOUNT, &body);
    assert_eq!(status, 200);
    assert_eq!(
        current["properties"]["encryption"]["keySource"],
        "Microsoft.Storage"
    );
    let (status, original_keys) = arm.list_keys(GROUP, ACCOUNT);
    assert_eq!(status, 200);
    assert_eq!(original_keys["keys"].as_array().map(Vec::len), Some(2));
    for patch in [
        json!({}),
        json!({"sku": {"name": "Standard_GRS"}}),
        json!({"tags": {"stage": "replacement"}}),
        json!({
            "sku": {"name": "Standard_LRS"},
            "tags": {},
            "properties": {"encryption": {"keySource": "Microsoft.Storage"}}
        }),
    ] {
        if let Some(sku) = patch["sku"].get("name") {
            current["sku"]["name"] = sku.clone();
        }
        if let Some(tags) = patch.get("tags") {
            current["tags"] = tags.clone();
        }
        assert_eq!(arm.send("PATCH", &path, &patch), (200, current.clone()));
        assert_eq!(arm.send("GET", &path, &Value::Null), (200, current.clone()));
    }
    let (status, keys) = arm.list_keys(GROUP, ACCOUNT);
    assert_eq!(status, 200);
    assert!(keys == original_keys, "PATCH changed the account keys");
}

#[test]
fn account_patch_refuses_unsupported_inputs_without_changing_metadata() {
    let server = start();
    let arm = Arm::new(&server);
    arm.create_account(ACCOUNT);
    let path = format!("{}?api-version={ARM_VERSION}", account_path(GROUP, ACCOUNT));
    let baseline = arm.send("GET", &path, &Value::Null);
    for patch in [
        json!({"tags": {"numeric": 1}}),
        json!({"tags": {"long": "v".repeat(257)}}),
        json!({"tags": {"k".repeat(129): "value"}}),
        json!({"tags": (0..16).map(|n| (format!("tag{n}"), json!("value"))).collect::<serde_json::Map<_, _>>()}),
        json!({"sku": {"name": "Standard_ZRS"}}),
        json!({"location": "eastus"}),
        json!({
            "tags": {"stage": "must-not-apply"},
            "properties": {"encryption": {"keySource": "Microsoft.Keyvault"}}
        }),
    ] {
        let (status, body) = arm.send("PATCH", &path, &patch);
        assert_eq!(status, 501, "{body}");
        assert_eq!(body["error"]["code"], "NotImplemented");
        assert_eq!(arm.send("GET", &path, &Value::Null), baseline);
    }
    for (query, expected, code) in [
        ("unimplemented=setting", 501, "NotImplemented"),
        (
            "repeated=first&repeated=second",
            400,
            "InvalidRequestContent",
        ),
    ] {
        let (status, body) = arm.send(
            "PATCH",
            &format!("{path}&{query}"),
            &json!({"tags": {"stage": "must-not-apply"}}),
        );
        assert_eq!(status, expected, "{body}");
        assert_eq!(body["error"]["code"], code);
        assert_eq!(arm.send("GET", &path, &Value::Null), baseline);
    }
}

/// Creates the storage account `name` through Resource Manager, and returns its two keys.
pub(super) fn create_account(server: &Instance, name: &str) -> Vec<Vec<u8>> {
    let [keys] = create_accounts(server, [name]);
    keys
}

/// Creates the storage accounts `names` through Resource Manager, and returns the keys of each.
pub(super) fn create_accounts<const N: usize>(
    server: &Instance,
    names: [&str; N],
) -> [Vec<Vec<u8>>; N] {
    let arm = Arm::new(server);
    names.map(|name| arm.create_account(name))
}

#[test]
fn an_account_omits_the_table_endpoint_when_the_listener_is_disabled() {
    let server = Instance::start(BIN, &["--queue-port", "0"]);
    let arm = Arm::new(&server);
    let (status, account) = arm.put(GROUP, "tableofffixture", &account_body());
    assert_eq!(status, 200, "{account}");
    assert_eq!(account["kind"], "StorageV2");
    assert!(
        account["properties"]["primaryEndpoints"]
            .get("table")
            .is_none(),
        "{account}"
    );
}

fn request(server: &Instance, key: &hmac::Key, method: &str, path: &str, body: &str) -> Answer {
    request_as(server, (ACCOUNT, key), method, path, body)
}

/// Sends a request signed as `account` with `key`.
fn request_as(
    server: &Instance,
    signer: (&str, &hmac::Key),
    method: &str,
    path: &str,
    body: &str,
) -> Answer {
    request_at(server, VERSION, signer, method, path, body)
}

/// Sends a request at the service version `version`, signed as `account` with `key`.
fn request_at(
    server: &Instance,
    version: &str,
    signer: (&str, &hmac::Key),
    method: &str,
    path: &str,
    body: &str,
) -> Answer {
    request_with(server, version, signer, method, path, &[], body)
}

/// Sends a request with the metadata headers `metadata`, which are in the order of their names.
fn request_with(
    server: &Instance,
    version: &str,
    (account, key): (&str, &hmac::Key),
    method: &str,
    path: &str,
    metadata: &[(&str, &str)],
    body: &str,
) -> Answer {
    let length = if body.is_empty() {
        String::new()
    } else {
        body.len().to_string()
    };
    let (resource, query) = path.split_once('?').unwrap_or((path, ""));
    let mut fields: Vec<_> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    fields.sort_unstable();
    let mut canonical = format!("{method}\n\n\n{length}\n\n\n\n\n\n\n\n\nx-ms-date:{DATE}\n");
    for (name, value) in metadata {
        writeln!(canonical, "{name}:{value}").expect("writing to a String succeeds");
    }
    write!(canonical, "x-ms-version:{version}\n/{account}{resource}")
        .expect("writing to a String succeeds");
    for (name, value) in fields {
        write!(canonical, "\n{name}:{value}").expect("writing to a String succeeds");
    }
    let tag = hmac::sign(key, canonical.as_bytes());
    let auth = format!("SharedKey {account}:{}", STANDARD.encode(tag.as_ref()));
    let mut headers = vec![
        ("x-ms-date", DATE),
        ("x-ms-version", version),
        ("Authorization", auth.as_str()),
    ];
    headers.extend(metadata);
    send(
        server.port("queue"),
        method,
        path,
        &headers,
        body.as_bytes(),
    )
}

// The JavaScript `@azure/storage-queue` sends an earlier service version than the .NET client.
#[test]
fn the_service_version_of_the_javascript_queue_sdk_is_accepted() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let path = "/fixtureaccount/work-ready";
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    for (version, status) in [("2026-04-06", 201), ("2025-07-05", 501)] {
        let answer = request_at(&server, version, (ACCOUNT, &key), "PUT", path, "");
        assert_eq!(answer.status, status, "{version}: {}", answer.text());
    }
    for version in ["2026-04-06", "2026-10-06"] {
        let messages = format!("{path}/messages");
        for (method, path) in [("GET", messages.as_str()), ("DELETE", messages.as_str())] {
            let answer = request_at(&server, version, (ACCOUNT, &key), method, path, "");
            assert_eq!(answer.header("x-ms-version"), Some(version), "{method}");
        }
    }
    let refused = request_at(&server, "2025-07-05", (ACCOUNT, &key), "PUT", path, "");
    assert_eq!(refused.header("x-ms-version"), None);
}

// covers: storage Queue_Create
// covers: storage Service_GetQueues
// covers: storage Queue_SendMessage
// covers: storage Queue_ReceiveMessages
// covers: storage Queue_PeekMessages
// covers: storage Queue_UpdateMessage
// covers: storage Queue_DeleteMessage
// covers: storage Queue_GetProperties
// covers: storage Queue_SetMetadata
// covers: storage Queue_Clear
// covers: storage Queue_Delete
#[test]
fn queue_operations_at_the_pinned_version() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    assert_ne!(keys[0], keys[1]);
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, &keys[1]);
    let call =
        |method: &str, path: &str, body: &str| request(&server, &signing_key, method, path, body);
    let queue = "/fixtureaccount/work-ready";
    let metadata = "/fixtureaccount/work-ready?comp=metadata";
    let messages = "/fixtureaccount/work-ready/messages";
    let peek = "/fixtureaccount/work-ready/messages?peekonly=true";
    assert_eq!(call("PUT", queue, "").status, 201);
    let list = call("GET", "/fixtureaccount?comp=list&prefix=work", "");
    assert_eq!(list.status, 200);
    assert!(list.text().contains("<Name>work-ready</Name>"));
    assert_eq!(call("PUT", metadata, "").status, 204);
    let sent = call(
        "POST",
        messages,
        "<QueueMessage><MessageText>work &amp; ready</MessageText></QueueMessage>",
    );
    assert_eq!(sent.status, 201, "{}", sent.text());
    let visible = call("GET", peek, "");
    assert_eq!(visible.status, 200);
    assert!(
        visible
            .text()
            .contains("<MessageText>work &amp; ready</MessageText>")
    );
    let received = call("GET", messages, "");
    assert_eq!(received.status, 200);
    let document = received.text();
    assert!(document.contains("<DequeueCount>1</DequeueCount>"));
    let id = element(&document, "MessageId");
    let receipt = element(&document, "PopReceipt");
    let message = format!("{messages}/{id}");
    let incomplete = call("PUT", &format!("{message}?popreceipt={receipt}"), "");
    assert_eq!(
        incomplete.status, 400,
        "an update names a visibility timeout"
    );
    let update = call(
        "PUT",
        &format!("{message}?popreceipt={receipt}&visibilitytimeout=0"),
        "",
    );
    assert_eq!(update.status, 204);
    let current = update
        .header("x-ms-popreceipt")
        .expect("the updated receipt");
    assert_ne!(receipt, current);
    assert_eq!(
        call("DELETE", &format!("{message}?popreceipt={current}"), "").status,
        204
    );
    let properties = call("GET", metadata, "");
    assert_eq!(properties.status, 200);
    assert_eq!(
        properties.header("x-ms-approximate-messages-count"),
        Some("0")
    );
    assert_eq!(call("DELETE", messages, "").status, 204);
    assert_eq!(call("DELETE", queue, "").status, 204);
    assert_eq!(call("GET", metadata, "").status, 404);
}

/// The message text limit that Azure documents for Put Message and Update Message.
const MESSAGE_LIMIT: usize = 64 * 1024;

fn message_body(fill: char, length: usize) -> String {
    format!(
        "<QueueMessage><MessageText>{}</MessageText></QueueMessage>",
        fill.to_string().repeat(length)
    )
}

#[test]
fn stale_pop_receipts_are_refused() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call =
        |method: &str, path: &str, body: &str| request(&server, &signing_key, method, path, body);
    let messages = "/fixtureaccount/work-ready/messages";
    let receive = "/fixtureaccount/work-ready/messages?visibilitytimeout=1";
    assert_eq!(call("PUT", "/fixtureaccount/work-ready", "").status, 201);
    assert_eq!(call("POST", messages, &message_body('a', 1)).status, 201);
    let document = call("GET", receive, "").text();
    let message = format!("{messages}/{}", element(&document, "MessageId"));
    let first = element(&document, "PopReceipt");
    let refused = |receipt: &str| {
        let update = format!("{message}?popreceipt={receipt}&visibilitytimeout=30");
        for reply in [
            call("PUT", &update, &message_body('b', 1)),
            call("DELETE", &format!("{message}?popreceipt={receipt}"), ""),
        ] {
            assert_eq!(reply.status, 404, "{}", reply.text());
            assert_eq!(reply.header("x-ms-error-code"), Some("MessageNotFound"));
        }
    };

    let update = format!("{message}?popreceipt={first}&visibilitytimeout=0");
    let updated = call("PUT", &update, "");
    assert_eq!(updated.status, 204);
    let second = updated
        .header("x-ms-popreceipt")
        .expect("the updated receipt")
        .to_owned();
    refused(first);

    let document = call("GET", receive, "").text();
    assert!(
        document.contains("<MessageText>a</MessageText>"),
        "{document}"
    );
    let third = element(&document, "PopReceipt");
    refused(&second);

    assert_eq!(
        call("DELETE", &format!("{message}?popreceipt={third}"), "").status,
        204
    );
}

#[test]
fn percent_encoded_queue_paths_are_decoded() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call =
        |method: &str, path: &str, body: &str| request(&server, &signing_key, method, path, body);
    assert_eq!(call("PUT", "/fixtureaccount/work-ready", "").status, 201);
    let messages = "/fixture%61ccount/work%2Dready/messages";
    let sent = call("POST", messages, &message_body('a', 1));
    assert_eq!(sent.status, 201, "{}", sent.text());
    let document = call("GET", messages, "").text();
    let id = element(&document, "MessageId").replace('-', "%2D");
    let receipt = element(&document, "PopReceipt");
    let removed = call(
        "DELETE",
        &format!("{messages}/{id}?popreceipt={receipt}"),
        "",
    );
    assert_eq!(removed.status, 204, "{}", removed.text());
}

#[test]
fn a_message_with_a_time_to_live_of_minus_one_never_expires() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call =
        |method: &str, path: &str, body: &str| request(&server, &signing_key, method, path, body);
    let messages = "/fixtureaccount/work-ready/messages";
    assert_eq!(call("PUT", "/fixtureaccount/work-ready", "").status, 201);
    for refused in ["0", "-2"] {
        let path = format!("{messages}?messagettl={refused}");
        assert_eq!(call("POST", &path, &message_body('a', 1)).status, 400);
    }
    let path = format!("{messages}?messagettl=-1");
    let sent = call("POST", &path, &message_body('a', 1));
    assert_eq!(sent.status, 201, "{}", sent.text());
    assert_eq!(
        element(&sent.text(), "ExpirationTime"),
        "Fri, 31 Dec 9999 23:59:59 GMT"
    );
    assert_eq!(
        server
            .call(
                "PUT",
                "/api/management/time",
                None,
                Some(r#"{"instant":"2100-01-01T00:00:00Z"}"#)
            )
            .status,
        200
    );
    let peek = format!("{messages}?peekonly=true");
    let peeked = call("GET", &peek, "").text();
    assert!(peeked.contains("<MessageText>a</MessageText>"), "{peeked}");

    // The reported expiration is a date, not a deadline that service time can reach.
    assert_eq!(
        server
            .call("POST", "/api/management/time/stop", None, Some("{}"))
            .status,
        200
    );
    assert_eq!(
        server
            .call(
                "PUT",
                "/api/management/time",
                None,
                Some(r#"{"instant":"9999-12-31T23:59:59Z"}"#)
            )
            .status,
        200
    );
    let peeked = call("GET", &peek, "").text();
    assert!(peeked.contains("<MessageText>a</MessageText>"), "{peeked}");
    let properties = call("GET", "/fixtureaccount/work-ready?comp=metadata", "");
    assert_eq!(
        properties.header("x-ms-approximate-messages-count"),
        Some("1")
    );
}

#[test]
fn a_message_that_never_expires_can_be_hidden_until_the_final_second() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call =
        |method: &str, path: &str, body: &str| request(&server, &signing_key, method, path, body);
    let messages = "/fixtureaccount/work-ready/messages";
    assert_eq!(call("PUT", "/fixtureaccount/work-ready", "").status, 201);
    let path = format!("{messages}?messagettl=-1");
    assert_eq!(call("POST", &path, &message_body('a', 1)).status, 201);
    assert_eq!(
        server
            .call("POST", "/api/management/time/stop", None, Some("{}"))
            .status,
        200
    );
    assert_eq!(
        server
            .call(
                "PUT",
                "/api/management/time",
                None,
                Some(r#"{"instant":"9999-12-31T23:59:29Z"}"#)
            )
            .status,
        200
    );

    let received = call("GET", messages, "");
    assert_eq!(received.status, 200, "{}", received.text());
    let document = received.text();
    let update = format!(
        "{messages}/{}?popreceipt={}&visibilitytimeout=30",
        element(&document, "MessageId"),
        element(&document, "PopReceipt")
    );
    let updated = call("PUT", &update, "");
    assert_eq!(updated.status, 204, "{}", updated.text());
    assert_eq!(
        updated.header("x-ms-time-next-visible"),
        Some("Fri, 31 Dec 9999 23:59:59 GMT")
    );
}

#[test]
fn messages_over_64_kib_are_refused() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call =
        |method: &str, path: &str, body: &str| request(&server, &signing_key, method, path, body);
    let messages = "/fixtureaccount/work-ready/messages";
    let peek = "/fixtureaccount/work-ready/messages?peekonly=true";
    assert_eq!(call("PUT", "/fixtureaccount/work-ready", "").status, 201);
    let at_limit = message_body('a', MESSAGE_LIMIT);
    assert_eq!(call("POST", messages, &at_limit).status, 201);
    let refused = call("POST", messages, &message_body('a', MESSAGE_LIMIT + 1));
    assert_eq!(refused.status, 400);
    assert!(
        refused.text().contains("MessageTooLarge"),
        "{}",
        refused.text()
    );

    let received = call("GET", messages, "");
    assert_eq!(received.status, 200);
    let document = received.text();
    let message = format!("{messages}/{}", element(&document, "MessageId"));
    let receipt = element(&document, "PopReceipt");
    let update = format!("{message}?popreceipt={receipt}&visibilitytimeout=0");
    let refused = call("PUT", &update, &message_body('c', MESSAGE_LIMIT + 1));
    assert_eq!(refused.status, 400);
    assert!(
        refused.text().contains("MessageTooLarge"),
        "{}",
        refused.text()
    );
    assert_eq!(
        server
            .call(
                "PUT",
                "/api/management/time",
                None,
                Some(r#"{"instant":"2026-01-01T00:01:00Z"}"#)
            )
            .status,
        200
    );
    let unchanged = call("GET", peek, "");
    assert_eq!(
        element(&unchanged.text(), "MessageText"),
        "a".repeat(MESSAGE_LIMIT),
        "a refused update leaves the stored message unchanged"
    );

    assert_eq!(
        call("PUT", &update, &message_body('b', MESSAGE_LIMIT)).status,
        204,
        "an update at the limit with the unchanged receipt succeeds"
    );
    assert_eq!(
        element(&call("GET", peek, "").text(), "MessageText"),
        "b".repeat(MESSAGE_LIMIT)
    );
}
fn element<'a>(xml: &'a str, name: &str) -> &'a str {
    // Azure writes a list without items as one empty element.
    if xml.contains(&format!("<{name} />")) {
        return "";
    }
    xml.split_once(&format!("<{name}>"))
        .and_then(|(_, tail)| tail.split_once(&format!("</{name}>")))
        .expect("an element in the response")
        .0
}

#[test]
fn a_queue_request_without_an_authorization_header_is_refused() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let queue = "/fixtureaccount/work-ready";
    let metadata = "/fixtureaccount/work-ready?comp=metadata";
    let messages = "/fixtureaccount/work-ready/messages";
    assert_eq!(request(&server, &key, "PUT", queue, "").status, 201);
    for (method, path) in [
        ("GET", "/fixtureaccount?comp=list"),
        ("PUT", "/fixtureaccount/other"),
        ("DELETE", queue),
        ("GET", metadata),
        ("PUT", metadata),
        ("POST", messages),
        ("GET", messages),
        ("DELETE", messages),
    ] {
        let headers = [("x-ms-date", DATE), ("x-ms-version", VERSION)];
        let answer = send(server.port("queue"), method, path, &headers, b"");
        // Azure's recorded refusal, with where a caller signs in to the tenant of the account's
        // creator.
        let message = "Server failed to authenticate the request. Please refer to the information in the www-authenticate header.";
        assert_refused(&answer, 401, "NoAuthenticationInformation", message);
        assert_eq!(
            answer.header("www-authenticate"),
            Some(
                format!(
                    "Bearer authorization_uri=http://localhost:{}/{TENANT}/oauth2/authorize \
                     resource_id=https://storage.azure.com",
                    server.port("authority")
                )
                .as_str()
            )
        );
    }
    // An account that doesn't exist has no tenant to sign in to.
    let headers = [("x-ms-date", DATE), ("x-ms-version", VERSION)];
    let unknown = send(
        server.port("queue"),
        "GET",
        "/missing?comp=list",
        &headers,
        b"",
    );
    let message = "Server failed to authenticate the request. Sign it with Shared Key, the only authorization that Azure Double accepts for Storage.";
    assert_refused(&unknown, 401, "NoAuthenticationInformation", message);
    assert_eq!(unknown.header("www-authenticate"), None);
    assert_eq!(request(&server, &key, "GET", metadata, "").status, 200);
}

/// The body of an answer that came in one chunk.
fn chunked(answer: &Answer) -> String {
    let text = String::from_utf8_lossy(&answer.body);
    let (_, rest) = text.split_once("\r\n").expect("a chunk's size");
    rest.strip_suffix("\r\n0\r\n\r\n")
        .expect("the last chunk")
        .to_owned()
}

/// Each answer has the headers and the body that Azure's answer has in
/// `tests/acceptance/storage/azure-exchanges.json`, which the acceptance suite compares in full.
/// This test pins the parts that the suite's patterns replace or its client doesn't send.
#[test]
fn queue_answers_have_the_form_of_azures_recorded_answers() {
    const SERVER: Option<&str> = Some("Windows-Azure-Queue/1.0 Microsoft-HTTPAPI/2.0");
    const START: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>";
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call = |method: &str, path: &str, body: &str| request(&server, &key, method, path, body);
    let messages = "/fixtureaccount/form/messages";

    let created = call("PUT", "/fixtureaccount/form", "");
    assert_eq!(created.status, 201);
    assert_eq!(created.header("server"), SERVER);
    assert_eq!(created.header("cache-control"), None);

    // A list starts with a byte order mark, names the account's address, and comes in chunks.
    let list = call("GET", "/fixtureaccount?comp=list", "");
    assert_eq!(list.header("server"), SERVER);
    assert_eq!(list.header("cache-control"), Some("no-cache"));
    assert_eq!(list.header("transfer-encoding"), Some("chunked"));
    assert_eq!(list.header("content-length"), None);
    assert_eq!(
        chunked(&list),
        format!(
            "{START}<EnumerationResults ServiceEndpoint=\"http://127.0.0.1:{}/fixtureaccount/\">\
             <Queues><Queue><Name>form</Name></Queue></Queues><NextMarker /></EnumerationResults>",
            server.port("queue")
        )
    );
    let none = call("GET", "/fixtureaccount?comp=list&prefix=other", "");
    assert!(
        chunked(&none)
            .ends_with("<Prefix>other</Prefix><Queues /><NextMarker /></EnumerationResults>")
    );

    // A queue without messages answers one empty element.
    let empty = call("GET", messages, "");
    assert_eq!(empty.header("cache-control"), Some("no-cache"));
    assert_eq!(chunked(&empty), format!("{START}<QueueMessagesList />"));

    // A message's text keeps its quotation marks and apostrophes, and an empty text is one
    // empty element.
    for (sent, read) in [
        (
            "&lt;it&apos;s &quot;here&quot;&gt;",
            "<MessageText>&lt;it's \"here\"&gt;</MessageText>",
        ),
        ("", "<MessageText />"),
    ] {
        let body = format!("<QueueMessage><MessageText>{sent}</MessageText></QueueMessage>");
        let put = call("POST", messages, &body);
        assert_eq!(put.status, 201, "{}", put.text());
        assert!(chunked(&put).starts_with(START));
        let received = call("GET", messages, "");
        let text = chunked(&received);
        assert!(
            text.starts_with(&format!(
                "{START}<QueueMessagesList><QueueMessage><MessageId>"
            )) && text.ends_with(&format!(
                "<DequeueCount>1</DequeueCount>{read}</QueueMessage></QueueMessagesList>"
            )),
            "{text}"
        );
    }

    // An error ends with the request's ID and the service's time.
    let missing = call("GET", "/fixtureaccount/other?comp=metadata", "");
    assert_eq!(missing.header("server"), SERVER);
    assert_eq!(missing.header("cache-control"), None);
    let id = missing.header("x-ms-request-id").expect("a request ID");
    let text = String::from_utf8_lossy(&missing.body).into_owned();
    assert!(
        text.starts_with(&format!(
            "{START}<Error><Code>QueueNotFound</Code>\
             <Message>The specified queue does not exist.\nRequestId:{id}\nTime:2026-01-01T00:0"
        )) && text.ends_with("Z</Message></Error>"),
        "{text}"
    );
}

/// A refused signature gets Azure's recorded answer: no service version, no client request ID,
/// and the signature and the string that the listener signed. A signature for an account that
/// doesn't exist is refused for the account.
#[test]
fn a_refused_queue_signature_has_the_form_of_azures_recorded_refusal() {
    let server = start();
    create_account(&server, ACCOUNT);
    let wrong = hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    let message = "Server failed to authenticate the request. Make sure the value of Authorization header is formed correctly including the signature.";

    let refused = request(&server, &wrong, "GET", "/fixtureaccount?comp=list", "");
    assert_refused(&refused, 403, "AuthenticationFailed", message);
    assert_eq!(refused.header("server"), Some("Microsoft-HTTPAPI/2.0"));
    assert_eq!(refused.header("x-ms-version"), None, "{}", refused.head);
    let text = refused.text();
    for part in [
        "</Message><AuthenticationErrorDetail>The MAC signature found in the HTTP request '",
        "' is not the same as any computed signature. Server used following string to sign: \
         'GET\n\n\n\n\n\n\n\n\n\n\n\nx-ms-date:Thu, 01 Jan 2026 00:00:00 GMT\n\
         x-ms-version:2026-10-06\n/fixtureaccount/fixtureaccount\ncomp:list'.\
         </AuthenticationErrorDetail></Error>",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }

    // A receipt isn't one of the secrets that the refusal redacts.
    let path = "/fixtureaccount/work/messages/1?popreceipt=c3ludGhldGlj";
    let shown = request(&server, &wrong, "DELETE", path, "");
    assert_refused(&shown, 403, "AuthenticationFailed", message);
    let text = shown.text();
    let end = "\npopreceipt:c3ludGhldGlj'.</AuthenticationErrorDetail></Error>";
    assert!(text.contains(end), "{text}");

    let claimed = request_as(
        &server,
        ("invalid", &wrong),
        "GET",
        "/fixtureaccount?comp=list",
        "",
    );
    assert_refused(&claimed, 403, "AuthenticationFailed", message);
    assert_eq!(claimed.header("server"), Some("Microsoft-HTTPAPI/2.0"));
    assert!(
        claimed.text().ends_with(
            "</Message><AuthenticationErrorDetail>Cannot find the claimed account when trying to \
             GetProperties for the account invalid.</AuthenticationErrorDetail></Error>"
        ),
        "{}",
        claimed.text()
    );
}

#[test]
fn queue_requests_need_a_created_account_and_its_key() {
    let server = start();
    let wrong = hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    let unknown = request(&server, &wrong, "PUT", "/fixtureaccount/work-ready", "");
    assert_eq!(unknown.status, 403);
    assert!(unknown.text().contains("AuthenticationFailed"));

    let arm = Arm::new(&server);
    let keys = arm.create_account(ACCOUNT);
    // Created before the clock moves past the lifetime of the Resource Manager token.
    let second = arm.create_account("secondaccount");
    let refused = request(&server, &wrong, "PUT", "/fixtureaccount/work-ready", "");
    assert_eq!(refused.status, 403);
    assert!(refused.text().contains("AuthenticationFailed"));
    let first = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    assert_eq!(
        request(&server, &first, "PUT", "/fixtureaccount/work-ready", "").status,
        201
    );
    assert_eq!(
        server
            .call(
                "PUT",
                "/api/management/time",
                None,
                Some(r#"{"instant":"2026-01-08T00:00:00Z"}"#)
            )
            .status,
        200
    );
    assert_eq!(
        request(
            &server,
            &first,
            "GET",
            "/fixtureaccount/work-ready?comp=metadata",
            ""
        )
        .status,
        200,
        "a request signed before the service clock moved a week still verifies"
    );

    let second = hmac::Key::new(hmac::HMAC_SHA256, &second[0]);
    assert_eq!(
        request_as(
            &server,
            ("secondaccount", &second),
            "GET",
            "/secondaccount/work-ready?comp=metadata",
            ""
        )
        .status,
        404,
        "each account has its own queues"
    );
    let unsupported = request(
        &server,
        &first,
        "GET",
        "/fixtureaccount/work-ready?comp=acl&popreceipt=synthetic-receipt-marker",
        "",
    );
    assert_eq!(unsupported.status, 501);
    let diagnostic = unsupported.text();
    assert!(
        diagnostic.contains("request GET /fixtureaccount/work-ready."),
        "{diagnostic}"
    );
    assert!(
        !diagnostic.contains("synthetic-receipt-marker"),
        "the diagnostic leaves out query values: {diagnostic}"
    );
}

#[test]
fn resource_manager_creates_an_account_once_and_keeps_its_keys() {
    let server = start();
    let arm = Arm::new(&server);
    let check = |name: &str| {
        let path = format!(
            "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Storage/checkNameAvailability?api-version={ARM_VERSION}"
        );
        let body = json!({"name": name, "type": "Microsoft.Storage/storageAccounts"});
        let (status, answer) = arm.send("POST", &path, &body);
        assert_eq!(status, 200, "{answer}");
        answer
    };
    assert_eq!(check(ACCOUNT)["nameAvailable"], true);
    assert_eq!(check("Not-Valid")["reason"], "AccountNameInvalid");

    let keys = arm.create_account(ACCOUNT);
    assert_eq!(check(ACCOUNT)["reason"], "AlreadyExists");

    let mut tagged = account_body();
    tagged["tags"] = json!({"stage": "test"});
    tagged["properties"] =
        json!({"encryption": {"keySource": "Microsoft.Storage", "services": {"blob": {}}}});
    let (status, updated) = arm.put(GROUP, ACCOUNT, &tagged);
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["tags"]["stage"], "test");
    let endpoint = updated["properties"]["primaryEndpoints"]["queue"]
        .as_str()
        .expect("a Queue endpoint");
    assert_eq!(
        endpoint,
        format!("http://localhost:{}/{ACCOUNT}/", server.port("queue"))
    );
    assert_eq!(
        arm.create_account(ACCOUNT),
        keys,
        "an update keeps the account's keys"
    );

    let (status, taken) = arm.put("other-group", ACCOUNT, &account_body());
    assert_eq!(status, 409, "{taken}");
    assert_eq!(taken["error"]["code"], "StorageAccountAlreadyTaken");
    let (status, elsewhere) = arm.list_keys("other-group", ACCOUNT);
    assert_eq!(status, 404, "{elsewhere}");
    let mut moved = account_body();
    moved["location"] = json!("eastus");
    let (status, moved) = arm.put(GROUP, ACCOUNT, &moved);
    assert_eq!(status, 409, "{moved}");

    let (status, kept) = arm.send(
        "DELETE",
        &format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}?api-version=2024-11-01"),
        &Value::Null,
    );
    assert_eq!(status, 501, "a group that holds an account stays: {kept}");
}

#[test]
fn resource_manager_refuses_what_an_account_cant_honor() {
    let server = start();
    let arm = Arm::new(&server);
    assert_arm_refused(
        &arm.put(GROUP, "Not-Valid", &account_body()),
        400,
        "AccountNameInvalid",
        "'Not-Valid' isn't a storage account name. Use 3 to 24 lowercase letters and digits, such as contosoqueues.",
    );
    let strings = "A storage account needs the strings location, kind and sku.name.";
    let tags = "The tags must be an object of string values.";
    for (field, value, message) in [
        ("location", json!(7), strings),
        ("kind", Value::Null, strings),
        ("sku", json!("Standard_LRS"), strings),
        ("location", json!(""), "The location is empty."),
        ("properties", json!([]), "The properties must be an object."),
        ("tags", json!("team"), tags),
        ("tags", json!({"team": {}}), tags),
    ] {
        let mut body = account_body();
        body[field] = value;
        let answer = arm.put(GROUP, ACCOUNT, &body);
        assert_arm_refused(&answer, 400, "InvalidRequestContent", message);
    }
    for body in [Value::Null, json!([account_body()])] {
        let answer = arm.put(GROUP, ACCOUNT, &body);
        let message = "The request body must be a JSON storage account.";
        assert_arm_refused(&answer, 400, "InvalidRequestContent", message);
    }
    for (field, value, named) in [
        ("kind", json!("BlobStorage"), "the kind BlobStorage"),
        ("sku", json!({"name": "Premium_LRS"}), "the SKU Premium_LRS"),
        (
            "identity",
            json!({"type": "SystemAssigned"}),
            "the property identity",
        ),
        (
            "properties",
            json!({"supportsHttpsTrafficOnly": true}),
            "the property properties.supportsHttpsTrafficOnly",
        ),
    ] {
        let mut body = account_body();
        body[field] = value;
        let (status, refused) = arm.put(GROUP, ACCOUNT, &body);
        assert_eq!(status, 501, "{field}: {refused}");
        assert_eq!(refused["error"]["code"], "NotImplemented");
        let message = refused["error"]["message"].as_str().expect("a message");
        assert!(message.contains(named), "{field}: {message}");
    }
    let (status, missing) = arm.list_keys(GROUP, ACCOUNT);
    assert_eq!(status, 404, "a refused create leaves no account: {missing}");
    let (status, absent) = arm.put("absent-group", ACCOUNT, &account_body());
    assert_eq!(status, 404, "{absent}");
    assert_eq!(absent["error"]["code"], "ResourceGroupNotFound");
    let (status, old) = arm.send(
        "PUT",
        &format!("{}?api-version=2023-01-01", account_path(GROUP, ACCOUNT)),
        &account_body(),
    );
    assert_eq!(status, 400, "{old}");
    assert_eq!(old["error"]["code"], "UnsupportedApiVersion");
    let anonymous = post(
        server.endpoint("resourceManager"),
        "PUT",
        &format!("{}?api-version={ARM_VERSION}", account_path(GROUP, ACCOUNT)),
        &account_body().to_string(),
        &[],
    );
    assert_eq!(anonymous.status, 401, "{}", anonymous.body);
}

#[test]
fn a_name_check_needs_a_name_and_the_storage_account_type() {
    let server = start();
    let arm = Arm::new(&server);
    let path = format!(
        "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Storage/checkNameAvailability?api-version={ARM_VERSION}"
    );
    let kind = "Microsoft.Storage/storageAccounts";
    for body in [
        Value::Null,
        json!([]),
        json!({"name": ACCOUNT}),
        json!({"type": kind}),
        json!({"name": 7, "type": kind}),
    ] {
        let answer = arm.send("POST", &path, &body);
        let message = "Send a JSON object with the strings name and type.";
        assert_arm_refused(&answer, 400, "InvalidRequestContent", message);
    }
    let vault = json!({"name": ACCOUNT, "type": "Microsoft.KeyVault/vaults"});
    assert_arm_refused(
        &arm.send("POST", &path, &vault),
        400,
        "InvalidRequestContent",
        "The type must be Microsoft.Storage/storageAccounts.",
    );
    let lowercase = json!({"name": ACCOUNT, "type": kind.to_lowercase()});
    let (status, available) = arm.send("POST", &path, &lowercase);
    assert_eq!((status, available), (200, json!({"nameAvailable": true})));
}

#[test]
fn query_parameters_are_checked_and_unsupported_requests_are_not_implemented() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call =
        |method: &str, path: &str, body: &str| request(&server, &signing_key, method, path, body);
    let messages = "/fixtureaccount/work-ready/messages";
    let text = "<QueueMessage><MessageText>ready</MessageText></QueueMessage>";
    let created = call("PUT", "/fixtureaccount/work-ready?timeout=30", "");
    assert_eq!(created.status, 201, "{}", created.text());
    assert!(created.header("x-ms-request-id").is_some());

    for (method, query, code) in [
        ("GET", "numofmessages=0", "OutOfRangeQueryParameterValue"),
        ("POST", "messagettl=soon", "InvalidQueryParameterValue"),
        ("GET", "numofmessages=33", "OutOfRangeQueryParameterValue"),
        ("GET", "numofmessages=many", "InvalidQueryParameterValue"),
        (
            "GET",
            "visibilitytimeout=691200",
            "OutOfRangeQueryParameterValue",
        ),
        (
            "POST",
            "visibilitytimeout=-1",
            "OutOfRangeQueryParameterValue",
        ),
        ("POST", "messagettl=0", "OutOfRangeQueryParameterValue"),
    ] {
        let body = if method == "POST" { text } else { "" };
        let refused = call(method, &format!("{messages}?{query}"), body);
        assert_error(&refused, 400, code);
    }
    let sent = call("POST", messages, text);
    assert_eq!(sent.status, 201, "{}", sent.text());
    let document = sent.text();
    let id = element(&document, "MessageId");
    let receipt = element(&document, "PopReceipt");
    let update = format!("{messages}/{id}?popreceipt={receipt}&visibilitytimeout=691200");
    let update = call("PUT", &update, "");
    assert_error(&update, 400, "OutOfRangeQueryParameterValue");
    for timeout in ["0", "soon"] {
        let refused = call("GET", &format!("{messages}?timeout={timeout}"), "");
        assert_error(&refused, 501, "NotImplemented");
    }
    for (method, path) in [
        (
            "GET",
            "/fixtureaccount/work-ready/messages?sv=x&sig=fixture",
        ),
        (
            "POST",
            "/fixtureaccount?restype=service&comp=userdelegationkey",
        ),
        ("POST", "/fixtureaccount/?comp=batch"),
    ] {
        let answer = send(server.port("queue"), method, path, &[], b"");
        assert_error(&answer, 501, "NotImplemented");
    }
}

/// Checks a refusal's status, code, and message.
#[track_caller]
fn assert_refused(answer: &Answer, status: u16, code: &str, message: &str) {
    assert_error(answer, status, code);
    // Azure ends the message with the request's ID and the service's time.
    let text = answer.text();
    let mut lines = element(&text, "Message").lines();
    assert_eq!(lines.next(), Some(message));
    let id = answer.header("x-ms-request-id").expect("a request ID");
    assert_eq!(lines.next(), Some(format!("RequestId:{id}").as_str()));
    assert!(
        lines
            .next()
            .is_some_and(|line| line.starts_with("Time:2026-")),
        "{text}"
    );
}

#[track_caller]
fn assert_invalid(answer: &Answer) {
    let message = "The Queue Storage request contains invalid input.";
    assert_refused(answer, 400, "InvalidInput", message);
}

/// Creating a queue again succeeds only with the metadata it has.
#[test]
fn a_queue_is_created_again_only_with_its_own_metadata() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let queue = "/fixtureaccount/work-ready";
    let metadata = "/fixtureaccount/work-ready?comp=metadata";
    let put = |path: &str, headers: &[(&str, &str)]| {
        request_with(&server, VERSION, (ACCOUNT, &key), "PUT", path, headers, "")
    };
    let owner = || {
        let properties = request(&server, &key, "GET", metadata, "");
        assert_eq!(properties.status, 200, "{}", properties.text());
        properties.header("x-ms-meta-owner").map(str::to_owned)
    };
    let team = [("x-ms-meta-owner", "team")];
    let other = [("x-ms-meta-owner", "other")];
    assert_eq!(put(queue, &team).status, 201);
    assert_eq!(put(queue, &team).status, 204);
    for different in [&other[..], &[]] {
        let refused = put(queue, different);
        let message = "The queue already exists.";
        assert_refused(&refused, 409, "QueueAlreadyExists", message);
        assert_eq!(owner().as_deref(), Some("team"));
    }

    assert_eq!(put(metadata, &other).status, 204);
    assert_eq!(owner().as_deref(), Some("other"));
    assert_eq!(put(queue, &other).status, 204);
    // Metadata that is set replaces all that the queue had.
    assert_eq!(put(metadata, &[("x-ms-meta-stage", "test")]).status, 204);
    assert_eq!(owner(), None);
    assert_eq!(put(metadata, &other).status, 204);

    // A metadata name must be an identifier.
    let malformed = [("x-ms-meta-1owner", "team")];
    assert_invalid(&put(metadata, &malformed));
    assert_eq!(owner().as_deref(), Some("other"));
    assert_invalid(&put("/fixtureaccount/unready", &malformed));
    let list = request(&server, &key, "GET", "/fixtureaccount?comp=list", "").text();
    assert_eq!(
        element(&list, "Queues"),
        "<Queue><Name>work-ready</Name></Queue>"
    );
}

/// Every operation but creation says that a queue that was never created doesn't exist.
#[test]
fn an_operation_on_a_missing_queue_is_refused() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let text = message_body('a', 1);
    for (method, path, body) in [
        ("DELETE", "", ""),
        ("GET", "?comp=metadata", ""),
        ("PUT", "?comp=metadata", ""),
        ("POST", "/messages", text.as_str()),
        ("GET", "/messages", ""),
        ("GET", "/messages?peekonly=true", ""),
        ("DELETE", "/messages", ""),
        ("PUT", "/messages/1?popreceipt=1&visibilitytimeout=0", ""),
        ("DELETE", "/messages/1?popreceipt=1", ""),
    ] {
        let path = format!("/fixtureaccount/work-ready{path}");
        let refused = request(&server, &key, method, &path, body);
        let message = "The specified queue does not exist.";
        assert_refused(&refused, 404, "QueueNotFound", message);
    }
}

#[test]
fn a_queue_name_that_breaks_the_naming_rules_is_refused() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let long = "a".repeat(64);
    let put = |name: &str| request(&server, &key, "PUT", &format!("/fixtureaccount/{name}"), "");
    // Azure's recorded answer for a name of two characters.
    for name in ["ab", &long] {
        let message = "The specified resource name length is not within the permissible limits.";
        assert_refused(&put(name), 400, "OutOfRangeInput", message);
    }
    for name in ["Work", "work--ready", "-work", "work-", "work_ready"] {
        // Azure spells it this way.
        let message = "The specifed resource name contains invalid characters.";
        assert_refused(&put(name), 400, "InvalidResourceName", message);
    }
    let list = request(&server, &key, "GET", "/fixtureaccount?comp=list", "").text();
    assert_eq!(element(&list, "Queues"), "");
}

/// A request that can't be read, or asks for times that can't hold, changes no message.
#[test]
fn invalid_queue_input_is_refused() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call = |method: &str, path: &str, body: &str| request(&server, &key, method, path, body);
    let messages = "/fixtureaccount/work-ready/messages";
    assert_eq!(call("PUT", "/fixtureaccount/work-ready", "").status, 201);
    for body in [
        "",
        "<QueueMessage>",
        "<Message><MessageText>a</MessageText></Message>",
        "<QueueMessage></QueueMessage>",
        "<QueueMessage><MessageText><b>a</b></MessageText></QueueMessage>",
    ] {
        assert_invalid(&call("POST", messages, body));
    }
    let text = message_body('a', 1);
    // A message can't stay hidden until it expires. Azure names the parameter and the reason.
    let hidden = call(
        "POST",
        &format!("{messages}?messagettl=60&visibilitytimeout=60"),
        &text,
    );
    let invalid_value =
        "Value for one of the query parameters specified in the request URI is invalid.";
    assert_refused(&hidden, 400, "InvalidQueryParameterValue", invalid_value);
    assert!(
        hidden.text().ends_with(
            "</Message><QueryParameterName>visibilitytimeout</QueryParameterName>\
             <QueryParameterValue>60</QueryParameterValue>\
             <Reason>messagettl must be greater than visibilitytimeout</Reason></Error>"
        ),
        "{}",
        hidden.text()
    );
    // The service clock starts in 2026, so this ends after the last date HTTP can write.
    assert_invalid(&call(
        "POST",
        &format!("{messages}?messagettl=253402300799"),
        &text,
    ));
    let peek = format!("{messages}?peekonly=true");
    let kept = call("GET", &peek, "").text();
    assert_eq!(element(&kept, "QueueMessagesList"), "");
    // A peek doesn't show hidden messages, but the count includes them.
    let properties = call("GET", "/fixtureaccount/work-ready?comp=metadata", "");
    let count = properties.header("x-ms-approximate-messages-count");
    assert_eq!(count, Some("0"));

    let sent = call("POST", &format!("{messages}?messagettl=60"), &text);
    assert_eq!(sent.status, 201, "{}", sent.text());
    let document = sent.text();
    let message = format!("{messages}/{}", element(&document, "MessageId"));
    let receipt = element(&document, "PopReceipt");
    for query in ["numofmessages", "numofmessages=1&numofmessages=2"] {
        assert_invalid(&call("GET", &format!("{messages}?{query}"), ""));
    }
    assert_invalid(&call("DELETE", &message, ""));
    assert_invalid(&call("PUT", &format!("{message}?visibilitytimeout=0"), ""));
    let update = format!("{message}?popreceipt={receipt}&visibilitytimeout");
    assert_invalid(&call("PUT", &format!("{update}=60"), &message_body('b', 1)));
    assert_invalid(&call("PUT", &format!("{update}=0"), "<QueueMessage>"));
    let refused = call("GET", &format!("{peek}&numofmessages=0"), "");
    let outside = "One of the query parameters specified in the request URI is outside the permissible range.";
    assert_refused(&refused, 400, "OutOfRangeQueryParameterValue", outside);
    assert!(
        refused.text().ends_with(
            "</Message><QueryParameterName>numofmessages</QueryParameterName>\
             <QueryParameterValue>0</QueryParameterValue><MinimumAllowed>1</MinimumAllowed>\
             <MaximumAllowed>32</MaximumAllowed></Error>"
        ),
        "{}",
        refused.text()
    );
    // A receipt that isn't Base64 text is refused before it is compared.
    let malformed = call("DELETE", &format!("{message}?popreceipt=invalid"), "");
    assert_refused(&malformed, 400, "InvalidQueryParameterValue", invalid_value);
    assert!(
        malformed.text().ends_with(
            "</Message><QueryParameterName>popreceipt</QueryParameterName>\
             <QueryParameterValue>invalid</QueryParameterValue>\
             <Reason>Invalid pop receipt format</Reason></Error>"
        ),
        "{}",
        malformed.text()
    );
    let update = format!("{message}?popreceipt=invalid&visibilitytimeout=0");
    assert_refused(
        &call("PUT", &update, ""),
        400,
        "InvalidQueryParameterValue",
        invalid_value,
    );

    let unchanged = call("GET", &peek, "").text();
    assert_eq!(element(&unchanged, "MessageText"), "a");
    let removed = call("DELETE", &format!("{message}?popreceipt={receipt}"), "");
    assert_eq!(removed.status, 204, "{}", removed.text());
}

/// A receipt that is Base64 text of any length, and that the service didn't give, doesn't match.
#[test]
fn a_receipt_the_service_did_not_give_matches_no_message() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let call = |method: &str, path: &str, body: &str| request(&server, &key, method, path, body);
    let messages = "/fixtureaccount/work-ready/messages";
    assert_eq!(call("PUT", "/fixtureaccount/work-ready", "").status, 201);
    let sent = call("POST", messages, &message_body('a', 1)).text();
    let missing = "The specified message does not exist.";
    for length in [4, 28, 32, 36] {
        let path = format!(
            "{messages}/{}?popreceipt={}",
            element(&sent, "MessageId"),
            "B".repeat(length)
        );
        let update = call("PUT", &format!("{path}&visibilitytimeout=0"), "");
        assert_refused(&update, 404, "MessageNotFound", missing);
        let delete = call("DELETE", &path, "");
        assert_refused(&delete, 404, "MessageNotFound", missing);
    }
    let kept = call("GET", &format!("{messages}?peekonly=true"), "").text();
    assert_eq!(element(&kept, "MessageText"), "a");
}

#[test]
fn management_deletes_a_queue_only_if_its_messages_have_not_changed() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let root = "/api/management/storage/accounts";
    let get = |path: &str| {
        let answer = server.call("GET", path, None, None);
        assert_eq!(answer.status, 200, "{}", answer.text());
        serde_json::from_slice::<Value>(&answer.body).expect("management JSON")
    };
    let account = get(root)[0]["etag"]
        .as_str()
        .expect("account version")
        .replace('"', "");
    let body = json!({"accountVersion": account}).to_string();
    let path = format!("{root}/{ACCOUNT}/queues");
    let list = || get(&format!("{path}?accountVersion={account}"));
    let item = format!("{path}/work-ready");
    let create = || server.call("PUT", &item, None, Some(&body));
    assert_eq!(create().status, 200);
    assert_eq!(create().status, 409);
    let first = list();
    assert_eq!(first[0]["queue"], "work-ready");
    assert_eq!(first[0]["messages"], 0);
    let sent = request(
        &server,
        &key,
        "POST",
        "/fixtureaccount/work-ready/messages",
        "<QueueMessage><MessageText>Review</MessageText></QueueMessage>",
    );
    assert_eq!(sent.status, 201, "{}", sent.text());
    let delete = |etag| server.call("DELETE", &item, etag, Some(&body)).status;
    assert_eq!(delete(first[0]["etag"].as_str()), 412);
    let current = list();
    assert_eq!(current[0]["messages"], 1);
    assert_eq!(delete(current[0]["etag"].as_str()), 204);
    assert_eq!(list(), json!([]));
    let queue = "/fixtureaccount/work-ready?comp=metadata";
    assert_eq!(request(&server, &key, "GET", queue, "").status, 404);
}

#[test]
fn management_peeks_without_hiding_messages_and_removes_only_the_seen_front() {
    let server = start();
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let send = |method, path, body| request(&server, &key, method, path, body);
    assert_eq!(send("PUT", "/fixtureaccount/work", "").status, 201);
    let root = "/api/management/storage/accounts";
    let get = |path: &str| {
        let answer = server.call("GET", path, None, None);
        assert_eq!(answer.status, 200, "{}", answer.text());
        serde_json::from_slice::<Value>(&answer.body).expect("management JSON")
    };
    let account = get(root)[0]["etag"]
        .as_str()
        .expect("account version")
        .replace('"', "");
    let path = format!("{root}/{ACCOUNT}/queues/work/messages");
    let list = || get(&format!("{path}?accountVersion={account}"));
    let first = list();
    assert_eq!(first["messages"], json!([]));
    let text = "Review & approve <order>";
    let body = json!({"accountVersion": account, "text": text}).to_string();
    let add = || server.call("PUT", &path, first["etag"].as_str(), Some(&body));
    assert_eq!(add().status, 200);
    assert_eq!(add().status, 412);
    let listed = list();
    assert_eq!(listed["messages"][0]["text"], text);
    let messages = "/fixtureaccount/work/messages";
    let peek = send("GET", "/fixtureaccount/work/messages?peekonly=true", "");
    assert!(peek.text().contains("Review &amp; approve &lt;order&gt;"));
    let body = json!({"accountVersion": account, "id": listed["messages"][0]["id"]}).to_string();
    let remove = || {
        server.call(
            "DELETE",
            &format!("{path}/front"),
            listed["etag"].as_str(),
            Some(&body),
        )
    };
    assert_eq!(remove().status, 204);
    assert_eq!(list()["messages"], json!([]));
    let message = "<QueueMessage><MessageText>Later</MessageText></QueueMessage>";
    assert_eq!(send("POST", messages, message).status, 201);
    assert_eq!(remove().status, 412);
    let received = send("GET", messages, "");
    assert!(received.text().contains("Later"));
    let hidden = list();
    assert_eq!(hidden["messages"], json!([]));
    assert_eq!(hidden["count"], 1);
    let body = json!({"accountVersion": account}).to_string();
    let cleared = server.call("DELETE", &path, hidden["etag"].as_str(), Some(&body));
    assert_eq!(cleared.status, 204);
    assert_eq!(list()["count"], 0);
}
