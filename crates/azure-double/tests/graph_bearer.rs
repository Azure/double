//! Exercises the bearer check in front of Microsoft Graph with tokens from the instance's own
//! authority, so a change to where the check lives can be compared on the same requests.
//!
//! A resource server accepts an access token only when its signature verifies with a key from the
//! issuer's discovery document, its `aud` names the resource, and the current time falls between
//! `nbf` and `exp`, as the
//! [access tokens](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens)
//! page describes. Microsoft Graph then needs an application role or a delegated user. Every
//! refusal is the 401 `InvalidAuthenticationToken` error that
//! [Microsoft Graph errors](https://learn.microsoft.com/en-us/graph/errors) lists.

#[path = "support/authority.rs"]
#[expect(dead_code, reason = "these tests need only the request helpers")]
mod authority;
#[path = "support/child_process.rs"]
#[expect(dead_code, reason = "these tests read only the first line")]
mod child_process;
#[path = "support/graph.rs"]
mod graph;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process and its commands"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use authority::{Answer, decode, send};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use graph::{CLIENT, GRAPH, Graph, UNASSIGNED, USER};
use serde_json::{Value, json};

/// Microsoft Graph's `User.Read.All` application permission.
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
/// A resource other than Microsoft Graph, with a role the first client holds.
const OTHER: &str = "https://other.example";
const OTHER_APP: &str = "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee";
const OTHER_SP: &str = "ffffffff-ffff-4fff-8fff-ffffffffffff";
const OTHER_ROLE: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const OTHER_LOCAL_APP: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const OTHER_LOCAL_SP: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
/// The stopped service time every token here is issued at.
const SELECTED: &str = "2030-01-02T03:04:05Z";
/// `SELECTED` in seconds since 1970.
const SELECTED_SECONDS: u64 = 1_893_553_445;

/// A running instance whose first client may read Microsoft Graph and another resource as itself.
struct Server {
    graph: Graph,
}

impl Server {
    fn start() -> Self {
        Self::at_fixed_time(Graph::start(Self::resources))
    }

    fn start_with_local_origins() -> Self {
        let graph = Graph::start_with_instance(|instance, document| {
            Self::resources(document);
            let graph_origin = instance.endpoint("graph");
            let graph_names =
                graph::service_principal(document, graph::GRAPH_SP)["servicePrincipalNames"]
                    .as_array_mut()
                    .expect("Graph service principal names");
            graph_names.extend([
                json!(graph_origin),
                json!(graph_origin.trim_end_matches('/')),
            ]);
            let resource_manager_origin = instance.endpoint("resourceManager");
            graph::add(
                document,
                "servicePrincipals",
                json!({"id":OTHER_LOCAL_SP,"appId":OTHER_LOCAL_APP,
                    "servicePrincipalNames":[resource_manager_origin,
                        resource_manager_origin.trim_end_matches('/')]}),
            );
        });
        Self::at_fixed_time(graph)
    }

    fn resources(document: &mut Value) {
        graph::grant_graph_role(document, USER_READ_ALL, "User.Read.All");
        graph::add(
            document,
            "servicePrincipals",
            json!({"id":OTHER_SP,"appId":OTHER_APP,"servicePrincipalNames":[OTHER],
                "appRoles":[{"id":OTHER_ROLE,"value":"Other.Read","isEnabled":true,
                    "allowedMemberTypes":["Application"]}]}),
        );
        graph::add(
            document,
            "appRoleAssignments",
            json!({"id":"other-reader","principalId":graph::CLIENT_SP,
                "resourceId":OTHER_SP,"appRoleId":OTHER_ROLE}),
        );
    }

    fn at_fixed_time(graph: Graph) -> Self {
        graph.instance.run_json(&["time", "stop"]);
        let server = Self { graph };
        server.set(SELECTED);
        server
    }

    fn set(&self, instant: &str) {
        self.graph
            .instance
            .run_json(&["time", "set", "--instant", instant]);
    }

