//! `AZURE_DOUBLE_RANDOM_SEED` sets the seed that services draw generated identifiers from, so two
//! runs with one seed and the same requests in the same order give the same identifiers.

use std::ffi::OsStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::{digest, hmac};

use crate::support::authority;
use crate::support::instance;
use authority::{form, random};
use instance::{Answer, Instance};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const APPLICATION: &str = "33333333-3333-4333-8333-333333333333";
/// The application's client ID.
const CLIENT: &str = "44444444-4444-4444-8444-444444444444";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const VAULT_APP: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
/// The object ID of the application's service principal.
const PRINCIPAL: &str = "77777777-7777-4777-8777-777777777777";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const ACCOUNT: &str = "fixtureaccount";
/// The time the service clock starts from, which signed requests name.
const NOW: &str = "2026-01-01T00:00:00Z";
const DATE: &str = "Thu, 01 Jan 2026 00:00:00 GMT";

/// The seed an instance reports, and the identifiers it generates for one fixed list of requests,
/// each under the name of what generated it.
fn run(seed: Option<&str>) -> (String, Vec<(&'static str, String)>) {
    let variables: Vec<(&str, &OsStr)> = seed
        .iter()
        .map(|seed| ("AZURE_DOUBLE_RANDOM_SEED", OsStr::new(seed)))
        .collect();
    let listeners = [
        "--app-configuration-port",
        "--blob-port",
        "--devops-port",
        "--queue-port",
        "--service-bus-port",
    ];
    let options: Vec<&str> = listeners.into_iter().flat_map(|port| [port, "0"]).collect();
    let server = Instance::start_with(BIN, &options, &variables);
    let mut ids = unauthenticated_requests(&server);

    let secret = random();
    import_tenant(&server, &secret);
    let added = server.call(
        "POST",
        &format!("/api/management/tenants/{TENANT}/applications/{APPLICATION}/add-password"),
        None,
        Some("{}"),
    );
    ids.push(("directory", text(&added.json()["keyId"])));

    server.run_json(&[
        "fault", "set", "--name", "throttle", "--path", "/v1.0/me", "--count", "1",
    ]);
    let throttled = server.graph("GET", "/v1.0/me", None).json();
    ids.push((
        "fault rule",
        text(&throttled["error"]["innerError"]["request-id"]),
    ));

    ids.push(("App Configuration", app_configuration_etag(&server)));

    let clock = server.call(
        "PUT",
        "/api/management/time",
        None,
        Some(&json!({"instant": NOW}).to_string()),
    );
    assert_eq!(clock.status, 200, "{}", clock.text());
    let arm = Arm::new(&server, &secret);
    ids.push(("Resource Manager delete", arm.delete_operation()));
    ids.push(("Service Bus", arm.namespace_operation()));
    ids.push(("Storage queue message", arm.queue_message()));
    let (request, version) = arm.vault(&secret);
    ids.push(("Key Vault child vault", request));
    ids.push(("Key Vault secret version", version));

    (text(&server.ready["seed"]), ids)
}

/// The identifiers of requests to a new instance that need nothing imported or created.
fn unauthenticated_requests(server: &Instance) -> Vec<(&'static str, String)> {
    let mut ids = Vec::new();

    let refused = server.send(
        "authority",
        "GET",
        "/unknown/v2.0/.well-known/openid-configuration",
        &[],
    );
    ids.push(("sign-in trace", text(&refused.json()["trace_id"])));
    ids.push((
        "sign-in correlation",
        text(&refused.json()["correlation_id"]),
    ));

    let graph = server.graph("GET", "/v1.0/users", None).json();
    ids.push(("Graph", text(&graph["error"]["innerError"]["request-id"])));

    let vault = server.send("keyVault", "GET", "/secrets/name?api-version=7.4", &[]);
    ids.push(("Key Vault", header(&vault, "x-ms-request-id")));

    let blob = server.send("blob", "GET", "/account/container", &[]);
    ids.push(("Storage", header(&blob, "x-ms-request-id")));

    let project = instance::send(
        server.port("devOps"),
        "POST",
        "/contoso/_apis/projects?api-version=7.1",
        &[
            (
                "Authorization",
                "Basic VnN0c0FnZW50OmF6dXJlLWRvdWJsZS1sb2NhbA==",
            ),
            ("Content-Type", "application/json"),
        ],
        json!({
            "name": "Fabrikam",
            "capabilities": {
                "versioncontrol": {"sourceControlType": "Git"},
                "processTemplate": {"templateTypeId": "6b724908-ef14-45cf-84f8-768b5384da45"},
            },
        })
        .to_string()
        .as_bytes(),
    );
    assert_eq!(project.status, 202, "{}", project.text());
    ids.push(("Azure DevOps", text(&project.json()["id"])));

    ids
}

/// Imports a tenant with a subscription, and an application that signs in with `secret`.
fn import_tenant(server: &Instance, secret: &str) {
    let document = json!({
        "organization": {"id": TENANT, "displayName": "Contoso"},
        "applications": [{
            "id": APPLICATION,
            "appId": CLIENT,
            "displayName": "daemon",
            "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"}],
        }],
        "servicePrincipals": [
            {"id": PRINCIPAL, "appId": CLIENT},
            {"id": "88888888-8888-4888-8888-888888888888", "appId": ARM_APP,
                "servicePrincipalNames": [ARM_APP, "https://management.azure.com"]},
            {"id": "99999999-9999-4999-8999-999999999999", "appId": VAULT_APP,
                "servicePrincipalNames": [VAULT_APP, "https://vault.azure.net"]},
        ],
        "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First"}],
    });
    let imported = server.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&json!({"document": document}).to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
}

