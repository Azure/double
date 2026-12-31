//! Exercises the directory and membership reads of Microsoft Graph, and the `getMemberGroups` and
//! `checkMemberGroups` requests that Azure Double refuses, with tokens from the instance's own
//! authority. The Graph acceptance suite checks the successful answers with the released .NET
//! client.
//!
//! [directoryObject: getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0)
//! and [directoryObject: checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0)
//! give the request bodies, the limit of 20 groups in a check, and that `securityEnabledOnly` can
//! be true only for a user or a service principal. Azure Double accepts true only for a user.
//! [List a user's direct memberships](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0)
//! and [List a user's transitive memberships](https://learn.microsoft.com/en-us/graph/api/user-list-transitivememberof?view=graph-rest-1.0)
//! tell the direct groups from the nested ones.

use crate::support::authority;
use crate::support::graph;
use authority::{Answer, send};
use graph::{CLIENT, Graph, USER};
use serde_json::{Value, json};

/// Microsoft Graph's `Directory.Read.All` application permission, which the client holds.
const DIRECTORY_READ_ALL: &str = "7ab1d382-f21e-4acd-a863-ba3e13f7da61";
/// The group that holds the member.
const GROUP: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
/// The group that holds `GROUP`, so the member belongs to it only through `GROUP`.
const OUTER: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
/// A group without members.
const EMPTY: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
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
            document["groups"] = json!([
                group(GROUP, "Inner", &[USER]),
                group(OUTER, "Outer", &[GROUP]),
                group(EMPTY, "Empty", &[]),
            ]);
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

    /// The body of Microsoft Graph's successful answer to `method /v1.0/{path}` with `token`.
    fn answers(&self, method: &str, path: &str, body: &str, token: &str) -> Value {
        let answer = send(
            self.graph.instance.endpoint("graph"),
            method,
            &format!("/v1.0/{path}"),
            body,
            &[
                ("Authorization", &format!("Bearer {token}")),
                ("Content-Type", "application/json"),
            ],
        );
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer.json()
    }

    /// Checks that `GET /v1.0/{path}` with `token` lists the groups `expected`, in any order.
    fn lists_groups(&self, path: &str, token: &str, expected: &[&str]) {
        let page = self.answers("GET", path, "", token);
        let items = page["value"].as_array().expect("a value array");
        assert!(
            items
                .iter()
                .all(|item| item["@odata.type"] == "#microsoft.graph.group"),
            "{path}: {page}"
        );
        let ids = items
            .iter()
            .map(|item| item["id"].as_str().expect("an id"))
            .collect();
        assert_eq!(sorted(ids), sorted(expected.to_vec()), "{path}");
    }

    /// Checks both membership actions on the object at `path`, which belongs to the groups
    /// `expected`: `getMemberGroups` returns them all, and `checkMemberGroups` those of the
    /// tenant's groups that the request names.
    fn acts_on_groups(&self, path: &str, token: &str, expected: &[&str]) {
        for (action, body) in [
            ("getMemberGroups", json!({"securityEnabledOnly":false})),
            (
                "checkMemberGroups",
                json!({"groupIds":[GROUP, OUTER, EMPTY]}),
            ),
        ] {
            let path = format!("{path}/{action}");
            let answer = self.answers("POST", &path, &body.to_string(), token);
            assert!(
                answer["@odata.context"]
                    .as_str()
                    .is_some_and(|context| context.ends_with("$metadata#Collection(Edm.String)")),
                "{path}: {answer}"
            );
            let ids = answer["value"]
                .as_array()
                .expect("a value array")
                .iter()
                .map(|id| id.as_str().expect("an id"))
                .collect();
            assert_eq!(sorted(ids), sorted(expected.to_vec()), "{path}");
        }
        let body = json!({"groupIds":[EMPTY, OUTER]}).to_string();
        let path = format!("{path}/checkMemberGroups");
        let answer = self.answers("POST", &path, &body, token);
        assert_eq!(answer["value"], json!([OUTER]), "{path}");
    }

    fn refuses(&self, path: &str, body: &str, message: &str) {
        let answer = self.post(path, body);
        assert_eq!(answer.status, 501, "{path} {body}: {}", answer.body);
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "NotImplemented", "{path} {body}");
        assert_eq!(error["message"], message, "{path} {body}");
    }
}

