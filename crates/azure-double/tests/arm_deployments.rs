//! The HTTP tests of Azure Resource Manager template deployments at resource group scope:
//! deployment create, read, list and delete, deployment operation status, and the deployment
//! operations list. The service registry lists this file among Resource Manager's paths, so a
//! build of the deployments service adds its tests here without changing the shared list of
//! test modules in `main.rs`.
//!
//! The operations are the `Deployments` and `DeploymentOperations` operations of
//! `Microsoft.Resources` at api-version 2025-04-01, in
//! [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/deployments/stable/2025-04-01/deployments.json).
//! The recordings that the tests name are the Azure CLI's, in
//! [azure-cli@5af7f6b7](https://github.com/Azure/azure-cli/tree/5af7f6b7cc7c74fb9432db9b5f1718882d0b359f/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings).
//! Each test starts its own instance, imports a tenant with a generated client secret, creates
//! the group `rg-deploy` in `westus` and sends requests with a token from the instance's own
//! authority.

use crate::support::authority;
use crate::support::instance;
use authority::{Answer, form, random, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const GROUP: &str = "rg-deploy";
const VERSION: &str = "api-version=2025-04-01";
const VAULT_VERSION: &str = "api-version=2026-05-15";

/// The instant at which each test stops its clock.
const START: &str = "2030-01-02T03:04:05Z";

struct Server {
    instance: Instance,
    token: String,
}

impl Server {
    /// Stops the clock of a new instance, imports the tenant, gets a token and creates
    /// [`GROUP`] in `westus`.
    fn start() -> Self {
        let instance = Instance::start(BIN, &[]);
        instance.run_json(&["time", "stop"]);
        instance.run_json(&["time", "set", "--instant", START]);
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
            "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "Orders"}]
        });
        let imported = send(
            instance.endpoint("portal"),
            "POST",
            "/api/management/tenants",
            &json!({"document": tenant}).to_string(),
            &[],
        );
        assert_eq!(imported.status, 200, "{}", imported.body);
        let issued = send(
            instance.endpoint("authority"),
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
        let server = Self { instance, token };
        let created = server.send(
            "PUT",
            &format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}?api-version=2024-11-01"),
            &json!({"location": "westus"}),
            true,
        );
        assert_eq!(created.status, 201, "{}", created.body);
        server
    }

    fn send(&self, method: &str, path: &str, body: &Value, signed: bool) -> Answer {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        self.send_text(method, path, &body, signed)
    }

    fn send_text(&self, method: &str, path: &str, body: &str, signed: bool) -> Answer {
        let bearer = format!("Bearer {}", self.token);
        let mut headers = vec![
            ("Accept", "application/json"),
            ("Content-Type", "application/json"),
        ];
        if signed {
            headers.push(("Authorization", &bearer));
        }
        send(
            self.instance.endpoint("resourceManager"),
            method,
            path,
            body,
            &headers,
        )
    }

    /// Sends `method` to the deployment `name` in `group`, with `suffix` after its path.
    fn deployment(
        &self,
        method: &str,
        group: &str,
        name: &str,
        suffix: &str,
        body: &Value,
    ) -> Answer {
        self.send(
            method,
            &format!(
                "/subscriptions/{SUBSCRIPTION}/resourceGroups/{group}/providers/Microsoft.Resources/deployments/{name}{suffix}?{VERSION}"
            ),
            body,
            true,
        )
    }

    /// The status of a read of the vault `name` in [`GROUP`].
    fn vault(&self, name: &str) -> u16 {
        self.send(
            "GET",
            &format!(
                "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.KeyVault/vaults/{name}?{VAULT_VERSION}"
            ),
            &Value::Null,
            true,
        )
        .status
    }

    /// Sends a body as it is to the deployment `name` in [`GROUP`].
    fn raw(&self, method: &str, name: &str, suffix: &str, body: &str) -> Answer {
        let path = format!("{}{suffix}?{VERSION}", deployment_id(name));
        self.send_text(method, &path, body, true)
    }

    /// Follows the link in the header `name` of `answer`.
    fn poll(&self, answer: &Answer, name: &str) -> Answer {
        let link = answer.header(name).expect("a link to poll");
        let path = link
            .strip_prefix(
                self.instance
                    .endpoint("resourceManager")
                    .trim_end_matches('/'),
            )
            .expect("a link on this server");
        self.send("GET", path, &Value::Null, true)
    }

    /// The operations of the deployment `name`, or the one that `suffix` names.
    fn operations(&self, name: &str, suffix: &str) -> Answer {
        self.send(
            "GET",
            &format!(
                "/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}/deployments/{name}/operations{suffix}?{VERSION}"
            ),
            &Value::Null,
            true,
        )
    }

    /// The list of [`GROUP`], whose path ends with `end`, with `query` after the api-version.
    fn list(&self, end: &str, query: &str) -> Answer {
        self.send(
            "GET",
            &format!(
                "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.Resources/deployments{end}?{VERSION}{query}"
            ),
            &Value::Null,
            true,
        )
    }

    /// The list that the released clients ask for, with a slash at the end of its path.
    fn listed(&self, query: &str) -> Value {
        let listed = self.list("/", query);
        assert_eq!(listed.status, 200, "{}", listed.body);
        listed.json()
    }
}

