//! Public HTTP tests for vaults created through the local Resource Manager: each vault gets its own
//! local endpoint in `properties.vaultUri`, that endpoint serves the vault's secrets, and it stops
//! serving them when the vault is deleted. Tokens come from the product's own authority.
//!
//! The Resource Manager requests follow `Vaults_CreateOrUpdate`, `Vaults_Get` and `Vaults_Delete`
//! of `Microsoft.KeyVault` at api-version 2026-05-15
//! (<https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults>).

use crate::support::instance;
use std::ffi::OsStr;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use instance::Instance;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-11111111111a";
const OTHER_TENANT: &str = "99999999-9999-4999-8999-999999999999";
const SUBSCRIPTION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
/// A second subscription of the tenant, which a test removes through Directory.
const REMOVED_SUBSCRIPTION: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const PRINCIPAL: &str = "3333cccc-3333-4333-8333-33333333cccc";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const RESOURCE_MANAGER_APPLICATION: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
/// The public cloud's Resource Manager audience, which every Resource Manager route accepts.
const RESOURCE_MANAGER_AUDIENCE: &str = "https://management.azure.com/";
const API_VERSION: &str = "2026-05-15";
const SECRET: &str = "synthetic-client-secret";

struct Server {
    instance: Instance,
    /// The Key Vault listener's `host:port`.
    vaults: String,
    /// The Key Vault listener's port.
    port: u16,
    /// The Resource Manager listener's `host:port`.
    resource_manager: String,
    arm_token: String,
    vault_token: String,
}

impl Server {
    fn start() -> Self {
        Self::launch(&["--key-vault-port", "0"], None)
    }

    /// Starts the Key Vault listener at the HTTPS origin `origin`, with an empty state directory
    /// named for `test` whose installation root issues the listener's certificate.
    fn start_at(origin: &str, test: &str) -> Self {
        Self::launch(&["--key-vault-origin", origin], Some(&state_home(test)))
    }

    fn launch(key_vault: &[&str], state: Option<&Path>) -> Self {
        let extra = [&["--devops-port", "0"], key_vault].concat();
        let variables: Vec<(&str, &OsStr)> = state
            .iter()
            .map(|state| ("XDG_STATE_HOME", state.as_os_str()))
            .collect();
        let instance = Instance::start_with(BIN, &extra, &variables);
        let ready = instance.ready.clone();
        let address = |name: &str| {
            ready["endpoints"][name]
                .as_str()
                .unwrap_or_else(|| panic!("{name} endpoint"))
                .split_once("://")
                .expect("an origin")
                .1
                .trim_end_matches('/')
                .to_owned()
        };
        let portal = address("portal");
        let authority = address("authority");
        let vaults = address("keyVault");
        let port = vaults
            .rsplit_once(':')
            .expect("a port")
            .1
            .parse()
            .expect("numeric port");
        import(&portal);
        let server = Self {
            instance,
            port,
            resource_manager: address("resourceManager"),
            arm_token: token(&authority, RESOURCE_MANAGER_AUDIENCE),
            vault_token: token(&authority, VAULT_APPLICATION),
            vaults,
        };
        for group in ["sample-group", "pinned-group"] {
            server.create_group(group);
        }
        server
    }

    /// Creates resource group `group` in the subscription, where the tests create their vaults.
    fn create_group(&self, group: &str) {
        let (status, _, body) = exchange(
            &self.resource_manager,
            &self.resource_manager,
            "PUT",
            &format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{group}?api-version=2024-11-01"),
            &json!({"location": "westus"}),
            Some(&self.arm_token),
        );
        assert_eq!(status, 201, "{body}");
    }

    /// Reads the management path `path`, which answers 200, and returns its JSON.
    fn management(&self, path: &str) -> Value {
        let answer = self.instance.call("GET", path, None, None);
        assert_eq!(answer.status, 200, "{path}: {}", answer.text());
        answer.json()
    }

    /// The number of vaults `service list` counts under Key Vault's resource type.
    fn vault_count(&self) -> u64 {
        let services = self.management("/api/management/services");
        let types = services
            .as_array()
            .expect("a list")
            .iter()
            .find(|service| service["name"] == "key-vault")
            .unwrap_or_else(|| panic!("key-vault is listed: {services}"))["resourceTypes"]
            .clone();
        assert_eq!(types[0]["type"], "Microsoft.KeyVault/vaults", "{types}");
        types[0]["count"].as_u64().expect("a count")
    }

    fn vault_path(group: &str, name: &str) -> String {
        format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.KeyVault/vaults/{name}?api-version={API_VERSION}"
        )
    }

    fn arm(&self, method: &str, group: &str, name: &str, body: &Value) -> (u16, Value) {
        self.resource_manager_call(method, &Self::vault_path(group, name), body)
    }

    /// Sends a Resource Manager request for `path` with the Resource Manager token.
    fn resource_manager_call(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let (status, _, body) = exchange(
            &self.resource_manager,
            &self.resource_manager,
            method,
            path,
            body,
            Some(&self.arm_token),
        );
        (status, body)
    }

    /// The local name of vault `name`.
    fn host(&self, name: &str) -> String {
        format!("{name}.vault.azure-double.localhost:{}", self.port)
    }

    /// Sends a secrets request to vault `name` by its local name, on the Key Vault listener.
    fn secrets(
        &self,
        name: &str,
        method: &str,
        path: &str,
        body: &Value,
        token: Option<&str>,
    ) -> (u16, String, Value) {
        exchange(
            &self.vaults,
            &self.host(name),
            method,
            &format!("{path}?api-version=7.5"),
            body,
            token,
        )
    }
}

/// An empty state home for one test, openable only by its owner.
fn state_home(test: &str) -> PathBuf {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt as _;

    let state_home =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("key-vault-endpoint-{test}"));
    if state_home.exists() {
        fs::remove_dir_all(&state_home).expect("the old state is removable");
    }
    fs::create_dir_all(&state_home).expect("the state home is created");
    #[cfg(unix)]
    fs::set_permissions(&state_home, fs::Permissions::from_mode(0o700)).expect("mode 0700");
    state_home
}

fn properties(tenant: &str, policies: &Value) -> Value {
    json!({
        "location": "eastus",
        "properties": {
            "tenantId": tenant,
            "sku": {"family": "A", "name": "standard"},
            "enableRbacAuthorization": false,
            "accessPolicies": policies
        }
    })
}

fn all_secrets() -> Value {
    json!([{"tenantId": TENANT, "objectId": PRINCIPAL, "permissions": {"secrets": ["all"]}}])
}

/// Imports a tenant that owns one subscription, an application that holds a client secret, and
/// the Key Vault and Resource Manager service principals by their public application identifiers.
fn import(portal: &str) {
    let document = json!({
        "document": {
            "organization": {"id": TENANT, "displayName": "Synthetic Tenant"},
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "Synthetic Subscription"},
                {"subscriptionId": REMOVED_SUBSCRIPTION, "displayName": "Synthetic Subscription 2"}],
            "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION},
                {"id": "77777777-7777-4777-8777-777777777777", "appId": RESOURCE_MANAGER_APPLICATION,
                    "servicePrincipalNames": [RESOURCE_MANAGER_APPLICATION, RESOURCE_MANAGER_AUDIENCE]}]
        }
    });
    let (status, _, body) = exchange(
        portal,
        portal,
        "POST",
        "/api/management/tenants",
        &document,
        None,
    );
    assert_eq!(status, 200, "{body}");
}

