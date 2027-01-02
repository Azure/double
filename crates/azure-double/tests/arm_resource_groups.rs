//! Resource Manager's resource groups, through a running instance: a token from the instance's
//! own sign-in authority creates and reads the groups of a subscription its tenant holds, and a
//! request that fails a gateway check changes nothing. The Key Vault vault routes declare access,
//! so the last tests show a vault request getting the same checks, in the same order.
//!
//! The operations are `ResourceGroups_CreateOrUpdate`, `ResourceGroups_Get`,
//! `ResourceGroups_CheckExistence` and `ResourceGroups_List` from
//! `Microsoft.Resources`, sent at api-version 2024-11-01 unless a test names another, in
//! [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2024-11-01/resources.json).
//! The bodies and statuses are the ones in the
//! [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml)
//! of the resource group commands. The not-found body is the gateway's answer to a group read
//! in
//! [another Azure CLI recording](https://github.com/Azure/azure-cli/blob/9e47218a137ba85eea7f952cd5bd5daa05e61761/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_no_wait.yaml#L100-L149).
//! A request that no published Azure response covers is Azure Double's own `501
//! NotImplemented`, whose message names the case.
//!
//! Every test stops the service clock at [`ISSUED`] before it issues a token, so token lifetimes
//! don't depend on the host's time.

use crate::support::authority;
use crate::support::instance;
use authority::{Answer, decode, form, random, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_TENANT: &str = "22222222-2222-4222-8222-222222222222";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const FIRST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const DISABLED: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const FOREIGN: &str = "bbbbbbbb-0000-4000-8000-000000000003";
const UNKNOWN: &str = "cccccccc-0000-4000-8000-000000000004";
const WARNED: &str = "aaaaaaaa-0000-4000-8000-000000000005";
const GONE: &str = "aaaaaaaa-0000-4000-8000-000000000006";
/// The case named in the `501` for a `$top` outside the specification's positive `int32`.
const TOP_OUT_OF_RANGE: &str = "with a $top that isn't one integer from 1 to 2147483647";
/// The case named in the `501` for a `continuation` that doesn't decode to a group name.
const MALFORMED_CURSOR: &str =
    "with a continuation that isn't lowercase hexadecimal spelling a valid group name";
/// The version Azure CLI 2.94.1 sends for resource groups.
const VERSION: &str = "api-version=2024-11-01";
/// The versions these releases send for resource groups unless their caller sets another:
/// azure-mgmt-resource 24.0.0 and 26.0.0, Azure CLI 2.94.1, and then azure-mgmt-resource 23.1.1
/// and Azure.ResourceManager 1.14.0.
const VERSIONS: [&str; 3] = ["2025-04-01", "2024-11-01", "2022-09-01"];

/// The version at which a delete and its poll aren't served, because no published response shows
/// the delete's `Location` link.
const NO_DELETE: &str = "2025-04-01";
/// The instant every test stops the service clock at before it issues a token.
const ISSUED: &str = "2030-01-02T03:04:05Z";
/// A resource ID for `managedBy`, which the REST reference describes as the ID of the resource
/// that manages the group.
const MANAGER: &str = "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/ops/providers/Microsoft.ManagedIdentity/userAssignedIdentities/manager";

struct Server {
    instance: Instance,
    secret: String,
}

impl Server {
    /// Starts an instance with two tenants, stops its clock at [`ISSUED`], and imports them.
    fn start() -> Self {
        let server = Self {
            instance: Instance::start(BIN, &[]),
            secret: random(),
        };
        server.instance.run_json(&["time", "stop"]);
        server.set_time(ISSUED);
        let subscription = |id: &str, name: &str, state: &str| json!({"subscriptionId": id, "displayName": name, "state": state});
        let tenant = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "applications": [{"id": CLIENT, "appId": CLIENT,
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": server.secret, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": "77777777-7777-4777-8777-777777777777", "appId": CLIENT},
                {"id": "88888888-8888-4888-8888-888888888888", "appId": ARM_APP,
                    "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                        "https://management.azure.com", "https://management.core.windows.net/",
                        "https://management.core.windows.net"]}],
            "subscriptions": [subscription(FIRST, "First", "Enabled"),
                subscription(DISABLED, "Disabled", "Disabled"),
                subscription(WARNED, "Warned", "Warned"),
                subscription(GONE, "Gone", "Deleted")]
        });
        let other = json!({
            "organization": {"id": OTHER_TENANT, "displayName": "Fabrikam",
                "verifiedDomains": [{"name": "fabrikam.example"}]},
            "subscriptions": [subscription(FOREIGN, "Foreign", "Enabled")]
        });
        for document in [tenant, other] {
            let imported = send(
                server.instance.endpoint("portal"),
                "POST",
                "/api/management/tenants",
                &json!({"document": document}).to_string(),
                &[],
            );
            assert_eq!(imported.status, 200, "{}", imported.body);
        }
        server
    }

    fn set_time(&self, instant: &str) {
        self.instance
            .run_json(&["time", "set", "--instant", instant]);
    }

    /// A Resource Manager token for the client, issued by the instance's authority.
    fn token(&self) -> String {
        self.token_for("https://management.azure.com/.default")
    }

    /// A token for `scope` for the client, issued by the instance's authority.
    fn token_for(&self, scope: &str) -> String {
        let issued = send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &self.secret),
                ("scope", scope),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    /// The group, method and status of each successful group write in the Activity Log after
    /// its first `skip` events.
    fn writes_after(&self, skip: usize) -> Vec<(String, String, String)> {
        let events = self.instance.run_json(&["monitor", "activity-log", "list"]);
        let text = |value: &Value| value.as_str().expect("a string").to_owned();
        events
            .as_array()
            .expect("a list of events")
            .iter()
            .skip(skip)
            .map(|event| {
                assert_eq!(
                    event["operationName"]["value"],
                    "Microsoft.Resources/subscriptions/resourceGroups/write"
                );
                assert_eq!(event["status"]["value"], "Succeeded");
                (
                    text(&event["resourceGroupName"]),
                    text(&event["httpRequest"]["method"]),
                    text(&event["properties"]["statusCode"]),
                )
            })
            .collect()
    }

    fn send(&self, method: &str, path: &str, body: &Value, token: Option<&str>) -> Answer {
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut headers = vec![("Accept", "application/json")];
        if let Some(bearer) = &bearer {
            headers.push(("Authorization", bearer));
        }
        send(
            self.instance.endpoint("resourceManager"),
            method,
            path,
            &body,
            &headers,
        )
    }

    /// Reads the group `name` in `subscription` and returns the status.
    fn read(&self, subscription: &str, name: &str, token: &str) -> u16 {
        self.send("GET", &group(subscription, name), &Value::Null, Some(token))
            .status
    }
}

fn group(subscription: &str, name: &str) -> String {
    format!("/subscriptions/{subscription}/resourcegroups/{name}?{VERSION}")
}

/// A group as Resource Manager returns it: the fields the CLI recording's create returns.
fn shown(subscription: &str, name: &str, location: &str, tags: &Value) -> Value {
    json!({
        "id": format!("/subscriptions/{subscription}/resourceGroups/{name}"),
        "name": name,
        "type": "Microsoft.Resources/resourceGroups",
        "location": location,
        "tags": tags,
        "properties": {"provisioningState": "Succeeded"}
    })
}

/// Asserts that `answer` is Azure Double's own `501` for a case no Azure response covers, and
/// that its message names `case`.
fn assert_not_emulated(answer: &Answer, case: &str) {
    assert_eq!(answer.status, 501, "{case}: {}", answer.body);
    assert_eq!(answer.json()["error"]["code"], "NotImplemented", "{case}");
    let message = answer.json()["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(message.contains(case), "{case}: {message}");
    assert_eq!(answer.header("x-ms-failure-cause"), None, "{case}");
}

/// The create is `201` and returns the group; a repeated create is `200` and returns the updated
/// group, whose tags and `managedBy` replace the stored ones, and which reads return under the
/// name in any case.
#[test]
fn a_group_is_created_read_and_updated() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "Scenario-Group");

    let created = server.send(
        "PUT",
        &path,
        &json!({"location": "westus", "tags": {"a": "b", "c": ""}, "ignored": 1}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    assert_eq!(
        created.json(),
        shown(
            FIRST,
            "Scenario-Group",
            "westus",
            &json!({"a": "b", "c": ""})
        )
    );

    let updated = server.send(
        "PUT",
        &path,
        &json!({"location": "westus", "tags": {"purpose": "after"}, "managedBy": MANAGER}),
        Some(&token),
    );
    assert_eq!(updated.status, 200, "{}", updated.body);
    let mut after = shown(
        FIRST,
        "Scenario-Group",
        "westus",
        &json!({"purpose": "after"}),
    );
    after["managedBy"] = json!(MANAGER);
    assert_eq!(updated.json(), after);

    for read in [path.clone(), group(FIRST, "scenario-group")] {
        let answer = server.send("GET", &read, &Value::Null, Some(&token));
        assert_eq!(answer.status, 200, "{read}: {}", answer.body);
        assert_eq!(answer.json(), after, "{read}");
    }

    let missing = server.send("GET", &group(FIRST, "missing"), &Value::Null, Some(&token));
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        missing.json(),
        json!({"error": {"code": "ResourceGroupNotFound",
            "message": "Resource group 'missing' could not be found."}})
    );
}

/// A create in another location than the existing group's is Azure's `409
/// InvalidResourceGroupLocation` and leaves the group as it was. A location no Azure response
/// shows a group in is Azure Double's `501`.
#[test]
fn a_create_names_only_a_proven_location_and_the_existing_one() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "placed");
    let created = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);

    let moved = server.send(
        "PUT",
        &path,
        &json!({"location": "westindia"}),
        Some(&token),
    );
    assert_eq!(moved.status, 409, "{}", moved.body);
    assert_eq!(
        moved.json(),
        json!({"error": {"code": "InvalidResourceGroupLocation",
            "message": "Invalid resource group location 'westindia'. The Resource group already exists in location 'westus'."}})
    );

    let unproven = server.send(
        "PUT",
        &group(FIRST, "elsewhere"),
        &json!({"location": "eastus"}),
        Some(&token),
    );
    assert_not_emulated(&unproven, "in location 'eastus'");
    assert_eq!(server.read(FIRST, "elsewhere", &token), 404);
    let kept = server.send("GET", &path, &Value::Null, Some(&token));
    assert_eq!(kept.json()["location"], "westus");
}

