//! Exercises the `getMemberGroups` and `checkMemberGroups` requests that Azure Double refuses, with
//! a token from the instance's own authority. The Graph acceptance suite checks the successful
//! answers.
//!
//! [directoryObject: getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0)
//! and [directoryObject: checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0)
//! give the request bodies, the limit of 20 groups in a check, and that `securityEnabledOnly` can
//! be true only for a user or a service principal. Azure Double accepts true only for a user.

use crate::support::authority;
use crate::support::graph;
use authority::{Answer, send};
use graph::{CLIENT, Graph, USER};
use serde_json::json;

/// Microsoft Graph's `Directory.Read.All` application permission, which the client holds.
const DIRECTORY_READ_ALL: &str = "7ab1d382-f21e-4acd-a863-ba3e13f7da61";
/// The tenant's group.
const GROUP: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
/// An ID that no object has.
const ABSENT: &str = "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee";

struct Server {
    graph: Graph,
    token: String,
}

impl Server {
    fn start() -> Self {
        let graph = Graph::start(|document| {
            graph::grant_graph_role(document, DIRECTORY_READ_ALL, "Directory.Read.All");
            document["groups"] = json!([{"id":GROUP,"displayName":"group","groupTypes":[],
                "mailEnabled":false,"mail":null,"mailNickname":"group","securityEnabled":true}]);
        });
        let token = graph.app_token(CLIENT, &graph.secret, "https://graph.microsoft.com");
        Self { graph, token }
    }

    /// Microsoft Graph's answer to `POST /v1.0/{path}` with `body`, sent as written.
    fn post(&self, path: &str, body: &str) -> Answer {
        send(
            self.graph.instance.endpoint("graph"),
            "POST",
            &format!("/v1.0/{path}"),
            body,
            &[
                ("Authorization", &format!("Bearer {}", self.token)),
                ("Content-Type", "application/json"),
            ],
        )
    }

    fn refuses(&self, path: &str, body: &str, message: &str) {
        let answer = self.post(path, body);
        assert_eq!(answer.status, 501, "{path} {body}: {}", answer.body);
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "NotImplemented", "{path} {body}");
        assert_eq!(error["message"], message, "{path} {body}");
    }
}

#[test]
fn unmodeled_membership_requests_are_refused_with_the_reason() {
    let server = Server::start();
    let get = format!("users/{USER}/getMemberGroups");
    let check = format!("users/{USER}/checkMemberGroups");
    for target in ["users", "groups", "directoryObjects"] {
        for (action, body) in [
            ("getMemberGroups", json!({"securityEnabledOnly":false})),
            ("checkMemberGroups", json!({"groupIds":[GROUP]})),
        ] {
            server.refuses(
                &format!("{target}/{ABSENT}/{action}"),
                &body.to_string(),
                "Membership actions on an object that doesn't exist are not modeled.",
            );
        }
    }
    for path in [&get, &check] {
        server.refuses(path, "{", "Membership actions require a JSON object.");
    }
    for body in ["{}", r#"{"securityEnabledOnly":"true"}"#] {
        server.refuses(&get, body, "getMemberGroups requires securityEnabledOnly.");
    }
    server.refuses(
        &format!("groups/{GROUP}/getMemberGroups"),
        r#"{"securityEnabledOnly":true}"#,
        "securityEnabledOnly for non-user targets is not modeled.",
    );
    server.refuses(&check, "{}", "checkMemberGroups requires groupIds.");
    for (ids, message) in [
        (json!(GROUP), "checkMemberGroups requires groupIds."),
        (
            json!(vec![GROUP; 21]),
            "checkMemberGroups with more than 20 groupIds is not modeled.",
        ),
        (json!([1]), "groupIds must be strings."),
        (json!([GROUP, ABSENT]), "Unknown groupIds are not modeled."),
        (
            json!([GROUP, GROUP.to_uppercase()]),
            "Duplicate groupIds are not modeled.",
        ),
    ] {
        server.refuses(&check, &json!({"groupIds":ids}).to_string(), message);
    }
}