/// Redeems the application's client secret at the product's authority for a token to `resource`.
fn token(authority: &str, resource: &str) -> String {
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={SECRET}&scope={resource}%2F.default"
    );
    let mut stream = TcpStream::connect(authority).expect("connect to the authority");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("bounded response read");
    write!(
        stream,
        "POST /{TENANT}/oauth2/v2.0/token HTTP/1.1\r\nHost: {authority}\r\n\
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

/// Sends one request to the listener at `address`, naming `host` in the `Host` header, and returns
/// the status, the raw headers and the JSON body (`null` when empty).
fn exchange(
    address: &str,
    host: &str,
    method: &str,
    path: &str,
    body: &Value,
    token: Option<&str>,
) -> (u16, String, Value) {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let mut stream = TcpStream::connect(address).expect("connect to the product");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("bounded response read");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{}Content-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        token.map_or_else(String::new, |token| format!(
            "Authorization: Bearer {token}\r\n"
        )),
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
    } else if !header_named(headers, "Content-Type")
        .iter()
        .any(|line| line.contains("json"))
    {
        Value::String(body.to_owned())
    } else {
        serde_json::from_str(body).unwrap_or_else(|error| {
            panic!("JSON response body: {error}\nheaders: {headers}\nbody: {body:?}")
        })
    };
    (status, headers.to_owned(), body)
}

/// Checks the document a create answers with, which names the vault's own local endpoint.
fn assert_created_vault(body: &Value, uri: &str) {
    assert_eq!(body["properties"]["vaultUri"], json!(uri), "{body}");
    assert_eq!(
        body["properties"]["provisioningState"], "Succeeded",
        "{body}"
    );
    assert_eq!(body["properties"]["tenantId"], TENANT, "{body}");
    assert_eq!(
        body["properties"]["enableRbacAuthorization"], false,
        "{body}"
    );
    assert_eq!(body["name"], "sample-vault", "{body}");
    assert_eq!(body["type"], "Microsoft.KeyVault/vaults", "{body}");
    assert_eq!(body["location"], "eastus", "{body}");
    assert_eq!(
        body["id"],
        format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/sample-vault"
        ),
        "{body}"
    );
}

/// An unauthenticated call to the vault's own name gets a challenge whose resource is
/// `vault.<suffix>`, the parent of every vault name, which a released client's challenge check
/// accepts.
fn assert_challenge_names_every_vault(server: &Server) {
    let (status, headers, _) = server.secrets(
        "sample-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        None,
    );
    assert_eq!(status, 401, "{headers}");
    let challenge = format!(
        "resource=\"http://vault.azure-double.localhost:{}\"",
        server.port
    );
    assert!(
        headers.to_ascii_lowercase().contains(&challenge),
        "{headers}"
    );
}

/// A new vault with a deleted vault's name starts empty.
fn assert_a_new_vault_with_the_name_starts_empty(server: &Server) {
    let token = Some(server.vault_token.as_str());
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "sample-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{body}");
    let (status, _, body) = server.secrets(
        "sample-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(status, 404, "{body}");
    assert_ne!(body["error"]["code"], "VaultNotFound", "{body}");
}

/// A request to vault `name`, which no vault has, answers 421 (Misdirected Request) before any
/// token check, naming the host it doesn't serve.
fn assert_misdirected(server: &Server, name: &str) {
    let (status, headers, body) = server.secrets(
        name,
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        Some(&server.vault_token),
    );
    assert_eq!(status, 421, "{headers}\n{body}");
    assert!(
        body.as_str().is_some_and(|text| text.starts_with(&format!(
            "Misdirected request: this listener doesn't serve {name}.vault.azure-double.localhost."
        ))),
        "{body}"
    );
    let (status, _, _) = server.secrets(name, "GET", "/secrets/sample-secret", &Value::Null, None);
    assert_eq!(
        status, 421,
        "no token is asked for a vault that isn't served"
    );
}

/// A vault created through the Resource Manager is a resource the management API lists by its
/// type, across resource groups, and counts under Key Vault in `service list`; a deleted vault
/// leaves both. The CLI prints what the API answers.
#[test]
fn a_created_vault_is_listed_by_type_and_counted_until_deleted() {
    let server = Server::start();
    for (group, name, location) in [
        ("sample-group", "sample-vault", "eastus"),
        ("pinned-group", "other-vault", "westus"),
    ] {
        let mut request = properties(TENANT, &all_secrets());
        request["location"] = json!(location);
        let (status, body) = server.arm("PUT", group, name, &request);
        assert_eq!(status, 201, "{body}");
    }

    let listed = server.management("/api/management/resources?type=microsoft.keyvault%2Fvaults");
    let expected = |group: &str, name: &str, location: &str| {
        json!({
            "id": format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.KeyVault/vaults/{name}"),
            "name": name,
            "type": "Microsoft.KeyVault/vaults",
            "location": location,
            "subscriptionId": SUBSCRIPTION,
            "resourceGroup": group,
        })
    };
    assert_eq!(
        listed,
        json!([
            expected("pinned-group", "other-vault", "westus"),
            expected("sample-group", "sample-vault", "eastus"),
        ])
    );
    assert_eq!(server.management("/api/management/resources"), listed);
    assert_eq!(
        server
            .instance
            .run_json(&["resource", "list", "--type", "Microsoft.KeyVault/vaults"]),
        listed
    );
    assert_eq!(server.vault_count(), 2);

    let (status, body) = server.arm("DELETE", "pinned-group", "other-vault", &Value::Null);
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        server.management("/api/management/resources?type=Microsoft.KeyVault%2Fvaults"),
        json!([expected("sample-group", "sample-vault", "eastus")])
    );
    assert_eq!(server.vault_count(), 1);
    assert_eq!(
        server.management("/api/management/resources?type=Microsoft.Storage%2FstorageAccounts"),
        json!([])
    );
}

/// `resource search` finds the services, the resource types and the resources whose name or ID holds
/// the query, in any letter case, grouped in that order. Each group lists at most `limit` matches,
/// and each match carries how many its group holds. The CLI prints what the API answers.
#[test]
fn a_search_finds_services_types_and_resources_by_name_or_id_in_any_case() {
    let server = Server::start();
    for (group, name) in [
        ("sample-group", "sample-vault"),
        ("pinned-group", "other-vault"),
    ] {
        let (status, body) = server.arm("PUT", group, name, &properties(TENANT, &all_secrets()));
        assert_eq!(status, 201, "{body}");
    }
    let service = json!({"kind": "service", "name": "Azure Key Vault", "id": "key-vault", "detail": "Security", "total": 1});
    let vault_type = json!({"kind": "resourceType", "name": "Microsoft.KeyVault/vaults", "id": "Microsoft.KeyVault/vaults", "detail": "Azure Key Vault", "total": 1});
    let vault = |group: &str, name: &str, total: u64| {
        json!({
            "kind": "resource",
            "name": name,
            "id": format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.KeyVault/vaults/{name}"),
            "detail": "Microsoft.KeyVault/vaults",
            "total": total,
        })
    };

    let found = server.management("/api/management/search?query=VAULT");

    assert_eq!(
        found,
        json!([
            service,
            vault_type,
            vault("pinned-group", "other-vault", 2),
            vault("sample-group", "sample-vault", 2),
        ])
    );
    assert_eq!(
        server
            .instance
            .run_json(&["resource", "search", "--query", "VAULT"]),
        found
    );
    // A resource group's name is part of each resource's ID, so it finds the resources in it, and
    // then the group itself.
    assert_eq!(
        server.management("/api/management/search?query=Pinned-Group"),
        json!([
            vault("pinned-group", "other-vault", 1),
            {
                "kind": "resourceGroup",
                "name": "pinned-group",
                "id": format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/pinned-group"),
                "detail": "Synthetic Subscription",
                "tenant": TENANT,
                "total": 1,
            },
        ])
    );
    assert_eq!(
        server.management("/api/management/search?query=vault&limit=1"),
        json!([service, vault_type, vault("pinned-group", "other-vault", 2)])
    );
    assert_eq!(
        server.management("/api/management/search?query=no-such-thing"),
        json!([])
    );
}

