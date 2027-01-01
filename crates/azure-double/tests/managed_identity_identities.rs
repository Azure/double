//! User-assigned managed identities through Resource Manager, as the pinned specification of
//! `Microsoft.ManagedIdentity` at api-version 2024-11-30 describes them. `az identity` in Azure
//! CLI 2.94.1 sends api-version 2025-05-31-preview, and `az identity federated-credential`
//! in Azure CLI 2.90.0 sends 2025-01-31-preview.

use serde_json::{Value, json};

use crate::support::authority::{form, random, send as post};
use crate::support::instance::Instance;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const GROUP: &str = "identity-group";
const VERSION: &str = "2024-11-30";
const CLI_VERSION: &str = "2025-05-31-preview";

/// Resource Manager on an instance, signed in to a tenant that owns [`SUBSCRIPTION`] and the
/// resource group [`GROUP`].
struct Arm {
    server: Instance,
    token: String,
}

impl Arm {
    fn start() -> Self {
        let server = Instance::start(BIN, &[]);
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
        let (status, body) = arm.send("PUT", &group(GROUP), &json!({"location": "westus"}));
        assert_eq!(status, 201, "{body}");
        arm
    }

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

    /// Creates the identity `name` in [`GROUP`] and returns it.
    fn create(&self, name: &str) -> Value {
        let (status, body) = self.send("PUT", &path(name), &json!({"location": "westus2"}));
        assert_eq!(status, 201, "{body}");
        body
    }

    /// The names of every identity in the list at `first`, following each `nextLink`, and the
    /// number of pages.
    fn listed(&self, first: &str) -> (Vec<String>, usize) {
        let origin = self.server.endpoint("resourceManager").to_owned();
        let mut next = first.to_owned();
        let version = first.split_once('?').expect("an api-version").1;
        let (mut names, mut pages) = (Vec::new(), 0);
        loop {
            let (status, body) = self.send("GET", &next, &Value::Null);
            assert_eq!(status, 200, "{body}");
            pages += 1;
            for identity in body["value"].as_array().expect("a value array") {
                names.push(identity["name"].as_str().expect("a name").to_owned());
            }
            let Some(link) = body["nextLink"].as_str() else {
                return (names, pages);
            };
            assert!(link.contains(version), "{link} changes the {version}");
            link.strip_prefix(origin.trim_end_matches('/'))
                .unwrap_or_else(|| panic!("{link} isn't on {origin}"))
                .clone_into(&mut next);
        }
    }
}

fn group(name: &str) -> String {
    format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/{name}?api-version=2024-11-01")
}

/// The path of the identity `name` in [`GROUP`].
fn path(name: &str) -> String {
    format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/{name}?api-version={VERSION}"
    )
}

fn assert_error(answer: &(u16, Value), status: u16, code: &str) {
    assert_eq!(answer.0, status, "{}", answer.1);
    assert_eq!(answer.1["error"]["code"], code, "{}", answer.1);
}

fn is_guid(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        text.len() == 36
            && text.char_indices().all(|(index, digit)| {
                matches!(index, 8 | 13 | 18 | 23) == (digit == '-')
                    && (digit == '-' || digit.is_ascii_hexdigit())
            })
    })
}

// covers: managed-identity UserAssignedIdentities_CreateOrUpdate
// covers: managed-identity UserAssignedIdentities_Get
#[test]
fn an_identity_keeps_its_ids_across_writes_and_reads() {
    let arm = Arm::start();
    let (status, created) = arm.send(
        "PUT",
        &path("builder"),
        &json!({"location": "West US 2", "tags": {"team": "a"}}),
    );
    assert_eq!(status, 201, "{created}");
    assert_eq!(
        created["id"],
        format!(
            "/subscriptions/{SUBSCRIPTION}/resourceGroups/{GROUP}/providers/Microsoft.ManagedIdentity/userAssignedIdentities/builder"
        )
    );
    assert_eq!(created["name"], "builder");
    assert_eq!(
        created["type"],
        "Microsoft.ManagedIdentity/userAssignedIdentities"
    );
    assert_eq!(created["location"], "West US 2");
    assert_eq!(created["tags"], json!({"team": "a"}));
    let properties = &created["properties"];
    assert_eq!(properties["tenantId"], TENANT);
    assert!(is_guid(&properties["principalId"]), "{created}");
    assert!(is_guid(&properties["clientId"]), "{created}");
    assert_ne!(properties["principalId"], properties["clientId"]);

    let (status, repeated) = arm.send(
        "PUT",
        &path("BUILDER"),
        &json!({"location": "westus2", "properties": properties}),
    );
    assert_eq!(status, 200, "{repeated}");
    assert_eq!(repeated["properties"], *properties);
    assert_eq!(repeated["name"], "builder");
    assert_eq!(repeated["tags"], json!({}), "a PUT replaces the tags");
    assert_eq!(properties["isolationScope"], "None");
    assert!(
        properties.get("assignmentRestrictions").is_none(),
        "{created}"
    );

    let read = arm.send("GET", &path("Builder"), &Value::Null);
    assert_eq!(read, (200, repeated));

    let other = arm.create("other");
    assert_ne!(
        other["properties"]["principalId"],
        properties["principalId"]
    );
    assert_ne!(other["properties"]["clientId"], properties["clientId"]);
}

