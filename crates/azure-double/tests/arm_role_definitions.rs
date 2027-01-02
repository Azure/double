//! The built-in roles of Azure role-based access control, through a running instance. Each answer
//! in `crates/azure-double-arm/src/role_definitions/recorded.json` was recorded from Azure, and
//! the same request gets the same status and body here. Of a longer list it holds the number of
//! roles.
//!
//! The operations are `RoleDefinitions_List` and `RoleDefinitions_Get` from
//! `Microsoft.Authorization`, at the tenant, a subscription and a resource group. A request that
//! no recorded answer covers is Azure Double's own `501 NotImplemented`.

use crate::support::authority;
use crate::support::instance;
use authority::{Answer, form, random, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const RECORDED: &str = include_str!("../../azure-double-arm/src/role_definitions/recorded.json");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const FIRST: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const UNKNOWN: &str = "cccccccc-0000-4000-8000-000000000004";
const ROLES: &str = "/providers/Microsoft.Authorization/roleDefinitions";
const READER: &str = "acdd72a7-3385-48ef-bd42-f606fba81ae7";
/// Key Vault Data Access Administrator.
const OTHER_DATES: &str = "8b54135c-b56d-4d72-a534-26097cfdc8d8";
const VERSION: &str = "api-version=2022-05-01-preview";

struct Server {
    instance: Instance,
    secret: String,
}

impl Server {
    /// Starts an instance with a tenant that holds the subscription [`FIRST`].
    fn start() -> Self {
        let server = Self {
            instance: Instance::start(BIN, &[]),
            secret: random(),
        };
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
                        "https://management.azure.com"]}],
            "subscriptions": [{"subscriptionId": FIRST, "displayName": "First",
                "state": "Enabled"}]
        });
        let imported = send(
            server.instance.endpoint("portal"),
            "POST",
            "/api/management/tenants",
            &json!({"document": tenant}).to_string(),
            &[],
        );
        assert_eq!(imported.status, 200, "{}", imported.body);
        server
    }

    /// A Resource Manager token for the client, issued by the instance's authority.
    fn token(&self) -> String {
        let issued = send(
            self.instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", &self.secret),
                ("scope", "https://management.azure.com/.default"),
            ]),
            &[],
        );
        assert_eq!(issued.status, 200, "{}", issued.body);
        issued.json()["access_token"]
            .as_str()
            .expect("an access token")
            .to_owned()
    }

    fn send(&self, method: &str, path: &str, body: &str, token: Option<&str>) -> Answer {
        let bearer = token.map(|token| format!("Bearer {token}"));
        let mut headers = vec![("Accept", "application/json")];
        if let Some(bearer) = &bearer {
            headers.push(("Authorization", bearer));
        }
        send(
            self.instance.endpoint("resourceManager"),
            method,
            path,
            body,
            &headers,
        )
    }

    fn get(&self, path: &str, token: Option<&str>) -> Answer {
        self.send("GET", path, "", token)
    }
}

/// The path of the role definitions at the tenant, the subscription [`FIRST`] and a resource
/// group that doesn't exist.
fn collections() -> [String; 3] {
    [
        ROLES.to_owned(),
        format!("/subscriptions/{FIRST}{ROLES}"),
        format!("/subscriptions/{FIRST}/resourceGroups/no-such-group{ROLES}"),
    ]
}

fn assert_error(answer: &Answer, status: u16, code: &str, case: &str) {
    assert_eq!(answer.status, status, "{case}: {}", answer.body);
    assert_eq!(answer.json()["error"]["code"], code, "{case}");
}