/// `resource search` ranks each group the way the portal ranks a search provider's results: a name
/// equal to the query first, then a name that starts with it, a name with a word that starts with
/// it, a name that holds it, and last a match only in the ID. Matches that rank the same keep
/// the order `resource list` gives them, and the CLI prints the same order.
#[test]
fn a_search_ranks_exact_names_first_then_prefixes_words_and_ids() {
    let server = Server::start();
    for name in [
        "a-vault",
        "b-myvault",
        "c-vault",
        "other",
        "vault",
        "vault-z",
    ] {
        let (status, body) = server.arm(
            "PUT",
            "sample-group",
            name,
            &properties(TENANT, &all_secrets()),
        );
        assert_eq!(status, 201, "{name}: {body}");
    }
    let names = |found: &Value| -> Vec<String> {
        found
            .as_array()
            .expect("a list")
            .iter()
            .filter(|found| found["kind"] == "resource")
            .map(|found| found["name"].as_str().expect("a name").to_owned())
            .collect()
    };

    let found = server.management("/api/management/search?query=vault&limit=8");

    assert_eq!(
        names(&found),
        [
            "vault",
            "vault-z",
            "a-vault",
            "c-vault",
            "b-myvault",
            "other"
        ]
    );
    assert_eq!(
        server
            .instance
            .run_json(&["resource", "search", "--query", "vault", "--limit", "8"]),
        found
    );
    assert_eq!(
        names(&server.management("/api/management/search?query=vault&limit=2")),
        ["vault", "vault-z"]
    );
}

/// Creates `removed-vault` in a resource group of the second subscription, with a secret, and
/// `kept-vault` in the first subscription, and returns the Resource Manager path of the first.
fn vaults_in_two_subscriptions(server: &Server) -> String {
    let (status, _, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "PUT",
        &format!(
            "/subscriptions/{REMOVED_SUBSCRIPTION}/resourcegroups/removed-group?api-version=2024-11-01"
        ),
        &json!({"location": "westus"}),
        Some(&server.arm_token),
    );
    assert_eq!(status, 201, "{body}");
    let removed_path = Server::vault_path("removed-group", "removed-vault")
        .replace(SUBSCRIPTION, REMOVED_SUBSCRIPTION);
    let (status, body) =
        server.resource_manager_call("PUT", &removed_path, &properties(TENANT, &all_secrets()));
    assert_eq!(status, 201, "{body}");
    let (status, _, body) = server.secrets(
        "removed-vault",
        "PUT",
        "/secrets/kept-secret",
        &json!({"value": "synthetic-value"}),
        Some(&server.vault_token),
    );
    assert_eq!(status, 200, "{body}");
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "kept-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{body}");
    assert_eq!(server.vault_count(), 2);
    removed_path
}

/// The inventory holds only `kept-vault`: `resource list`, filtered or not, lists it alone, and
/// `service list` counts one vault.
fn assert_only_kept_vault_listed(server: &Server) {
    let kept = json!([{
        "id": format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/kept-vault"),
        "name": "kept-vault",
        "type": "Microsoft.KeyVault/vaults",
        "location": "eastus",
        "subscriptionId": SUBSCRIPTION,
        "resourceGroup": "sample-group",
    }]);
    assert_eq!(
        server.management("/api/management/resources?type=Microsoft.KeyVault%2Fvaults"),
        kept
    );
    assert_eq!(server.management("/api/management/resources"), kept);
    assert_eq!(server.vault_count(), 1);
}

