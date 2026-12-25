//! Exercises the query option values that Microsoft Graph's collection reads accept and refuse,
//! with a token from the instance's own authority.
//!
//! [Use query parameters](https://learn.microsoft.com/en-us/graph/query-parameters) gives the
//! options, and says to double a single quote inside a filter's literal. Azure Double answers `501`
//! to a value that it doesn't model.

use crate::support::authority;
use crate::support::graph;
use authority::{Answer, send};
use graph::{CLIENT, Graph};
use serde_json::{Value, json};

/// Microsoft Graph's `Directory.Read.All` application permission, which the client holds.
const DIRECTORY_READ_ALL: &str = "7ab1d382-f21e-4acd-a863-ba3e13f7da61";
/// The name of one of the tenant's two groups, with two quotes and a character outside ASCII.
const QUOTED: &str = "Zoë's 'readers";
const PLAIN: &str = "writers";

struct Server {
    graph: Graph,
    token: String,
}

impl Server {
    fn start() -> Self {
        let graph = Graph::start(|document| {
            graph::grant_graph_role(document, DIRECTORY_READ_ALL, "Directory.Read.All");
            document["groups"] = [
                ("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", QUOTED, "readers"),
                ("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", PLAIN, "writers"),
            ]
            .map(|(id, name, nickname)| {
                json!({"id":id,"displayName":name,"groupTypes":[],"mailEnabled":false,
                    "mail":null,"mailNickname":nickname,"securityEnabled":true})
            })
            .to_vec()
            .into();
        });
        let token = graph.app_token(CLIENT, &graph.secret, "https://graph.microsoft.com");
        Self { graph, token }
    }

    /// Microsoft Graph's answer to `GET /v1.0/groups?{query}`, sent as written.
    fn groups(&self, query: &str) -> Answer {
        send(
            self.graph.instance.endpoint("graph"),
            "GET",
            &format!("/v1.0/groups?{query}"),
            "",
            &[("Authorization", &format!("Bearer {}", self.token))],
        )
    }

    fn accepts(&self, query: &str) -> Value {
        let answer = self.groups(query);
        assert_eq!(answer.status, 200, "{query}: {}", answer.body);
        answer.json()
    }

    /// The names of the groups that `query` returns, in order.
    fn names(&self, query: &str) -> Vec<String> {
        self.accepts(query)["value"]
            .as_array()
            .expect("a group collection")
            .iter()
            .map(|group| group["displayName"].as_str().expect("a name").to_owned())
            .collect()
    }

    fn refuses(&self, query: &str, message: &str) {
        let answer = self.groups(query);
        assert_eq!(answer.status, 501, "{query}: {}", answer.body);
        let error = &answer.json()["error"];
        assert_eq!(error["code"], "NotImplemented", "{query}");
        assert_eq!(error["message"], message, "{query}");
    }
}

#[test]
fn a_filter_literal_carries_doubled_quotes_and_either_case_of_percent_encoding() {
    let server = Server::start();
    for literal in ["Zo%C3%AB''s ''readers", "Zo%c3%ab%27%27s%20%27%27readers"] {
        let query = format!("$filter=displayName eq '{literal}'").replace(' ', "%20");
        assert_eq!(server.names(&query), [QUOTED], "{query}");
    }
    let either =
        "$filter=displayName%20eq%20'Zo%C3%AB''s%20''readers'%20or%20displayName%20eq%20'writers'";
    assert_eq!(server.names(either).len(), 2);
}

#[test]
fn malformed_page_sizes_counts_and_continuations_are_refused() {
    let server = Server::start();
    assert_eq!(server.names("$top=1").len(), 1);
    for value in ["0", "-1", "x", ""] {
        server.refuses(&format!("$top={value}"), "The $top value must be positive.");
    }
    server.refuses("$top", "Query parameters require values.");

    assert_eq!(server.accepts("$count=true")["@odata.count"], 2);
    assert!(server.accepts("$count=false").get("@odata.count").is_none());
    server.refuses("$count=yes", "This query option is not modeled.");

    // `MQ` is the unpadded base64url form of `1`, which starts after the first group.
    let all = server.names("$top=2");
    assert_eq!(server.names("$skiptoken=MQ"), all[1..]);
    // Not base64url, then the encoded forms of the byte 0xFF, of `x` and of `-1`.
    for cursor in ["!", "_w", "eA", "LTE"] {
        server.refuses(
            &format!("$skiptoken={cursor}"),
            "Invalid continuation token.",
        );
    }
    // `Mw` is `3`, past both groups.
    server.refuses(
        "$skiptoken=Mw",
        "The continuation is outside this collection.",
    );
}

#[test]
fn malformed_filters_and_encodings_are_refused() {
    let server = Server::start();
    assert_eq!(server.names("$filter=displayName+eq+'writers'"), [PLAIN]);
    let equality = "Only equality filters joined by or are modeled.";
    for (filter, message) in [
        ("displayName+ne+'writers'", equality),
        ("displayName+eq+'writers'+and+mail+eq+'x'", equality),
        (
            "description+eq+'writers'",
            "This filter field is not modeled.",
        ),
        ("displayName+eq+writers", "Filter literals must be quoted."),
        ("displayName+eq+'writers", "Unterminated filter literal."),
        ("displayName+eq+'writers''", "Unterminated filter literal."),
        ("displayName+eq+'writers%2'", "Invalid percent encoding."),
        ("displayName+eq+'writers'%2", "Invalid percent encoding."),
        ("displayName+eq+'writers%FF'", "Query text must be UTF-8."),
    ] {
        server.refuses(&format!("$filter={filter}"), message);
    }
}