/// A template that deploys one vault, with `vault_name` as its `variables.vaultName`.
fn template(vault_name: &str) -> Value {
    json!({
        "$schema": "https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#",
        "contentVersion": "1.0.0.0",
        "parameters": {
            "vaultPrefix": {"type": "string", "defaultValue": "kv"},
            "skuName": {"type": "string", "defaultValue": "standard"},
            "nameSeed": {"type": "string"},
            "tenantId": {"type": "string"}
        },
        "variables": {"vaultName": vault_name},
        "resources": [{
            "type": "Microsoft.KeyVault/vaults",
            "apiVersion": "2026-05-15",
            "name": "[variables('vaultName')]",
            "location": "[resourceGroup().location]",
            "properties": {
                "tenantId": "[parameters('tenantId')]",
                "sku": {"family": "A", "name": "[parameters('skuName')]"},
                "enableRbacAuthorization": true,
                "accessPolicies": []
            }
        }],
        "outputs": {
            "vaultName": {"type": "string", "value": "[variables('vaultName')]"},
            "vaultId": {"type": "string",
                "value": "[resourceId('Microsoft.KeyVault/vaults', variables('vaultName'))]"},
            "subscriptionId": {"type": "string", "value": "[subscription().subscriptionId]"},
            "location": {"type": "string", "value": "[resourceGroup().location]"},
            "skuName": {"type": "string", "value": "[parameters('skuName')]"}
        }
    })
}

const FIXED: &str = "[concat(parameters('vaultPrefix'), parameters('nameSeed'))]";

/// A deployment's content in `Incremental` mode, with `nameSeed` and the tenant as parameters.
fn content(template: &Value, seed: &str) -> Value {
    json!({"properties": {"mode": "Incremental", "template": template, "parameters": {
        "nameSeed": {"value": seed}, "tenantId": {"value": TENANT}}}})
}

const TYPE: &str = "Microsoft.KeyVault/vaults";

fn vault_id(name: &str) -> String {
    format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/{TYPE}/{name}")
}

fn deployment_id(name: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.Resources/deployments/{name}"
    )
}

/// A vault resource of a template, with a literal name.
fn vault(name: &str) -> Value {
    json!({
        "type": TYPE, "apiVersion": "2026-05-15", "name": name, "location": "westus",
        "properties": {"tenantId": TENANT, "sku": {"family": "A", "name": "standard"},
            "enableRbacAuthorization": true, "accessPolicies": []}
    })
}

/// The content of a deployment of `resources`, with `parts` as other members of its template.
fn deploying(resources: &Value, parts: &Value) -> Value {
    let mut template = json!({
        "$schema": "https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#",
        "contentVersion": "1.0.0.0",
        "resources": resources
    });
    for (name, part) in parts.as_object().expect("an object") {
        template[name] = part.clone();
    }
    json!({"properties": {"mode": "Incremental", "template": template}})
}

/// Asserts that `answer` is Azure Double's `501` and that its message names `case`.
fn assert_not_emulated(answer: &Answer, case: &str) {
    assert_eq!(answer.status, 501, "{case}: {}", answer.body);
    assert_eq!(answer.json()["error"]["code"], "NotImplemented", "{case}");
    let message = answer.json()["error"]["message"].to_string();
    assert!(message.contains(case), "{case}: {message}");
}

/// Asserts that `answer` is Resource Manager's `400 InvalidTemplate`, and returns its error.
fn invalid_template(answer: &Answer) -> Value {
    assert_eq!(answer.status, 400, "{}", answer.body);
    assert_eq!(answer.header("x-ms-failure-cause"), Some("gateway"));
    let error = answer.json()["error"].clone();
    assert_eq!(error["code"], "InvalidTemplate");
    error
}