/// No pinned contract or recording gives Azure's answer to a write that names another region.
#[test]
fn a_write_that_changes_the_region_is_not_implemented() {
    let arm = Arm::start();
    let created = arm.create("builder");
    for (method, operation) in [
        ("PUT", "UserAssignedIdentities_CreateOrUpdate"),
        ("PATCH", "UserAssignedIdentities_Update"),
    ] {
        let body = json!({"location": "eastus", "tags": {"team": "b"}});
        let refused = arm.send(method, &path("builder"), &body);
        assert_error(&refused, 501, "NotImplemented");
        let message = refused.1["error"]["message"].as_str().expect("a message");
        assert!(message.contains(operation), "{method}: {message}");
        assert!(message.contains("location"), "{method}: {message}");
    }
    assert_eq!(
        arm.send("GET", &path("builder"), &Value::Null),
        (200, created)
    );
}

/// Only the literal `api-version` key selects the version, so a percent-encoded key beside it
/// changes neither the fields of an answer nor the version of a `nextLink`.
#[test]
fn the_admitted_api_version_decides_the_response() {
    let arm = Arm::start();
    // One more than a page holds.
    for index in 0..101 {
        arm.create(&format!("id-{index:03}"));
    }
    for (admitted, other, restricted) in
        [(VERSION, CLI_VERSION, false), (CLI_VERSION, VERSION, true)]
    {
        let query = format!("?api%2Dversion={other}&api-version={admitted}");
        let identity = path("id-000").replace(&format!("?api-version={VERSION}"), &query);
        let list = path("x").replace(&format!("/x?api-version={VERSION}"), &query);

        for (method, body) in [
            ("GET", Value::Null),
            ("PUT", json!({"location": "westus2"})),
            ("PATCH", json!({})),
        ] {
            let (status, answer) = arm.send(method, &identity, &body);
            assert_eq!(status, 200, "{method}: {answer}");
            assert_eq!(
                answer["properties"].get("assignmentRestrictions").is_some(),
                restricted,
                "{method} at {admitted}: {answer}"
            );
        }

        let (status, page) = arm.send("GET", &list, &Value::Null);
        assert_eq!(status, 200, "{page}");
        assert_eq!(
            page["value"][0]["properties"]
                .get("assignmentRestrictions")
                .is_some(),
            restricted,
            "list at {admitted}"
        );
        let link = page["nextLink"].as_str().expect("a nextLink");
        assert!(
            link.contains(&format!("?api-version={admitted}&")),
            "{link} at {admitted}"
        );
    }
}

// covers: managed-identity UserAssignedIdentities_Update
#[test]
fn a_patch_replaces_the_tags_and_keeps_the_rest() {
    let arm = Arm::start();
    let created = arm.create("builder");
    assert_eq!(created["tags"], json!({}), "{created}");

    for (method, operation) in [
        ("PATCH", "UserAssignedIdentities_Update"),
        ("PUT", "UserAssignedIdentities_CreateOrUpdate"),
    ] {
        let body = json!({"location": "westus2", "properties": {"isolationScope": "Regional"}});
        let (status, refused) = arm.send(method, &path("builder"), &body);
        assert_eq!(status, 501, "{refused}");
        let message = refused["error"]["message"].as_str().expect("a message");
        assert!(message.contains(operation), "{method}: {message}");
    }

    let (status, tagged) = arm.send("PATCH", &path("builder"), &json!({"tags": {"team": "b"}}));
    assert_eq!(status, 200, "{tagged}");
    let mut expected = created;
    expected["tags"] = json!({"team": "b"});
    assert_eq!(tagged, expected);

    let (status, unchanged) = arm.send("PATCH", &path("builder"), &json!({}));
    assert_eq!(status, 200, "{unchanged}");
    assert_eq!(unchanged, expected);
    assert_eq!(
        arm.send("GET", &path("builder"), &Value::Null),
        (200, expected)
    );

    assert_error(
        &arm.send("PATCH", &path("absent"), &json!({"tags": {}})),
        404,
        "ResourceNotFound",
    );
}