/// The inventory holds both vaults again: `resource list`, filtered or not, lists `kept-vault`
/// and the restored `removed-vault` in ID order, and `service list` counts two vaults.
fn assert_both_vaults_listed(server: &Server) {
    let ids = |path: &str| -> Vec<String> {
        server
            .management(path)
            .as_array()
            .expect("a list")
            .iter()
            .map(|resource| resource["id"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let both = [
        format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/kept-vault"
        ),
        format!(
            "/subscriptions/{REMOVED_SUBSCRIPTION}/resourceGroups/removed-group/providers/Microsoft.KeyVault/vaults/removed-vault"
        ),
    ];
    assert_eq!(
        ids("/api/management/resources?type=Microsoft.KeyVault%2Fvaults"),
        both
    );
    assert_eq!(ids("/api/management/resources"), both);
    assert_eq!(server.vault_count(), 2);
}

/// Sets the second subscription of the tenant to `state` through Directory, at the version
/// `version` when it replaces one, or creates it when `version` is `None`.
fn put_removed_subscription(server: &Server, state: &str, version: Option<&str>) {
    let subscription =
        format!("/api/management/tenants/{TENANT}/subscriptions/{REMOVED_SUBSCRIPTION}");
    let resource = json!({
        "subscriptionId": REMOVED_SUBSCRIPTION,
        "displayName": "Synthetic Subscription 2",
        "state": state,
    });
    let set = server.instance.call(
        "PUT",
        &subscription,
        version,
        Some(&json!({"resource": resource}).to_string()),
    );
    assert!(
        (200..300).contains(&set.status),
        "{}: {}",
        set.status,
        set.text()
    );
}

/// The Key Vault listener still serves the secret of `removed-vault`: the inventory's
/// subscription check doesn't reach the data plane.
fn assert_removed_vault_serves_secrets(server: &Server) {
    let (status, _, body) = server.secrets(
        "removed-vault",
        "GET",
        "/secrets/kept-secret",
        &Value::Null,
        Some(&server.vault_token),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["value"], "synthetic-value", "{body}");
}

/// A vault whose subscription Directory removes leaves the inventory at once: the Resource
/// Manager read of it is refused, and `resource list`, the Key Vault count in `service list` and
/// `resource search` leave it out, while the vault in the subscription that remains is still
/// listed, counted and found. The Key Vault listener serves the removed vault's secrets as it did
/// before. Adding the subscription back returns the vault to both lists and the count.
#[test]
fn a_vault_in_a_removed_subscription_is_neither_read_listed_counted_nor_found() {
    let server = Server::start();
    let removed_path = vaults_in_two_subscriptions(&server);

    let subscription =
        format!("/api/management/tenants/{TENANT}/subscriptions/{REMOVED_SUBSCRIPTION}");
    let read = server.instance.call("GET", &subscription, None, None);
    assert_eq!(read.status, 200, "{}", read.text());
    let removed = server.instance.call(
        "DELETE",
        &subscription,
        Some(read.header("etag").expect("the subscription's version")),
        Some("{}"),
    );
    assert!(
        (200..300).contains(&removed.status),
        "{}: {}",
        removed.status,
        removed.text()
    );

    let (status, body) = server.resource_manager_call("GET", &removed_path, &Value::Null);
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"]["code"], "SubscriptionNotFound", "{body}");
    assert_only_kept_vault_listed(&server);
    assert_eq!(
        server.management("/api/management/search?query=removed-vault"),
        json!([])
    );
    let found = server.management("/api/management/search?query=kept-vault");
    let ids: Vec<&Value> = found
        .as_array()
        .expect("a list")
        .iter()
        .map(|result| &result["id"])
        .collect();
    let kept = json!(format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/kept-vault"
    ));
    assert_eq!(ids, [&kept], "{found}");
    assert_removed_vault_serves_secrets(&server);

    put_removed_subscription(&server, "Enabled", None);
    let (status, body) = server.resource_manager_call("GET", &removed_path, &Value::Null);
    assert_eq!(status, 200, "{body}");
    assert_both_vaults_listed(&server);
}

/// A vault whose subscription's state Directory sets to `Deleted` leaves the inventory while the
/// tenant still holds the subscription: the Resource Manager read of it is refused, and
/// `resource list`, the count and `resource search` leave it out. Setting the state back to
/// `Enabled` returns it.
#[test]
fn a_vault_in_a_deleted_state_subscription_is_neither_read_listed_counted_nor_found() {
    let server = Server::start();
    let removed_path = vaults_in_two_subscriptions(&server);

    let subscription =
        format!("/api/management/tenants/{TENANT}/subscriptions/{REMOVED_SUBSCRIPTION}");
    let set_state = |state: &str| {
        let read = server.instance.call("GET", &subscription, None, None);
        assert_eq!(read.status, 200, "{}", read.text());
        put_removed_subscription(
            &server,
            state,
            Some(read.header("etag").expect("the subscription's version")),
        );
    };

    set_state("Deleted");
    let held = server.instance.call("GET", &subscription, None, None);
    assert_eq!(
        held.status,
        200,
        "the tenant still holds it: {}",
        held.text()
    );
    let (status, body) = server.resource_manager_call("GET", &removed_path, &Value::Null);
    assert_eq!(status, 501, "{body}");
    assert_only_kept_vault_listed(&server);
    assert_eq!(
        server.management("/api/management/search?query=removed-vault"),
        json!([])
    );
    assert_removed_vault_serves_secrets(&server);

    set_state("Enabled");
    let (status, body) = server.resource_manager_call("GET", &removed_path, &Value::Null);
    assert_eq!(status, 200, "{body}");
    assert_both_vaults_listed(&server);
    let found = server.management("/api/management/search?query=removed-vault");
    assert_eq!(found.as_array().map(Vec::len), Some(1), "{found}");
}

// covers: key-vault Vaults_CreateOrUpdate
// covers: key-vault Vaults_Get
// covers: key-vault Vaults_Delete
#[test]
fn a_vault_created_through_resource_manager_serves_secrets_at_its_uri_until_deleted() {
    let server = Server::start();
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "sample-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{body}");
    let uri = format!("http://{}/", server.host("sample-vault"));
    assert_created_vault(&body, &uri);

    let (status, body) = server.arm("GET", "sample-group", "sample-vault", &Value::Null);
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["properties"]["vaultUri"], json!(uri), "{body}");
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "sample-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 200, "an update answers 200: {body}");

    assert_challenge_names_every_vault(&server);

    let token = Some(server.vault_token.as_str());
    let (status, _, body) = server.secrets(
        "sample-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        token,
    );
    assert_eq!(status, 200, "{body}");
    assert!(
        body["id"]
            .as_str()
            .is_some_and(|id| id.starts_with(&format!("{uri}secrets/sample-secret/"))),
        "{body}"
    );
    let (status, _, body) = server.secrets(
        "sample-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["value"], "synthetic-value", "{body}");

    // A second vault has its own secrets.
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "other-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{body}");
    let (status, _, body) = server.secrets(
        "other-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(status, 404, "{body}");

    // A name no vault has is misdirected: no vault on this listener serves it.
    assert_misdirected(&server, "missing-vault");

    let (status, body) = server.arm("DELETE", "sample-group", "sample-vault", &Value::Null);
    assert_eq!(status, 200, "{body}");
    let (status, body) = server.arm("DELETE", "sample-group", "sample-vault", &Value::Null);
    assert_eq!(status, 204, "{body}");
    let (status, body) = server.arm("GET", "sample-group", "sample-vault", &Value::Null);
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"]["code"], "ResourceNotFound", "{body}");
    assert_misdirected(&server, "sample-vault");

    assert_a_new_vault_with_the_name_starts_empty(&server);
}

/// A created vault's secrets answers name the vault's own location as their region, in the short
/// form also when the location is a display name, and Resource Manager's answers about the vault
/// carry none of the secrets service's headers.
#[test]
fn a_created_vault_answers_from_its_own_region() {
    let server = Server::start();
    let mut vault = properties(TENANT, &all_secrets());
    vault["location"] = json!("West US 2");
    let (status, body) = server.arm("PUT", "sample-group", "regional-vault", &vault);
    assert_eq!(status, 201, "{body}");

    let (status, headers, body) = server.secrets(
        "regional-vault",
        "GET",
        "/secrets",
        &Value::Null,
        Some(&server.vault_token),
    );
    assert_eq!(status, 200, "{body}");
    let headers = headers.to_ascii_lowercase();
    assert!(
        headers.contains("x-ms-keyvault-region: westus2"),
        "{headers}"
    );

    let (status, headers, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "GET",
        &Server::vault_path("sample-group", "regional-vault"),
        &Value::Null,
        Some(&server.arm_token),
    );
    assert_eq!(status, 200, "{body}");
    assert!(
        !headers.to_ascii_lowercase().contains("x-ms-keyvault-"),
        "{headers}"
    );
}

/// Pins each Resource Manager answer to a vault create, read, update and delete: the status, the
/// content type and the whole body. The registry reads the vault routes into its resource type
/// table when the services start, and these answers stay as they are.
#[test]
fn resource_manager_answers_vault_writes_reads_and_deletes_with_fixed_documents() {
    let server = Server::start();
    let request = properties(TENANT, &all_secrets());
    let vault = |method: &str, body: &Value| {
        exchange(
            &server.resource_manager,
            &server.resource_manager,
            method,
            &Server::vault_path("pinned-group", "pinned-vault"),
            body,
            Some(&server.arm_token),
        )
    };
    let json_type = |headers: &str| {
        let types: Vec<String> = header_named(headers, "Content-Type")
            .iter()
            .map(|line| {
                line.split_once(':')
                    .map_or("", |(_, value)| value.trim())
                    .to_owned()
            })
            .collect();
        assert_eq!(types, ["application/json; charset=utf-8"], "{headers}");
    };
    let uri = format!("http://{}/", server.host("pinned-vault"));
    let id = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/pinned-group/providers/Microsoft.KeyVault/vaults/pinned-vault"
    );

    let document = json!({
        "id": id,
        "name": "pinned-vault",
        "type": "Microsoft.KeyVault/vaults",
        "location": "eastus",
        "tags": {},
        "properties": {
            "tenantId": TENANT,
            "sku": {"family": "A", "name": "standard"},
            "enableRbacAuthorization": false,
            "accessPolicies": all_secrets(),
            "enableSoftDelete": true,
            "softDeleteRetentionInDays": 90,
            "vaultUri": uri,
            "provisioningState": "Succeeded"
        }
    });

    let (status, headers, created) = vault("PUT", &request);
    assert_eq!(status, 201, "{created}");
    json_type(&headers);
    assert_eq!(created, document);

    let (status, headers, read) = vault("GET", &Value::Null);
    assert_eq!(status, 200, "{read}");
    json_type(&headers);
    assert_eq!(
        read, created,
        "a read answers the document the create answered"
    );

    let (status, headers, updated) = vault("PUT", &request);
    assert_eq!(status, 200, "{updated}");
    json_type(&headers);
    assert_eq!(
        updated, created,
        "the same request leaves the same document"
    );

    let (status, _, body) = vault("DELETE", &Value::Null);
    assert_eq!((status, body), (200, Value::Null));
    let (status, _, body) = vault("DELETE", &Value::Null);
    assert_eq!((status, body), (204, Value::Null));

    let (status, headers, missing) = vault("GET", &Value::Null);
    assert_eq!(status, 404, "{missing}");
    json_type(&headers);
    assert_eq!(
        missing,
        json!({"error": {
            "code": "ResourceNotFound",
            "message": "The Resource 'Microsoft.KeyVault/vaults/pinned-vault' was not found."
        }})
    );
}