    /// The first client's token for the resource that `resource` names.
    fn graph_token(&self, resource: &str) -> String {
        self.graph.app_token(CLIENT, &self.graph.secret, resource)
    }

    /// Microsoft Graph's answer to `GET path` with the `Authorization` header `authorization`,
    /// or with none.
    fn read(&self, path: &str, authorization: Option<&str>) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if let Some(value) = authorization {
            headers.push(("Authorization", value));
        }
        send(
            self.graph.instance.endpoint("graph"),
            "GET",
            path,
            "",
            &headers,
        )
    }

    /// Reads the member with `authorization` and checks Microsoft Graph returned the member.
    fn reads_member(&self, authorization: &str) {
        let answer = self.read(&format!("/v1.0/users/{USER}"), Some(authorization));
        assert_eq!(answer.status, 200, "{}", answer.body);
        let user = answer.json();
        assert_eq!(user["id"], USER);
        assert_eq!(user["displayName"], "Synthetic Member");
        assert_eq!(user["userPrincipalName"], "member@tenant.example");
    }

    /// Reads the member with `authorization` and checks Microsoft Graph refused the token.
    fn refuses(&self, authorization: Option<&str>) {
        let answer = self.read(&format!("/v1.0/users/{USER}"), authorization);
        assert_eq!(answer.status, 401, "{}", answer.body);
        assert_eq!(
            answer.json()["error"]["code"],
            "InvalidAuthenticationToken",
            "{}",
            answer.body
        );
    }
}

/// The claims of a token, read without checking its signature.
fn claims(token: &str) -> Value {
    let payload = token.split('.').nth(1).expect("a JWS payload");
    serde_json::from_slice(&decode(payload)).expect("claims")
}

/// `token` with its header or claims replaced, keeping the original signature.
fn altered(token: &str, part: usize, change: impl FnOnce(&mut Value)) -> String {
    let mut parts: Vec<String> = token.split('.').map(str::to_owned).collect();
    let mut value: Value = serde_json::from_slice(&decode(&parts[part])).expect("JSON part");
    change(&mut value);
    parts[part] = URL_SAFE_NO_PAD.encode(value.to_string());
    parts.join(".")
}

/// Microsoft Graph accepts a token for each of its three resource identifiers, with the scheme
/// in any case, and refuses one whose `aud` differs from them in case.
#[test]
fn graph_accepts_each_of_its_audiences() {
    let server = Server::start();
    for resource in [
        "https://graph.microsoft.com",
        "https://graph.microsoft.com/",
        GRAPH,
    ] {
        let token = server.graph_token(resource);
        let claims = claims(&token);
        assert_eq!(claims["aud"], resource);
        assert_eq!(claims["roles"], json!(["User.Read.All"]));
        server.reads_member(&format!("Bearer {token}"));
    }
    let token = server.graph_token("https://graph.microsoft.com");
    server.reads_member(&format!("bearer {token}"));
    server.reads_member(&format!("BEARER {token}"));

    let shouted = server.graph_token("HTTPS://GRAPH.MICROSOFT.COM");
    assert_eq!(claims(&shouted)["aud"], "HTTPS://GRAPH.MICROSOFT.COM");
    server.refuses(Some(&format!("Bearer {shouted}")));
}

/// Microsoft Graph accepts the local origin that the registered cloud uses as its audience, with
/// or without the final slash.
#[test]
fn graph_accepts_its_local_origin_as_an_audience_with_or_without_the_final_slash() {
    let server = Server::start_with_local_origins();
    let origin = server.graph.instance.endpoint("graph");

    for audience in [origin, origin.trim_end_matches('/')] {
        let token = server.graph_token(audience);
        assert_eq!(claims(&token)["aud"], audience);
        server.reads_member(&format!("Bearer {token}"));
    }
}