/// A create is `201` with the accepted deployment and the link to poll, as in the Azure CLI
/// recording `test_group_deployment.yaml`. The poll and the read give the end, the vault exists
/// with the evaluated values, and the operations list holds the vault's create before the
/// evaluation of the outputs.
// covers: arm Deployments_CreateOrUpdate
// covers: arm Deployments_Get
// covers: arm DeploymentOperations_List
// covers: arm DeploymentOperations_Get
#[test]
fn a_create_deploys_the_template() {
    let server = Server::start();
    let name = "kvseed0001";
    let created = server.deployment(
        "PUT",
        GROUP,
        "Main",
        "",
        &content(&template(FIXED), "seed0001"),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let accepted = created.json();
    assert_eq!(accepted["id"], deployment_id("Main"));
    assert_eq!(accepted["name"], "Main");
    assert_eq!(accepted["type"], "Microsoft.Resources/deployments");
    let properties = &accepted["properties"];
    assert_eq!(properties["provisioningState"], "Accepted");
    assert_eq!(properties["mode"], "Incremental");
    assert_eq!(properties["duration"], "PT0S");
    assert_eq!(properties["timestamp"], START);
    assert_eq!(
        properties["parameters"],
        json!({"vaultPrefix": {"type": "String", "value": "kv"},
            "skuName": {"type": "String", "value": "standard"},
            "nameSeed": {"type": "String", "value": "seed0001"},
            "tenantId": {"type": "String", "value": TENANT}})
    );
    assert_eq!(
        properties["providers"],
        json!([{"namespace": "Microsoft.KeyVault",
            "resourceTypes": [{"resourceType": "vaults", "locations": ["westus"]}]}])
    );
    assert_eq!(properties["dependencies"], json!([]));
    assert_eq!(properties.get("outputs"), None);

    let poll = server.poll(&created, "azure-asyncoperation");
    assert_eq!(
        (poll.status, poll.json()),
        (200, json!({"status": "Succeeded"}))
    );

    let read = server.deployment("GET", GROUP, "main", "", &Value::Null);
    assert_eq!(read.status, 200, "{}", read.body);
    let read = read.json();
    assert_eq!(read["id"], deployment_id("Main"));
    let properties = &read["properties"];
    assert_eq!(properties["provisioningState"], "Succeeded");
    assert_eq!(
        properties["correlationId"],
        accepted["properties"]["correlationId"]
    );
    assert_eq!(
        properties["outputs"],
        json!({"vaultName": {"type": "String", "value": name},
            "vaultId": {"type": "String", "value": vault_id(name)},
            "subscriptionId": {"type": "String", "value": SUBSCRIPTION},
            "location": {"type": "String", "value": "westus"},
            "skuName": {"type": "String", "value": "standard"}})
    );
    assert_eq!(
        properties["outputResources"],
        json!([{"id": vault_id(name)}])
    );
    assert_eq!(server.vault(name), 200);

    let listed = server.operations("Main", "");
    assert_eq!(listed.status, 200, "{}", listed.body);
    let listed = listed.json();
    let [vault, outputs] = listed["value"].as_array().expect("a list").as_slice() else {
        panic!("two operations: {listed}");
    };
    assert_eq!(vault["properties"]["provisioningOperation"], "Create");
    assert_eq!(vault["properties"]["provisioningState"], "Succeeded");
    assert_eq!(
        vault["properties"]["targetResource"],
        json!({"id": vault_id(name), "resourceType": TYPE, "resourceName": name})
    );
    assert_eq!(
        outputs["properties"]["provisioningOperation"],
        "EvaluateDeploymentOutput"
    );
    assert_eq!(outputs["properties"]["statusCode"], "OK");
    let id = vault["operationId"].as_str().expect("an ID");
    let one = server.operations("Main", &format!("/{id}"));
    assert_eq!((one.status, &one.json()), (200, vault));
    assert_not_emulated(
        &server.operations("Main", "/0000000000000000"),
        "for an operation the deployment doesn't have",
    );
}

/// A second deployment with the same name is `200`, creates no second vault and leaves the vault
/// that its template doesn't name. The link of the first one still answers.
#[test]
fn a_deployment_can_run_again_and_leaves_other_resources() {
    let server = Server::start();
    let other = server.send(
        "PUT",
        &format!("{}?{VAULT_VERSION}", vault_id("kvother0001")),
        &json!({"location": "westus", "properties": vault("x")["properties"]}),
        true,
    );
    assert!([200, 201].contains(&other.status), "{}", other.body);
    let body = content(&template(FIXED), "seed0002");
    let first = server.deployment("PUT", GROUP, "main", "", &body);
    assert_eq!(first.status, 201, "{}", first.body);
    let second = server.deployment("PUT", GROUP, "MAIN", "", &body);
    assert_eq!(second.status, 200, "{}", second.body);
    for created in [&first, &second] {
        let poll = server.poll(created, "azure-asyncoperation");
        assert_eq!(
            (poll.status, poll.json()),
            (200, json!({"status": "Succeeded"}))
        );
    }
    assert_eq!(server.listed("")["value"].as_array().map(Vec::len), Some(1));
    for name in ["kvother0001", "kvseed0002"] {
        assert_eq!(server.vault(name), 200, "{name}");
    }
}

/// A vault's name can come from `uniqueString()`. The expected value is the one that Bicep CLI
/// 0.50.24 gives for the same two strings.
#[test]
fn a_name_can_be_a_unique_string() {
    let server = Server::start();
    let template = template(
        "[concat('kv', uniqueString(subscription().subscriptionId, resourceGroup().name))]",
    );
    let created = server.deployment("PUT", GROUP, "main", "", &content(&template, "unused"));
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(server.vault("kvvjxf52zxly5rc"), 200);
}

/// The Azure CLI sends the template as its user wrote it: with comments, unquoted names and
/// strings that go over a line break. It sends the same body to validate and to create.
#[test]
fn the_body_of_the_azure_cli_is_read() {
    let server = Server::start();
    let template =
        template(FIXED)
            .to_string()
            .replacen('{', "{ // the template\n /* of a vault */", 1);
    let body = format!(
        "{{\"properties\": {{\"parameters\": {{\"nameSeed\": {{\"value\": \"seed0003\"}}, \
         \"tenantId\": {{\"value\": \"{TENANT}\"}}}}, \"mode\": \"Incremental\", \
         template:{template}}}}}"
    );
    let validated = server.raw("POST", "cli", "/validate", &body);
    assert_eq!(validated.status, 200, "{}", validated.body);
    let created = server.raw("PUT", "cli", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(server.vault("kvseed0003"), 200);
    assert_not_emulated(
        &server.raw("PUT", "cli", "", "{\"properties\": "),
        "can't read the deployment's JSON",
    );
}

/// A validate answers with the evaluated deployment and the IDs of its resources, and creates
/// neither a vault nor a deployment.
// covers: arm Deployments_Validate
#[test]
fn a_validate_creates_nothing() {
    let server = Server::start();
    let mut body = content(&template(FIXED), "seed0004");
    body["properties"]["validationLevel"] = json!("Provider");
    let validated = server.deployment("POST", GROUP, "check", "/validate", &body);
    assert_eq!(validated.status, 200, "{}", validated.body);
    let validated = validated.json();
    assert_eq!(validated["id"], deployment_id("check"));
    let properties = &validated["properties"];
    assert_eq!(properties["provisioningState"], "Succeeded");
    assert_eq!(properties["validationLevel"], "Provider");
    assert_eq!(properties["duration"], "PT0S");
    assert_eq!(
        properties["validatedResources"],
        json!([{"id": vault_id("kvseed0004")}])
    );
    assert_eq!(server.vault("kvseed0004"), 404);
    assert_eq!(server.listed(""), json!({"value": []}));
}

/// A template that Azure refuses is `400 InvalidTemplate`, from a create and from a validate, and
/// creates nothing.
#[test]
fn an_invalid_template_creates_nothing() {
    let server = Server::start();
    let mut one = vault("kvone0001");
    one["dependsOn"] = json!(["kvtwo0001"]);
    let mut two = vault("kvtwo0001");
    two["dependsOn"] = json!(["kvone0001"]);
    let mut missing = content(&template(FIXED), "seed0005");
    missing["properties"]["parameters"]
        .as_object_mut()
        .expect("parameters")
        .remove("nameSeed");
    for (method, suffix) in [("PUT", ""), ("POST", "/validate")] {
        let send = |body: &Value| {
            invalid_template(&server.deployment(method, GROUP, "bad", suffix, body))["message"]
                .as_str()
                .expect("a message")
                .to_owned()
        };
        let syntax = send(&content(
            &template("[concat(parameters('vaultPrefix'), parameters('nameSeed')]"),
            "seed0005",
        ));
        assert!(syntax.contains("template.variables.vaultName"), "{syntax}");
        let absent = send(&missing);
        assert!(absent.contains("'nameSeed'"), "{absent}");
        let circular = send(&deploying(&json!([one, two]), &json!({})));
        assert!(
            circular.contains(&vault_id("kvone0001")) && circular.contains("ircular"),
            "{circular}"
        );
    }
    let error = invalid_template(&server.deployment("PUT", GROUP, "bad", "", &missing));
    let info = &error["additionalInfo"][0];
    assert_eq!(info["type"], "TemplateViolation");
    assert_eq!(info["info"]["lineNumber"], 1);
    assert!(info["info"]["linePosition"].as_u64() > Some(1), "{info}");
    for name in ["kvseed0005", "kvone0001", "kvtwo0001"] {
        assert_eq!(server.vault(name), 404, "{name}");
    }
    assert_eq!(server.listed(""), json!({"value": []}));
}

/// A case that Azure Double doesn't emulate is a `501` that names it, and creates nothing, even
/// when another resource of the template could be created.
#[test]
fn an_unsupported_case_is_named_and_creates_nothing() {
    let server = Server::start();
    let with = |member: &str, value: Value| {
        let mut body = deploying(&json!([vault("kvkept0001")]), &json!({}));
        body["properties"][member] = value;
        body
    };
    let resources = |second: Value| deploying(&json!([vault("kvkept0001"), second]), &json!({}));
    let output = |value: Value| {
        deploying(
            &json!([vault("kvkept0001")]),
            &json!({"outputs": {"it": {"type": "string", "value": value}}}),
        )
    };
    let mut located = with("mode", json!("Incremental"));
    located["location"] = json!("westus");
    let mut conditional = vault("kvother0001");
    conditional["condition"] = json!(true);
    for (body, case) in [
        (
            resources(json!({"type": "Microsoft.Network/publicIPAddresses",
                "apiVersion": "2024-05-01", "name": "ip"})),
            "Microsoft.Network/publicIPAddresses",
        ),
        (
            resources(json!({"type": "Microsoft.Resources/deployments",
                "apiVersion": "2025-04-01", "name": "inner"})),
            "nested deployment",
        ),
        (resources(conditional), "resources[1].condition"),
        (
            content(&template("[toLower(parameters('nameSeed'))]"), "SEED"),
            "'toLower'",
        ),
        (
            content(&template("[guid(parameters('nameSeed'))]"), "seed"),
            "'guid'",
        ),
        (with("mode", json!("Complete")), "properties.mode"),
        (with("mode", Value::Null), "properties.mode"),
        (with("mode", json!({})), "properties.mode"),
        (with("mode", json!([])), "properties.mode"),
        (with("template", Value::Null), "properties.template"),
        (with("template", json!([])), "properties.template"),
        (with("parameters", json!([])), "properties.parameters"),
        (with("parameters", json!("")), "properties.parameters"),
        (
            with("validationLevel", json!({})),
            "properties.validationLevel",
        ),
        (
            output(json!(
                "[concat(variables('nope'), reference('kvkept0001').vaultUri)]"
            )),
            "'nope'",
        ),
        (
            output(json!("[format('{5}', reference('kvkept0001').vaultUri)]")),
            "format()",
        ),
        (
            output(json!({"uri": "[reference('kvkept0001').vaultUri]"})),
            "'template.outputs.it'",
        ),
        (
            with("templateLink", json!({"uri": "https://example.com/t.json"})),
            "properties.templateLink",
        ),
        (
            with("onErrorDeployment", json!({"type": "LastSuccessful"})),
            "properties.onErrorDeployment",
        ),
        (
            with("validationLevel", json!("Template")),
            "properties.validationLevel",
        ),
        (located, "'location'"),
        (json!([]), "JSON object"),
    ] {
        for (method, suffix) in [("PUT", ""), ("POST", "/validate")] {
            let answer = server.deployment(method, GROUP, "own", suffix, &body);
            assert_not_emulated(&answer, case);
        }
    }
    let body = deploying(&json!([vault("kvkept0001")]), &json!({}));
    let twice = body
        .to_string()
        .replacen("\"mode\"", "\"Mode\":\"Complete\",\"mode\"", 1);
    assert_not_emulated(&server.raw("PUT", "own", "", &twice), "'mode'");
    let long = "n".repeat(65);
    assert_not_emulated(
        &server.deployment("PUT", GROUP, &long, "", &body),
        "1 to 64",
    );
    assert_not_emulated(
        &server.deployment("PUT", GROUP, "a%20b", "", &body),
        "1 to 64",
    );
    assert_eq!(server.vault("kvkept0001"), 404);
    assert_eq!(server.listed(""), json!({"value": []}));
}

/// A resource waits for what it depends on and for what it reads, and gets the value that the
/// provider returned.
#[test]
fn a_resource_reads_another_one() {
    let server = Server::start();
    let mut reader = vault("kvreader0001");
    reader["tags"] = json!({"uri": "[reference('kvfirst0001').vaultUri]"});
    let body = deploying(
        &json!([reader, vault("kvfirst0001")]),
        &json!({"outputs": {"uri": {"type": "string",
            "value": "[reference(resourceId('Microsoft.KeyVault/vaults', 'kvfirst0001'), '2026-05-15').vaultUri]"}}}),
    );
    let created = server.deployment("PUT", GROUP, "read", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);
    let reads = |name: &str| {
        server
            .send(
                "GET",
                &format!("{}?{VAULT_VERSION}", vault_id(name)),
                &Value::Null,
                true,
            )
            .json()
    };
    let uri = reads("kvfirst0001")["properties"]["vaultUri"].clone();
    assert!(uri.is_string(), "{uri}");
    assert_eq!(reads("kvreader0001")["tags"]["uri"], uri);
    let read = server
        .deployment("GET", GROUP, "read", "", &Value::Null)
        .json();
    assert_eq!(read["properties"]["outputs"]["uri"]["value"], uri);
    assert_eq!(
        read["properties"]["dependencies"],
        json!([{"id": vault_id("kvreader0001"), "resourceType": TYPE,
            "resourceName": "kvreader0001",
            "dependsOn": [{"id": vault_id("kvfirst0001"), "resourceType": TYPE,
                "resourceName": "kvfirst0001"}]}])
    );
}

/// A provider's refusal ends the deployment as `Failed` with the provider's error in its details,
/// leaves out the resource that depends on it, and keeps the resource that doesn't.
#[test]
fn a_refused_resource_fails_the_deployment() {
    let server = Server::start();
    let mut refused = vault("kvbad0001");
    refused["properties"]
        .as_object_mut()
        .expect("properties")
        .remove("sku");
    let direct = server.send(
        "PUT",
        &format!("{}?{VAULT_VERSION}", vault_id("kvbad0001")),
        &json!({"location": "westus", "properties": refused["properties"]}),
        true,
    );
    assert_eq!(direct.status, 400, "{}", direct.body);
    let mut waits = vault("kvwaits0001");
    waits["dependsOn"] = json!(["kvbad0001"]);
    let body = deploying(
        &json!([waits, refused, vault("kvgood0001")]),
        &json!({"outputs": {"a": {"type": "string", "value": "b"}}}),
    );
    let created = server.deployment("PUT", GROUP, "fails", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);
    let read = server
        .deployment("GET", GROUP, "fails", "", &Value::Null)
        .json();
    let properties = &read["properties"];
    assert_eq!(properties["provisioningState"], "Failed");
    assert_eq!(properties.get("outputs"), None);
    let error = &properties["error"];
    assert_eq!(error["code"], "DeploymentFailed");
    assert_eq!(error["target"], deployment_id("fails"));
    assert_eq!(error["details"], json!([direct.json()["error"]]));
    let poll = server.poll(&created, "azure-asyncoperation");
    assert_eq!(
        (poll.status, poll.json()),
        (200, json!({"status": "Failed", "error": error}))
    );
    let operations = server.operations("fails", "").json();
    let ended: Vec<(&Value, &Value)> = operations["value"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|operation| {
            let properties = &operation["properties"];
            (
                &properties["targetResource"]["resourceName"],
                &properties["statusCode"],
            )
        })
        .collect();
    assert_eq!(ended.len(), 2, "{operations}");
    assert_eq!(ended[0], (&json!("kvbad0001"), &json!("BadRequest")));
    assert_eq!(ended[1].0, "kvgood0001");
    assert_eq!(server.vault("kvgood0001"), 200);
    assert_eq!(server.vault("kvbad0001"), 404);
    assert_eq!(server.vault("kvwaits0001"), 404);
}

/// A `reference()` to a resource that doesn't exist, or to a property that the created resource
/// doesn't have, ends the deployment as `Failed`, and the resource it created stays.
#[test]
fn a_reference_that_cannot_be_read_fails_the_deployment() {
    let server = Server::start();
    for (name, value, named) in [
        ("kvlacks0001", "[reference('kvlacks0001').nope]", "'nope'"),
        (
            "kvlacks0002",
            "[reference(resourceId('Microsoft.KeyVault/vaults', 'kvnone0001'), '2026-05-15').vaultUri]",
            "kvnone0001",
        ),
    ] {
        let body = deploying(
            &json!([vault(name)]),
            &json!({"outputs": {"it": {"type": "string", "value": value}}}),
        );
        let created = server.deployment("PUT", GROUP, name, "", &body);
        assert_eq!(created.status, 201, "{}", created.body);
        let read = server
            .deployment("GET", GROUP, name, "", &Value::Null)
            .json();
        assert_eq!(read["properties"]["provisioningState"], "Failed");
        let error = &read["properties"]["error"];
        assert_eq!(error["code"], "DeploymentFailed");
        assert_eq!(error["details"][0]["code"], "NotImplemented", "{error}");
        assert!(error.to_string().contains(named), "{error}");
        assert_eq!(server.vault(name), 200);
    }
}

/// The list holds the group's deployments, and a `$filter` keeps the ones in one state.
// covers: arm Deployments_ListByResourceGroup
#[test]
fn a_group_lists_its_deployments() {
    let server = Server::start();
    let mut refused = vault("kvbad0002");
    refused["properties"] = json!({});
    for (name, resource) in [("good", vault("kvgood0002")), ("bad", refused)] {
        let body = deploying(&json!([resource]), &json!({}));
        let created = server.deployment("PUT", GROUP, name, "", &body);
        assert_eq!(created.status, 201, "{}", created.body);
    }
    let names = |query: &str| -> Vec<String> {
        server.listed(query)["value"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|one| one["name"].as_str().expect("a name").to_owned())
            .collect()
    };
    assert_eq!(names(""), ["bad", "good"]);
    assert_eq!(names("&$filter=provisioningState%20eq%20'Failed'"), ["bad"]);
    assert_eq!(
        names("&%24filter=provisioningState+eq+%27succeeded%27"),
        ["good"]
    );
    assert_eq!(
        names("&$filter=provisioningState%20eq%20'Running'"),
        Vec::<String>::new()
    );
    for (query, case) in [
        ("&$filter=provisioningState%20ne%20'Failed'", "$filter"),
        ("&$filter=", "$filter"),
        (
            "&$filter=provisioningState%20eq%20'A'&$filter=provisioningState%20eq%20'B'",
            "$filter",
        ),
        ("&$top=1", "$top"),
    ] {
        assert_not_emulated(&server.list("/", query), case);
    }
    let plain = server.list("", "");
    assert_eq!(plain.json(), server.listed(""));
}

/// A delete is `202` with a `Location` whose poll ends with `204`, as in the Azure CLI recording
/// `test_group_deployment.yaml`. It removes the deployment and keeps its vault. A delete of a
/// deployment that isn't there is the specification's `204`.
// covers: arm Deployments_Delete
#[test]
fn a_delete_keeps_the_resources() {
    let server = Server::start();
    let body = deploying(&json!([vault("kvkept0002")]), &json!({}));
    let created = server.deployment("PUT", GROUP, "gone", "", &body);
    assert_eq!(created.status, 201, "{}", created.body);
    let deleted = server.deployment("DELETE", GROUP, "gone", "", &Value::Null);
    assert_eq!((deleted.status, deleted.body.as_str()), (202, ""));
    let poll = server.poll(&deleted, "location");
    assert_eq!((poll.status, poll.body.as_str()), (204, ""));
    let read = server.deployment("GET", GROUP, "gone", "", &Value::Null);
    assert_eq!(read.status, 404, "{}", read.body);
    assert_eq!(server.vault("kvkept0002"), 200);
    let again = server.deployment("DELETE", GROUP, "gone", "", &Value::Null);
    assert_eq!((again.status, again.body.as_str()), (204, ""));
    assert_eq!(again.header("location"), None);
}

/// A missing deployment is `404 DeploymentNotFound`, and a missing group `404
/// ResourceGroupNotFound`, whose create deploys nothing.
#[test]
fn a_missing_deployment_or_group_is_not_found() {
    let server = Server::start();
    for missing in [
        server.deployment("GET", GROUP, "none", "", &Value::Null),
        server.operations("none", ""),
        server.deployment("GET", GROUP, "none", "/operationStatuses/1", &Value::Null),
    ] {
        assert_eq!(missing.status, 404, "{}", missing.body);
        assert_eq!(
            missing.json()["error"],
            json!({"code": "DeploymentNotFound",
                "message": "Deployment 'none' could not be found."})
        );
    }
    let body = content(&template(FIXED), "seed0006");
    for (method, suffix, body) in [
        ("PUT", "", &body),
        ("POST", "/validate", &body),
        ("GET", "", &Value::Null),
        ("DELETE", "", &Value::Null),
    ] {
        let missing = server.deployment(method, "rg-none", "main", suffix, body);
        assert_eq!(missing.status, 404, "{method}: {}", missing.body);
        assert_eq!(missing.json()["error"]["code"], "ResourceGroupNotFound");
    }
}

/// A group that was deleted and created again has none of its earlier deployments.
#[test]
fn a_new_group_has_no_earlier_deployment() {
    let server = Server::start();
    let created = server.deployment("PUT", GROUP, "main", "", &deploying(&json!([]), &json!({})));
    assert_eq!(created.status, 201, "{}", created.body);
    let group =
        format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{GROUP}?api-version=2024-11-01");
    let deleted = server.send("DELETE", &group, &Value::Null, true);
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    server
        .instance
        .run_json(&["time", "set", "--instant", "2030-01-02T03:04:15Z"]);
    assert_eq!(server.poll(&deleted, "location").status, 200);
    let again = server.send("PUT", &group, &json!({"location": "westus"}), true);
    assert_eq!(again.status, 201, "{}", again.body);
    assert_eq!(server.listed(""), json!({"value": []}));
    let read = server.deployment("GET", GROUP, "main", "", &Value::Null);
    assert_eq!(read.status, 404, "{}", read.body);
}

/// Deployments with one name that run at the same time each end, and each link answers.
#[test]
fn deployments_at_the_same_time_keep_their_own_links() {
    let server = Server::start();
    let origin = server.instance.endpoint("resourceManager");
    let bearer = format!("Bearer {}", server.token);
    let path = format!("{}?{VERSION}", deployment_id("same"));
    let created: Vec<Answer> = std::thread::scope(|threads| {
        let running: Vec<_> = (0..6)
            .map(|index| {
                let (bearer, path) = (&bearer, &path);
                threads.spawn(move || {
                    let resources: Value = (0..3)
                        .map(|one| vault(&format!("kv{index}at{one}0001")))
                        .collect();
                    let body = deploying(&resources, &json!({})).to_string();
                    let headers = [
                        ("Content-Type", "application/json"),
                        ("Authorization", bearer.as_str()),
                    ];
                    send(origin, "PUT", path, &body, &headers)
                })
            })
            .collect();
        running
            .into_iter()
            .map(|one| one.join().expect("an answer"))
            .collect()
    });
    assert_eq!(created.iter().filter(|one| one.status == 201).count(), 1);
    for created in &created {
        assert!([200, 201].contains(&created.status), "{}", created.body);
        let poll = server.poll(created, "azure-asyncoperation");
        assert_eq!(poll.json(), json!({"status": "Succeeded"}));
    }
    for index in 0..6 {
        for one in 0..3 {
            assert_eq!(server.vault(&format!("kv{index}at{one}0001")), 200);
        }
    }
}

/// Resource Manager's own checks answer before the template is read: the version, then the
/// token.
#[test]
fn resource_manager_checks_answer_first() {
    let server = Server::start();
    let path = deployment_id("main");
    let body = content(&template(FIXED), "seed0007");
    let unsigned = server.send("PUT", &format!("{path}?{VERSION}"), &body, false);
    assert_eq!(unsigned.status, 401, "{}", unsigned.body);
    assert_eq!(unsigned.json()["error"]["code"], "AuthenticationFailed");
    let missing = server.send("PUT", &path, &body, true);
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_eq!(
        missing.json()["error"]["code"],
        "MissingApiVersionParameter"
    );
    let other = server.send(
        "PUT",
        &format!("{path}?api-version=2024-03-01"),
        &body,
        true,
    );
    assert_not_emulated(&other, "api-version=2025-04-01 only");
    assert_eq!(server.vault("kvseed0007"), 404);
    assert_eq!(server.listed(""), json!({"value": []}));
}
