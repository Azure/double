//! `resource search` over the directory and Resource Manager, through a running instance: it finds
//! the resource groups Resource Manager holds and the subscriptions, users, groups and applications
//! the Directory page shows, by name or ID, with the same ranking and limit as services, resource
//! types and resources. It finds only what Resource Manager and the Directory page would show:
//! nothing in a removed subscription, no deleted group or user, and never a password or a client
//! secret.

use crate::support::authority;
use crate::support::instance;
use authority::{form, send};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_TENANT: &str = "22222222-2222-4222-8222-222222222222";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const PRODUCTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const TEST: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const LYRA: &str = "bbbbbbbb-0000-4000-8000-000000000003";
/// The users, in id order: the order the Directory page lists them in.
const ADA: &str = "c0000000-0000-4000-8000-000000000001";
const MORION: &str = "c0000000-0000-4000-8000-000000000002";
const ORION: &str = "c0000000-0000-4000-8000-000000000003";
const OPERATORS: &str = "d0000000-0000-4000-8000-000000000001";
const OTHER_OPERATORS: &str = "d0000000-0000-4000-8000-000000000002";
/// A user's password and the application's client secret, which no search result may hold.
const PASSWORD: &str = "Search-Pass-Never-Shown-1";
const SECRET: &str = "search-secret-never-shown";
/// The instant the tests stop the service clock at before they issue a token.
const ISSUED: &str = "2030-01-02T03:04:05Z";
/// Eleven seconds later, after a resource group's ten-second delete has finished.
const DELETED: &str = "2030-01-02T03:04:16Z";

struct Server {
    instance: Instance,
    token: String,
}