/// A created vault answers an authorized secrets request at an unsupported `api-version`, or
/// without one, with the same `400 BadParameter` the configured vault gives, before the request
/// runs, so nothing is stored.
#[test]
fn a_created_vault_refuses_an_unserved_api_version_before_the_request_runs() {
    let server = Server::start();
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "sample-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{body}");
    let host = server.host("sample-vault");
    for (query, named) in [
        ("?api-version=7.1", "doesn't serve api-version 7.1"),
        ("", "has no api-version"),
    ] {
        let (status, headers, body) = exchange(
            &server.vaults,
            &host,
            "PUT",
            &format!("/secrets/unserved{query}"),
            &json!({"value": "synthetic-value"}),
            Some(&server.vault_token),
        );
        assert_eq!(status, 400, "{query}: {body}");
        assert_eq!(body["error"]["code"], "BadParameter", "{query}: {body}");
        assert!(
            body["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains(named)),
            "{query}: {body}"
        );
        // A grant allowed the request, so the answer names it.
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("x-ms-keyvault-rbac-assignment-id: "),
            "{query}: {headers}"
        );
    }
    let (status, _, body) = server.secrets(
        "sample-vault",
        "GET",
        "/secrets/unserved",
        &Value::Null,
        Some(&server.vault_token),
    );
    assert_eq!(status, 404, "nothing was stored: {body}");
}

/// A vault created with its tenant ID in other letter case stores the directory's spelling of the
/// tenant, so the tenant's own tokens reach the vault's secrets.
#[test]
fn a_tenant_id_in_any_case_stores_the_directorys_tenant() {
    let server = Server::start();
    let upper = TENANT.to_ascii_uppercase();
    assert_ne!(upper, TENANT, "the tenant ID has letters");
    let policies =
        json!([{"tenantId": upper, "objectId": PRINCIPAL, "permissions": {"secrets": ["all"]}}]);
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "cased-vault",
        &properties(&upper, &policies),
    );
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["properties"]["tenantId"], TENANT, "{body}");

    let token = Some(server.vault_token.as_str());
    let (status, _, body) = server.secrets(
        "cased-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        token,
    );
    assert_eq!(status, 200, "{body}");
    let (status, _, body) = server.secrets(
        "cased-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["value"], "synthetic-value", "{body}");
}

#[test]
fn resource_manager_checks_the_caller_the_subscription_and_the_vault_document() {
    let server = Server::start();
    let path = Server::vault_path("sample-group", "checked-vault");
    let (status, headers, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "PUT",
        &path,
        &properties(TENANT, &all_secrets()),
        None,
    );
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["error"]["code"], "AuthenticationFailed", "{body}");
    assert_eq!(
        header_named(&headers, "WWW-Authenticate").len(),
        1,
        "Resource Manager's challenge: {headers}"
    );

    let (status, _, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "GET",
        &path.replace(API_VERSION, "2015-06-01"),
        &Value::Null,
        Some(&server.arm_token),
    );
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["code"], "UnsupportedApiVersion", "{body}");

    let (status, _, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "GET",
        &path.replace(SUBSCRIPTION, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"),
        &Value::Null,
        Some(&server.arm_token),
    );
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"]["code"], "SubscriptionNotFound", "{body}");

    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "checked-vault",
        &properties(OTHER_TENANT, &all_secrets()),
    );
    assert_eq!(status, 400, "a vault in another tenant: {body}");
    let mut missing_sku = properties(TENANT, &all_secrets());
    missing_sku["properties"]
        .as_object_mut()
        .expect("properties")
        .remove("sku");
    let (status, body) = server.arm("PUT", "sample-group", "checked-vault", &missing_sku);
    assert_eq!(status, 400, "a vault without a SKU: {body}");
    let (status, body) = server.arm("GET", "sample-group", "checked-vault", &Value::Null);
    assert_eq!(status, 404, "a refused create leaves no vault: {body}");

    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "checked-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{body}");
    server.create_group("other-group");
    let (status, body) = server.arm(
        "PUT",
        "other-group",
        "checked-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 409, "vault names are global: {body}");
}

#[test]
fn a_created_vault_grants_only_what_its_access_policies_name() {
    let server = Server::start();
    let token = Some(server.vault_token.as_str());
    let read_only =
        json!([{"tenantId": TENANT, "objectId": PRINCIPAL, "permissions": {"secrets": ["get"]}}]);
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "reading-vault",
        &properties(TENANT, &read_only),
    );
    assert_eq!(status, 201, "{body}");
    let (status, _, body) = server.secrets(
        "reading-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        token,
    );
    assert_eq!(status, 403, "{body}");
    let (status, _, body) = server.secrets(
        "reading-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(
        status, 404,
        "get is granted, and the secret doesn't exist: {body}"
    );

    // Without enableRbacAuthorization, a vault created at this api-version uses Azure RBAC, and
    // Azure Double models no role assignments, so access policies grant nothing.
    let mut rbac = properties(TENANT, &all_secrets());
    rbac["properties"]
        .as_object_mut()
        .expect("properties")
        .remove("enableRbacAuthorization");
    let (status, body) = server.arm("PUT", "sample-group", "rbac-vault", &rbac);
    assert_eq!(status, 201, "{body}");
    assert_eq!(
        body["properties"]["enableRbacAuthorization"], true,
        "{body}"
    );
    let (status, _, body) = server.secrets(
        "rbac-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        token,
    );
    assert_eq!(status, 403, "{body}");
}

/// The listener's own host keeps reaching the configured vault, so a vault whose endpoint would be
/// that host could never be reached. Creating it is refused and leaves no vault.
#[test]
fn a_vault_named_for_the_listeners_own_host_is_refused() {
    let server = Server::start_at("https://contoso.vault.azure-double.localhost:0", "own-host");
    for name in ["contoso", "Contoso"] {
        let (status, body) = server.arm(
            "PUT",
            "sample-group",
            name,
            &properties(TENANT, &all_secrets()),
        );
        assert_eq!(status, 409, "{name}: {body}");
        assert_eq!(body["error"]["code"], "VaultAlreadyExists", "{body}");
    }
    let (status, body) = server.arm("GET", "sample-group", "contoso", &Value::Null);
    assert_eq!(status, 404, "a refused create leaves no vault: {body}");

    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "sample-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{body}");
    assert_eq!(
        body["properties"]["vaultUri"],
        format!(
            "https://sample-vault.vault.azure-double.localhost:{}/",
            server.port
        ),
        "{body}"
    );
}