// covers: managed-identity UserAssignedIdentities_Delete
#[test]
fn a_deleted_identity_is_gone() {
    let arm = Arm::start();
    let created = arm.create("builder");
    assert_eq!(
        arm.send("DELETE", &group(GROUP), &Value::Null).0,
        501,
        "the resource group holds the identity"
    );

    assert_eq!(arm.send("DELETE", &path("builder"), &Value::Null).0, 200);
    assert_error(
        &arm.send("GET", &path("builder"), &Value::Null),
        404,
        "ResourceNotFound",
    );
    assert_eq!(arm.send("DELETE", &path("builder"), &Value::Null).0, 204);

    let again = arm.create("builder");
    assert_ne!(
        again["properties"]["principalId"],
        created["properties"]["principalId"]
    );
}

#[test]
fn an_invalid_request_creates_nothing() {
    let arm = Arm::start();
    let invalid = arm.send("PUT", &path("builder"), &json!({"location": "narnia"}));
    assert_error(&invalid, 400, "LocationNotAvailableForResourceType");
    assert_error(
        &arm.send("PUT", &path("builder"), &json!({})),
        400,
        "LocationRequired",
    );
    assert_error(
        &arm.send(
            "PUT",
            &path("builder"),
            &json!({"location": "westus", "tags": {"team": 1}}),
        ),
        400,
        "InvalidRequestContent",
    );
    assert_error(
        &arm.send("PUT", &path("ab"), &json!({"location": "westus"})),
        400,
        "InvalidResourceName",
    );
    assert_error(
        &arm.send("GET", &path("builder"), &Value::Null),
        404,
        "ResourceNotFound",
    );
    let elsewhere = path("builder").replace(GROUP, "no-group");
    assert_error(
        &arm.send("PUT", &elsewhere, &json!({"location": "westus"})),
        404,
        "ResourceGroupNotFound",
    );
}

/// The requests of `az identity create` and `az identity update`, which sends back what it read,
/// as [this recording of Azure CLI](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/identity/tests/latest/recordings/test_identity_management.yaml#L127-L149)
/// shows them.
#[test]
fn the_azure_cli_api_version_is_served() {
    let arm = Arm::start();
    let identity = path("builder").replace(VERSION, CLI_VERSION);
    let (status, created) = arm.send("PUT", &identity, &json!({"location": "westus"}));
    assert_eq!(status, 201, "{created}");
    assert_eq!(created["tags"], json!({}), "{created}");
    assert_eq!(created["properties"]["isolationScope"], "None");
    let empty = json!({"providers": []});
    assert_eq!(created["properties"]["assignmentRestrictions"], empty);
    assert_eq!(
        arm.send("GET", &identity, &Value::Null),
        (200, created.clone())
    );
    let (status, updated) = arm.send(
        "PATCH",
        &identity,
        &json!({"location": "westus", "tags": {"team": "b"},
            "properties": {"assignmentRestrictions": empty, "isolationScope": "None"}}),
    );
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["properties"], created["properties"]);
    assert_eq!(updated["tags"], json!({"team": "b"}));
    let restricted = json!({"location": "westus",
        "properties": {"assignmentRestrictions": {"providers": ["Microsoft.Compute"]}}});
    assert_eq!(arm.send("PUT", &identity, &restricted).0, 501);
    assert_eq!(arm.send("DELETE", &identity, &Value::Null).0, 200);

    assert_error(
        &arm.send(
            "GET",
            &identity.replace(CLI_VERSION, "2018-11-30"),
            &Value::Null,
        ),
        400,
        "UnsupportedApiVersion",
    );
}

// covers: managed-identity UserAssignedIdentities_ListByResourceGroup
// covers: managed-identity UserAssignedIdentities_ListBySubscription
#[test]
fn lists_page_through_a_group_and_a_subscription() {
    let arm = Arm::start();
    let by_group = path("x").replace("/x?", "?");
    let by_subscription = by_group
        .replace(&format!("/resourceGroups/{GROUP}"), "")
        .replace(VERSION, CLI_VERSION);
    assert_eq!(arm.listed(&by_group), (Vec::new(), 1));

    let (status, body) = arm.send("PUT", &group("second"), &json!({"location": "westus"}));
    assert_eq!(status, 201, "{body}");
    let (status, body) = arm.send(
        "PUT",
        &path("elsewhere").replace(GROUP, "second"),
        &json!({"location": "westus"}),
    );
    assert_eq!(status, 201, "{body}");
    // One more than a page holds.
    let names: Vec<String> = (0..101).map(|index| format!("id-{index:03}")).collect();
    for name in &names {
        arm.create(name);
    }

    assert_eq!(arm.listed(&by_group), (names.clone(), 2));
    let (listed, pages) = arm.listed(&by_subscription);
    assert_eq!(pages, 2);
    assert_eq!(listed.len(), 102);
    assert!(listed.contains(&"elsewhere".to_owned()));
    assert!(names.iter().all(|name| listed.contains(name)));

    assert_error(
        &arm.send("GET", &by_group.replace(GROUP, "no-group"), &Value::Null),
        404,
        "ResourceGroupNotFound",
    );
}

