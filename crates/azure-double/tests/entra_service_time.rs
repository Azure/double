//! Exercises the sign-in authority on the instance's service clock, set with the `azure-double
//! time` commands the way a test harness sets it.
//!
//! The clock operations are the ones
//! [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md#clock-operations)
//! defines. Every provider reads the one clock, so a token the authority issues after a test sets
//! the time is dated in that time, and Microsoft Graph checks its lifetime in the same time. An
//! authorization code expires 60 seconds after it's issued, which the
//! [authorization-code documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#successful-response)
//! describes as "about 1 minute", so a test can expire one by moving the clock.

#[path = "support/authority.rs"]
#[expect(dead_code, reason = "these tests need only the request helpers")]
mod authority;
#[path = "support/child_process.rs"]
#[expect(dead_code, reason = "these tests read only the first line")]
mod child_process;
#[path = "support/graph.rs"]
#[expect(
    dead_code,
    reason = "these tests redeem the member's authorization code themselves"
)]
mod graph;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process and its commands"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use authority::{decode, no_tokens, send};
use graph::{CLIENT, Graph, USER};
use serde_json::{Value, json};

/// Microsoft Graph's `User.Read.All` application permission.
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
/// An instant past the lifetime of any token issued at the time of a host running these tests.
const SELECTED: &str = "2030-01-02T03:04:05Z";
/// `SELECTED` in seconds since 1970.
const SELECTED_SECONDS: u64 = 1_893_553_445;

/// A running instance with one tenant: a confidential client that may read Microsoft Graph as
/// itself, and a member with a mail address who has consented to it signing in.
struct Server {
    graph: Graph,
}

impl Server {
    fn start() -> Self {
        let graph = Graph::start(|document| {
            document["users"][0]["mail"] = json!("member+tag@tenant.example");
            graph::grant_graph_role(document, USER_READ_ALL, "User.Read.All");
        });
        Self { graph }
    }

    /// Stops the service clock at `instant`.
    fn stop_at(&self, instant: &str) {
        self.graph.instance.run_json(&["time", "stop"]);
        self.set(instant);
    }

    fn set(&self, instant: &str) {
        self.graph
            .instance
            .run_json(&["time", "set", "--instant", instant]);
    }
}

/// The claims of a token, read without checking its signature.
fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("a JWS payload");
    serde_json::from_slice(&decode(payload)).expect("claims")
}

fn graph_token(server: &Server) -> String {
    server
        .graph
        .app_token(CLIENT, &server.graph.secret, "https://graph.microsoft.com")
}
#[test]
fn graph_users_filter_distinguishes_spaces_from_encoded_plus() {
    let server = Server::start();
    server.stop_at(SELECTED);
    let authorization = format!("Bearer {}", graph_token(&server));
    let get = |path: &str| {
        send(
            server.graph.instance.endpoint("graph"),
            "GET",
            path,
            "",
            &[("Authorization", &authorization)],
        )
    };
    for filter in [
        "userPrincipalName%20eq%20'member@tenant.example'",
        "mail%20eq%20'member%2Btag@tenant.example'",
        "mail+eq+'member%2Btag@tenant.example'",
        "userPrincipalName+eq+'member@tenant.example'",
        "displayName+eq+'Synthetic+Member'",
    ] {
        let users = get(&format!("/v1.0/users?$filter={filter}&$select=id"));
        assert_eq!(users.status, 200, "{filter}: {}", users.body);
        let body = users.json();
        assert_eq!(body["value"].as_array().expect("user list").len(), 1);
        assert_eq!(body["value"][0]["id"], USER);
    }
    let absent = get("/v1.0/users?$filter=mail+eq+'member+tag@tenant.example'");
    assert_eq!(absent.status, 200);
    assert_eq!(absent.json()["value"], json!([]));
    for path in [
        "/v1.0/users?$filter=mail+eq+'bad%2G'",
        "/v1.0/users/member@tenant.example?$filter=displayName+eq+'Synthetic+Member'",
    ] {
        assert_eq!(get(path).status, 501, "{path}");
    }
}

/// A test that sets the service time past the lifetime of a token issued at the host's time
/// still gets a token Microsoft Graph accepts, because the authority dates it in service time.
#[test]
fn graph_accepts_a_token_issued_in_service_time() {
    let server = Server::start();
    server.stop_at(SELECTED);
    let token = graph_token(&server);
    let users = send(
        server.graph.instance.endpoint("graph"),
        "GET",
        "/v1.0/users",
        "",
        &[
            ("Accept", "application/json"),
            ("Authorization", &format!("Bearer {token}")),
        ],
    );
    assert_eq!(users.status, 200, "{}", users.body);
    assert_eq!(users.json()["value"][0]["id"], USER);

    let claims = claims(&token);
    assert_eq!(claims["nbf"], SELECTED_SECONDS);
    assert_eq!(claims["exp"], SELECTED_SECONDS + 3600);
}

/// An authorization code redeems 59 seconds after it's issued in service time, and is refused
/// 61 seconds after, without any wait on the host.
#[test]
fn an_authorization_code_expires_in_service_time() {
    let server = Server::start();
    server.stop_at(SELECTED);
    let fresh = server.graph.sign_in();
    server.set("2030-01-02T03:05:04Z");
    let redeemed = server.graph.redeem(&fresh);
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    assert!(redeemed.json()["access_token"].is_string());

    let stale = server.graph.sign_in();
    server.set("2030-01-02T03:06:05Z");
    let refused = server.graph.redeem(&stale);
    assert_eq!(refused.status, 400, "{}", refused.body);
    let body = refused.json();
    assert_eq!(body["error"], "invalid_grant");
    no_tokens(&body);
}