/// A write to a `Disabled` subscription is Azure's `409 ReadOnlyDisabledSubscription`, and the
/// refused write leaves no group.
#[test]
fn a_disabled_subscription_refuses_a_create_and_keeps_no_group() {
    let server = Server::start();
    let token = server.token();
    let refused = server.send(
        "PUT",
        &group(DISABLED, "blocked"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(refused.status, 409, "{}", refused.body);
    assert_eq!(
        refused.json(),
        json!({"error": {"code": "ReadOnlyDisabledSubscription", "message": format!(
            "The subscription '{DISABLED}' is disabled and therefore marked as read only. You \
             cannot perform any write actions on this subscription until it is re-enabled.")}})
    );
    assert_eq!(server.read(DISABLED, "blocked", &token), 404);
}

/// A body that isn't a group, an update that omits a stored `tags` or `managedBy`, and a create
/// of an existing group under its name in other letter case each get Azure Double's `501`, and
/// none changes the stored group.
#[test]
fn a_create_outside_the_proven_shapes_is_not_emulated() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "Scenario-Group");
    let created = server.send(
        "PUT",
        &path,
        &json!({"location": "westus", "tags": {"a": "b"}, "managedBy": MANAGER}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let stored = created.json();

    let cases = [
        (path.clone(), json!([1]), "with a body other than"),
        (
            path.clone(),
            json!({"location": "westus", "tags": {"a": 1}, "managedBy": MANAGER}),
            "with a body other than",
        ),
        (
            path.clone(),
            json!({"location": "westus", "tags": {"a": "b"}, "managedBy": null}),
            "with a body other than",
        ),
        (
            path.clone(),
            json!({"location": "westus", "managedBy": MANAGER}),
            "that omits the existing group's tags or managedBy",
        ),
        (
            path.clone(),
            json!({"location": "westus", "tags": {"a": "b"}}),
            "that omits the existing group's tags or managedBy",
        ),
        (
            group(FIRST, "scenario-group"),
            json!({"location": "westus", "tags": {"a": "b"}, "managedBy": MANAGER}),
            "with a name in other letter case",
        ),
    ];
    for (target, body, case) in cases {
        let answer = server.send("PUT", &target, &body, Some(&token));
        assert_not_emulated(&answer, case);
        let kept = server.send("GET", &path, &Value::Null, Some(&token));
        assert_eq!(kept.status, 200, "{case}: {}", kept.body);
        assert_eq!(kept.json(), stored, "{case}: {body}");
    }
}

/// A write to a `Warned` subscription and any request in a `Deleted` one have no Azure response
/// Azure Double reproduces, so each is Azure Double's `501`, and none writes a group.
#[test]
fn a_subscription_state_without_evidence_is_not_emulated() {
    let server = Server::start();
    let token = server.token();
    let body = json!({"location": "westus"});
    let warned = server.send("PUT", &group(WARNED, "g"), &body, Some(&token));
    assert_not_emulated(&warned, "in a subscription in the Warned state");
    assert_eq!(server.read(WARNED, "g", &token), 404);
    for (method, sent) in [("PUT", &body), ("GET", &Value::Null)] {
        let answer = server.send(method, &group(GONE, "g"), sent, Some(&token));
        assert_not_emulated(&answer, "in a subscription in the Deleted state");
    }
}

/// Names outside the supported subset of the naming rule get Azure Double's `501`, including
/// `½`, which Rust counts as numeric and `Char.IsLetterOrDigit` doesn't, and create nothing.
#[test]
fn a_name_outside_the_supported_subset_is_not_emulated() {
    let server = Server::start();
    let token = server.token();
    for name in ["half%C2%BD", "%C3%A9t%C3%A9", "trailing.", &"a".repeat(91)] {
        let answer = server.send(
            "PUT",
            &group(FIRST, name),
            &json!({"location": "westus"}),
            Some(&token),
        );
        assert_not_emulated(&answer, "with a name outside");
        assert_eq!(server.read(FIRST, name, &token), 404, "{name}");
    }
    let longest = "a".repeat(90);
    let created = server.send(
        "PUT",
        &group(FIRST, &longest),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
}

/// A token from another tenant, a subscription no tenant holds, a missing token, an expired token
/// and a malformed one each get the gateway's answer or Azure Double's `501`, and none writes a
/// group.
#[test]
fn a_gateway_refusal_writes_nothing() {
    let server = Server::start();
    let token = server.token();
    let body = json!({"location": "westus"});

    let foreign = server.send("PUT", &group(FOREIGN, "g"), &body, Some(&token));
    assert_eq!(foreign.status, 401, "{}", foreign.body);
    assert_eq!(
        foreign.json()["error"]["code"],
        "InvalidAuthenticationTokenTenant"
    );

    let unknown = server.send("PUT", &group(UNKNOWN, "g"), &body, Some(&token));
    assert_eq!(unknown.status, 404, "{}", unknown.body);
    assert_eq!(unknown.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        unknown.json(),
        json!({"error": {"code": "SubscriptionNotFound",
            "message": format!("The subscription '{UNKNOWN}' could not be found.")}})
    );

    let anonymous = server.send("PUT", &group(FIRST, "g"), &body, None);
    assert_eq!(anonymous.status, 401, "{}", anonymous.body);
    assert_eq!(
        anonymous.json(),
        json!({"error": {"code": "AuthenticationFailed",
            "message": "Authentication failed. The 'Authorization' header is missing."}})
    );
    let anonymous_unknown = server.send("PUT", &group(UNKNOWN, "g"), &body, None);
    assert_not_emulated(
        &anonymous_unknown,
        "without a token for a subscription that no tenant holds",
    );
    let malformed = server.send("PUT", &group(UNKNOWN, "g"), &body, Some("not-a-token"));
    assert_not_emulated(
        &malformed,
        "with a token that fails the check other than by expiring",
    );

    assert_eq!(server.read(FIRST, "g", &token), 404);
}

/// A token the instance issued is refused once the service clock passes its `exp`: the gateway's
/// `ExpiredAuthenticationToken` for a subscription a tenant holds, and Azure Double's `501` for
/// one no tenant holds. Neither writes a group.
#[test]
fn an_expired_token_writes_nothing() {
    let server = Server::start();
    let token = server.token();
    let payload = token.split('.').nth(1).expect("a JWS payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
    let exp = claims["exp"].as_i64().expect("an exp claim");
    let fresh = server.token();
    server.set_time(&instant(exp + 3600));
    let body = json!({"location": "westus"});

    let expired = server.send("PUT", &group(FIRST, "late"), &body, Some(&token));
    assert_eq!(expired.status, 401, "{}", expired.body);
    assert_eq!(expired.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        expired.json()["error"]["code"],
        "ExpiredAuthenticationToken"
    );
    let unknown = server.send("PUT", &group(UNKNOWN, "late"), &body, Some(&token));
    assert_not_emulated(
        &unknown,
        "with an expired token for a subscription that no tenant holds",
    );

    server.set_time(ISSUED);
    assert_eq!(server.read(FIRST, "late", &fresh), 404);
}

/// A missing api-version is the gateway's `MissingApiVersionParameter`. A bare `api-version`
/// field, a repeated one, and a version outside [`VERSIONS`] are Azure Double's `501`, and so is a
/// request whose token and api-version both fail. None writes a group.
#[test]
fn an_unserved_api_version_writes_nothing() {
    let server = Server::start();
    let token = server.token();
    let body = json!({"location": "westus"});
    let base = format!("/subscriptions/{FIRST}/resourcegroups/v");

    let missing = server.send("PUT", &base, &body, Some(&token));
    assert_eq!(missing.status, 400, "{}", missing.body);
    assert_eq!(missing.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        missing.json(),
        json!({"error": {"code": "MissingApiVersionParameter",
            "message": "The api-version query parameter (?api-version=) is required for all requests."}})
    );

    for (query, case) in [
        ("?api-version", "at api-version ''"),
        ("?api-version=", "at api-version ''"),
        ("?api-version=2021-04-01", "at api-version '2021-04-01'"),
        (
            "?api-version=2024-11-01&api-version=2024-11-01",
            "with more than one api-version",
        ),
        (
            "?api-version=2025-04-01&api-version=2022-09-01",
            "with more than one api-version",
        ),
    ] {
        let answer = server.send("PUT", &format!("{base}{query}"), &body, Some(&token));
        assert_not_emulated(&answer, case);
    }
    let both = server.send("PUT", &base, &body, None);
    assert_not_emulated(&both, "when both the token and the api-version fail");

    assert_eq!(server.read(FIRST, "v", &token), 404);
}

/// Every served operation gives the same answers at each version a released client sends, except a
/// delete and its poll, which aren't served at [`NO_DELETE`]. Each `PUT` is a
/// write event in the Activity Log, and the links a delete and a list return keep the version of
/// their request, as the `Location` of the delete does in the Azure CLI recordings at
/// [2022-09-01](https://github.com/Azure/azure-cli/blob/610453d14e73a7d6b2da5fefc5c3f1e5538e5853/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L1-L250)
/// and
/// [2024-11-01](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L1-L143).
#[test]
fn each_default_client_version_gets_the_same_answers() {
    let server = Server::start();
    let token = server.token();
    let origin = server.instance.endpoint("resourceManager");
    let on_server = |link: &str| {
        link.strip_prefix(origin.trim_end_matches('/'))
            .expect("a link on this server")
            .to_owned()
    };
    let body = json!({"location": "westus", "tags": {"a": "b"}});
    let mut seconds = ISSUED_SECONDS;
    let mut logged = 0;
    for version in VERSIONS {
        let query = format!("api-version={version}");
        let send =
            |method: &str, path: &str, body: &Value| server.send(method, path, body, Some(&token));
        let groups = format!("/subscriptions/{FIRST}/resourcegroups");
        let first = format!("{groups}/first?{query}");
        for (name, status) in [("first", 201), ("second", 201), ("first", 200)] {
            let put = send("PUT", &format!("{groups}/{name}?{query}"), &body);
            assert_eq!(put.status, status, "{version} {name}: {}", put.body);
            assert_eq!(
                put.json(),
                shown(FIRST, name, "westus", &json!({"a": "b"})),
                "{version}"
            );
        }
        assert_eq!(
            server.writes_after(logged),
            [("first", "Created"), ("second", "Created"), ("first", "OK")].map(|(name, status)| (
                name.to_owned(),
                "PUT".to_owned(),
                status.to_owned()
            )),
            "{version}"
        );
        logged += 3;
        let read = send("GET", &first, &Value::Null);
        assert_eq!(read.status, 200, "{version}: {}", read.body);
        assert_eq!(
            read.json(),
            shown(FIRST, "first", "westus", &json!({"a": "b"})),
            "{version}"
        );
        assert_eq!(send("HEAD", &first, &Value::Null).status, 204, "{version}");

        let page = send("GET", &format!("{groups}?{query}&$top=1"), &Value::Null);
        assert_eq!(page.status, 200, "{version}: {}", page.body);
        assert_eq!(names(&page), ["first"], "{version}");
        let next = on_server(page.json()["nextLink"].as_str().expect("a nextLink"));
        assert!(next.contains(&format!("?{query}&")), "{version}: {next}");
        let last = send("GET", &next, &Value::Null);
        assert_eq!(last.status, 200, "{version}: {}", last.body);
        assert_eq!(names(&last), ["second"], "{version}");

        // The next version starts without these groups, so they are deleted at another one.
        let query = if version == NO_DELETE {
            "api-version=2024-11-01".to_owned()
        } else {
            query
        };
        let mut polls = Vec::new();
        for name in ["first", "second"] {
            let deleted = send("DELETE", &format!("{groups}/{name}?{query}"), &Value::Null);
            assert_eq!(deleted.status, 202, "{version}: {}", deleted.body);
            assert_eq!(deleted.body, "", "{version}");
            assert_eq!(deleted.header("retry-after"), None, "{version}");
            let link = deleted.header("location").expect("a Location").to_owned();
            assert!(link.ends_with(&format!("?{query}")), "{version}: {link}");
            let running = send("GET", &on_server(&link), &Value::Null);
            assert_eq!(running.status, 202, "{version}: {}", running.body);
            assert_eq!(running.header("location"), Some(link.as_str()), "{version}");
            polls.push(on_server(&link));
        }
        seconds += 10;
        server.set_time(&instant(seconds));
        for poll in polls {
            let done = send("GET", &poll, &Value::Null);
            assert_eq!(done.status, 200, "{version}: {}", done.body);
        }
        assert_eq!(send("HEAD", &first, &Value::Null).status, 404, "{version}");
        let missing = send("GET", &first, &Value::Null);
        assert_eq!(missing.status, 404, "{version}: {}", missing.body);
        assert_eq!(
            missing.json()["error"]["code"],
            "ResourceGroupNotFound",
            "{version}"
        );
    }
}

/// A delete at [`NO_DELETE`] and a poll at it, even of a delete that another version started, are
/// Azure Double's `501`. The delete leaves the group as it was, and the poll leaves the other
/// delete running.
#[test]
fn a_delete_at_a_version_without_a_known_link_leaves_the_group() {
    let server = Server::start();
    let token = server.token();
    let origin = server.instance.endpoint("resourceManager");
    let send = |method: &str, path: &str| server.send(method, path, &Value::Null, Some(&token));
    let case = format!("at api-version '{NO_DELETE}'");
    let kept = format!("/subscriptions/{FIRST}/resourcegroups/kept?api-version={NO_DELETE}");
    let body = json!({"location": "westus"});
    let created = server.send("PUT", &kept, &body, Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);

    assert_not_emulated(&send("DELETE", &kept), &case);
    let read = send("GET", &kept);
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(read.json(), created.json());

    let deleted = send("DELETE", &group(FIRST, "kept"));
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    let link = deleted
        .header("location")
        .and_then(|link| link.strip_prefix(origin.trim_end_matches('/')))
        .expect("a link on this server");
    let (path, _) = link.split_once('?').expect("a query");
    let poll = send("GET", &format!("{path}?api-version={NO_DELETE}"));
    assert_not_emulated(&poll, &case);
    assert_eq!(send("GET", link).status, 202);

    // The refused poll doesn't stop the delete, which finishes and removes the group.
    server.set_time(&instant(ISSUED_SECONDS + 10));
    assert_eq!(send("GET", link).status, 200);
    assert_eq!(server.read(FIRST, "kept", &token), 404);
}

/// The existence check is `204` for a group, under its name in any case, and the gateway's
/// `404` for a missing one, each without a body or a content type, as `az group exists` and
/// `az group wait` see them in the
/// [Azure CLI recording](https://github.com/Azure/azure-cli/blob/9e47218a137ba85eea7f952cd5bd5daa05e61761/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_no_wait.yaml#L150-L294).
/// A refused check keeps the refusal's status and headers and drops its body.
#[test]
fn the_existence_check_answers_with_a_status_only() {
    let server = Server::start();
    let token = server.token();
    let missing = server.send("HEAD", &group(FIRST, "probe"), &Value::Null, Some(&token));
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(missing.header("content-type"), None);
    assert_eq!(missing.body, "");

    let created = server.send(
        "PUT",
        &group(FIRST, "probe"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let present = server.send("HEAD", &group(FIRST, "PROBE"), &Value::Null, Some(&token));
    assert_eq!(present.status, 204, "{}", present.body);
    assert_eq!(present.header("x-ms-failure-cause"), None);
    assert_eq!(present.header("content-type"), None);
    assert_eq!(present.body, "");

    let anonymous = server.send("HEAD", &group(FIRST, "probe"), &Value::Null, None);
    assert_eq!(anonymous.status, 401, "{}", anonymous.body);
    assert_eq!(anonymous.header("x-ms-failure-cause"), Some("gateway"));
    assert!(
        anonymous
            .header("www-authenticate")
            .is_some_and(|challenge| challenge.contains(TENANT)),
        "{:?}",
        anonymous.headers
    );
    assert_eq!(anonymous.body, "");

    let other = server.send(
        "HEAD",
        &format!("/subscriptions/{FIRST}/resourcegroups/probe?api-version=2021-04-01"),
        &Value::Null,
        Some(&token),
    );
    assert_eq!(other.status, 501, "{}", other.body);
    assert_eq!(other.body, "");
}
/// A `$filter` as a client sends it: spaces and quotes percent-encoded.
fn encoded(filter: &str) -> String {
    filter.replace(' ', "%20").replace('\'', "%27")
}

/// Lists the groups of `subscription` with `query` after the version.
fn listed(server: &Server, subscription: &str, query: &str, token: &str) -> Answer {
    server.send(
        "GET",
        &format!("/subscriptions/{subscription}/resourcegroups?{VERSION}{query}"),
        &Value::Null,
        Some(token),
    )
}

/// The names of the groups in a list's `value`, in order.
fn names(answer: &Answer) -> Vec<String> {
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.json()["value"]
        .as_array()
        .expect("a value array")
        .iter()
        .map(|group| group["name"].as_str().expect("a name").to_owned())
        .collect()
}

/// A list returns the subscription's groups in name order, as the create returned them. The two
/// `$filter` forms `az group list --tag` sends select by tag name, in any case, and by exact
/// value, and a value may contain ` and `.
#[test]
fn a_list_selects_groups_by_tag() {
    let server = Server::start();
    let token = server.token();
    for (name, tags) in [
        ("gamma", json!({"Team": "red"})),
        ("alpha", json!({"team": "research and development"})),
        ("beta", json!({"team": "Red", "c": ""})),
        ("delta", json!({})),
    ] {
        let created = server.send(
            "PUT",
            &group(FIRST, name),
            &json!({"location": "westus", "tags": tags}),
            Some(&token),
        );
        assert_eq!(created.status, 201, "{}", created.body);
    }

    let all = listed(&server, FIRST, "", &token);
    assert_eq!(names(&all), ["alpha", "beta", "delta", "gamma"]);
    assert_eq!(
        all.json()["value"][1],
        shown(FIRST, "beta", "westus", &json!({"team": "Red", "c": ""}))
    );
    assert_eq!(all.json().get("nextLink"), None);

    for (filter, expected) in [
        ("tagname eq 'team'", vec!["alpha", "beta", "gamma"]),
        ("tagName eq 'TEAM'", vec!["alpha", "beta", "gamma"]),
        ("tagname eq 'team' and tagvalue eq 'red'", vec!["gamma"]),
        ("tagName eq 'team' and tagValue eq 'Red'", vec!["beta"]),
        (
            "tagname eq 'team' and tagvalue eq 'research and development'",
            vec!["alpha"],
        ),
        ("tagname eq 'missing'", vec![]),
    ] {
        let answer = listed(
            &server,
            FIRST,
            &format!("&$filter={}", encoded(filter)),
            &token,
        );
        assert_eq!(names(&answer), expected, "{filter}");
    }

    let other = listed(&server, DISABLED, "", &token);
    assert_eq!(names(&other), Vec::<String>::new());
}

/// A `$filter` the Azure CLI doesn't send, an empty, bare or repeated one, an empty tag value, a
/// percent-encoded field name, and Azure's `$skiptoken` each get Azure Double's `501`.
#[test]
fn a_list_option_without_evidence_is_not_emulated() {
    let server = Server::start();
    let token = server.token();
    let created = server.send(
        "PUT",
        &group(FIRST, "only"),
        &json!({"location": "westus", "tags": {"a": "b"}}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let one = format!("$filter={}", encoded("tagname eq 'a'"));
    for (query, case) in [
        ("&$filter=".to_owned(), "with a $filter other than"),
        ("&$filter".to_owned(), "with a $filter other than"),
        (
            format!("&$filter={}", encoded("tagname eq 'a' or tagvalue eq 'b'")),
            "with a $filter other than",
        ),
        (
            format!("&$filter={}", encoded("tagname eq 'it''s'")),
            "with a $filter other than",
        ),
        (
            format!("&$filter={}", encoded("tagname eq 'c' and tagvalue eq ''")),
            "with a $filter other than",
        ),
        (format!("&{one}&{one}"), "with more than one $filter"),
        (
            format!("&%24filter={}", encoded("tagname eq 'zzz'")),
            "with a percent-encoded query field name",
        ),
        ("&$skiptoken=x".to_owned(), "with $skiptoken"),
    ] {
        assert_not_emulated(&listed(&server, FIRST, &query, &token), case);
    }
}

/// A list of another tenant's subscription gets the gateway's refusal, and a list without a
/// token gets the gateway's `401`.
#[test]
fn a_list_passes_the_gateway_checks() {
    let server = Server::start();
    let token = server.token();
    let foreign = listed(&server, FOREIGN, "", &token);
    assert_eq!(foreign.status, 401, "{}", foreign.body);
    assert_eq!(
        foreign.json()["error"]["code"],
        "InvalidAuthenticationTokenTenant"
    );
    let anonymous = server.send(
        "GET",
        &format!("/subscriptions/{FIRST}/resourcegroups?{VERSION}"),
        &Value::Null,
        None,
    );
    assert_eq!(anonymous.status, 401, "{}", anonymous.body);
    assert_eq!(anonymous.json()["error"]["code"], "AuthenticationFailed");
}

/// `$top` sets the page size, and following each `nextLink` as it is returns the next groups in
/// name order with the same filter: a group the filter doesn't select, sorted after the first
/// match, never appears, a group created before the cursor between pages doesn't appear, and the
/// last page has no `nextLink`. Each link carries one cursor.
#[test]
fn a_list_pages_through_next_links() {
    let server = Server::start();
    let token = server.token();
    for (name, tags) in [
        ("a1", json!({"team": "x"})),
        ("a2", json!({})),
        ("a3", json!({"team": "x"})),
        ("a4", json!({"team": "x"})),
    ] {
        let created = server.send(
            "PUT",
            &group(FIRST, name),
            &json!({"location": "westus", "tags": tags}),
            Some(&token),
        );
        assert_eq!(created.status, 201, "{}", created.body);
    }
    let origin = server.instance.endpoint("resourceManager");
    let follow = |answer: &Answer| -> Option<Answer> {
        let link = answer.json().get("nextLink")?.as_str()?.to_owned();
        let path = link
            .strip_prefix(origin.trim_end_matches('/'))
            .expect("a link on this server");
        assert_eq!(path.matches("continuation=").count(), 1, "{path}");
        Some(server.send("GET", path, &Value::Null, Some(&token)))
    };

    let filter = format!("&$filter={}&$top=1", encoded("tagname eq 'team'"));
    let mut pages = vec![listed(&server, FIRST, &filter, &token)];
    let earlier = server.send(
        "PUT",
        &group(FIRST, "a0"),
        &json!({"location": "westus", "tags": {"team": "x"}}),
        Some(&token),
    );
    assert_eq!(earlier.status, 201, "{}", earlier.body);
    while let Some(next) = follow(pages.last().expect("a page")) {
        pages.push(next);
    }
    let selected: Vec<Vec<String>> = pages.iter().map(names).collect();
    assert_eq!(selected, [["a1"], ["a3"], ["a4"]]);

    let mut pages = vec![listed(&server, FIRST, "&$top=3", &token)];
    while let Some(next) = follow(pages.last().expect("a page")) {
        pages.push(next);
    }
    let all: Vec<Vec<String>> = pages.iter().map(names).collect();
    assert_eq!(all, [vec!["a0", "a1", "a2"], vec!["a3", "a4"]]);
}

/// A list reads `continuation` in lowercase alone, so a next link replaces that field and keeps
/// every other one as the request sent it, `Continuation` included.
#[test]
fn a_next_link_replaces_only_the_cursor_the_list_reads() {
    let server = Server::start();
    let token = server.token();
    for name in ["a1", "a2", "a3"] {
        let created = server.send(
            "PUT",
            &group(FIRST, name),
            &json!({"location": "westus"}),
            Some(&token),
        );
        assert_eq!(created.status, 201, "{}", created.body);
    }
    // The cursors name a1, and then a2.
    let page = listed(
        &server,
        FIRST,
        "&Continuation=6&continuation=6131&CONTINUATION&$top=1",
        &token,
    );
    assert_eq!(names(&page), ["a2"]);
    let page = page.json();
    let link = page["nextLink"].as_str().expect("a nextLink");
    assert!(
        link.ends_with("&Continuation=6&CONTINUATION&$top=1&continuation=6132"),
        "{link}"
    );
    let origin = server.instance.endpoint("resourceManager");
    let path = link
        .strip_prefix(origin.trim_end_matches('/'))
        .expect("a link on this server");
    let last = server.send("GET", path, &Value::Null, Some(&token));
    assert_eq!(names(&last), ["a3"]);
    assert_eq!(last.json().get("nextLink"), None);
}

/// A `$top` that isn't one integer from 1 to 2147483647, and a `continuation` that is repeated
/// or isn't lowercase hexadecimal spelling a valid group name in UTF-8, get Azure Double's `501`.
#[test]
fn a_page_option_without_evidence_is_not_emulated() {
    let server = Server::start();
    let token = server.token();
    for (query, case) in [
        ("&$top=0", TOP_OUT_OF_RANGE),
        ("&$top=-1", TOP_OUT_OF_RANGE),
        ("&$top=x", TOP_OUT_OF_RANGE),
        ("&$top=", TOP_OUT_OF_RANGE),
        ("&$top", TOP_OUT_OF_RANGE),
        ("&$top=1&$top=2", "with more than one $top"),
        ("&%24top=1", "with a percent-encoded query field name"),
        ("&continuation=6", MALFORMED_CURSOR),
        ("&continuation=6G", MALFORMED_CURSOR),
        ("&continuation=4A", MALFORMED_CURSOR),
        ("&continuation=", MALFORMED_CURSOR),
        ("&continuation=c2bd", MALFORMED_CURSOR),
        (
            "&continuation=61&continuation=62",
            "with more than one continuation",
        ),
    ] {
        assert_not_emulated(&listed(&server, FIRST, query, &token), case);
    }
}

/// The pinned specification defines `$top` as `int32`, so the largest page size served is
/// 2147483647 on every build; a larger `$top`, or `0`, gets Azure Double's `501`.
#[test]
fn a_top_outside_positive_int32_is_not_emulated() {
    let server = Server::start();
    let token = server.token();
    let created = server.send(
        "PUT",
        &group(FIRST, "a1"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    for query in ["&$top=2147483648", "&$top=0", "&$top=18446744073709551616"] {
        assert_not_emulated(&listed(&server, FIRST, query, &token), TOP_OUT_OF_RANGE);
    }
    assert_eq!(
        names(&listed(&server, FIRST, "&$top=2147483647", &token)),
        ["a1"]
    );
}

/// A `continuation` is honored whoever made it: a well-formed cursor that names a valid group,
/// even one that doesn't exist and that no `nextLink` carried, starts the page after that name.
#[test]
fn a_well_formed_cursor_is_honored_whoever_made_it() {
    let server = Server::start();
    let token = server.token();
    for name in ["a1", "a2", "a3"] {
        let created = server.send(
            "PUT",
            &group(FIRST, name),
            &json!({"location": "westus"}),
            Some(&token),
        );
        assert_eq!(created.status, 201, "{}", created.body);
    }
    // `6131` is `a1` and `613135` is `a15`, which no group has.
    assert_eq!(
        names(&listed(&server, FIRST, "&continuation=6131", &token)),
        ["a2", "a3"]
    );
    assert_eq!(
        names(&listed(&server, FIRST, "&continuation=613135", &token)),
        ["a2", "a3"]
    );
}

/// A group `PUT` is a write event in the Activity Log, named after the group. `PATCH` of a group
/// stays unrouted, a `HEAD` isn't a write, and the Activity Log leaves out `202 Accepted`
/// answers, so none of them, and no group `DELETE`, is an event.
#[test]
fn a_group_write_is_in_the_activity_log() {
    let server = Server::start();
    let token = server.token();
    let created = server.send(
        "PUT",
        &group(FIRST, "logged"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let patched = server.send("PATCH", &group(FIRST, "logged"), &json!({}), Some(&token));
    assert_eq!(patched.status, 405, "{}", patched.body);
    let checked = server.send("HEAD", &group(FIRST, "logged"), &Value::Null, Some(&token));
    assert_eq!(checked.status, 204);
    let deleted = server.send(
        "DELETE",
        &group(FIRST, "logged"),
        &Value::Null,
        Some(&token),
    );
    assert_eq!(deleted.status, 202, "{}", deleted.body);

    let events = server
        .instance
        .run_json(&["monitor", "activity-log", "list"]);
    let events = events.as_array().expect("a list of events");
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(
        event["operationName"]["value"],
        "Microsoft.Resources/subscriptions/resourceGroups/write"
    );
    assert_eq!(
        event["resourceId"],
        format!("/subscriptions/{FIRST}/resourceGroups/logged")
    );
    assert_eq!(event["resourceGroupName"], "logged");
    assert_eq!(event["status"]["value"], "Succeeded");
    assert_eq!(event["httpRequest"]["method"], "PUT");
    assert_eq!(event["properties"]["statusCode"], "Created");
}

/// The Unix time of [`ISSUED`].
const ISSUED_SECONDS: i64 = 1_893_553_445;

/// A group `DELETE` is `202` with an empty body, a `Location` on this server and no
/// `Retry-After`. Until 10 seconds pass on the service clock, the group reads as `Deleting`, a
/// `PUT` is `409 ResourceGroupBeingDeleted`, and each poll of the `Location` is `202` with the
/// same `Location`. From then on the poll is `200` with an empty body, a read and a check are
/// `404`, and a `PUT` creates the group again.
#[test]
fn a_group_delete_finishes_after_its_delay() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "doomed");
    let created = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);

    let deleted = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    assert_eq!(deleted.body, "");
    assert_eq!(deleted.header("retry-after"), None);
    let origin = server.instance.endpoint("resourceManager");
    let link = deleted.header("location").expect("a Location").to_owned();
    let poll = link
        .strip_prefix(origin.trim_end_matches('/'))
        .expect("a link on this server")
        .to_owned();
    let prefix = format!("/subscriptions/{FIRST}/operationresults/");
    assert!(poll.starts_with(&prefix), "{poll}");
    assert!(poll.ends_with(&format!("?{VERSION}")), "{poll}");

    let read = server.send("GET", &path, &Value::Null, Some(&token));
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(read.json()["properties"]["provisioningState"], "Deleting");
    let written = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(written.status, 409, "{}", written.body);
    assert_eq!(
        written.json(),
        json!({"error": {"code": "ResourceGroupBeingDeleted", "message":
            "The resource group 'doomed' is in deprovisioning state and cannot perform this \
             operation."}})
    );
    let running = server.send("GET", &poll, &Value::Null, Some(&token));
    assert_eq!(running.status, 202, "{}", running.body);
    assert_eq!(running.body, "");
    assert_eq!(running.header("location"), Some(link.as_str()));
    assert_eq!(running.header("retry-after"), None);

    server.set_time(&instant(ISSUED_SECONDS + 9));
    let still = server.send("GET", &poll, &Value::Null, Some(&token));
    assert_eq!(still.status, 202, "{}", still.body);
    server.set_time(&instant(ISSUED_SECONDS + 10));
    let done = server.send("GET", &poll, &Value::Null, Some(&token));
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(done.body, "");
    assert_eq!(done.header("location"), None);
    assert_eq!(server.read(FIRST, "doomed", &token), 404);
    let checked = server.send("HEAD", &path, &Value::Null, Some(&token));
    assert_eq!(checked.status, 404);
    let again = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(again.status, 201, "{}", again.body);
}

/// A delete of a group that doesn't exist, a delete with `forceDeletionTypes`, a second delete
/// while one runs, a poll of an operation this subscription didn't start, and a check while a
/// delete runs have no Azure response Azure Double reproduces, so each is Azure Double's own
/// `501`, and the refused delete leaves the group as it was.
#[test]
fn a_delete_case_without_evidence_is_not_emulated() {
    let server = Server::start();
    let token = server.token();
    let missing = server.send(
        "DELETE",
        &group(FIRST, "absent"),
        &Value::Null,
        Some(&token),
    );
    assert_not_emulated(&missing, "for a group that doesn't exist");

    let path = group(FIRST, "doomed");
    let created = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);
    for force in [
        "forceDeletionTypes=Microsoft.Compute/virtualMachines",
        "forcedeletiontypes=Microsoft.Compute/virtualMachines",
        "forceDeletionTypes=",
    ] {
        let forced = server.send(
            "DELETE",
            &format!("{path}&{force}"),
            &Value::Null,
            Some(&token),
        );
        assert_not_emulated(&forced, "with forceDeletionTypes");
        let kept = server.send("GET", &path, &Value::Null, Some(&token));
        assert_eq!(kept.status, 200, "{force}: {}", kept.body);
        assert_eq!(
            kept.json()["properties"]["provisioningState"],
            "Succeeded",
            "{force}"
        );
    }
    let deleted = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    let twice = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_not_emulated(&twice, "for a group whose delete has started");
    let checked = server.send("HEAD", &path, &Value::Null, Some(&token));
    assert_eq!(checked.status, 501);
    assert_eq!(checked.body, "");
    let listed = server.send(
        "GET",
        &format!("/subscriptions/{FIRST}/resourcegroups?{VERSION}"),
        &Value::Null,
        Some(&token),
    );
    assert_not_emulated(
        &listed,
        "while a group in the subscription has a delete in progress",
    );
    let unknown = server.send(
        "GET",
        &format!(
            "/subscriptions/{FIRST}/operationresults/00000000-0000-4000-8000-000000000000?{VERSION}"
        ),
        &Value::Null,
        Some(&token),
    );
    assert_not_emulated(&unknown, "for an operation this subscription didn't start");
}

/// Moving service time back doesn't undo a finished delete, as the clock contract in
/// `docs/design/ambient-conditions.md` keeps completed effects. The clock passes the delete's end
/// and comes back before it with no request in between: the group still reads and checks `404`,
/// the poll is still `200`, and a `PUT` creates the group again.
#[test]
fn a_finished_delete_stays_finished_when_the_clock_moves_back() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "doomed");
    let created = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);
    let deleted = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    let origin = server.instance.endpoint("resourceManager");
    let poll = deleted
        .header("location")
        .and_then(|link| link.strip_prefix(origin.trim_end_matches('/')))
        .expect("a link on this server")
        .to_owned();

    server.set_time(&instant(ISSUED_SECONDS + 10));
    server.set_time(ISSUED);

    let done = server.send("GET", &poll, &Value::Null, Some(&token));
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(done.header("location"), None);
    assert_eq!(server.read(FIRST, "doomed", &token), 404);
    let checked = server.send("HEAD", &path, &Value::Null, Some(&token));
    assert_eq!(checked.status, 404);
    let again = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(again.status, 201, "{}", again.body);
}

/// The one api-version the Key Vault vault routes serve.
const VAULT_VERSION: &str = "2026-05-15";

/// The vault `name` in the group `group` of `subscription`, at [`VAULT_VERSION`].
fn vault(subscription: &str, group: &str, name: &str) -> String {
    format!(
        "/subscriptions/{subscription}/resourceGroups/{group}/providers/Microsoft.KeyVault/vaults/{name}?api-version={VAULT_VERSION}"
    )
}

/// The specification's delete removes the group's resources, which Resource Manager here can't
/// yet ask Key Vault to do. So deleting a group that holds a vault is Azure Double's `501` before
/// anything changes: the group still reads `Succeeded` and the vault still reads. The vault's
/// request names the group with an escaped, differently cased segment, `Demo%2DGroup`, which
/// names the same group both when the write is admitted and when the delete looks for resources.
/// Once the vault is deleted, the group deletes.
#[test]
fn a_group_that_holds_a_vault_is_not_deleted() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "demo-group");
    let created = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);
    let vault = vault(FIRST, "Demo%2DGroup", "held-vault");
    let made = server.send("PUT", &vault, &vault_body(), Some(&token));
    assert_eq!(made.status, 201, "{}", made.body);

    let refused = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_not_emulated(
        &refused,
        "for a group that holds resources; Azure Double doesn't yet delete a group's resources, \
         so delete them first",
    );
    let kept = server.send("GET", &path, &Value::Null, Some(&token));
    assert_eq!(kept.status, 200, "{}", kept.body);
    assert_eq!(kept.json()["properties"]["provisioningState"], "Succeeded");
    let still = server.send("GET", &vault, &Value::Null, Some(&token));
    assert_eq!(still.status, 200, "{}", still.body);

    let removed = server.send("DELETE", &vault, &Value::Null, Some(&token));
    assert_eq!(removed.status, 200, "{}", removed.body);
    let deleted = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    server.set_time(&instant(ISSUED_SECONDS + 10));
    assert_eq!(server.read(FIRST, "demo-group", &token), 404);
}

/// While a group's delete runs, Resource Manager refuses a vault `PUT` into it, in any letter
/// case, with the `409 ResourceGroupBeingDeleted` an Azure PowerShell recording shows for a Redis
/// cache `PUT` into a group being deleted, before Key Vault writes anything. No vault exists, so
/// the delete finishes: its poll is `200` and the group is gone.
#[test]
fn a_vault_put_into_a_group_being_deleted_is_refused() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "draining");
    let created = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);
    let deleted = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    let origin = server.instance.endpoint("resourceManager");
    let poll = deleted
        .header("location")
        .and_then(|link| link.strip_prefix(origin.trim_end_matches('/')))
        .expect("a link on this server")
        .to_owned();

    for name in ["draining", "DRAINING"] {
        let vault = vault(FIRST, name, "late-vault");
        let refused = server.send("PUT", &vault, &vault_body(), Some(&token));
        assert_eq!(refused.status, 409, "{}", refused.body);
        assert_eq!(refused.header("x-ms-failure-cause"), Some("gateway"));
        assert_eq!(
            refused.json(),
            json!({"error": {"code": "ResourceGroupBeingDeleted", "message": format!(
                "The resource group '{name}' is in deprovisioning state and cannot perform \
                 this operation.")}})
        );
        let read = server.send("GET", &vault, &Value::Null, Some(&token));
        assert_eq!(read.status, 404, "{}", read.body);
    }
    let running = server.send("GET", &poll, &Value::Null, Some(&token));
    assert_eq!(running.status, 202, "{}", running.body);

    server.set_time(&instant(ISSUED_SECONDS + 10));
    let done = server.send("GET", &poll, &Value::Null, Some(&token));
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(server.read(FIRST, "draining", &token), 404);
}