const ISSUER: &str = "https://token.actions.githubusercontent.com";
const AUDIENCE: &str = "api://AzureADTokenExchange";
/// The api-version that `az identity federated-credential` sends.
const CREDENTIAL_CLI_VERSION: &str = "2025-01-31-preview";

/// The path of `suffix` under the federated identity credentials of the identity `identity`.
fn credentials(identity: &str, suffix: &str) -> String {
    path(identity).replace('?', &format!("/federatedIdentityCredentials{suffix}?"))
}

fn federated(subject: &str) -> Value {
    json!({"properties": {"issuer": ISSUER, "subject": subject, "audiences": [AUDIENCE]}})
}

// covers: managed-identity FederatedIdentityCredentials_CreateOrUpdate
// covers: managed-identity FederatedIdentityCredentials_Get
#[test]
fn a_federated_credential_is_created_read_and_replaced() {
    let arm = Arm::start();
    let identity = arm.create("builder");
    let main = credentials("builder", "/Main");

    let created = arm.send(
        "PUT",
        &main,
        &federated("repo:contoso/app:ref:refs/heads/main"),
    );
    assert_eq!(created.0, 201, "{}", created.1);
    let id = identity["id"].as_str().expect("an ID");
    assert_eq!(
        created.1,
        json!({
            "id": format!("{id}/federatedIdentityCredentials/Main"),
            "name": "Main",
            "type": "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials",
            "properties": {
                "issuer": ISSUER,
                "subject": "repo:contoso/app:ref:refs/heads/main",
                "audiences": [AUDIENCE],
            },
        })
    );
    for version in [VERSION, CREDENTIAL_CLI_VERSION, CLI_VERSION] {
        let read = arm.send("GET", &main.replace(VERSION, version), &Value::Null);
        assert_eq!(read, (200, created.1.clone()));
    }
    let unsupported = arm.send("GET", &main.replace(VERSION, "2023-01-31"), &Value::Null);
    assert_error(&unsupported, 400, "UnsupportedApiVersion");

    let replaced = arm.send("PUT", &credentials("builder", "/main"), &federated("other"));
    assert_eq!(replaced.0, 200, "{}", replaced.1);
    assert_eq!(replaced.1["name"], "Main");
    assert_eq!(replaced.1["properties"]["subject"], "other");

    // A write of the identity keeps its credentials.
    let (status, _) = arm.send("PUT", &path("builder"), &json!({"location": "westus2"}));
    assert_eq!(status, 200);
    assert_eq!(arm.send("GET", &main, &Value::Null), (200, replaced.1));
}

// covers: managed-identity FederatedIdentityCredentials_Delete
#[test]
fn a_deleted_federated_credential_is_gone() {
    let arm = Arm::start();
    arm.create("builder");
    let main = credentials("builder", "/main");
    let missing = arm.send("GET", &main, &Value::Null);
    assert_error(&missing, 404, "ResourceNotFound");

    assert_eq!(arm.send("PUT", &main, &federated("main")).0, 201);
    assert_eq!(arm.send("DELETE", &main, &Value::Null), (200, Value::Null));
    assert_error(
        &arm.send("GET", &main, &Value::Null),
        404,
        "ResourceNotFound",
    );
    assert_eq!(arm.send("DELETE", &main, &Value::Null), (204, Value::Null));

    // An identity created again with the same name has none of the earlier credentials.
    assert_eq!(arm.send("PUT", &main, &federated("main")).0, 201);
    assert_eq!(arm.send("DELETE", &path("builder"), &Value::Null).0, 200);
    for (method, target) in [
        ("GET", "/main"),
        ("GET", ""),
        ("PUT", "/main"),
        ("DELETE", "/main"),
    ] {
        let answer = arm.send(method, &credentials("builder", target), &federated("main"));
        assert_error(&answer, 404, "ParentResourceNotFound");
    }
    arm.create("builder");
    let listed = arm.send("GET", &credentials("builder", ""), &Value::Null);
    assert_eq!(listed, (200, json!({"value": []})));
}