impl Server {
    /// Starts an instance, stops its clock at [`ISSUED`], imports two tenants, and creates the
    /// resource groups `orion-web` in the production subscription and `orion` in the test one.
    fn start() -> Self {
        let instance = Instance::start(BIN, &[]);
        instance.run_json(&["time", "stop"]);
        instance.run_json(&["time", "set", "--instant", ISSUED]);
        let user = |id: &str, name: &str, nickname: &str| {
            json!({"id": id, "displayName": name, "mailNickname": nickname,
                "userPrincipalName": format!("{nickname}@orion.example"), "accountEnabled": true,
                "passwordProfile": {"password": PASSWORD, "forceChangePasswordNextSignIn": false}})
        };
        let group = |id: &str| {
            json!({"id": id, "displayName": "Orion Operators", "mailNickname": "orion-operators",
                "securityEnabled": true, "mailEnabled": false, "groupTypes": []})
        };
        let mut users = vec![
            user(ADA, "Ada Orion", "ada"),
            user(MORION, "Zed Morion", "zed"),
            user(ORION, "Orion", "orion"),
        ];
        users.extend((1..=9).map(|n| {
            user(
                &format!("e0000000-0000-4000-8000-00000000000{n}"),
                &format!("Crew {n}"),
                &format!("crew{n}"),
            )
        }));
        let tenant = json!({
            "organization": {"id": TENANT, "displayName": "Orion Tenant",
                "verifiedDomains": [{"name": "orion.example"}]},
            "users": users,
            "groups": [group(OPERATORS)],
            "applications": [{"id": CLIENT, "appId": CLIENT, "displayName": "Orion Client",
                "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                    "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                    "endDateTime": "2099-01-01T00:00:00Z"}]}],
            "servicePrincipals": [{"id": "77777777-7777-4777-8777-777777777777", "appId": CLIENT},
                {"id": "88888888-8888-4888-8888-888888888888", "appId": ARM_APP,
                    "servicePrincipalNames": [ARM_APP, "https://management.azure.com/",
                        "https://management.azure.com"]}],
            "subscriptions": [{"subscriptionId": PRODUCTION, "displayName": "Orion Production"},
                {"subscriptionId": TEST, "displayName": "Orion Test"}]
        });
        let other = json!({
            "organization": {"id": OTHER_TENANT, "displayName": "Lyra Tenant"},
            "groups": [group(OTHER_OPERATORS)],
            "subscriptions": [{"subscriptionId": LYRA, "displayName": "Lyra Orion"}]
        });
        for document in [tenant, other] {
            let imported = instance.call(
                "POST",
                "/api/management/tenants",
                None,
                Some(&json!({"document": document}).to_string()),
            );
            assert_eq!(imported.status, 200, "{}", imported.text());
        }
        let issued = send(
            instance.endpoint("authority"),
            "POST",
            &format!("/{TENANT}/oauth2/v2.0/token"),
            &form(&[
                ("grant_type", "client_credentials"),
                ("client_id", CLIENT),
                ("client_secret", SECRET),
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
        for (subscription, name) in [(PRODUCTION, "orion-web"), (TEST, "orion")] {
            assert_eq!(server.group("PUT", subscription, name), 201);
        }
        server
    }

    /// Sends `method` for the resource group `name` in `subscription` to Resource Manager, and
    /// returns the status.
    fn group(&self, method: &str, subscription: &str, name: &str) -> u16 {
        let body = if method == "PUT" {
            json!({"location": "westus"}).to_string()
        } else {
            String::new()
        };
        let bearer = format!("Bearer {}", self.token);
        let answer = send(
            self.instance.endpoint("resourceManager"),
            method,
            &format!("/subscriptions/{subscription}/resourcegroups/{name}?api-version=2024-11-01"),
            &body,
            &[("Accept", "application/json"), ("Authorization", &bearer)],
        );
        assert!(answer.status < 300, "{method} {name}: {}", answer.body);
        answer.status
    }

    /// The search answer for the query string `query`, which answers 200.
    fn search(&self, query: &str) -> Value {
        let answer = self.instance.call(
            "GET",
            &format!("/api/management/search?{query}"),
            None,
            None,
        );
        assert_eq!(answer.status, 200, "{query}: {}", answer.text());
        answer.json()
    }

    /// Removes `id` from `collection` of `tenant` through Directory, at the version it reads.
    fn remove(&self, tenant: &str, collection: &str, id: &str) {
        let path = format!("/api/management/tenants/{tenant}/{collection}/{id}");
        let read = self.instance.call("GET", &path, None, None);
        assert_eq!(read.status, 200, "{}", read.text());
        let removed = self.instance.call(
            "DELETE",
            &path,
            Some(read.header("etag").expect("a version")),
            Some("{}"),
        );
        assert!(
            (200..300).contains(&removed.status),
            "{}: {}",
            removed.status,
            removed.text()
        );
    }
}

fn found(kind: &str, name: &str, id: &str, detail: &str, tenant: &str, total: u64) -> Value {
    json!({"kind": kind, "name": name, "id": id, "detail": detail, "tenant": tenant, "total": total})
}

fn resource_group(subscription: &str, name: &str, detail: &str, total: u64) -> Value {
    found(
        "resourceGroup",
        name,
        &format!("/subscriptions/{subscription}/resourceGroups/{name}"),
        detail,
        TENANT,
        total,
    )
}

fn subscription(id: &str, name: &str, tenant: &str, detail: &str, total: u64) -> Value {
    found(
        "subscription",
        name,
        &format!("/subscriptions/{id}"),
        detail,
        tenant,
        total,
    )
}

fn user(id: &str, name: &str, nickname: &str, total: u64) -> Value {
    found(
        "user",
        name,
        id,
        &format!("{nickname}@orion.example"),
        TENANT,
        total,
    )
}

/// The kinds of a search answer, in the order it gives them, one entry per match.
fn kinds(answer: &Value) -> Vec<String> {
    answer
        .as_array()
        .expect("a list")
        .iter()
        .map(|found| found["kind"].as_str().expect("a kind").to_owned())
        .collect()
}

/// A search finds resource groups, subscriptions, users, groups and applications by name, in any
/// case, after services, resource types and resources. Each comes with its tenant, which the
/// portal links to, and a detail: a group's subscription, the tenant of a subscription or a
/// directory group, a user's sign-in name, an application's client ID. Each kind is ranked as
/// the other kinds are: a name equal to the query, then one that starts with it, one with a word
/// that starts with it, one that holds it, in the order Resource Manager and the Directory page
/// list them when they rank the same. The CLI prints what the API answers.
#[test]
fn a_search_finds_groups_subscriptions_users_groups_and_applications_by_name() {
    let server = Server::start();

    let answer = server.search("query=ORION");

    assert_eq!(
        answer,
        json!([
            resource_group(TEST, "orion", "Orion Test", 2),
            resource_group(PRODUCTION, "orion-web", "Orion Production", 2),
            subscription(PRODUCTION, "Orion Production", TENANT, "Orion Tenant", 3),
            subscription(TEST, "Orion Test", TENANT, "Orion Tenant", 3),
            subscription(LYRA, "Lyra Orion", OTHER_TENANT, "Lyra Tenant", 3),
            user(ORION, "Orion", "orion", 3),
            user(ADA, "Ada Orion", "ada", 3),
            user(MORION, "Zed Morion", "zed", 3),
            found(
                "group",
                "Orion Operators",
                OPERATORS,
                "Orion Tenant",
                TENANT,
                2
            ),
            found(
                "group",
                "Orion Operators",
                OTHER_OPERATORS,
                "Lyra Tenant",
                OTHER_TENANT,
                2
            ),
            found("application", "Orion Client", CLIENT, CLIENT, TENANT, 1),
        ])
    );
    assert_eq!(
        server
            .instance
            .run_json(&["resource", "search", "--query", "ORION"]),
        answer
    );
}

/// A search matches an ID too, after every name: a subscription's ID finds the subscription and
/// the resource group in it, and a user's object ID finds the user.
#[test]
fn a_search_finds_a_subscription_its_groups_and_a_user_by_id() {
    let server = Server::start();

    assert_eq!(
        server.search(&format!("query={PRODUCTION}")),
        json!([
            resource_group(PRODUCTION, "orion-web", "Orion Production", 1),
            subscription(PRODUCTION, "Orion Production", TENANT, "Orion Tenant", 1),
        ])
    );
    assert_eq!(
        server.search(&format!("query={}", ORION.to_uppercase())),
        json!([user(ORION, "Orion", "orion", 1)])
    );
}

/// Each new kind lists at most `limit` matches, 8 when the query leaves it out, and says how many
/// it holds, as every other kind does.
#[test]
fn each_kind_lists_at_most_the_limit_and_says_how_many_it_holds() {
    let server = Server::start();
    let crew = |n: u64| {
        user(
            &format!("e0000000-0000-4000-8000-00000000000{n}"),
            &format!("Crew {n}"),
            &format!("crew{n}"),
            9,
        )
    };

    let answer = server.search("query=crew");

    assert_eq!(answer, Value::Array((1..=8).map(crew).collect()));
    assert_eq!(
        server.search("query=crew&limit=2"),
        json!([crew(1), crew(2)])
    );
    assert_eq!(
        server
            .instance
            .run_json(&["resource", "search", "--query", "crew", "--limit", "2"]),
        json!([crew(1), crew(2)])
    );
}

/// A search finds only what still exists: a subscription Directory removes takes its resource
/// groups with it, a user or group Directory deletes is gone, and a resource group is found
/// while its delete runs and gone once the delete has finished on the service clock.
#[test]
fn a_removed_subscription_its_groups_and_deleted_objects_are_not_found() {
    let server = Server::start();
    assert_eq!(
        kinds(&server.search("query=orion")),
        [
            "resourceGroup",
            "resourceGroup",
            "subscription",
            "subscription",
            "subscription",
            "user",
            "user",
            "user",
            "group",
            "group",
            "application"
        ]
    );

    server.remove(TENANT, "subscriptions", TEST);
    server.remove(TENANT, "users", ADA);
    server.remove(OTHER_TENANT, "groups", OTHER_OPERATORS);
    assert_eq!(server.group("DELETE", PRODUCTION, "orion-web"), 202);

    let answer = server.search("query=orion");
    assert_eq!(
        answer,
        json!([
            resource_group(PRODUCTION, "orion-web", "Orion Production", 1),
            subscription(PRODUCTION, "Orion Production", TENANT, "Orion Tenant", 2),
            subscription(LYRA, "Lyra Orion", OTHER_TENANT, "Lyra Tenant", 2),
            user(ORION, "Orion", "orion", 2),
            user(MORION, "Zed Morion", "zed", 2),
            found(
                "group",
                "Orion Operators",
                OPERATORS,
                "Orion Tenant",
                TENANT,
                1
            ),
            found("application", "Orion Client", CLIENT, CLIENT, TENANT, 1),
        ])
    );
    server
        .instance
        .run_json(&["time", "set", "--instant", DELETED]);
    assert_eq!(
        kinds(&server.search("query=orion")),
        [
            "subscription",
            "subscription",
            "user",
            "user",
            "group",
            "application"
        ]
    );
}

/// A subscription whose state Directory sets to `Deleted` is still found, since its tenant holds
/// it, but its resource groups are not, as a Resource Manager read of them is refused. Setting the
/// state back to `Enabled` finds them again.
#[test]
fn a_deleted_state_subscription_is_found_without_its_groups() {
    let server = Server::start();
    let path = format!("/api/management/tenants/{TENANT}/subscriptions/{TEST}");
    let set_state = |state: &str| {
        let read = server.instance.call("GET", &path, None, None);
        assert_eq!(read.status, 200, "{}", read.text());
        let resource = json!({"subscriptionId": TEST, "displayName": "Orion Test", "state": state});
        let set = server.instance.call(
            "PUT",
            &path,
            Some(read.header("etag").expect("the subscription's version")),
            Some(&json!({"resource": resource}).to_string()),
        );
        assert_eq!(set.status, 200, "{}", set.text());
    };
    let query = format!("query={TEST}");

    set_state("Deleted");
    assert_eq!(
        server.search(&query),
        json!([subscription(TEST, "Orion Test", TENANT, "Orion Tenant", 1)])
    );

    set_state("Enabled");
    assert_eq!(
        server.search(&query),
        json!([
            resource_group(TEST, "orion", "Orion Test", 1),
            subscription(TEST, "Orion Test", TENANT, "Orion Tenant", 1),
        ])
    );
}

/// No search result holds a user's password or an application's client secret, whatever the
/// query, and searching for either finds nothing.
#[test]
fn a_search_never_shows_a_password_or_a_client_secret() {
    let server = Server::start();

    for query in ["orion", "crew", CLIENT, ORION, PASSWORD, SECRET] {
        let answer = server.search(&format!("query={query}"));
        let text = answer.to_string();
        assert!(
            !text.contains(PASSWORD) && !text.contains(SECRET),
            "{query}: {text}"
        );
        let output = server
            .instance
            .run(&["resource", "search", "--query", query, "--output", "json"]);
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(
            !printed.contains(PASSWORD) && !printed.contains(SECRET),
            "{query}: {printed}"
        );
    }
    assert_eq!(server.search(&format!("query={PASSWORD}")), json!([]));
    assert_eq!(server.search(&format!("query={SECRET}")), json!([]));
}