/// The request log names the service whose route answered each Resource Manager request: the
/// group writes are `arm`'s, and the vault `PUT` that the gate refuses with `409
/// ResourceGroupBeingDeleted` while its group is deleted is `key-vault`'s.
#[test]
fn a_vault_put_refused_while_its_group_is_deleted_names_key_vault() {
    let server = Server::start();
    let token = server.token();
    let path = group(FIRST, "emptying");
    let created = server.send("PUT", &path, &json!({"location": "westus"}), Some(&token));
    assert_eq!(created.status, 201, "{}", created.body);
    let deleted = server.send("DELETE", &path, &Value::Null, Some(&token));
    assert_eq!(deleted.status, 202, "{}", deleted.body);
    let vault = vault(FIRST, "emptying", "late-vault");
    let refused = server.send("PUT", &vault, &vault_body(), Some(&token));
    assert_eq!(refused.status, 409, "{}", refused.body);

    let listed = server
        .instance
        .call("GET", "/api/management/requests?after=0", None, None);
    assert_eq!(listed.status, 200, "{}", listed.text());
    let listed = listed.json();
    let seen: Vec<(&str, u64, Option<&str>)> = listed
        .as_array()
        .expect("a list of entries")
        .iter()
        .filter(|entry| entry["host"] == "resourceManager")
        .map(|entry| {
            (
                entry["method"].as_str().expect("a method"),
                entry["status"].as_u64().expect("a status"),
                entry["service"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("PUT", 201, Some("arm")),
            ("DELETE", 202, Some("arm")),
            ("PUT", 409, Some("key-vault")),
        ],
        "{listed}"
    );
}

/// A vault's body: a standard vault in the first tenant whose access policy lets the client read
/// and write secrets.
fn vault_body() -> Value {
    json!({"location": "westus", "properties": {
        "tenantId": TENANT,
        "sku": {"family": "A", "name": "standard"},
        "enableRbacAuthorization": false,
        "accessPolicies": [{"tenantId": TENANT, "objectId": CLIENT,
            "permissions": {"secrets": ["all"]}}]}})
}

/// The days since 1970-01-01 as a proleptic Gregorian (year, month, day).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// A Unix time as an RFC 3339 UTC instant.
fn instant(seconds: i64) -> String {
    let (year, month, day) = civil(seconds.div_euclid(86_400));
    let of_day = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

#[test]
fn the_instant_form_is_rfc_3339() {
    // 2030-01-02T03:04:05Z.
    assert_eq!(instant(ISSUED_SECONDS), ISSUED);
}

/// A vault write that the gate admitted and that publishes while a delete of its group runs, run
/// in process against the real Resource Manager and Key Vault providers, so the test decides
/// where the write pauses without a sleep. A delete finishes at its end without waiting for the
/// write, and a delete that succeeds never leaves a readable vault: the write that publishes
/// after it is refused, and its vault isn't readable.
mod publish {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::SystemTime;

    use azure_double_ambient::ServiceClock;
    use azure_double_arm::ResourceManager;
    use azure_double_directory::Directory;
    use azure_double_keyvault::KeyVault;
    use azure_double_provider::http::{Method, StatusCode, header::LOCATION};
    use azure_double_provider::resources::{Admission, Resources, Scopes};
    use azure_double_provider::{
        Ask, Authorizer, Call, Decision, Gate, Host, Origins, Principal, Provider, Reason, Request,
        Response,
    };
    use serde_json::{Value, json};

    const TENANT: &str = "11111111-1111-4111-8111-111111111111";
    const SUB: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const GROUPS: &str = "api-version=2024-11-01";
    const VAULTS: &str = "api-version=2026-05-15";

    /// Lets every request through as one principal of the tenant, so the test needs no token.
    #[derive(Debug)]
    struct Allows;

    impl Authorizer for Allows {
        fn decide(&self, _ask: Ask<'_>) -> Decision {
            Decision::Allow {
                principal: caller(),
                reason: Reason::Provider,
            }
        }
    }

    /// The principal of the tenant every request runs as.
    fn caller() -> Principal {
        Principal::verified(
            "44444444-4444-4444-8444-444444444444".to_owned(),
            Some(TENANT.to_owned()),
        )
    }

    thread_local! {
        /// The step a pausing scope runs once, on the test's own thread, where the provider
        /// handles the request.
        static STEP: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    /// Arms the step the next pausing scope runs.
    fn arm(step: impl FnOnce() + 'static) {
        STEP.with(|slot| slot.set(Some(Box::new(step))));
    }

    /// Runs the armed step, once: it is taken before it runs, so the requests it sends pass.
    fn pause() {
        if let Some(step) = STEP.with(Cell::take) {
            step();
        }
    }

    /// Runs the armed step at the end of the gate's admission of a write. It registers after the
    /// resource groups, so the gate has already asked them: the write is admitted, and the step
    /// runs before Resource Manager's remaining checks and before the provider publishes.
    struct Admitted;

    impl Scopes for Admitted {
        fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
            pause();
            None
        }
    }

    /// One instance's Resource Manager and Key Vault over one resource index, on a stopped clock.
    struct Instance {
        arm: ResourceManager,
        vaults: KeyVault,
        resources: Resources,
        clock: ServiceClock,
        start: SystemTime,
    }

    impl Instance {
        fn new() -> Arc<Self> {
            let document = json!({
                "organization": {"id": TENANT, "displayName": "Contoso",
                    "verifiedDomains": [{"name": "contoso.example"}]},
                "subscriptions": [{"subscriptionId": SUB, "displayName": "First"}]
            });
            let directory = Directory::new();
            directory
                .import(document.as_object().expect("an object"), None)
                .expect("the tenant imports");
            let directory = Arc::new(directory);
            let clock = ServiceClock::new();
            let start = clock.stop(None).expect("a new clock stops").reading.instant;
            let resources = Resources::default();
            let arm = ResourceManager::new(Arc::clone(&directory), clock.clone())
                .with_resources(resources.clone());
            let vaults =
                KeyVault::with_clock(directory, clock.clone()).with_resources(resources.clone());
            Arc::new(Self {
                arm,
                vaults,
                resources,
                clock,
                start,
            })
        }

        /// Sends `method` to `path` with `body` on `route` of `provider`, through the gate of the
        /// instance's resource index. A route that declares access, such as a vault's, first
        /// passes Resource Manager's checks, as the server runs them, with [`caller`] as the
        /// caller of a dispatched call, so the request needs no token.
        fn send(
            &self,
            provider: &dyn Provider,
            (route, method, path): (&'static str, Method, &str),
            params: &[(&'static str, String)],
            body: &Value,
        ) -> Response {
            let body = if body.is_null() {
                Vec::new()
            } else {
                body.to_string().into_bytes()
            };
            let request: Request = azure_double_provider::http::Request::builder()
                .method(method)
                .uri(path)
                .body(body.into())
                .expect("a valid request");
            let origins = Origins::new(vec![
                (Host::Authority, "https://localhost:7400/".to_owned()),
                (Host::ResourceManager, "https://localhost:7401/".to_owned()),
                (Host::KeyVault, "https://keys.localhost:7404/".to_owned()),
            ]);
            let gate = Gate::new(Arc::new(Allows)).with_resources(self.resources.clone());
            let call = Call::new(route, params, &request, &origins, &gate);
            let Some(access) = provider.access(&call) else {
                return provider.handle(&call);
            };
            let template = provider
                .routes()
                .into_iter()
                .find(|declared| declared.id == route)
                .expect("the provider declares the route")
                .path;
            let admission = self.arm.admission();
            match admission.admit(&call, &access, template, Some(caller())) {
                Ok(principal) => provider.handle(&call.with_admitted(principal)),
                Err(refused) => refused,
            }
        }

        fn group(&self, route: &'static str, method: Method) -> Response {
            let body = if method == Method::PUT {
                json!({"location": "westus"})
            } else {
                Value::Null
            };
            self.send(
                &self.arm,
                (
                    route,
                    method,
                    &format!("/subscriptions/{SUB}/resourcegroups/g?{GROUPS}"),
                ),
                &[
                    ("subscriptionId", SUB.to_owned()),
                    ("resourceGroupName", "g".to_owned()),
                ],
                &body,
            )
        }

        fn poll(&self, location: &str) -> Response {
            let operation = location
                .split("/operationresults/")
                .nth(1)
                .and_then(|rest| rest.split('?').next())
                .expect("an operation link")
                .to_owned();
            self.send(
                &self.arm,
                (
                    "group-operation",
                    Method::GET,
                    &format!("/subscriptions/{SUB}/operationresults/{operation}?{GROUPS}"),
                ),
                &[
                    ("subscriptionId", SUB.to_owned()),
                    ("operationId", operation.clone()),
                ],
                &Value::Null,
            )
        }

        fn vault(&self, route: &'static str, method: Method) -> Response {
            let body = if method == Method::PUT {
                vault_document()
            } else {
                Value::Null
            };
            self.send_vault(route, method, &body)
        }

        /// A vault `PUT` whose vault has the tag `writer`, so a read shows which write the vault
        /// holds.
        fn vault_by(&self, writer: &str) -> Response {
            let mut body = vault_document();
            body["tags"] = json!({"writer": writer});
            self.send_vault("vault-create-or-update", Method::PUT, &body)
        }

        fn send_vault(&self, route: &'static str, method: Method, body: &Value) -> Response {
            self.send(
                &self.vaults,
                (
                    route,
                    method,
                    &format!(
                        "/subscriptions/{SUB}/resourceGroups/g/providers/Microsoft.KeyVault/vaults/vault-one?{VAULTS}"
                    ),
                ),
                &[
                    ("subscriptionId", SUB.to_owned()),
                    ("resourceGroupName", "g".to_owned()),
                    ("vaultName", "vault-one".to_owned()),
                ],
                body,
            )
        }

        /// Moves service time to the end of a delete started at the start.
        fn past_the_delete(&self) {
            self.clock
                .set(self.start + std::time::Duration::from_secs(10), None)
                .expect("the clock is set");
        }
    }

    fn location(answer: &Response) -> String {
        answer.headers()[LOCATION]
            .to_str()
            .expect("a text header")
            .to_owned()
    }

    fn error(answer: &Response) -> Value {
        serde_json::from_slice::<Value>(answer.body()).expect("a JSON body")["error"].clone()
    }

    /// The body of a vault `PUT` in the tests' tenant.
    fn vault_document() -> Value {
        json!({
            "location": "eastus",
            "properties": {
                "tenantId": TENANT,
                "sku": {"family": "A", "name": "standard"},
                "accessPolicies": [],
            },
        })
    }

    /// A vault `PUT` is admitted, then pauses before it publishes. Meanwhile the group's delete
    /// starts, service time reaches its end, and its poll is `200`. When the write goes on, the
    /// group is gone, so the `PUT` is the gateway's `404 ResourceGroupNotFound` and publishes
    /// nothing: the group, the vault and the poll all agree the delete succeeded.
    #[test]
    fn a_vault_write_admitted_before_a_delete_finishes_doesnt_publish_after_it() {
        let instance = Instance::new();
        assert_eq!(
            instance.group("group-create", Method::PUT).status(),
            StatusCode::CREATED
        );
        instance.resources.govern("zz-pause", Arc::new(Admitted));
        let polled = Rc::new(Cell::new(None));
        let (during, seen) = (Arc::clone(&instance), Rc::clone(&polled));
        arm(move || {
            let deleted = during.group("group-delete", Method::DELETE);
            assert_eq!(deleted.status(), StatusCode::ACCEPTED);
            during.past_the_delete();
            let link = location(&deleted);
            let done = during.poll(&link);
            seen.set(Some((link, done.status())));
        });

        let put = instance.vault("vault-create-or-update", Method::PUT);
        let (link, status) = polled
            .take()
            .expect("the delete ran while the write paused");
        assert_eq!(status, StatusCode::OK, "the delete succeeded");
        assert_eq!(put.status(), StatusCode::NOT_FOUND);
        assert_eq!(put.headers()["x-ms-failure-cause"], "gateway");
        assert_eq!(
            error(&put),
            json!({"code": "ResourceGroupNotFound",
                "message": "Resource group 'g' could not be found."})
        );
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::NOT_FOUND,
            "no vault outlives the delete"
        );
        assert_eq!(
            instance.group("group-get", Method::GET).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(instance.poll(&link).status(), StatusCode::OK);
    }

    /// A scope that runs its armed step once, when a write is about to publish: it registers
    /// after the resource groups, so the group has already let the write publish.
    struct Publishing;

    impl Scopes for Publishing {
        fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
            None
        }

        fn enter(&self, _path: &str, _resources: &Resources) -> Result<Option<u64>, Response> {
            pause();
            Ok(None)
        }
    }

    /// A scope that runs its armed step once, when a write has published and the resource groups
    /// haven't confirmed it: it registers before them.
    struct Published;

    impl Scopes for Published {
        fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
            None
        }

        fn confirm(
            &self,
            _path: &str,
            _admission: &Admission,
            _resources: &Resources,
        ) -> Result<(), Response> {
            pause();
            Ok(())
        }
    }

    /// The gateway's `404 ResourceGroupNotFound` for group `g`, which a write that publishes
    /// after its group's delete finished gets.
    fn assert_group_not_found(put: &Response) {
        assert_eq!(
            put.status(),
            StatusCode::NOT_FOUND,
            "{:?}",
            String::from_utf8_lossy(put.body())
        );
        assert_eq!(put.headers()["x-ms-failure-cause"], "gateway");
        assert_eq!(
            error(put),
            json!({"code": "ResourceGroupNotFound",
                "message": "Resource group 'g' could not be found."})
        );
    }

    /// A vault `PUT` is admitted and the group lets it publish before the group's delete starts,
    /// then the write pauses. The delete starts, since the group holds nothing, and finishes at
    /// its end without waiting for the paused write: its poll is `200` and the group is gone.
    /// When the write goes on, its publish is refused with the gateway's `404
    /// ResourceGroupNotFound`, and the vault isn't readable.
    #[test]
    fn a_delete_finishes_at_its_end_while_a_vault_write_in_its_group_is_paused() {
        let instance = Instance::new();
        assert_eq!(
            instance.group("group-create", Method::PUT).status(),
            StatusCode::CREATED
        );
        instance.resources.govern("zz-pause", Arc::new(Publishing));
        let seen = Rc::new(Cell::new(None));
        let (during, record) = (Arc::clone(&instance), Rc::clone(&seen));
        arm(move || {
            let deleted = during.group("group-delete", Method::DELETE);
            assert_eq!(deleted.status(), StatusCode::ACCEPTED);
            during.past_the_delete();
            let link = location(&deleted);
            let done = during.poll(&link).status();
            let read = during.group("group-get", Method::GET).status();
            record.set(Some((link, done, read)));
        });

        let put = instance.vault("vault-create-or-update", Method::PUT);
        let (link, done, read) = seen.take().expect("the delete ran while the write paused");
        assert_eq!(done, StatusCode::OK, "the delete finished at its end");
        assert_eq!(read, StatusCode::NOT_FOUND, "the group was gone");
        assert_group_not_found(&put);
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::NOT_FOUND,
            "no vault outlives the delete"
        );
        assert_eq!(
            instance.group("group-get", Method::GET).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(instance.poll(&link).status(), StatusCode::OK);
    }

    /// A vault `PUT` is let publish before the group's delete starts, and the delete starts while
    /// it pauses, since the group holds nothing. The write publishes before the delete's end, so
    /// the `PUT` is `201`. At its end the delete finds the vault: its poll is the `501` of a group
    /// that holds resources, and the group and the vault both stay readable. With the vault
    /// deleted, a new delete succeeds.
    #[test]
    fn a_vault_that_publishes_while_its_group_is_deleted_keeps_the_group() {
        let instance = Instance::new();
        assert_eq!(
            instance.group("group-create", Method::PUT).status(),
            StatusCode::CREATED
        );
        instance.resources.govern("zz-pause", Arc::new(Publishing));
        let started = Rc::new(Cell::new(None));
        let (during, seen) = (Arc::clone(&instance), Rc::clone(&started));
        arm(move || {
            let deleted = during.group("group-delete", Method::DELETE);
            assert_eq!(deleted.status(), StatusCode::ACCEPTED);
            seen.set(Some(location(&deleted)));
        });

        let put = instance.vault("vault-create-or-update", Method::PUT);
        assert_eq!(
            put.status(),
            StatusCode::CREATED,
            "{:?}",
            String::from_utf8_lossy(put.body())
        );
        let link = started
            .take()
            .expect("the delete started while the write paused");
        instance.past_the_delete();
        let kept = instance.poll(&link);
        assert_eq!(kept.status(), StatusCode::NOT_IMPLEMENTED);
        let message = error(&kept)["message"]
            .as_str()
            .expect("a message")
            .to_owned();
        assert!(message.contains("delete them first"), "{message}");
        assert_eq!(
            instance.group("group-get", Method::GET).status(),
            StatusCode::OK
        );
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::OK
        );

        assert_eq!(
            instance.vault("vault-delete", Method::DELETE).status(),
            StatusCode::OK
        );
        let again = location(&instance.group("group-delete", Method::DELETE));
        instance
            .clock
            .set(instance.start + std::time::Duration::from_secs(20), None)
            .expect("the clock is set");
        assert_eq!(instance.poll(&again).status(), StatusCode::OK);
        assert_eq!(
            instance.group("group-get", Method::GET).status(),
            StatusCode::NOT_FOUND
        );
    }

    /// A vault `PUT` is let publish before the group's delete starts, and the delete starts and
    /// reaches its end while the write is paused, so it finishes and deletes the group. The write
    /// then publishes and pauses again before the resource groups confirm it, and meanwhile a
    /// group of the same name is created again. The vault was admitted under the deleted group,
    /// so it is never readable: not in the window, and not after. The confirmation refuses the
    /// write with the gateway's `404`, which takes the vault back, even though a group named `g`
    /// exists now. The delete's poll stays `200`, and the new group is empty, so it deletes.
    #[test]
    fn a_vault_published_after_its_group_was_deleted_is_never_readable() {
        let instance = Instance::new();
        assert_eq!(
            instance.group("group-create", Method::PUT).status(),
            StatusCode::CREATED
        );
        instance.resources.govern("zz-pause", Arc::new(Publishing));
        instance.resources.govern("aa-pause", Arc::new(Published));
        let seen = Rc::new(Cell::new(None));
        let (during, record) = (Arc::clone(&instance), Rc::clone(&seen));
        arm(move || {
            let deleted = during.group("group-delete", Method::DELETE);
            assert_eq!(deleted.status(), StatusCode::ACCEPTED);
            during.past_the_delete();
            let link = location(&deleted);
            assert_eq!(during.poll(&link).status(), StatusCode::OK);
            let (after, again) = (Arc::clone(&during), link.clone());
            // The next pause is the write's, after it publishes.
            arm(move || {
                let before = after.vault("vault-get", Method::GET).status();
                let created = after.group("group-create", Method::PUT).status();
                let read = after.vault("vault-get", Method::GET).status();
                let poll = after.poll(&again).status();
                record.set(Some((again, before, created, read, poll)));
            });
        });

        let put = instance.vault("vault-create-or-update", Method::PUT);
        let (link, before, created, read, poll) =
            seen.take().expect("the write paused after it published");
        assert_eq!(
            before,
            StatusCode::NOT_FOUND,
            "a vault in a deleted group isn't readable"
        );
        assert_eq!(created, StatusCode::CREATED, "the group was created again");
        assert_eq!(
            read,
            StatusCode::NOT_FOUND,
            "a vault admitted under the deleted group isn't readable in the new one"
        );
        assert_eq!(poll, StatusCode::OK);
        assert_group_not_found(&put);
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::NOT_FOUND,
            "the write took its vault back"
        );
        assert_eq!(instance.poll(&link).status(), StatusCode::OK);
        assert_eq!(
            instance.group("group-get", Method::GET).status(),
            StatusCode::OK,
            "the new group stays"
        );
        // The new group holds nothing, so it deletes.
        let again = location(&instance.group("group-delete", Method::DELETE));
        instance
            .clock
            .set(instance.start + std::time::Duration::from_secs(20), None)
            .expect("the clock is set");
        assert_eq!(instance.poll(&again).status(), StatusCode::OK);
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::NOT_FOUND
        );
    }

    /// A scope that runs its armed step once, when a write asks its scopes about a resource whose
    /// admission is `confirmed` or not, as the field says. Registered before the resource groups,
    /// it pauses before they answer; registered after them, once they have answered.
    struct Asked {
        confirmed: bool,
    }

    impl Scopes for Asked {
        fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
            None
        }

        fn confirm(
            &self,
            _path: &str,
            admission: &Admission,
            _resources: &Resources,
        ) -> Result<(), Response> {
            if admission.confirmed == self.confirmed {
                pause();
            }
            Ok(())
        }
    }

    /// A vault `PUT` is let publish before the group's delete starts, and the delete starts while
    /// it pauses. Service time then reaches the delete's end, with no poll, at one of three
    /// points: before the write's check after it publishes; after the group answered that check
    /// and before the write confirms its vault; or after the write confirmed its vault and before
    /// the group hears it. The write's next check is then the first request to see the end, and
    /// it settles the delete with the rule a poll applies: the group hadn't heard the write
    /// confirm its vault before the end, so the vault doesn't count, and the group is deleted.
    /// The `PUT` is the gateway's `404`, the poll that follows is `200`, and the vault is never
    /// readable: the same results as when the poll comes first.
    #[test]
    fn a_write_that_reaches_the_delete_end_before_any_poll_settles_it_as_a_poll_would() {
        let cases = [
            ("before the write's check after the publish", None),
            (
                "after the group's answer, before the write confirms",
                Some(("zz-asked", false)),
            ),
            (
                "after the write confirmed, before the group hears it",
                Some(("aa-asked", true)),
            ),
        ];
        for (case, second) in cases {
            let instance = Instance::new();
            assert_eq!(
                instance.group("group-create", Method::PUT).status(),
                StatusCode::CREATED
            );
            instance.resources.govern("zz-pause", Arc::new(Publishing));
            if let Some((name, confirmed)) = second {
                instance
                    .resources
                    .govern(name, Arc::new(Asked { confirmed }));
            }
            let started = Rc::new(Cell::new(None));
            let read = Rc::new(Cell::new(None));
            let (during, seen, reads) =
                (Arc::clone(&instance), Rc::clone(&started), Rc::clone(&read));
            arm(move || {
                let deleted = during.group("group-delete", Method::DELETE);
                assert_eq!(deleted.status(), StatusCode::ACCEPTED);
                seen.set(Some(location(&deleted)));
                if second.is_none() {
                    during.past_the_delete();
                    return;
                }
                // The next pause is the write's second one, where service time reaches the end.
                let later = Arc::clone(&during);
                arm(move || {
                    reads.set(Some(later.vault("vault-get", Method::GET).status()));
                    later.past_the_delete();
                });
            });

            let put = instance.vault("vault-create-or-update", Method::PUT);
            let link = started
                .take()
                .expect("the delete started while the write paused");
            assert_eq!(
                put.status(),
                StatusCode::NOT_FOUND,
                "{case}: {:?}",
                String::from_utf8_lossy(put.body())
            );
            assert_group_not_found(&put);
            if second.is_some() {
                assert_eq!(
                    read.take(),
                    Some(StatusCode::NOT_FOUND),
                    "{case}: the vault isn't readable before the group hears it confirmed"
                );
            }
            assert_eq!(instance.poll(&link).status(), StatusCode::OK, "{case}");
            assert_eq!(
                instance.vault("vault-get", Method::GET).status(),
                StatusCode::NOT_FOUND,
                "{case}: no vault outlives the delete"
            );
            assert_eq!(
                instance.group("group-get", Method::GET).status(),
                StatusCode::NOT_FOUND,
                "{case}"
            );
        }
    }

    /// Writer A's vault `PUT` is admitted under group `g`, which is then deleted and created
    /// again. A publishes and pauses before it confirms, and writer B writes the same vault
    /// under the new group. When A goes on, its incarnation is gone, so it is refused with the
    /// gateway's `404` and takes back what it wrote: only the version it wrote, so B's newer
    /// vault survives and stays readable.
    #[test]
    fn a_refused_write_takes_back_only_its_own_version() {
        let instance = Instance::new();
        assert_eq!(
            instance.group("group-create", Method::PUT).status(),
            StatusCode::CREATED
        );
        instance.resources.govern("zz-pause", Arc::new(Publishing));
        instance.resources.govern("aa-pause", Arc::new(Published));
        let seen = Rc::new(Cell::new(None));
        let (during, record) = (Arc::clone(&instance), Rc::clone(&seen));
        arm(move || {
            let deleted = during.group("group-delete", Method::DELETE);
            assert_eq!(deleted.status(), StatusCode::ACCEPTED);
            during.past_the_delete();
            assert_eq!(during.poll(&location(&deleted)).status(), StatusCode::OK);
            assert_eq!(
                during.group("group-create", Method::PUT).status(),
                StatusCode::CREATED
            );
            let after = Arc::clone(&during);
            // The next pause is A's, after it publishes: B writes the same vault then.
            arm(move || {
                let b = after.vault("vault-create-or-update", Method::PUT);
                let read = after.vault("vault-get", Method::GET).status();
                record.set(Some((b.status(), read)));
            });
        });

        let a = instance.vault("vault-create-or-update", Method::PUT);
        let (b, read) = seen.take().expect("B wrote while A paused");
        assert!(b.is_success(), "B's write succeeds: {b}");
        assert_eq!(read, StatusCode::OK, "B's vault is readable");
        assert_group_not_found(&a);
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::OK,
            "A's take-back left B's newer vault"
        );
    }

    /// Writer A's vault `PUT` is admitted under group `g`, then pauses before it publishes. The
    /// group is deleted and created again, and writer B creates the same vault under the new
    /// group, tagged as B's. When A goes on, the vault it would replace comes from a later
    /// incarnation of the group than A's, so A's incarnation is gone: A is refused with the
    /// gateway's `404` before it writes anything, and B's vault stays readable as B wrote it.
    #[test]
    fn a_write_admitted_under_a_deleted_group_leaves_the_new_groups_vault() {
        let instance = Instance::new();
        assert_eq!(
            instance.group("group-create", Method::PUT).status(),
            StatusCode::CREATED
        );
        instance.resources.govern("zz-pause", Arc::new(Publishing));
        let seen = Rc::new(Cell::new(None));
        let (during, record) = (Arc::clone(&instance), Rc::clone(&seen));
        arm(move || {
            let deleted = during.group("group-delete", Method::DELETE);
            assert_eq!(deleted.status(), StatusCode::ACCEPTED);
            during.past_the_delete();
            assert_eq!(during.poll(&location(&deleted)).status(), StatusCode::OK);
            assert_eq!(
                during.group("group-create", Method::PUT).status(),
                StatusCode::CREATED
            );
            let b = during.vault_by("b").status();
            record.set(Some((b, during.vault("vault-get", Method::GET))));
        });

        let a = instance.vault_by("a");
        let (b, read) = seen.take().expect("B wrote while A paused");
        assert_eq!(
            b,
            StatusCode::CREATED,
            "B creates the vault in the new group"
        );
        assert_eq!(read.status(), StatusCode::OK, "B's vault is readable");
        assert_group_not_found(&a);
        let after = instance.vault("vault-get", Method::GET);
        assert_eq!(
            after.status(),
            StatusCode::OK,
            "A's refused write left B's vault: {:?}",
            String::from_utf8_lossy(after.body())
        );
        let vault: Value = serde_json::from_slice(after.body()).expect("a JSON vault");
        assert_eq!(
            vault,
            serde_json::from_slice::<Value>(read.body()).expect("a JSON vault"),
            "B's vault is as B wrote it"
        );
        assert_eq!(vault["tags"], json!({"writer": "b"}));
    }

    /// Where a write on a writer thread stops until the test lets it go on.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Stop {
        /// The resource groups admitted the write, and it hasn't published.
        Admitted,
        /// The write marked its vault confirmed, and the resource groups haven't heard it.
        Confirming,
    }

    /// The stops left for the write on this thread, in order, with the channel it reports each
    /// stop on and the channel it waits on to go on.
    struct Stops {
        left: VecDeque<Stop>,
        reached: mpsc::Sender<Stop>,
        go: mpsc::Receiver<()>,
    }

    thread_local! {
        /// The stops of the write on this thread. The test's own thread has none.
        static STOPS: RefCell<Option<Stops>> = const { RefCell::new(None) };
    }

    /// Stops the write on this thread at `at` when that is its next stop, and waits until the
    /// test lets it go on.
    fn stop(at: Stop) {
        STOPS.with_borrow_mut(|stops| {
            let Some(stops) = stops.as_mut() else {
                return;
            };
            if stops.left.front() == Some(&at) {
                stops.left.pop_front();
                stops.reached.send(at).expect("the test waits for the stop");
                stops.go.recv().expect("the test lets the write go on");
            }
        });
    }

    /// A scope that stops each writer thread's write at its stop: [`Stop::Admitted`] when it
    /// enters, registered after the resource groups, and [`Stop::Confirming`] when it asks with
    /// its vault confirmed, registered before them.
    struct Stopping(Stop);

    impl Scopes for Stopping {
        fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
            None
        }

        fn enter(&self, _path: &str, _resources: &Resources) -> Result<Option<u64>, Response> {
            if self.0 == Stop::Admitted {
                stop(Stop::Admitted);
            }
            Ok(None)
        }

        fn confirm(
            &self,
            _path: &str,
            admission: &Admission,
            _resources: &Resources,
        ) -> Result<(), Response> {
            if self.0 == Stop::Confirming && admission.confirmed {
                stop(Stop::Confirming);
            }
            Ok(())
        }
    }

    /// A vault `PUT` on a thread of its own, which stops at each of its stops until the test
    /// lets it go on.
    struct Writer {
        reached: mpsc::Receiver<Stop>,
        go: mpsc::Sender<()>,
        thread: thread::JoinHandle<Response>,
    }

    impl Writer {
        fn start(instance: &Arc<Instance>, stops: &[Stop]) -> Self {
            let (reports, reached) = mpsc::channel();
            let (go, waits) = mpsc::channel();
            let left = stops.iter().copied().collect();
            let instance = Arc::clone(instance);
            let thread = thread::spawn(move || {
                STOPS.set(Some(Stops {
                    left,
                    reached: reports,
                    go: waits,
                }));
                instance.vault("vault-create-or-update", Method::PUT)
            });
            Self {
                reached,
                go,
                thread,
            }
        }

        /// Waits until the write stops at `at`.
        fn reaches(&self, at: Stop) {
            let stopped = self
                .reached
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the write stops");
            assert_eq!(stopped, at);
        }

        /// Lets the write go on from its stop.
        fn go_on(&self) {
            self.go.send(()).expect("the write waits");
        }

        /// Lets the write go on from its last stop, and returns its answer once it finishes.
        fn finish(self) -> Response {
            self.go_on();
            self.thread.join().expect("the write finishes")
        }
    }

    /// Writers A and B both `PUT` the vault, and the group admits both before its delete starts.
    /// A publishes the vault, the group notes A's write, and A marks the vault confirmed, then
    /// stops before it tells the group so. B updates the vault meanwhile and returns `200`: the
    /// vault is readable at once, and a delete that ends before A goes on keeps the group, so its
    /// poll is the `501` of a group that holds resources. A then finishes with `201`, and the
    /// vault stays readable.
    #[test]
    fn a_write_that_finishes_while_an_earlier_write_waits_to_tell_the_group_keeps_the_group() {
        let instance = Instance::new();
        assert_eq!(
            instance.group("group-create", Method::PUT).status(),
            StatusCode::CREATED
        );
        instance
            .resources
            .govern("aa-stop", Arc::new(Stopping(Stop::Confirming)));
        instance
            .resources
            .govern("zz-stop", Arc::new(Stopping(Stop::Admitted)));
        let a = Writer::start(&instance, &[Stop::Admitted, Stop::Confirming]);
        a.reaches(Stop::Admitted);
        let b = Writer::start(&instance, &[Stop::Admitted]);
        b.reaches(Stop::Admitted);
        let deleted = instance.group("group-delete", Method::DELETE);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        let link = location(&deleted);

        a.go_on();
        a.reaches(Stop::Confirming);
        let b = b.finish();
        assert_eq!(
            b.status(),
            StatusCode::OK,
            "{:?}",
            String::from_utf8_lossy(b.body())
        );
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::OK,
            "B's vault is readable once B returns"
        );
        instance.past_the_delete();
        assert_eq!(
            instance.poll(&link).status(),
            StatusCode::NOT_IMPLEMENTED,
            "B's write, which finished before the end, keeps the group"
        );
        assert_eq!(
            instance.group("group-get", Method::GET).status(),
            StatusCode::OK
        );

        let a = a.finish();
        assert_eq!(
            a.status(),
            StatusCode::CREATED,
            "{:?}",
            String::from_utf8_lossy(a.body())
        );
        assert_eq!(
            instance.vault("vault-get", Method::GET).status(),
            StatusCode::OK
        );
    }
}

