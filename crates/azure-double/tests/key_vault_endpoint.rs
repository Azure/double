//! Public HTTP tests for vaults created through the local Resource Manager: each vault gets its own
//! local endpoint in `properties.vaultUri`, that endpoint serves the vault's secrets, and it stops
//! serving them when the vault is deleted. Tokens come from the product's own authority.
//!
//! The Resource Manager requests follow `Vaults_CreateOrUpdate`, `Vaults_Get` and `Vaults_Delete`
//! of `Microsoft.KeyVault` at api-version 2026-05-15
//! (<https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults>).

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use serde_json::{Value, json};

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_TENANT: &str = "99999999-9999-4999-8999-999999999999";
const SUBSCRIPTION: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const PRINCIPAL: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";
const VAULT_APPLICATION: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
const RESOURCE_MANAGER_APPLICATION: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const API_VERSION: &str = "2026-05-15";
const SECRET: &str = "synthetic-client-secret";

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if self
            .0
            .try_wait()
            .expect("inspect this test's child")
            .is_none()
        {
            self.0.kill().expect("stop this test's child");
        }
        self.0.wait().expect("reap this test's child");
    }
}

struct Server {
    _child: Running,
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
        Self::launch(&["--key-vault-origin", origin], Some(state_home(test)))
    }

    fn launch(key_vault: &[&str], state: Option<PathBuf>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_azure-double"));
        command
            .args([
                "start",
                "--portal-port",
                "0",
                "--resource-manager-port",
                "0",
                "--authority-port",
                "0",
                "--graph-port",
                "0",
                "--devops-port",
                "0",
                "--output",
                "json",
            ])
            .args(key_vault)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(state) = state {
            command.env("XDG_STATE_HOME", state);
        }
        let mut child = Running(command.spawn().expect("the product starts"));
        let mut line = String::new();
        BufReader::new(child.0.stdout.take().expect("server stdout"))
            .read_line(&mut line)
            .expect("server readiness");
        let ready: Value = serde_json::from_str(&line).expect("JSON readiness");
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
        Self {
            _child: child,
            port,
            resource_manager: address("resourceManager"),
            arm_token: token(&authority, RESOURCE_MANAGER_APPLICATION),
            vault_token: token(&authority, VAULT_APPLICATION),
            vaults,
        }
    }

    fn vault_path(group: &str, name: &str) -> String {
        format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.KeyVault/vaults/{name}?api-version={API_VERSION}"
        )
    }

    fn arm(&self, method: &str, group: &str, name: &str, body: &Value) -> (u16, Value) {
        let (status, _, body) = exchange(
            &self.resource_manager,
            &self.resource_manager,
            method,
            &Self::vault_path(group, name),
            body,
            Some(&self.arm_token),
        );
        (status, body)
    }

    /// The local name of vault `name`.
    fn host(&self, name: &str) -> String {
        format!("{name}.vault.localhost:{}", self.port)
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
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "Synthetic Subscription"}],
            "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
                {"id": "55555555-5555-4555-8555-555555555555", "appId": VAULT_APPLICATION},
                {"id": "77777777-7777-4777-8777-777777777777", "appId": RESOURCE_MANAGER_APPLICATION}]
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

/// An unauthenticated call to the vault's own name gets a challenge whose resource is the parent
/// of every vault name, which a released client's challenge check accepts.
fn assert_challenge_names_every_vault(server: &Server) {
    let (status, headers, _) = server.secrets(
        "sample-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        None,
    );
    assert_eq!(status, 401, "{headers}");
    let challenge = format!("resource=\"http://vault.localhost:{}\"", server.port);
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

    // A name no vault has is not served.
    let (status, _, body) = server.secrets(
        "missing-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"]["code"], "VaultNotFound", "{body}");

    let (status, body) = server.arm("DELETE", "sample-group", "sample-vault", &Value::Null);
    assert_eq!(status, 200, "{body}");
    let (status, body) = server.arm("DELETE", "sample-group", "sample-vault", &Value::Null);
    assert_eq!(status, 204, "{body}");
    let (status, body) = server.arm("GET", "sample-group", "sample-vault", &Value::Null);
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"]["code"], "ResourceNotFound", "{body}");
    let (status, _, body) = server.secrets(
        "sample-vault",
        "GET",
        "/secrets/sample-secret",
        &Value::Null,
        token,
    );
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"]["code"], "VaultNotFound", "{body}");

    assert_a_new_vault_with_the_name_starts_empty(&server);
}

#[test]
fn resource_manager_checks_the_caller_the_subscription_and_the_vault_document() {
    let server = Server::start();
    let path = Server::vault_path("sample-group", "checked-vault");
    let (status, _, body) = exchange(
        &server.resource_manager,
        &server.resource_manager,
        "PUT",
        &path,
        &properties(TENANT, &all_secrets()),
        None,
    );
    assert_eq!(status, 401, "{body}");
    assert_eq!(
        body["error"]["code"], "InvalidAuthenticationToken",
        "{body}"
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
    let server = Server::start_at("https://contoso.vault.localhost:0", "own-host");
    for name in ["contoso", "Contoso"] {
        let (status, body) = server.arm(
            "PUT",
            "sample-group",
            name,
            &properties(TENANT, &all_secrets()),
        );
        assert_eq!(status, 409, "{name}: {body}");
        assert_eq!(body["error"]["code"], "Conflict", "{body}");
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
        format!("https://sample-vault.vault.localhost:{}/", server.port),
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

/// A vault request needs exactly one supported api-version and a Resource Manager token, and the
/// vault operations Azure Double doesn't serve, listing, deleted vaults and access-policy updates,
/// answer 501.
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
    assert_eq!(
        body["error"]["code"], "InvalidAuthenticationToken",
        "{body}"
    );
    assert_eq!(
        header_named(&headers, "WWW-Authenticate"),
        Vec::<String>::new(),
        "{headers}"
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