/// The entity tag of the first key-value written to a new App Configuration store.
fn app_configuration_etag(server: &Instance) -> String {
    let created = server.call(
        "POST",
        "/api/management/app-configuration/stores",
        None,
        Some(r#"{"name":"settings"}"#),
    );
    assert_eq!(created.status, 200, "{}", created.text());
    let record = created.json();
    let connection = text(&record["connectionString"]);
    let field = |name: &str| {
        connection
            .split(';')
            .find_map(|field| field.strip_prefix(name))
            .unwrap_or_else(|| panic!("{name} in the connection string"))
    };
    let access_key = STANDARD.decode(field("Secret=")).expect("a base64 secret");

    let port = server.port("appConfiguration");
    let target = "/settings/kv/color?api-version=2026-04-01";
    let body = br#"{"value":"blue"}"#;
    let hash = STANDARD.encode(digest::digest(&digest::SHA256, body));
    let signed = format!("PUT\n{target}\n{DATE};127.0.0.1:{port};{hash}");
    let authorization = format!(
        "HMAC-SHA256 Credential={}&SignedHeaders=date;host;x-ms-content-sha256&Signature={}",
        field("Id="),
        sign(&access_key, &signed)
    );
    let written = instance::send(
        port,
        "PUT",
        target,
        &[
            ("Date", DATE),
            ("x-ms-content-sha256", &hash),
            ("Authorization", &authorization),
        ],
        body,
    );
    assert_eq!(written.status, 200, "{}", written.text());
    text(&written.json()["etag"])
}

fn sign(key: &[u8], message: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, key);
    STANDARD.encode(hmac::sign(&key, message.as_bytes()))
}

/// Resource Manager on an instance, with a token for it and a resource group `kept`.
struct Arm<'a> {
    server: &'a Instance,
    bearer: String,
}

impl<'a> Arm<'a> {
    fn new(server: &'a Instance, secret: &str) -> Self {
        let bearer = token(server, secret, "https://management.azure.com/.default");
        let arm = Self { server, bearer };
        arm.create_group("kept");
        arm
    }

    /// Sends a request for `path` under the subscription, and checks that it succeeded.
    fn send(&self, method: &str, path: &str, body: &Value) -> authority::Answer {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let answer = authority::send(
            self.server.endpoint("resourceManager"),
            method,
            &format!("/subscriptions/{SUBSCRIPTION}{path}"),
            &body,
            &[("Authorization", &self.bearer)],
        );
        assert!(
            answer.status < 300,
            "{method} {path}: {} {}",
            answer.status,
            answer.body
        );
        answer
    }

    fn create_group(&self, name: &str) {
        self.send(
            "PUT",
            &format!("/resourcegroups/{name}?api-version=2024-11-01"),
            &json!({"location": "westus"}),
        );
    }

    fn delete_operation(&self) -> String {
        self.create_group("gone");
        let deleted = self.send(
            "DELETE",
            "/resourcegroups/gone?api-version=2024-11-01",
            &Value::Null,
        );
        operation(&deleted, "/operationresults/")
    }

    fn namespace_operation(&self) -> String {
        let created = self.send(
            "PUT",
            "/resourceGroups/kept/providers/Microsoft.ServiceBus/namespaces/fixturebus?api-version=2026-01-01",
            &json!({"location": "westus", "sku": {"name": "Standard"}}),
        );
        operation(&created, "/namespaceOperationResults/")
    }

    /// The ID of a message sent to a queue of a new storage account.
    fn queue_message(&self) -> String {
        let account =
            format!("/resourceGroups/kept/providers/Microsoft.Storage/storageAccounts/{ACCOUNT}");
        self.send(
            "PUT",
            &format!("{account}?api-version=2026-09-01"),
            &json!({"location": "westus", "kind": "StorageV2", "sku": {"name": "Standard_LRS"}}),
        );
        let keys = self
            .send(
                "POST",
                &format!("{account}/listKeys?api-version=2026-09-01"),
                &Value::Null,
            )
            .json();
        let key = STANDARD
            .decode(text(&keys["keys"][0]["value"]))
            .expect("a base64 key");
        let queue = |method: &str, path: &str, body: &str| {
            let length = if body.is_empty() {
                String::new()
            } else {
                body.len().to_string()
            };
            let signed = format!(
                "{method}\n\n\n{length}\n\n\n\n\n\n\n\n\nx-ms-date:{DATE}\nx-ms-version:2026-10-06\n/{ACCOUNT}{path}"
            );
            let authorization = format!("SharedKey {ACCOUNT}:{}", sign(&key, &signed));
            let answer = instance::send(
                self.server.port("queue"),
                method,
                path,
                &[
                    ("x-ms-date", DATE),
                    ("x-ms-version", "2026-10-06"),
                    ("Authorization", &authorization),
                ],
                body.as_bytes(),
            );
            assert_eq!(answer.status, 201, "{}", answer.text());
            answer.text()
        };
        queue("PUT", &format!("/{ACCOUNT}/work"), "");
        let sent = queue(
            "POST",
            &format!("/{ACCOUNT}/work/messages"),
            "<QueueMessage><MessageText>work</MessageText></QueueMessage>",
        );
        sent.split_once("<MessageId>")
            .and_then(|(_, rest)| rest.split_once("</MessageId>"))
            .unwrap_or_else(|| panic!("a message ID: {sent}"))
            .0
            .to_owned()
    }