/// Resource Manager's answer for the missing group `name`.
fn group_not_found(name: &str) -> Value {
    json!({"error": {"code": "ResourceGroupNotFound",
        "message": format!("Resource group '{name}' could not be found.")}})
}

/// A vault `PUT`, `GET` or `DELETE` in a group that doesn't exist is Resource Manager's `404
/// ResourceGroupNotFound`, and the `PUT` creates no vault: once the group exists, the vault is
/// still missing.
#[test]
fn a_vault_request_into_a_missing_group_answers_404_and_creates_nothing() {
    let server = Server::start();
    let token = server.token();
    let path = vault(FIRST, "absent", "held-vault");
    for (method, body) in [
        ("PUT", vault_body()),
        ("GET", Value::Null),
        ("DELETE", Value::Null),
    ] {
        let answer = server.send(method, &path, &body, Some(&token));
        assert_eq!(answer.status, 404, "{method}: {}", answer.body);
        assert_eq!(
            answer.header("x-ms-failure-cause"),
            Some("gateway"),
            "{method}"
        );
        assert_eq!(answer.json(), group_not_found("absent"), "{method}");
    }
    let created = server.send(
        "PUT",
        &group(FIRST, "absent"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let read = server.send("GET", &path, &Value::Null, Some(&token));
    assert_eq!(
        read.status, 404,
        "the refused PUT created no vault: {}",
        read.body
    );
    assert_ne!(read.json()["error"]["code"], "ResourceGroupNotFound");
}

/// The standard authorization point keeps a refused token's verdict, so a vault request without
/// a token gets Resource Manager's `401` and challenge, the same whether the group exists or not:
/// it learns nothing about the group. Without a token for a subscription no tenant holds, the
/// answer is Azure Double's `501`.
#[test]
fn a_refused_vault_caller_gets_the_same_answer_whether_the_group_exists() {
    let server = Server::start();
    let token = server.token();
    let created = server.send(
        "PUT",
        &group(FIRST, "present"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    for name in ["present", "absent"] {
        let answer = server.send("PUT", &vault(FIRST, name, "v"), &vault_body(), None);
        assert_eq!(answer.status, 401, "{name}: {}", answer.body);
        assert_eq!(
            answer.json(),
            json!({"error": {"code": "AuthenticationFailed",
                "message": "Authentication failed. The 'Authorization' header is missing."}}),
            "{name}"
        );
        assert!(
            answer
                .header("www-authenticate")
                .is_some_and(|challenge| challenge.starts_with("Bearer ")),
            "{name}: {:?}",
            answer.headers
        );
    }
    let unknown = server.send("GET", &vault(UNKNOWN, "g", "v"), &Value::Null, None);
    assert_not_emulated(
        &unknown,
        "without a token for a subscription that no tenant holds",
    );
}

/// An api-version the vault routes don't serve, or a repeated one, is Key Vault's `400
/// UnsupportedApiVersion` before any token check, so a request without a token or with a
/// malformed one gets it too. With no api-version and no usable token, the answer is Azure
/// Double's `501`, as for a resource group.
#[test]
fn a_vault_api_version_is_checked_before_the_token() {
    let server = Server::start();
    let path = vault(FIRST, "g", "v");
    let unsupported = json!({"error": {"code": "UnsupportedApiVersion",
        "message": "Azure Double requires api-version=2026-05-15 exactly once for Microsoft.KeyVault/vaults."}});
    for target in [
        path.replace(VAULT_VERSION, "2015-06-01"),
        format!("{path}&api-version={VAULT_VERSION}"),
    ] {
        for token in [None, Some("not-a-token")] {
            let answer = server.send("GET", &target, &Value::Null, token);
            assert_eq!(answer.status, 400, "{target} {token:?}: {}", answer.body);
            assert_eq!(answer.json(), unsupported, "{target} {token:?}");
        }
    }
    let bare = path.split_once('?').expect("a query").0;
    let neither = server.send("GET", bare, &Value::Null, None);
    assert_not_emulated(&neither, "when both the token and the api-version fail");
}

/// An expired token is Resource Manager's `401 ExpiredAuthenticationToken` with a challenge for a
/// vault request, as for a resource group.
#[test]
fn an_expired_token_gets_resource_managers_answer_for_a_vault() {
    let server = Server::start();
    let token = server.token();
    let created = server.send(
        "PUT",
        &group(FIRST, "late"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let payload = token.split('.').nth(1).expect("a JWS payload");
    let claims: Value = serde_json::from_slice(&decode(payload)).expect("claims");
    let exp = claims["exp"].as_i64().expect("an exp claim");
    server.set_time(&instant(exp + 3600));

    let expired = server.send(
        "PUT",
        &vault(FIRST, "late", "v"),
        &vault_body(),
        Some(&token),
    );
    assert_eq!(expired.status, 401, "{}", expired.body);
    assert_eq!(expired.header("x-ms-failure-cause"), Some("gateway"));
    assert_eq!(
        expired.json()["error"]["code"],
        "ExpiredAuthenticationToken"
    );
    assert!(
        expired.header("www-authenticate").is_some(),
        "{:?}",
        expired.headers
    );
}

/// A token that fails the check other than by expiring is Azure Double's `501` for a vault
/// request: a malformed token, and a token whose audience is Resource Manager's application ID,
/// which the resource group routes don't accept either.
#[test]
fn a_token_that_fails_otherwise_gets_501_for_a_vault() {
    let server = Server::start();
    let token = server.token();
    let created = server.send(
        "PUT",
        &group(FIRST, "g"),
        &json!({"location": "westus"}),
        Some(&token),
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let application = server.token_for(&format!("{ARM_APP}/.default"));
    for token in ["not-a-token", application.as_str()] {
        let answer = server.send("GET", &vault(FIRST, "g", "v"), &Value::Null, Some(token));
        assert_not_emulated(
            &answer,
            "with a token that fails the check other than by expiring",
        );
    }
}

/// A token from a tenant that doesn't hold the subscription, when another tenant holds it, is
/// Resource Manager's `401 InvalidAuthenticationTokenTenant` for a vault request.
#[test]
fn a_token_from_another_tenant_gets_resource_managers_answer_for_a_vault() {
    let server = Server::start();
    let token = server.token();
    let answer = server.send("GET", &vault(FOREIGN, "g", "v"), &Value::Null, Some(&token));
    assert_eq!(answer.status, 401, "{}", answer.body);
    assert_eq!(
        answer.json()["error"]["code"],
        "InvalidAuthenticationTokenTenant"
    );
    assert!(
        answer.header("www-authenticate").is_some(),
        "{:?}",
        answer.headers
    );
}

/// A vault write in a `Disabled` subscription is Azure's `409 ReadOnlyDisabledSubscription`, and
/// a read there passes on to the group check. A write in a `Warned` subscription and any request
/// in a `Deleted` one are Azure Double's `501`, as for a resource group.
#[test]
fn a_vault_request_follows_the_subscription_state() {
    let server = Server::start();
    let token = server.token();
    let read_only = json!({"error": {"code": "ReadOnlyDisabledSubscription", "message": format!(
        "The subscription '{DISABLED}' is disabled and therefore marked as read only. You \
         cannot perform any write actions on this subscription until it is re-enabled.")}});
    for (method, body) in [("PUT", vault_body()), ("DELETE", Value::Null)] {
        let answer = server.send(method, &vault(DISABLED, "g", "v"), &body, Some(&token));
        assert_eq!(answer.status, 409, "{method}: {}", answer.body);
        assert_eq!(answer.json(), read_only, "{method}");
    }
    let read = server.send(
        "GET",
        &vault(DISABLED, "g", "v"),
        &Value::Null,
        Some(&token),
    );
    assert_eq!(read.status, 404, "{}", read.body);
    assert_eq!(read.json(), group_not_found("g"));

    let warned = server.send("PUT", &vault(WARNED, "g", "v"), &vault_body(), Some(&token));
    assert_not_emulated(&warned, "in a subscription in the Warned state");
    let gone = server.send("GET", &vault(GONE, "g", "v"), &Value::Null, Some(&token));
    assert_not_emulated(&gone, "in a subscription in the Deleted state");
}