// covers: managed-identity FederatedIdentityCredentials_List
#[test]
fn federated_credentials_are_listed_by_name_and_paged() {
    let arm = Arm::start();
    arm.create("builder");
    arm.create("runner");
    for name in ["c", "a", "B"] {
        let target = credentials("builder", &format!("/{name}-credential"));
        assert_eq!(arm.send("PUT", &target, &federated(name)).0, 201);
    }
    let all = credentials("builder", "");
    let names = ["a-credential", "B-credential", "c-credential"];

    let (listed, pages) = arm.listed(&all);
    assert_eq!((listed, pages), (names.map(String::from).to_vec(), 1));
    let (listed, pages) = arm.listed(&format!("{all}&$top=2"));
    assert_eq!((listed, pages), (names.map(String::from).to_vec(), 2));
    assert_eq!(arm.listed(&format!("{all}&$top=3")).1, 1);
    assert_eq!(arm.listed(&credentials("runner", "")).0, [""; 0]);

    for refused in ["$top=0", "$top=two", "$skiptoken=%2F"] {
        let answer = arm.send("GET", &format!("{all}&{refused}"), &Value::Null);
        assert_error(&answer, 501, "NotImplemented");
    }
}

#[test]
fn a_refused_federated_credential_changes_nothing() {
    let arm = Arm::start();
    arm.create("builder");
    let held = credentials("builder", "/held");
    assert_eq!(arm.send("PUT", &held, &federated("held")).0, 201);
    let with = |field: &str, value: Value| {
        let mut body = federated("new");
        body["properties"][field] = value;
        body
    };
    let empty = "Federated Identity Credential from HTTP body has empty properties";
    let audience = "Federated identity credentials must have exactly one audience.";
    let duplicate = "Issuer and subject combination already exists for this Managed Identity.";
    for (body, message) in [
        (json!({}), empty),
        (with("issuer", Value::Null), empty),
        (with("subject", json!("")), empty),
        (with("audiences", Value::Null), empty),
        (with("audiences", json!([])), audience),
        (with("audiences", json!([AUDIENCE, "other"])), audience),
        (federated("held"), duplicate),
    ] {
        let answer = arm.send("PUT", &credentials("builder", "/new"), &body);
        assert_error(&answer, 400, "BadRequest");
        assert_eq!(answer.1["error"]["message"], message, "{body}");
    }
    for name in ["ab", "-ab", "a.b", &"a".repeat(121)] {
        let target = credentials("builder", &format!("/{name}"));
        let answer = arm.send("PUT", &target, &federated("new"));
        assert_error(&answer, 400, "BadRequest");
        assert_eq!(
            answer.1["error"]["message"],
            format!("Federated Identity Credential name '{name}' is invalid.")
        );
    }
    for body in [
        json!([]),
        json!({"properties": "text"}),
        with("subject", json!(1)),
        with("audiences", json!("text")),
    ] {
        let answer = arm.send("PUT", &credentials("builder", "/new"), &body);
        assert_error(&answer, 400, "InvalidRequestContent");
    }
    for body in [
        with("issuer", json!("http://issuer.example")),
        with("issuer", json!("https://")),
        with("issuer", json!("https:///path")),
        with("subject", json!("a".repeat(601))),
        with("subject", json!("repo:contoso/*")),
        with(
            "claimsMatchingExpression",
            json!({"languageVersion": 1, "value": "claims"}),
        ),
    ] {
        let answer = arm.send("PUT", &credentials("builder", "/new"), &body);
        assert_error(&answer, 501, "NotImplemented");
    }
    assert_eq!(arm.listed(&credentials("builder", "")).0, ["held"]);
}

#[test]
fn an_identity_holds_twenty_federated_credentials() {
    let arm = Arm::start();
    arm.create("builder");
    let target = |index| credentials("builder", &format!("/credential-{index}"));
    for index in 0..20 {
        let subject = if index == 0 {
            "a".repeat(600)
        } else {
            index.to_string()
        };
        assert_eq!(arm.send("PUT", &target(index), &federated(&subject)).0, 201);
    }
    let extra = arm.send("PUT", &target(20), &federated("20"));
    assert_error(&extra, 501, "NotImplemented");
    assert_eq!(arm.send("PUT", &target(3), &federated("other")).0, 200);
    assert_eq!(arm.send("DELETE", &target(3), &Value::Null).0, 200);
    assert_eq!(arm.send("PUT", &target(20), &federated("20")).0, 201);
}