/// Azure Double's own `501`, whose message says which request it is.
fn assert_not_emulated(answer: &Answer, reason: &str) {
    assert_error(answer, 501, "NotImplemented", reason);
    let body = answer.json();
    let message = body["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains(reason), "{reason}: {message}");
}

/// Azure answers from two copies of its roles, which hold other dates for most roles. The record
/// and the recorded answers for [`OTHER_DATES`] are from different copies, so the comparison of
/// that role leaves the dates out.
#[test]
fn each_recorded_request_gets_azures_answer() {
    let server = Server::start();
    let token = server.token();
    let recorded: Value = serde_json::from_str(&RECORDED.replace("{subscription}", FIRST))
        .expect("the recorded answers are JSON");
    let answers = recorded["answers"].as_array().expect("a list of answers");
    assert_eq!(answers.len(), 42);
    let without_dates = |body: &Value| {
        let mut body = body.clone();
        if let Some(properties) = body["properties"].as_object_mut() {
            properties.remove("createdOn");
            properties.remove("updatedOn");
        }
        body
    };
    for expected in answers {
        let request = expected["request"].as_str().expect("a request");
        let answer = server.get(request, Some(&token));
        assert_eq!(expected["status"], answer.status, "{request}");
        if request.contains(OTHER_DATES) {
            assert_eq!(
                without_dates(&answer.json()),
                without_dates(&expected["body"]),
                "{request}"
            );
        } else {
            assert_eq!(answer.json(), expected["body"], "{request}");
        }
    }
}

/// The recorded lists hold counts and no role. Azure also returned a role whose `createdBy`
/// names an account, which `notInRecord` counts.
#[test]
fn each_recorded_list_has_as_many_roles_here() {
    let server = Server::start();
    let token = server.token();
    let recorded: Value = serde_json::from_str(&RECORDED.replace("{subscription}", FIRST))
        .expect("the recorded answers are JSON");
    let lists = recorded["lists"].as_array().expect("a list of lists");
    assert_eq!(lists.len(), 7);
    for expected in lists {
        let request = expected["request"].as_str().expect("a request");
        let answer = server.get(request, Some(&token));
        assert_eq!(expected["status"], answer.status, "{request}");
        let body = answer.json();
        let roles = body["value"].as_array().expect("a list of roles").len();
        assert_eq!(
            expected["roles"].as_u64(),
            expected["notInRecord"]
                .as_u64()
                .map(|other| roles as u64 + other),
            "{request}"
        );
        assert_eq!(
            expected["nextLink"],
            body.get("nextLink").is_some(),
            "{request}"
        );
    }
}

#[test]
fn each_recorded_request_without_a_token_gets_azures_answer() {
    let server = Server::start();
    let recorded: Value = serde_json::from_str(RECORDED).expect("the recorded answers are JSON");
    let answers = recorded["withoutToken"]
        .as_array()
        .expect("a list of answers");
    assert_eq!(answers.len(), 3);
    for expected in answers {
        let request = expected["request"].as_str().expect("a request");
        let answer = server.get(request, None);
        assert_eq!(expected["status"], answer.status, "{request}");
        assert_eq!(answer.json(), expected["body"], "{request}");
    }
}

/// Azure returns a role that is assignable only at a provider's scope at the tenant alone.
#[test]
fn a_list_holds_the_roles_of_its_scope() {
    let server = Server::start();
    let token = server.token();
    let list = |collection: &str, query: &str| {
        let answer = server.get(&format!("{collection}?{VERSION}{query}"), Some(&token));
        assert_eq!(answer.status, 200, "{}", answer.body);
        let body = answer.json();
        assert_eq!(body.get("nextLink"), None);
        body["value"].as_array().expect("a list of roles").clone()
    };
    let [tenant, subscription, group] = collections();
    let everywhere = list(&tenant, "");
    let below = list(&subscription, "");
    assert_eq!(list(&group, ""), below);
    let assignable_at_root = |role: &Value| {
        role["properties"]["assignableScopes"]
            .as_array()
            .is_some_and(|scopes| scopes.contains(&json!("/")))
    };
    assert!(everywhere.len() > below.len());
    assert!(below.iter().all(assignable_at_root));
    assert_eq!(
        everywhere
            .iter()
            .filter(|role| assignable_at_root(role))
            .count(),
        below.len()
    );
    assert!(
        below
            .iter()
            .all(|role| role["id"] == format!("{subscription}/{}", role["name"].as_str().unwrap()))
    );
    for query in ["&$filter=", "&$filter=type%20eq%20'builtinrole'", "&$top=1"] {
        assert_eq!(list(&subscription, query), below, "{query}");
    }
}

/// The missing version comes before the token, and the token before every other check. Below the
/// tenant, a malformed token is the `501` that the resource group routes answer.
#[test]
fn a_request_without_a_valid_token_is_refused() {
    let server = Server::start();
    for collection in collections() {
        let role = format!("{collection}/{READER}");
        for path in [&collection, &role] {
            let read = format!("{path}?{VERSION}");
            assert_error(
                &server.get(path, None),
                400,
                "MissingApiVersionParameter",
                path,
            );
            assert_error(&server.get(&read, None), 401, "AuthenticationFailed", &read);
            let malformed = server.get(&read, Some("not-a-token"));
            if collection == ROLES {
                assert_error(&malformed, 401, "InvalidAuthenticationToken", &read);
            } else {
                assert_not_emulated(
                    &malformed,
                    "with a token that fails the check other than by expiring",
                );
            }
            assert_error(
                &server.get(&format!("{path}?api-version=2001-01-01"), None),
                401,
                "AuthenticationFailed",
                path,
            );
        }
    }
}

/// For a subscription that no tenant holds, a missing and an expired token are the `501` that the
/// resource group routes answer.
#[test]
fn a_missing_or_expired_token_is_refused_by_who_holds_the_subscription() {
    let server = Server::start();
    let token = server.token();
    let unheld = format!("/subscriptions/{UNKNOWN}{ROLES}?{VERSION}");
    assert_not_emulated(
        &server.get(&unheld, None),
        "without a token for a subscription that no tenant holds",
    );
    server
        .instance
        .run_json(&["time", "set", "--instant", "2090-01-01T00:00:00Z"]);
    for collection in collections() {
        let path = format!("{collection}?{VERSION}");
        assert_error(
            &server.get(&path, Some(&token)),
            401,
            "ExpiredAuthenticationToken",
            &path,
        );
    }
    assert_not_emulated(
        &server.get(&unheld, Some(&token)),
        "with an expired token for a subscription that no tenant holds",
    );
}

#[test]
fn a_subscription_that_the_tenant_does_not_hold_is_not_read() {
    let server = Server::start();
    let token = server.token();
    for scope in ["", "/resourceGroups/ops"] {
        let path = format!("/subscriptions/{UNKNOWN}{scope}{ROLES}/{READER}?{VERSION}");
        assert_error(
            &server.get(&path, Some(&token)),
            404,
            "SubscriptionNotFound",
            &path,
        );
    }
}

/// A custom role isn't emulated, so each write is a `501` and changes nothing.
#[test]
fn requests_for_what_is_not_emulated_say_so() {
    let server = Server::start();
    let token = server.token();
    let custom = "99999999-9999-4999-8999-999999999999";
    for collection in collections() {
        let role = format!("{collection}/{custom}?{VERSION}");
        let body = json!({"properties": {"roleName": "Custom", "type": "CustomRole",
            "permissions": [{"actions": ["*/read"]}],
            "assignableScopes": [format!("/subscriptions/{FIRST}")]}});
        for (method, body) in [("PUT", body.to_string()), ("DELETE", String::new())] {
            assert_not_emulated(
                &server.send(method, &role, &body, Some(&token)),
                "it serves only the built-in roles",
            );
        }
        assert_error(
            &server.get(&role, Some(&token)),
            404,
            "RoleDefinitionDoesNotExist",
            &role,
        );
        assert_not_emulated(
            &server.get(
                &format!("{collection}?api-version=2015-07-01"),
                Some(&token),
            ),
            "at api-version 2015-07-01",
        );
        let posted = server.send("POST", &format!("{collection}?{VERSION}"), "", Some(&token));
        assert_eq!(posted.status, 405, "{}", posted.body);
    }
    for scope in [
        "/providers/Microsoft.Management/managementGroups/contoso".to_owned(),
        format!(
            "/subscriptions/{FIRST}/resourceGroups/ops/providers/Microsoft.KeyVault/vaults/contoso"
        ),
    ] {
        for role in [String::new(), format!("/{READER}")] {
            let path = format!("{scope}{ROLES}{role}?{VERSION}");
            let answer = server.get(&path, Some(&token));
            assert_error(&answer, 501, "NotImplemented", &path);
        }
    }
}