/// A valid token for another resource is refused even though it carries a role, and a valid
/// Microsoft Graph token that carries neither a role nor a delegated scope is denied the read with
/// Graph's 403 `Authorization_RequestDenied`.
#[test]
fn graph_refuses_other_audiences_and_callers_without_a_role() {
    let server = Server::start();
    let other = server.graph_token(OTHER);
    assert_eq!(claims(&other)["aud"], OTHER);
    assert_eq!(claims(&other)["roles"], json!(["Other.Read"]));
    server.refuses(Some(&format!("Bearer {other}")));

    let roleless = server.graph.app_token(
        UNASSIGNED,
        &server.graph.unassigned_secret,
        "https://graph.microsoft.com",
    );
    let roleless_claims = claims(&roleless);
    assert_eq!(roleless_claims["aud"], "https://graph.microsoft.com");
    assert_eq!(roleless_claims.get("roles"), None);
    assert_eq!(roleless_claims.get("scp"), None);
    let denied = server.read(
        &format!("/v1.0/users/{USER}"),
        Some(&format!("Bearer {roleless}")),
    );
    assert_eq!(denied.status, 403, "{}", denied.body);
    assert_eq!(
        denied.json()["error"]["code"],
        "Authorization_RequestDenied",
        "{}",
        denied.body
    );
}

/// A token for another local listener is not a Microsoft Graph token.
#[test]
fn graph_refuses_another_local_origin_as_an_audience() {
    let server = Server::start_with_local_origins();
    let audience = server
        .graph
        .instance
        .endpoint("resourceManager")
        .trim_end_matches('/');
    let token = server.graph_token(audience);

    assert_eq!(claims(&token)["aud"], audience);
    server.refuses(Some(&format!("Bearer {token}")));
}

/// A missing, malformed or altered token is refused, while the same token unaltered is accepted.
#[test]
fn graph_refuses_malformed_and_altered_tokens() {
    let server = Server::start();
    let token = server.graph_token("https://graph.microsoft.com");
    server.reads_member(&format!("Bearer {token}"));

    server.refuses(None);
    server.refuses(Some(&format!("Basic {token}")));
    server.refuses(Some("Bearer"));
    server.refuses(Some(&format!("Bearer{token}")));
    server.refuses(Some(&format!("Bearer {token}.extra")));
    let (unsigned, _) = token.rsplit_once('.').expect("a signature");
    server.refuses(Some(&format!("Bearer {unsigned}")));
    server.refuses(Some(&format!("Bearer {unsigned}.")));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 0, |header| header["alg"] = json!("none"))
    )));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 0, |header| header["kid"] = json!("absent-key"))
    )));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 1, |claims| claims["exp"] =
            json!(SELECTED_SECONDS + 7200))
    )));
    server.refuses(Some(&format!(
        "Bearer {}",
        altered(&token, 1, |claims| claims["aud"] = json!(GRAPH))
    )));
}

/// The token's lifetime is checked on the service clock: it's accepted from `nbf` until the
/// second before `exp`.
#[test]
fn graph_checks_the_token_lifetime_on_the_service_clock() {
    let server = Server::start();
    let token = server.graph_token("https://graph.microsoft.com");
    let claims = claims(&token);
    assert_eq!(claims["nbf"], SELECTED_SECONDS);
    assert_eq!(claims["exp"], SELECTED_SECONDS + 3600);
    let bearer = format!("Bearer {token}");

    server.reads_member(&bearer);
    server.set("2030-01-02T03:04:04Z");
    server.refuses(Some(&bearer));
    server.set("2030-01-02T04:04:04Z");
    server.reads_member(&bearer);
    server.set("2030-01-02T04:04:05Z");
    server.refuses(Some(&bearer));
}

/// A signed-in member's delegated token reads the member's own profile.
#[test]
fn graph_accepts_a_delegated_member_token() {
    let server = Server::start();
    let token = server.graph.member_token();
    let claims = claims(&token);
    assert_eq!(claims["oid"], USER);
    assert!(
        claims["scp"]
            .as_str()
            .is_some_and(|scope| !scope.is_empty())
    );

    let me = server.read("/v1.0/me", Some(&format!("Bearer {token}")));
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.json()["id"], USER);
    assert_eq!(me.json()["userPrincipalName"], "member@tenant.example");
}