/// A security group with the display name `name` that holds the objects `members`.
fn group(id: &str, name: &str, members: &[&str]) -> Value {
    let members: Vec<String> = members
        .iter()
        .map(|member| format!("https://graph.microsoft.com/v1.0/directoryObjects/{member}"))
        .collect();
    json!({"id":id,"displayName":name,"groupTypes":[],"mailEnabled":false,"mail":null,
        "mailNickname":name,"securityEnabled":true,"members@odata.bind":members})
}

fn sorted(mut ids: Vec<&str>) -> Vec<&str> {
    ids.sort_unstable();
    ids
}

// covers: graph users.user.ListUser
// covers: graph groups.group.ListGroup
// covers: graph groups.group.GetGroup
// covers: graph directoryObjects.directoryObject.GetDirectoryObject
#[test]
fn directory_reads_return_the_tenants_users_and_groups() {
    let server = Server::start();
    let read = |path: &str| server.answers("GET", path, "", &server.token);

    let users = read("users");
    assert_eq!(users["value"].as_array().map(Vec::len), Some(1), "{users}");
    assert_eq!(users["value"][0]["id"], USER);
    assert_eq!(
        users["value"][0]["userPrincipalName"],
        "member@tenant.example"
    );
    server.lists_groups("groups", &server.token, &[GROUP, OUTER, EMPTY]);

    let group = read(&format!("groups/{OUTER}"));
    assert_eq!(group["id"], OUTER);
    assert_eq!(group["displayName"], "Outer");
    for (id, kind, name) in [
        (USER, "#microsoft.graph.user", "Synthetic Member"),
        (GROUP, "#microsoft.graph.group", "Inner"),
    ] {
        let object = read(&format!("directoryObjects/{id}"));
        assert_eq!(object["id"], id);
        assert_eq!(object["@odata.type"], kind, "{object}");
        assert_eq!(object["displayName"], name);
    }
}

// covers: graph users.ListMemberOf
// covers: graph users.ListTransitiveMemberOf
// covers: graph groups.ListMemberOf
// covers: graph groups.ListTransitiveMemberOf
// covers: graph me.ListMemberOf
#[test]
fn a_nested_group_is_only_a_transitive_membership() {
    let server = Server::start();
    let token = &server.token;

    server.lists_groups(&format!("users/{USER}/memberOf"), token, &[GROUP]);
    server.lists_groups(
        &format!("users/{USER}/transitiveMemberOf"),
        token,
        &[GROUP, OUTER],
    );
    for relation in ["memberOf", "transitiveMemberOf"] {
        server.lists_groups(&format!("groups/{GROUP}/{relation}"), token, &[OUTER]);
        server.lists_groups(&format!("groups/{OUTER}/{relation}"), token, &[]);
    }
    server.lists_groups("me/memberOf", &server.graph.member_token(), &[GROUP]);
}

// covers: graph users.user.checkMemberGroups
// covers: graph users.user.getMemberGroups
// covers: graph groups.group.checkMemberGroups
// covers: graph groups.group.getMemberGroups
// covers: graph directoryObjects.directoryObject.checkMemberGroups
// covers: graph directoryObjects.directoryObject.getMemberGroups
// covers: graph me.checkMemberGroups
// covers: graph me.getMemberGroups
#[test]
fn membership_actions_return_direct_and_nested_groups() {
    let server = Server::start();
    let token = &server.token;

    server.acts_on_groups(&format!("users/{USER}"), token, &[GROUP, OUTER]);
    server.acts_on_groups(&format!("groups/{GROUP}"), token, &[OUTER]);
    server.acts_on_groups(&format!("directoryObjects/{USER}"), token, &[GROUP, OUTER]);
    server.acts_on_groups(&format!("directoryObjects/{GROUP}"), token, &[OUTER]);
    server.acts_on_groups("me", &server.graph.member_token(), &[GROUP, OUTER]);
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