/// Purge protection can't be turned off once it's on: the published `enablePurgeProtection`
/// property doesn't accept `false` for such a vault, and leaving it out keeps it on.
#[test]
fn purge_protection_once_on_stays_on() {
    let server = Server::start();
    let with_protection = |enabled: Option<bool>| {
        let mut vault = properties(TENANT, &all_secrets());
        if let Some(enabled) = enabled {
            vault["properties"]["enablePurgeProtection"] = json!(enabled);
        }
        vault
    };
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "kept-vault",
        &with_protection(Some(true)),
    );
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["properties"]["enablePurgeProtection"], true, "{body}");

    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "kept-vault",
        &with_protection(Some(false)),
    );
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["code"], "BadRequest", "{body}");
    let (status, body) = server.arm("GET", "sample-group", "kept-vault", &Value::Null);
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["properties"]["enablePurgeProtection"], true,
        "the refused update leaves the vault unchanged: {body}"
    );

    let (status, body) = server.arm("PUT", "sample-group", "kept-vault", &with_protection(None));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["properties"]["enablePurgeProtection"], true, "{body}");
}

/// A setting that asks for behavior Azure Double doesn't have is refused, and the refused request
/// leaves the vault and its secrets as they were. A setting whose value is the behavior every vault
/// here has is accepted.
#[test]
fn a_setting_the_vault_cannot_honor_is_refused_and_leaves_the_vault_unchanged() {
    let server = Server::start();
    let token = Some(server.vault_token.as_str());
    let created = create_strict_vault(&server);

    let read_only =
        json!([{"tenantId": TENANT, "objectId": PRINCIPAL, "permissions": {"secrets": ["get"]}}]);
    for (setting, value) in [
        ("enabledForDeployment", json!(true)),
        ("enabledForDiskEncryption", json!(true)),
        ("enabledForTemplateDeployment", json!(true)),
        ("enableSoftDelete", json!(false)),
        ("softDeleteRetentionInDays", json!(7)),
        ("createMode", json!("recover")),
        ("publicNetworkAccess", json!("Disabled")),
        (
            "networkAcls",
            json!({"defaultAction": "Deny", "bypass": "AzureServices"}),
        ),
        (
            "networkAcls",
            json!({"defaultAction": "Allow", "ipRules": [{"value": "192.0.2.1"}]}),
        ),
        (
            "networkAcls",
            json!({"defaultAction": "Allow", "ipRules": {"value": "192.0.2.1"}}),
        ),
        (
            "networkAcls",
            json!({"defaultAction": "Allow", "virtualNetworkRules": "subnet"}),
        ),
        ("unknownSetting", json!("value")),
    ] {
        // The refused update also names a narrower access policy, which must not apply either.
        let mut update = properties(TENANT, &read_only);
        update["properties"][setting] = value;
        assert_refused_and_unchanged(&server, &created, &update, setting);
    }

    // A policy for a user through one application (a compound identity) can't be honored, because
    // a secret request is checked by its object ID alone. The earlier policy stays in place.
    let compound = json!([{
        "tenantId": TENANT,
        "objectId": PRINCIPAL,
        "applicationId": "22222222-2222-4222-8222-222222222222",
        "permissions": {"secrets": ["get"]},
    }]);
    assert_refused_and_unchanged(
        &server,
        &created,
        &properties(TENANT, &compound),
        "applicationId",
    );

    let mut defaults = properties(TENANT, &all_secrets());
    for (setting, value) in [
        ("enabledForDeployment", json!(false)),
        ("enableSoftDelete", json!(true)),
        ("softDeleteRetentionInDays", json!(90)),
        ("createMode", json!("default")),
        ("publicNetworkAccess", json!("Enabled")),
        (
            "networkAcls",
            json!({"defaultAction": "Allow", "bypass": "AzureServices", "ipRules": [], "virtualNetworkRules": []}),
        ),
    ] {
        defaults["properties"][setting] = value;
    }
    let (status, body) = server.arm("PUT", "sample-group", "strict-vault", &defaults);
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["properties"]["softDeleteRetentionInDays"], 90,
        "{body}"
    );
    let (status, _, body) = server.secrets(
        "strict-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(status, 200, "an update keeps the vault's secrets: {body}");
}

/// A vault body that isn't JSON, or that has a malformed or unsupported tag, setting or access
/// policy, answers 400 with what to send, and leaves the vault as it was.
#[test]
fn a_malformed_vault_body_is_refused_and_leaves_the_vault_unchanged() {
    let server = Server::start();
    let created = create_strict_vault(&server);
    // No refused update grants set, so set still working shows the update didn't apply.
    let update = |pointer: &str, value: Value| {
        let read_only = json!([
            {"tenantId": TENANT, "objectId": PRINCIPAL, "permissions": {"secrets": ["get"]}}
        ]);
        let mut update = properties(TENANT, &read_only);
        update["tags"] = json!({"purpose": "test"});
        update["properties"]["enablePurgeProtection"] = json!(false);
        *update
            .pointer_mut(pointer)
            .expect("the update has the value") = value;
        update
    };

    let tags = "The vault's tags must be an object of strings.";
    let sku = "The vault needs properties.sku with family A and name standard or premium.";
    let rbac = "properties.enableRbacAuthorization must be a boolean.";
    let purge = "properties.enablePurgeProtection must be a boolean.";
    let policy = "Each access policy needs tenantId, objectId and permissions.";
    let secrets = "permissions.secrets must be an array.";
    for (pointer, value, message) in [
        ("/tags", json!(["test"]), tags),
        ("/tags", Value::Null, tags),
        ("/tags/purpose", json!(1), tags),
        ("/properties/sku/family", json!("B"), sku),
        ("/properties/sku/name", json!("basic"), sku),
        ("/properties/enableRbacAuthorization", json!("false"), rbac),
        ("/properties/enablePurgeProtection", json!("true"), purge),
        ("/properties/accessPolicies/0/tenantId", Value::Null, policy),
        ("/properties/accessPolicies/0/objectId", json!(1), policy),
        (
            "/properties/accessPolicies/0/permissions",
            json!(["get"]),
            policy,
        ),
        (
            "/properties/accessPolicies/0/permissions/secrets",
            json!("get"),
            secrets,
        ),
        (
            "/properties/accessPolicies/0/permissions/secrets",
            Value::Null,
            secrets,
        ),
    ] {
        assert_refused_and_unchanged(&server, &created, &update(pointer, value), message);
    }

    let stream = TcpStream::connect(&server.resource_manager).expect("connect to the product");
    let authorization = format!("Bearer {}", server.arm_token);
    let answer = instance::send_on(
        stream,
        &server.resource_manager,
        "PUT",
        &Server::vault_path("sample-group", "strict-vault"),
        &[
            ("Authorization", &authorization),
            ("Content-Type", "application/json"),
        ],
        b"{\"location\":",
    );
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(
        answer.json()["error"],
        json!({"code": "BadRequest", "message": "The request body must be a JSON vault."})
    );
    let (status, body) = server.arm("GET", "sample-group", "strict-vault", &Value::Null);
    assert_eq!((status, body), (200, created), "the vault is unchanged");
}