    /// The request ID of an answer from a vault created through Resource Manager, and the
    /// version of a secret set in that vault.
    fn vault(&self, secret: &str) -> (String, String) {
        let vault = self
            .send(
                "PUT",
                "/resourceGroups/kept/providers/Microsoft.KeyVault/vaults/seeded-vault?api-version=2026-05-15",
                &json!({"location": "eastus", "properties": {
                    "tenantId": TENANT,
                    "sku": {"family": "A", "name": "standard"},
                    "enableRbacAuthorization": false,
                    "accessPolicies": [{"tenantId": TENANT, "objectId": PRINCIPAL,
                        "permissions": {"secrets": ["set"]}}],
                }}),
            )
            .json();
        let uri = text(&vault["properties"]["vaultUri"]);
        let host = uri
            .split_once("://")
            .expect("an origin")
            .1
            .trim_end_matches('/');
        assert!(host.starts_with("seeded-vault."), "{uri}");
        let bearer = token(self.server, secret, "https://vault.azure.net/.default");
        let set = |headers: &[(&str, &str)]| {
            instance::send_to(
                "127.0.0.1",
                host,
                self.server.port("keyVault"),
                "PUT",
                "/secrets/name?api-version=7.5",
                headers,
                br#"{"value":"kept"}"#,
            )
        };
        let refused = set(&[]);
        assert_eq!(refused.status, 401, "{}", refused.text());
        let written = set(&[
            ("Authorization", &bearer),
            ("Content-Type", "application/json"),
        ]);
        assert_eq!(written.status, 200, "{}", written.text());
        let id = text(&written.json()["id"]);
        let (_, version) = id
            .split_once("/secrets/name/")
            .unwrap_or_else(|| panic!("a secret version: {id}"));
        (header(&refused, "x-ms-request-id"), version.to_owned())
    }
}

/// A `Bearer` credential for `scope`, issued to the client by the instance's authority.
fn token(server: &Instance, secret: &str, scope: &str) -> String {
    let issued = authority::send(
        server.endpoint("authority"),
        "POST",
        &format!("/{TENANT}/oauth2/v2.0/token"),
        &form(&[
            ("grant_type", "client_credentials"),
            ("client_id", CLIENT),
            ("client_secret", secret),
            ("scope", scope),
        ]),
        &[],
    );
    assert_eq!(issued.status, 200, "{}", issued.body);
    format!("Bearer {}", text(&issued.json()["access_token"]))
}

/// The operation ID that follows `marker` in the `Location` header of `answer`.
fn operation(answer: &authority::Answer, marker: &str) -> String {
    answer
        .header("location")
        .and_then(|location| location.split_once(marker))
        .and_then(|(_, rest)| rest.split('?').next())
        .unwrap_or_else(|| panic!("a Location with {marker}: {}", answer.body))
        .to_owned()
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("text: {value}"))
        .to_owned()
}

fn header(answer: &Answer, name: &str) -> String {
    answer
        .header(name)
        .unwrap_or_else(|| panic!("{name}: {}", answer.text()))
        .to_owned()
}

#[test]
fn a_rerun_with_the_reported_seed_generates_the_same_identifiers() {
    let (seed, first) = run(None);
    let (reported, rerun) = run(Some(&seed));
    assert_eq!(reported, seed);
    assert_eq!(rerun, first);

    let (_, other) = run(Some(
        &seed
            .parse::<u64>()
            .expect("a seed")
            .wrapping_add(1)
            .to_string(),
    ));
    for ((service, id), (_, other)) in first.iter().zip(&other) {
        assert_ne!(id, other, "{service} follows the seed");
    }
}

/// An `AZURE_DOUBLE_RANDOM_SEED` that isn't a whole number stops `start`.
#[test]
fn an_invalid_random_seed_stops_start() {
    let (status, stdout, stderr) = crate::support::child::Child::spawn(
        instance::start_command(BIN, &[]).env("AZURE_DOUBLE_RANDOM_SEED", "0x2a"),
    )
    .exit_within(crate::support::child::HANG_LIMIT);

    assert_eq!(status.code(), Some(1), "{stderr}");
    assert!(stdout.is_empty(), "no ready line is printed");
    assert!(
        stderr.contains("AZURE_DOUBLE_RANDOM_SEED is 0x2a, which isn't a seed."),
        "{stderr}"
    );
}