/// A vault here serves only secrets, so an access policy that names a key, certificate or storage
/// permission, or a secret permission the published enum doesn't have, would report access the
/// vault never applies. It's refused and leaves the vault unchanged. Empty lists or null for
/// the families the vault doesn't serve grant nothing, so they're accepted.
#[test]
fn an_access_policy_naming_a_permission_the_vault_doesnt_apply_is_refused() {
    let server = Server::start();
    let token = Some(server.vault_token.as_str());
    let created = create_strict_vault(&server);

    // Each refused update grants only get, so set still working shows the update didn't apply.
    for (permissions, named) in [
        (
            json!({"secrets": ["get"], "keys": ["get"]}),
            "permissions.keys",
        ),
        (
            json!({"secrets": ["get"], "certificates": ["list"]}),
            "permissions.certificates",
        ),
        (json!({"storage": ["get"]}), "permissions.storage"),
        (json!({"secrets": ["get", "encrypt"]}), "encrypt"),
    ] {
        let policy =
            json!([{"tenantId": TENANT, "objectId": PRINCIPAL, "permissions": permissions}]);
        assert_refused_and_unchanged(&server, &created, &properties(TENANT, &policy), named);
    }

    // Empty lists for the families the vault doesn't serve grant nothing, so they're accepted.
    let empty_families = json!([{
        "tenantId": TENANT,
        "objectId": PRINCIPAL,
        "permissions": {"secrets": ["All"], "keys": [], "certificates": [], "storage": []},
    }]);
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "strict-vault",
        &properties(TENANT, &empty_families),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["properties"]["accessPolicies"], empty_families,
        "{body}"
    );
    let (status, _, body) = server.secrets(
        "strict-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        token,
    );
    assert_eq!(status, 200, "All grants set: {body}");

    // So are null families, and the update applies: its policy grants only get, so set is refused.
    let null_families = json!([{
        "tenantId": TENANT,
        "objectId": PRINCIPAL,
        "permissions": {"secrets": ["get"], "keys": null, "certificates": null, "storage": null},
    }]);
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "strict-vault",
        &properties(TENANT, &null_families),
    );
    assert_eq!(status, 200, "{body}");
    for (method, body, expected) in [
        ("GET", Value::Null, 200),
        ("PUT", json!({"value": "synthetic-value"}), 403),
    ] {
        let (status, _, answer) = server.secrets(
            "strict-vault",
            method,
            "/secrets/sample-secret",
            &body,
            token,
        );
        assert_eq!(status, expected, "{method}: {answer}");
    }
}

/// The published `AccessPolicyEntry` requires every policy to use the vault's tenant and each
/// object ID to appear in one policy only. A create that breaks either rule answers 400 and
/// leaves no vault, and an update that does, with or without Azure RBAC, answers 400 and leaves
/// the vault and its earlier policy as they were.
#[test]
fn an_access_policy_for_another_tenant_or_a_repeated_object_is_refused() {
    let server = Server::start();
    let foreign = json!([
        {"tenantId": TENANT, "objectId": PRINCIPAL, "permissions": {"secrets": ["get"]}},
        {"tenantId": OTHER_TENANT, "objectId": CLIENT, "permissions": {"secrets": ["get"]}},
    ]);
    let repeated = json!([
        {"tenantId": TENANT, "objectId": PRINCIPAL, "permissions": {"secrets": ["get"]}},
        {
            "tenantId": TENANT,
            "objectId": PRINCIPAL.to_ascii_uppercase(),
            "permissions": {"secrets": ["list"]},
        },
    ]);

    for (policies, named) in [(&foreign, OTHER_TENANT), (&repeated, "more than one")] {
        let (status, body) = server.arm(
            "PUT",
            "sample-group",
            "refused-vault",
            &properties(TENANT, policies),
        );
        assert_eq!(status, 400, "{policies}: {body}");
        assert_eq!(body["error"]["code"], "BadRequest", "{body}");
        assert!(
            body["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains(named)),
            "{body}"
        );
        let (status, body) = server.arm("GET", "sample-group", "refused-vault", &Value::Null);
        assert_eq!(status, 404, "a refused create leaves no vault: {body}");
    }

    let created = create_strict_vault(&server);
    for (policies, named) in [(&foreign, OTHER_TENANT), (&repeated, "more than one")] {
        assert_refused_and_unchanged(&server, &created, &properties(TENANT, policies), named);
        let mut rbac = properties(TENANT, policies);
        rbac["properties"]["enableRbacAuthorization"] = json!(true);
        assert_refused_and_unchanged(&server, &created, &rbac, named);
    }
}

/// Object IDs are GUIDs, so a policy that spells the principal's ID in capitals grants the
/// principal the directory spells in lowercase.
#[test]
fn a_policy_grants_its_object_in_any_letter_case() {
    let server = Server::start();
    let upper = PRINCIPAL.to_ascii_uppercase();
    assert_ne!(upper, PRINCIPAL, "the fixture ID has hex letters");
    let policies =
        json!([{"tenantId": TENANT, "objectId": upper, "permissions": {"secrets": ["set"]}}]);
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "upper-vault",
        &properties(TENANT, &policies),
    );
    assert_eq!(status, 201, "{body}");
    let (status, _, body) = server.secrets(
        "upper-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        Some(server.vault_token.as_str()),
    );
    assert_eq!(status, 200, "{body}");
}

/// The published `VaultProperties` requires `accessPolicies` outside recovery, so a create or
/// update that omits it or sends null answers 400 and leaves the earlier policy in force.
#[test]
fn a_vault_without_an_access_policy_array_is_refused() {
    let server = Server::start();
    let mut omitted = properties(TENANT, &Value::Null);
    omitted["properties"]
        .as_object_mut()
        .expect("properties")
        .remove("accessPolicies");
    let null = properties(TENANT, &Value::Null);
    for body in [&omitted, &null] {
        let (status, answer) = server.arm("PUT", "sample-group", "unlisted-vault", body);
        assert_eq!(status, 400, "{body}: {answer}");
        let (status, answer) = server.arm("GET", "sample-group", "unlisted-vault", &Value::Null);
        assert_eq!(status, 404, "a refused create leaves no vault: {answer}");
    }

    let created = create_strict_vault(&server);
    for body in [&omitted, &null] {
        assert_refused_and_unchanged(&server, &created, body, "accessPolicies");
    }
    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "strict-vault",
        &properties(TENANT, &json!([])),
    );
    assert_eq!(status, 200, "an empty array is accepted: {body}");
    let (status, _, body) = server.secrets(
        "strict-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        Some(server.vault_token.as_str()),
    );
    assert_eq!(status, 403, "no policy grants set: {body}");
}

/// The published `VaultProperties` takes 0 to 1,024 access policies. An update with 1,025 answers
/// 400 and leaves the vault and its grants as they were; one with 1,024 is accepted and applies.
#[test]
fn a_vault_takes_at_most_1024_access_policies() {
    let server = Server::start();
    let policies = |count: usize| {
        let mut policies = all_secrets().as_array().expect("an array").clone();
        policies.extend((1..count).map(|n| {
            json!({
                "tenantId": TENANT,
                "objectId": format!("00000000-0000-4000-8000-{n:012x}"),
                "permissions": {"secrets": ["get"]},
            })
        }));
        Value::Array(policies)
    };
    let created = create_strict_vault(&server);

    assert_refused_and_unchanged(
        &server,
        &created,
        &properties(TENANT, &policies(1025)),
        "at most 1024",
    );

    let (status, body) = server.arm(
        "PUT",
        "sample-group",
        "strict-vault",
        &properties(TENANT, &policies(1024)),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["properties"]["accessPolicies"]
            .as_array()
            .map(Vec::len),
        Some(1024)
    );
    let (status, _, body) = server.secrets(
        "strict-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        Some(server.vault_token.as_str()),
    );
    assert_eq!(
        status, 200,
        "the first of 1,024 policies grants set: {body}"
    );
}

/// Creates `strict-vault`, whose policy grants every secret permission to the vault token's
/// principal, sets a secret in it, and returns the vault as the create answered it.
fn create_strict_vault(server: &Server) -> Value {
    let (status, created) = server.arm(
        "PUT",
        "sample-group",
        "strict-vault",
        &properties(TENANT, &all_secrets()),
    );
    assert_eq!(status, 201, "{created}");
    let (status, _, body) = server.secrets(
        "strict-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        Some(server.vault_token.as_str()),
    );
    assert_eq!(status, 200, "{body}");
    created
}

/// Checks that `update` to `strict-vault` is refused with a message naming `named`, that the vault
/// still reads as `created`, and that its earlier policy still lets the vault token set a secret.
fn assert_refused_and_unchanged(server: &Server, created: &Value, update: &Value, named: &str) {
    let (status, body) = server.arm("PUT", "sample-group", "strict-vault", update);
    assert_eq!(status, 400, "{update}: {body}");
    assert_eq!(body["error"]["code"], "BadRequest", "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains(named)),
        "{body}"
    );
    let (status, body) = server.arm("GET", "sample-group", "strict-vault", &Value::Null);
    assert_eq!(status, 200, "{body}");
    assert_eq!(&body, created, "{update} leaves the vault unchanged");
    let (status, _, body) = server.secrets(
        "strict-vault",
        "PUT",
        "/secrets/sample-secret",
        &json!({"value": "synthetic-value"}),
        Some(server.vault_token.as_str()),
    );
    assert_eq!(status, 200, "the earlier policy still grants set: {body}");
}

/// The header lines of `headers` whose name is `name`, in any letter case.
fn header_named(headers: &str, name: &str) -> Vec<String> {
    headers
        .lines()
        .filter(|line| {
            line.split_once(':')
                .is_some_and(|(found, _)| found.trim().eq_ignore_ascii_case(name))
        })
        .map(str::to_owned)
        .collect()
}

/// A create finishes before it answers, the vault name follows the published rules, and the
/// document names its location and tenant; a delete answers with an empty body.
#[test]
fn a_create_answers_once_finished_and_checks_the_name_and_the_document() {
    let server = Server::start();
    let (status, headers, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "PUT",
        &Server::vault_path("sample-group", "finished-vault"),
        &properties(TENANT, &all_secrets()),
        Some(&server.arm_token),
    );
    assert_eq!(status, 201, "{body}");
    assert_eq!(
        body["properties"]["provisioningState"], "Succeeded",
        "{body}"
    );
    assert_eq!(
        header_named(&headers, "Content-Type"),
        ["content-type: application/json; charset=utf-8"],
        "{headers}"
    );
    for name in ["Location", "Azure-AsyncOperation"] {
        assert_eq!(
            header_named(&headers, name),
            Vec::<String>::new(),
            "{headers}"
        );
    }

    for name in [
        "ab",
        "1-vault",
        "vault-",
        "double--hyphen",
        "a-name-longer-than-24-chars",
    ] {
        let (status, body) = server.arm(
            "PUT",
            "sample-group",
            name,
            &properties(TENANT, &all_secrets()),
        );
        assert_eq!(status, 400, "{name}: {body}");
        assert_eq!(body["error"]["code"], "BadRequest", "{body}");
    }

    for missing in ["location", "tenantId"] {
        let mut vault = properties(TENANT, &all_secrets());
        if missing == "location" {
            vault.as_object_mut().expect("vault").remove("location");
        } else {
            vault["properties"]
                .as_object_mut()
                .expect("properties")
                .remove("tenantId");
        }
        let (status, body) = server.arm("PUT", "sample-group", "incomplete-vault", &vault);
        assert_eq!(status, 400, "without {missing}: {body}");
        assert_eq!(body["error"]["code"], "BadRequest", "{body}");
    }
    let (status, body) = server.arm("GET", "sample-group", "incomplete-vault", &Value::Null);
    assert_eq!(status, 404, "a refused create leaves no vault: {body}");

    let (status, body) = server.arm("DELETE", "sample-group", "finished-vault", &Value::Null);
    assert_eq!((status, body), (200, Value::Null));
    let (status, body) = server.arm("DELETE", "sample-group", "finished-vault", &Value::Null);
    assert_eq!((status, body), (204, Value::Null));
}

/// A vault request needs exactly one supported api-version and a Resource Manager token, a request
/// without a token gets Resource Manager's challenge, and the vault operations Azure Double
/// doesn't serve, listing, deleted vaults and access-policy updates, answer 501.
#[test]
fn resource_manager_answers_api_versions_tokens_and_unserved_vault_operations() {
    let server = Server::start();
    let path = Server::vault_path("sample-group", "versioned-vault");
    let without = path.split_once('?').expect("a query").0.to_owned();
    let repeated = format!("{path}&api-version={API_VERSION}");
    for target in [&without, &repeated] {
        let (status, _, body) = exchange(
            &server.resource_manager,
            &server.resource_manager,
            "GET",
            target,
            &Value::Null,
            Some(&server.arm_token),
        );
        assert_eq!(status, 400, "{target}: {body}");
        assert_eq!(body["error"]["code"], "UnsupportedApiVersion", "{body}");
    }

    let (status, headers, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "GET",
        &path,
        &Value::Null,
        None,
    );
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["error"]["code"], "AuthenticationFailed", "{body}");
    assert_eq!(
        header_named(&headers, "WWW-Authenticate").len(),
        1,
        "Resource Manager's challenge: {headers}"
    );

    let provider = format!("/subscriptions/{SUBSCRIPTION}/providers/Microsoft.KeyVault");
    let group = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/sample-group/providers/Microsoft.KeyVault"
    );
    let version = format!("api-version={API_VERSION}");
    for (method, target) in [
        ("GET", format!("{group}/vaults?{version}")),
        ("GET", format!("{provider}/vaults?{version}")),
        (
            "GET",
            format!(
                "/subscriptions/{SUBSCRIPTION}/resources?$filter=resourceType%20eq%20%27Microsoft.KeyVault%2Fvaults%27&api-version=2015-11-01"
            ),
        ),
        (
            "GET",
            format!("{provider}/locations/eastus/deletedVaults/versioned-vault?{version}"),
        ),
        (
            "POST",
            format!("{provider}/locations/eastus/deletedVaults/versioned-vault/purge?{version}"),
        ),
        (
            "PUT",
            format!("{group}/vaults/versioned-vault/accessPolicies/add?{version}"),
        ),
    ] {
        let (status, _, body) = exchange(
            &server.resource_manager,
            &server.resource_manager,
            method,
            &target,
            &Value::Null,
            Some(&server.arm_token),
        );
        assert_eq!(status, 501, "{method} {target} isn't served: {body}");
    }
}
