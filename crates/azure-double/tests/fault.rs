//! Runs `azure-double start` and sets fault rules the way a test harness does: `azure-double fault
//! set` makes the next requests on a path of one listener answer with an error, until the rule's
//! count runs out. Without a status or a body, a rule answers Microsoft Graph's throttling error.
//!
//! The throttling error's shape comes from Microsoft Graph's throttling guidance:
//! <https://learn.microsoft.com/en-us/graph/throttling#sample-response>.

use crate::support::instance;
use crate::support::tls_client::StateHome;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use instance::{Answer, Instance, send, stderr};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Riley Reader's object ID in the harness seed.
const RILEY: &str = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
/// An unsigned access token whose `oid` claim is Riley's object ID. Fault rules read the claim
/// without checking the signature, because they decide which response to fake, not who may call.
const RILEY_TOKEN: &str = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJvaWQiOiJkZWQyZGVmYi1jMmJmLTQ3MTEtOGU2MC0zNDczZjczZTNiNmEiLCJ0aWQiOiI5NjEwNWJlYS03NjY2LTQxNjUtOGU0ZS0yMjA0MDdhZGRiOWIifQ.";
/// An unsigned access token whose `oid` claim is Alex's object ID.
const ALEX_TOKEN: &str = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJvaWQiOiI0ZDc0M2RiMC0xZjQzLTQ5NTctYTZmMi05Nzk1OTUyNGEwZDkiLCJ0aWQiOiI5NjEwNWJlYS03NjY2LTQxNjUtOGU0ZS0yMjA0MDdhZGRiOWIifQ.";

/// Checks that `answer` is the throttling error from Microsoft Graph's sample response, with this
/// `Retry-After`, or with none.
fn assert_throttled(answer: &Answer, retry_after: Option<&str>) {
    assert_eq!(answer.status, 429, "{}", answer.text());
    assert_eq!(answer.header("retry-after"), retry_after);
    assert_eq!(answer.header("content-type"), Some("application/json"));
    let body = answer.json();
    assert_eq!(body["error"]["code"], "TooManyRequests");
    assert_eq!(body["error"]["message"], "Please retry again later.");
    let inner = &body["error"]["innerError"];
    assert_eq!(inner["code"], "429");
    assert_eq!(inner["status"], "429");
    assert_eq!(inner["message"], "Please retry after");
    let keys: BTreeSet<&str> = inner
        .as_object()
        .expect("innerError is an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from(["code", "date", "message", "request-id", "status"])
    );
    let date = inner["date"].as_str().expect("a date");
    assert!(
        date.len() == 19
            && date.char_indices().all(|(index, character)| match index {
                4 | 7 => character == '-',
                10 => character == 'T',
                13 | 16 => character == ':',
                _ => character.is_ascii_digit(),
            }),
        "the date looks like 2020-08-18T12:51:51: {date}"
    );
    let request_id = inner["request-id"].as_str().expect("a request ID");
    let groups: Vec<usize> = request_id.split('-').map(str::len).collect();
    assert_eq!(groups, [8, 4, 4, 4, 12], "{request_id}");
    assert!(
        request_id
            .chars()
            .all(|character| character == '-' || character.is_ascii_hexdigit()),
        "{request_id}"
    );
}

/// The status codes the Microsoft Graph SDK for .NET's retry handler retries: `503`, `504`, and
/// `429`. See `ShouldRetry` in Kiota's `RetryHandler.cs` at v1.17.1, lines 225 to 233.
const RETRIED: [u16; 3] = [503, 504, 429];
/// How many times the handler retries a request by default: `DefaultMaxRetry` in Kiota's
/// `RetryHandlerOption.cs` at v1.17.1, line 17.
const MAX_RETRY: u32 = 3;

/// Sends `GET path` to Microsoft Graph and retries it on the wire the way the default retry
/// handler of the Microsoft Graph SDK for .NET does, and returns every answer in order.
///
/// Microsoft.Graph 5.99.0 depends on Microsoft.Graph.Core 3.2.4, which depends on
/// Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. Microsoft.Graph.Core's `GraphClientFactory`
/// takes Kiota's default handlers
/// (<https://github.com/microsoftgraph/msgraph-sdk-dotnet-core/blob/70a464414ea13d0aa4f557cf5c809dc013f83c73/src/Microsoft.Graph.Core/Requests/GraphClientFactory.cs#L171-L173>,
/// tag 3.2.4), which include a `RetryHandler` with the default options
/// (<https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/KiotaClientFactory.cs#L116>).
/// The handler at Kiota tag v1.17.1
/// (<https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/RetryHandler.cs>):
///
/// - retries a response whose status `ShouldRetry` lists (lines 76 and 225 to 233), at most
///   `MaxRetry` times (line 104), which defaults to 3
///   (<https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/Options/RetryHandlerOption.cs#L17>);
/// - waits the number of seconds in the response's `Retry-After` header, and falls back to its
///   own exponential delay when the header is missing or isn't a number of seconds or an HTTP date
///   (lines 180 to 207);
/// - sends each retry with a `Retry-Attempt` header holding the retry number (lines 136 to 138
///   and 162 to 169);
/// - returns the first response it doesn't retry (lines 146 to 149), and after the last retry
///   throws an `AggregateException` whose last inner exception holds the last response (lines 152
///   to 154).
fn send_like_the_graph_retry_handler(server: &Instance, path: &str) -> Vec<Answer> {
    let mut answers = vec![server.graph("GET", path, None)];
    for attempt in 1..=MAX_RETRY {
        let last = answers.last().expect("an answer");
        if !RETRIED.contains(&last.status) {
            break;
        }
        let seconds: u64 = last
            .header("retry-after")
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("a Retry-After in seconds: {}", last.text()));
        thread::sleep(Duration::from_secs(seconds));
        let attempt = attempt.to_string();
        let headers = [("Accept", "application/json"), ("Retry-Attempt", &attempt)];
        answers.push(server.send("graph", "GET", path, &headers));
    }
    answers
}

/// A rule with a count of 3 throttles the first three attempts and lets the fourth reach routing.
/// A rule with a count of 4 throttles all four attempts. Each `429` carries `Retry-After` in
/// seconds, which the raw HTTP client waits before sending another request.
#[test]
fn the_graph_retry_handler_absorbs_a_count_of_3_and_not_a_count_of_4() {
    let server = Instance::start(BIN, &[]);
    for (name, path, count) in [("three", "/v1.0/users", 3), ("four", "/v1.0/groups", 4)] {
        let body = json!({ "path": path, "method": "GET", "count": count, "retryAfter": 1 });
        let set = server.call(
            "PUT",
            &format!("/api/management/faults/{name}"),
            None,
            Some(&body.to_string()),
        );
        assert_eq!(set.status, 200, "{}", set.text());
    }

    let absorbed = send_like_the_graph_retry_handler(&server, "/v1.0/users");
    assert_eq!(absorbed.len(), 4, "the first request and 3 retries");
    for answer in &absorbed[..3] {
        assert_throttled(answer, Some("1"));
    }
    let last = &absorbed[3];
    assert!(!RETRIED.contains(&last.status), "{}", last.text());

    let seen = send_like_the_graph_retry_handler(&server, "/v1.0/groups");
    assert_eq!(seen.len(), 4, "the first request and 3 retries");
    for answer in &seen {
        assert_throttled(answer, Some("1"));
    }
}

/// The rule's fields, without its `etag`.
fn without_etag(mut rule: Value) -> Value {
    rule.as_object_mut()
        .and_then(|rule| rule.remove("etag"))
        .expect("a rule has an etag");
    rule
}

/// The next requests on the rule's Microsoft Graph path get the documented throttling error, as
/// many as the rule's count, and then requests pass again. Other paths and other listeners never
/// see the rule.
#[test]
fn graph_requests_get_the_throttling_error_until_the_count_runs_out() {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "users",
        "--path",
        "/v1.0/users",
        "--count",
        "2",
        "--retry-after",
        "7",
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let created: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        without_etag(created),
        json!({
            "name": "users",
            "host": "graph",
            "path": "/v1.0/users",
            "count": 2,
            "remaining": 2,
            "retryAfter": 7,
        })
    );

    let other_path = server.graph("GET", "/v1.0/groups", None);
    assert_ne!(other_path.status, 429, "{}", other_path.text());
    let other_listener = server.send("resourceManager", "GET", "/v1.0/users", &[]);
    assert_ne!(other_listener.status, 429, "{}", other_listener.text());

    assert_throttled(&server.graph("GET", "/v1.0/users?$top=1", None), Some("7"));
    assert_throttled(&server.graph("GET", "/V1.0/Users", None), Some("7"));
    let after = server.graph("GET", "/v1.0/users", None);
    assert_ne!(after.status, 429, "{}", after.text());

    let output = server.run(&["fault", "show", "--name", "users", "--output", "json"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let shown: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(shown["remaining"], 0);
    assert_eq!(shown["count"], 2);

    let output = server.run(&["fault", "list"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    let row = text
        .lines()
        .find(|line| line.starts_with("users "))
        .unwrap_or_else(|| panic!("a row for the rule: {text}"));
    assert!(row.contains("/v1.0/users"), "{text}");
}

/// A rule scoped to a method and a principal throttles only that principal's requests with that
/// method, and `*` stands for exactly one path segment.
#[test]
fn a_rule_can_be_scoped_to_a_method_and_a_principal() {
    let server = Instance::start(BIN, &[]);
    let body = json!({
        "path": "/v1.0/users/*/memberOf",
        "method": "post",
        "principal": RILEY,
        "count": 1,
        "retryAfter": 0,
    })
    .to_string();
    let set = server.call("PUT", "/api/management/faults/riley", None, Some(&body));
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(set.json()["method"], "POST");
    assert_eq!(set.json()["principal"], RILEY);

    let riley = format!("Bearer {RILEY_TOKEN}");
    let alex = format!("Bearer {ALEX_TOKEN}");
    for (method, path, token) in [
        ("POST", "/v1.0/users/abc/memberOf", None),
        ("GET", "/v1.0/users/abc/memberOf", Some(riley.as_str())),
        ("POST", "/v1.0/users/abc/memberOf", Some(alex.as_str())),
        ("POST", "/v1.0/users/abc/def/memberOf", Some(riley.as_str())),
        ("POST", "/v1.0/users/memberOf", Some(riley.as_str())),
        (
            "POST",
            "/v1.0/users/abc/memberOf",
            Some("Bearer not-a-token"),
        ),
    ] {
        let answer = server.graph(method, path, token);
        assert_ne!(answer.status, 429, "{method} {path} {token:?}");
    }
    let shown = server.call("GET", "/api/management/faults/riley", None, None);
    assert_eq!(shown.json()["remaining"], 1, "{}", shown.text());

    assert_throttled(
        &server.graph("POST", "/v1.0/users/abc/memberOf", Some(&riley)),
        Some("0"),
    );
    let again = server.graph("POST", "/v1.0/users/abc/memberOf", Some(&riley));
    assert_ne!(again.status, 429, "{}", again.text());
}

/// A rule changes only at the version that was read. Each throttled request changes the rule, so
/// a change made from a version read before the request fails too, and its message names the
/// version to send.
#[test]
fn rules_change_only_at_the_version_you_read() {
    let server = Instance::start(BIN, &[]);
    let body = r#"{"path":"/v1.0/me","count":1,"retryAfter":1}"#;
    let created = server.call("PUT", "/api/management/faults/me", None, Some(body));
    assert_eq!(created.status, 200, "{}", created.text());
    let first = created.header("etag").expect("an ETag").to_owned();

    let again = server.call("PUT", "/api/management/faults/me", None, Some(body));
    assert_eq!(again.status, 428, "{}", again.text());
    assert_eq!(again.json()["error"]["code"], "VersionRequired");

    assert_throttled(&server.graph("GET", "/v1.0/me", None), Some("1"));
    let stale = server.call("PUT", "/api/management/faults/me", Some(&first), Some(body));
    assert_eq!(stale.status, 412, "{}", stale.text());
    let message = stale.json()["error"]["message"]
        .as_str()
        .expect("a message")
        .to_owned();
    let shown = server.call("GET", "/api/management/faults/me", None, None);
    let current = shown.header("etag").expect("an ETag").to_owned();
    assert_ne!(current, first);
    assert!(
        message.contains(&format!("If-Match: {current}")),
        "{message}"
    );

    let reset = server.call(
        "PUT",
        "/api/management/faults/me",
        Some(&current),
        Some(body),
    );
    assert_eq!(reset.status, 200, "{}", reset.text());
    assert_eq!(reset.json()["remaining"], 1);
    let current = reset.header("etag").expect("an ETag").to_owned();

    let output = server.run(&["fault", "delete", "--name", "me"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("VersionRequired: "),
        "{}",
        stderr(&output)
    );
    let version = current.trim_matches('"');
    let output = server.run(&["fault", "delete", "--name", "me", "--if-match", version]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let passes = server.graph("GET", "/v1.0/me", None);
    assert_ne!(passes.status, 429, "{}", passes.text());

    let output = server.run(&["fault", "show", "--name", "me"]);
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(
        message.starts_with("NotFound: ") && message.contains("azure-double fault list"),
        "{message}"
    );
}

/// A rule Azure Double can't apply is refused with a message that says what to send instead, and
/// nothing is stored.
#[test]
fn bad_rules_are_refused_with_what_to_do() {
    let server = Instance::start(BIN, &[]);
    for (name, body, expected) in [
        (
            "storage",
            json!({ "host": "storage", "path": "/subscriptions", "count": 1, "retryAfter": 1 }),
            "portal, resourceManager, authority, graph, keyVault, devOps, blob, queue, appConfiguration, managedIdentity, communicationEmail, or table",
        ),
        (
            "relative",
            json!({ "path": "v1.0/users", "count": 1, "retryAfter": 1 }),
            "start with '/'",
        ),
        (
            "query",
            json!({ "path": "/v1.0/users?$top=1", "count": 1, "retryAfter": 1 }),
            "query",
        ),
        (
            "partial",
            json!({ "path": "/v1.0/us*", "count": 1, "retryAfter": 1 }),
            "whole path segment",
        ),
        (
            "method",
            json!({ "path": "/v1.0/users", "method": "FETCH", "count": 1, "retryAfter": 1 }),
            "GET, HEAD, POST, PUT, PATCH, DELETE, or OPTIONS",
        ),
        (
            "zero",
            json!({ "path": "/v1.0/users", "count": 0, "retryAfter": 1 }),
            "azure-double fault delete",
        ),
        (
            "negative",
            json!({ "path": "/v1.0/users", "count": 1, "retryAfter": -1 }),
            "0 or more seconds",
        ),
        (
            "bad%20name",
            json!({ "path": "/v1.0/users", "count": 1, "retryAfter": 1 }),
            "letters, digits, and hyphens",
        ),
        (
            "success",
            json!({ "path": "/v1.0/users", "status": 200, "body": {}, "count": 1 }),
            "400 to 599",
        ),
        (
            "redirect",
            json!({ "path": "/v1.0/users", "status": 302, "body": {}, "count": 1 }),
            "400 to 599",
        ),
        (
            "undocumented",
            json!({ "host": "keyVault", "path": "/secrets/*", "status": 418, "count": 1 }),
            "--body",
        ),
        (
            "graph-unavailable",
            json!({ "path": "/v1.0/users", "status": 503, "count": 1 }),
            "for status 503 on graph",
        ),
        (
            "vault-throttled",
            json!({ "host": "keyVault", "path": "/secrets/*", "count": 1 }),
            "for status 429 on keyVault",
        ),
        (
            "body-array",
            json!({ "path": "/v1.0/users", "status": 500, "body": [1], "count": 1 }),
            "must be an object",
        ),
        (
            "retry-header",
            json!({ "path": "/v1.0/users", "header": { "Retry-After": "1" }, "count": 1 }),
            "--retry-after",
        ),
        (
            "length-header",
            json!({ "path": "/v1.0/users", "header": { "Content-Length": "0" }, "count": 1 }),
            "sets it",
        ),
        (
            "hop-header",
            json!({ "path": "/v1.0/users", "header": { "Connection": "close" }, "count": 1 }),
            "sets it",
        ),
        (
            "header-name",
            json!({ "path": "/v1.0/users", "header": { "bad name": "x" }, "count": 1 }),
            "header name",
        ),
        (
            "header-value",
            json!({ "path": "/v1.0/users", "header": { "x-ms-a": "line\nbreak" }, "count": 1 }),
            "header value",
        ),
        (
            "header-twice",
            json!({ "path": "/v1.0/users", "header": { "x-ms-a": "1", "X-MS-A": "2" }, "count": 1 }),
            "twice",
        ),
        (
            "header-number",
            json!({ "path": "/v1.0/users", "header": { "x-ms-a": 1 }, "count": 1 }),
            "values are strings",
        ),
        (
            "management",
            json!({ "host": "portal", "path": "/api/management/faults/*", "count": 1, "status": 500, "body": {} }),
            "management API",
        ),
    ] {
        let answer = server.call(
            "PUT",
            &format!("/api/management/faults/{name}"),
            None,
            Some(&body.to_string()),
        );
        assert_eq!(answer.status, 400, "{name}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{name}");
        let message = answer.json()["error"]["message"]
            .as_str()
            .expect("a message")
            .to_owned();
        assert!(message.contains(expected), "{name}: {message}");
    }
    let listed = server.call("GET", "/api/management/faults", None, None);
    assert_eq!(listed.json(), json!([]), "{}", listed.text());
}

/// Without a body, a rule answers the error body Microsoft documents for its status on its
/// listener. Microsoft documents one for Microsoft Graph's `429`, so a Graph rule that names the
/// status gets the same throttling error as one that names neither, and without `--retry-after`
/// it has no `Retry-After` header, which Microsoft Graph's guidance allows for.
#[test]
fn a_graph_429_without_a_body_is_the_documented_throttling_error() {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&[
        "fault", "set", "--name", "me", "--path", "/v1.0/me", "--status", "429", "--count", "1",
        "--output", "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let created: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        without_etag(created),
        json!({
            "name": "me",
            "host": "graph",
            "path": "/v1.0/me",
            "status": 429,
            "count": 1,
            "remaining": 1,
        })
    );
    assert_throttled(&server.graph("GET", "/v1.0/me", None), None);
}

/// An error body for the tests' rules to answer with. Its code and message are the test's own,
/// because Azure Double knows no `503` body that Microsoft documents for it. The error's shape
/// follows [Answer with any error](https://github.com/Azure/double/blob/main/docs/management.md#answer-with-any-error).
const ARM_UNAVAILABLE: &str =
    r#"{"error":{"code":"ServiceUnavailable","message":"The service is unavailable."}}"#;

/// A path on the Resource Manager listener that the rules in these tests answer.
const RESOURCE_GROUPS: &str =
    "/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups?api-version=2021-04-01";

/// A rule on the Resource Manager listener answers with the status, the body, the headers, and the
/// `Retry-After` it names, before any route runs, until its count runs out. The same path on
/// every other listener never sees it. The header is one that Resource Manager returns on read
/// operations, with the number of reads the subscription has left, as its throttling guidance
/// describes:
/// <https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/request-limits-and-throttling#remaining-requests>.
#[test]
fn a_resource_manager_path_gets_the_status_body_and_headers_the_rule_names() {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "arm",
        "--host",
        "resourceManager",
        "--path",
        "/subscriptions/*/resourceGroups",
        "--status",
        "503",
        "--body",
        ARM_UNAVAILABLE,
        "--header",
        "x-ms-ratelimit-remaining-subscription-reads=0",
        "--header",
        "content-type=application/problem+json",
        "--retry-after",
        "5",
        "--count",
        "2",
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let created: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let body: Value = serde_json::from_str(ARM_UNAVAILABLE).expect("JSON");
    assert_eq!(
        without_etag(created),
        json!({
            "name": "arm",
            "host": "resourceManager",
            "path": "/subscriptions/*/resourceGroups",
            "status": 503,
            "body": body,
            "header": {
                "x-ms-ratelimit-remaining-subscription-reads": "0",
                "content-type": "application/problem+json"
            },
            "count": 2,
            "remaining": 2,
            "retryAfter": 5,
        })
    );

    for host in ["portal", "authority", "graph", "keyVault"] {
        let answer = server.send(host, "GET", RESOURCE_GROUPS, &[]);
        assert_ne!(answer.status, 503, "{host}: {}", answer.text());
    }
    for _ in 0..2 {
        let answer = server.send("resourceManager", "GET", RESOURCE_GROUPS, &[]);
        assert_eq!(answer.status, 503, "{}", answer.text());
        assert_eq!(answer.header("retry-after"), Some("5"));
        assert_eq!(
            answer.header("x-ms-ratelimit-remaining-subscription-reads"),
            Some("0")
        );
        assert_eq!(
            answer.header("content-type"),
            Some("application/problem+json")
        );
        assert_eq!(answer.json(), body);
    }
    let after = server.send("resourceManager", "GET", RESOURCE_GROUPS, &[]);
    assert_ne!(after.status, 503, "{}", after.text());
    let shown = server.call("GET", "/api/management/faults/arm", None, None);
    assert_eq!(shown.json()["remaining"], 0, "{}", shown.text());
}

/// A rule answers only the listener it names: requests on the same path to every other listener
/// pass, and its count stays where it was until a request reaches its own listener.
#[test]
fn a_rule_for_one_listener_never_answers_another() {
    let server = Instance::start(BIN, &[]);
    let body = r#"{"path":"/secrets/*","host":"keyVault","status":500,"body":{"error":{"code":"x"}},"count":1}"#;
    let set = server.call("PUT", "/api/management/faults/vault", None, Some(body));
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(set.json()["host"], "keyVault");

    for host in ["portal", "resourceManager", "authority", "graph"] {
        let answer = server.send(host, "GET", "/secrets/one?api-version=7.4", &[]);
        assert_ne!(answer.status, 500, "{host}: {}", answer.text());
    }
    let shown = server.call("GET", "/api/management/faults/vault", None, None);
    assert_eq!(shown.json()["remaining"], 1, "{}", shown.text());

    let answer = server.send("keyVault", "GET", "/secrets/one?api-version=7.4", &[]);
    assert_eq!(answer.status, 500, "{}", answer.text());
    assert_eq!(answer.json(), json!({ "error": { "code": "x" } }));
    assert_eq!(answer.header("retry-after"), None);
    let shown = server.call("GET", "/api/management/faults/vault", None, None);
    assert_eq!(shown.json()["remaining"], 0, "{}", shown.text());
}

/// A rule can name the managed identity listener as `managedIdentity`, the name `start` gives its
/// endpoint. It answers the IMDS token path there and nowhere else. The body is IMDS's documented
/// `500` token error, whose `error` is `unknown`:
/// <https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference>.
#[test]
fn a_rule_can_answer_the_managed_identity_listener() {
    let server = Instance::start(BIN, &["--managed-identity-origin", "http://127.0.0.1:0"]);
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "imds",
        "--host",
        "managedIdentity",
        "--path",
        "/metadata/identity/oauth2/token",
        "--status",
        "500",
        "--body",
        r#"{"error":"unknown","error_description":"Failed to retrieve token from the Active directory."}"#,
        "--count",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let shown = server.call("GET", "/api/management/faults/imds", None, None);
    assert_eq!(shown.json()["host"], "managedIdentity", "{}", shown.text());

    let path = "/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https%3A%2F%2Fvault.azure.net";
    for host in [
        "portal",
        "resourceManager",
        "authority",
        "graph",
        "keyVault",
    ] {
        let answer = server.send(host, "GET", path, &[("Metadata", "true")]);
        assert_ne!(answer.status, 500, "{host}: {}", answer.text());
    }
    let answer = server.send("managedIdentity", "GET", path, &[("Metadata", "true")]);
    assert_eq!(answer.status, 500, "{}", answer.text());
    assert_eq!(
        answer.json(),
        json!({ "error": "unknown", "error_description": "Failed to retrieve token from the Active directory." })
    );
    // Once the count runs out, the rule no longer answers: the request gets the listener's own
    // answer, not the rule's 500, and the rule shows none remaining.
    let after = server.send("managedIdentity", "GET", path, &[("Metadata", "true")]);
    assert_ne!(after.status, 500, "{}", after.text());
    let shown = server.call("GET", "/api/management/faults/imds", None, None);
    assert_eq!(shown.json()["remaining"], 0, "{}", shown.text());
}

/// Every answer is JSON unless the rule's headers say otherwise: a `content-type` header replaces
/// `application/json`. The problem-details type and body are the test's own.
#[test]
fn a_rule_header_replaces_the_content_type() {
    let server = Instance::start(BIN, &[]);
    let body = r#"{"path":"/v1.0/me","status":400,"body":{"title":"Bad"},"header":{"Content-Type":"application/problem+json"},"count":1}"#;
    let set = server.call("PUT", "/api/management/faults/problem", None, Some(body));
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(
        set.json()["header"],
        json!({ "content-type": "application/problem+json" })
    );
    let answer = server.graph("GET", "/v1.0/me", None);
    assert_eq!(answer.status, 400, "{}", answer.text());
    assert_eq!(
        answer.header("content-type"),
        Some("application/problem+json")
    );
    assert_eq!(answer.json(), json!({ "title": "Bad" }));
}

/// When more requests race for a rule than its count, exactly the count of them get the error,
/// and the rest reach the listener's routes.
#[test]
fn a_rule_answers_exactly_its_count_when_requests_race() {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "token",
        "--host",
        "authority",
        "--method",
        "post",
        "--path",
        "/*/oauth2/v2.0/token",
        "--status",
        "500",
        "--body",
        r#"{"error":"temporarily_unavailable"}"#,
        "--count",
        "3",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let port = server.port("authority");
    let statuses: Vec<u16> = thread::scope(|scope| {
        let requests: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(move || {
                    send(port, "POST", "/organizations/oauth2/v2.0/token", &[], b"").status
                })
            })
            .collect();
        requests
            .into_iter()
            .map(|request| request.join().expect("no panic"))
            .collect()
    });
    assert_eq!(
        statuses.iter().filter(|status| **status == 500).count(),
        3,
        "{statuses:?}"
    );
    let shown = server.call("GET", "/api/management/faults/token", None, None);
    assert_eq!(shown.json()["remaining"], 0, "{}", shown.text());
    let after = server.send("authority", "POST", "/organizations/oauth2/v2.0/token", &[]);
    assert_ne!(after.status, 500, "{}", after.text());
}

/// Every listener that `start` reports takes rules, by the name it reports.
#[test]
fn every_listener_start_reports_takes_rules() {
    let server = Instance::start(BIN, &[]);
    let hosts: Vec<String> = server.ready["endpoints"]
        .as_object()
        .expect("the endpoints are an object")
        .keys()
        .cloned()
        .collect();
    assert_eq!(hosts.len(), 5, "{}", server.ready["endpoints"]);
    for host in &hosts {
        let output = server.run(&[
            "fault",
            "set",
            "--name",
            host,
            "--host",
            host,
            "--path",
            "/fault-check",
            "--status",
            "500",
            "--body",
            "{}",
            "--count",
            "1",
            "--output",
            "json",
        ]);
        assert_eq!(output.status.code(), Some(0), "{host}: {}", stderr(&output));
        let created: Value = serde_json::from_slice(&output.stdout).expect("JSON");
        assert_eq!(created["host"], host.as_str());
        let answer = server.send(host, "GET", "/fault-check", &[]);
        assert_eq!(answer.status, 500, "{host}: {}", answer.text());
    }
}

/// The new options make the same rule from the command line as from the API, whether the body
/// comes from a file or inline, and the rules give the same answer.
#[test]
fn the_command_and_the_api_set_the_same_rule() {
    let server = Instance::start(BIN, &[]);
    let scratch = StateHome::new("fault-body");
    let file = scratch.path().join("body.json");
    fs::write(&file, format!("\u{feff}{ARM_UNAVAILABLE}")).expect("the body file is written");
    let file_text = file.to_str().expect("a UTF-8 path").to_owned();
    let options = |name: &'static str, body: &str| -> Vec<String> {
        [
            "fault",
            "set",
            "--name",
            name,
            "--host",
            "keyVault",
            "--method",
            "GET",
            "--path",
            "/secrets/*",
            "--status",
            "503",
            "--body",
            body,
            "--header",
            "x-ms-b=2",
            "--header",
            "x-ms-a=1",
            "--retry-after",
            "3",
            "--count",
            "1",
            "--output",
            "json",
        ]
        .map(str::to_owned)
        .to_vec()
    };
    for (name, body) in [
        ("a-file", file_text.as_str()),
        ("b-inline", ARM_UNAVAILABLE),
    ] {
        let args = options(name, body);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = server.run(&args);
        assert_eq!(output.status.code(), Some(0), "{name}: {}", stderr(&output));
    }
    let request = json!({
        "host": "keyVault",
        "method": "GET",
        "path": "/secrets/*",
        "status": 503,
        "body": serde_json::from_str::<Value>(ARM_UNAVAILABLE).expect("JSON"),
        "header": { "x-ms-a": "1", "x-ms-b": "2" },
        "retryAfter": 3,
        "count": 1,
    });
    let set = server.call(
        "PUT",
        "/api/management/faults/c-api",
        None,
        Some(&request.to_string()),
    );
    assert_eq!(set.status, 200, "{}", set.text());

    let rules: Vec<Value> = ["a-file", "b-inline", "c-api"]
        .iter()
        .map(|name| {
            let shown = server.call("GET", &format!("/api/management/faults/{name}"), None, None);
            let mut rule = without_etag(shown.json());
            rule.as_object_mut().expect("an object").remove("name");
            rule
        })
        .collect();
    assert_eq!(rules[0], rules[1]);
    assert_eq!(rules[1], rules[2]);

    let answers: Vec<Value> = (0..3)
        .map(|_| {
            let answer = server.send("keyVault", "GET", "/secrets/one", &[]);
            json!({
                "status": answer.status,
                "retry-after": answer.header("retry-after"),
                "x-ms-a": answer.header("x-ms-a"),
                "x-ms-b": answer.header("x-ms-b"),
                "body": answer.json(),
            })
        })
        .collect();
    assert_eq!(
        answers[0],
        json!({
            "status": 503,
            "retry-after": "3",
            "x-ms-a": "1",
            "x-ms-b": "2",
            "body": serde_json::from_str::<Value>(ARM_UNAVAILABLE).expect("JSON"),
        })
    );
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[1], answers[2]);
}

/// The running instance's listing marks `fault set`'s header input as repeating. A command
/// written from the listing, with the input's option once for each of two headers, and an API
/// call with the same two headers, set the same rule, which answers with both headers.
#[test]
fn two_headers_from_the_listing_set_the_same_rule_both_ways() {
    let server = Instance::start(BIN, &[]);
    let listing = server.call("GET", "/api/management", None, None);
    assert_eq!(listing.status, 200, "{}", listing.text());
    let listing = listing.json();
    let set = listing["operations"]
        .as_array()
        .expect("an operations array")
        .iter()
        .find(|operation| operation["command"] == "azure-double fault set")
        .unwrap_or_else(|| panic!("the listing has fault set: {listing}"));
    let repeating: Vec<&Value> = set["input"]
        .as_array()
        .expect("an input array")
        .iter()
        .filter(|input| input["repeats"] == true)
        .collect();
    assert_eq!(repeating.len(), 1, "{set}");
    let header = repeating[0];
    assert_eq!(header["name"], "header", "{header}");
    assert_eq!(header["kind"], "object", "{header}");
    let option = header["option"].as_str().expect("an option");

    let headers = [("x-ms-b", "2"), ("x-ms-a", "1")];
    let mut args: Vec<String> = [
        "fault",
        "set",
        "--name",
        "by-command",
        "--path",
        "/v1.0/me",
        "--count",
        "1",
    ]
    .map(str::to_owned)
    .to_vec();
    for (name, value) in headers {
        args.extend([option.to_owned(), format!("{name}={value}")]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = server.run(&args);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let pairs: serde_json::Map<String, Value> = headers
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Value::from(*value)))
        .collect();
    let request = json!({
        "path": "/v1.0/me",
        "count": 1,
        "header": pairs,
    });
    let set = server.call(
        "PUT",
        "/api/management/faults/by-api",
        None,
        Some(&request.to_string()),
    );
    assert_eq!(set.status, 200, "{}", set.text());

    let rules: Vec<Value> = ["by-command", "by-api"]
        .iter()
        .map(|name| {
            let shown = server.call("GET", &format!("/api/management/faults/{name}"), None, None);
            assert_eq!(shown.status, 200, "{}", shown.text());
            let mut rule = without_etag(shown.json());
            rule.as_object_mut().expect("an object").remove("name");
            rule
        })
        .collect();
    assert_eq!(rules[0], rules[1]);
    assert_eq!(
        rules[0]["header"],
        json!({ "x-ms-a": "1", "x-ms-b": "2" }),
        "{}",
        rules[0]
    );
    for _ in 0..2 {
        let answer = server.graph("GET", "/v1.0/me", None);
        assert_eq!(answer.status, 429, "{}", answer.text());
        assert_eq!(answer.header("x-ms-a"), Some("1"));
        assert_eq!(answer.header("x-ms-b"), Some("2"));
    }
}

/// `--header` takes `name=value` and repeats, once for each header; anything else is a usage
/// error that sends nothing.
#[test]
fn headers_are_name_value_pairs_on_the_command_line() {
    let server = Instance::start(BIN, &[]);
    for (args, problem) in [
        (
            &["--header", "x-ms-a"][..],
            "--header needs name=value, not \"x-ms-a\"",
        ),
        (
            &["--header", "=1"][..],
            "--header needs name=value, not \"=1\"",
        ),
        (
            &["--header", "x-ms-a=1", "--header", "x-ms-a=2"][..],
            "--header names x-ms-a twice, in \"x-ms-a=2\"",
        ),
    ] {
        let mut all = vec![
            "fault", "set", "--name", "h", "--path", "/v1.0/me", "--count", "1",
        ];
        all.extend_from_slice(args);
        let output = server.run(&all);
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}: {}",
            stderr(&output)
        );
        assert!(stderr(&output).starts_with(problem), "{}", stderr(&output));
    }
    let listed = server.call("GET", "/api/management/faults", None, None);
    assert_eq!(listed.json(), json!([]), "{}", listed.text());
}

/// The delay the latency tests set: long enough that a request it holds can't finish within it by
/// chance, and short enough to keep the tests quick.
const LATENCY: Duration = Duration::from_millis(1_500);

/// A path on the authority listener that answers the same document each time.
const DISCOVERY: &str = "/organizations/v2.0/.well-known/openid-configuration";

/// Sends `GET path` to the listener on `port`, and returns the answer with the times, on the
/// host's monotonic clock, at which the request was sent and its answer read.
fn timed(port: u16, path: &str) -> (Answer, Duration, Duration) {
    let clock = azure_double_ambient::SystemClock::new();
    let sent = clock.now().monotonic;
    let answer = send(port, "GET", path, &[], b"");
    (answer, sent, clock.now().monotonic)
}

/// A latency rule never answers: it holds each matching request for its delay and then lets the
/// route answer, as many requests as its count. Requests it holds at the same time each wait the
/// delay, and their waits overlap. Requests on other paths never wait, and once the count runs
/// out, matching requests don't either.
#[test]
fn a_latency_rule_holds_matching_requests_and_then_the_route_answers() {
    let server = Instance::start(BIN, &[]);
    let authority = server.port("authority");
    let (expected, sent, read) = timed(authority, DISCOVERY);
    assert_eq!(expected.status, 200, "{}", expected.text());
    assert!(
        read.saturating_sub(sent) < LATENCY,
        "{:?}",
        read.saturating_sub(sent)
    );

    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "slow-discovery",
        "--host",
        "authority",
        "--method",
        "GET",
        "--path",
        "/*/v2.0/.well-known/openid-configuration",
        "--latency-ms",
        "1500",
        "--count",
        "3",
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let created: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        without_etag(created),
        json!({
            "name": "slow-discovery",
            "host": "authority",
            "method": "GET",
            "path": "/*/v2.0/.well-known/openid-configuration",
            "latencyMs": 1500,
            "count": 3,
            "remaining": 3,
        })
    );

    let (_, sent, read) = timed(authority, "/organizations/discovery/instance");
    assert!(
        read.saturating_sub(sent) < LATENCY,
        "another path waits: {:?}",
        read.saturating_sub(sent)
    );
    let shown = server.call("GET", "/api/management/faults/slow-discovery", None, None);
    assert_eq!(shown.json()["remaining"], 3, "{}", shown.text());

    let (held, sent, read) = timed(authority, DISCOVERY);
    assert!(
        read.saturating_sub(sent) >= LATENCY,
        "the request waits: {:?}",
        read.saturating_sub(sent)
    );
    assert_eq!(held.status, expected.status, "{}", held.text());
    assert_eq!(held.json(), expected.json());

    let clock = azure_double_ambient::SystemClock::new();
    let started = clock.now().monotonic;
    let intervals: Vec<(Answer, Duration, Duration)> = thread::scope(|scope| {
        let requests: Vec<_> = (0..2)
            .map(|_| scope.spawn(move || timed(authority, DISCOVERY)))
            .collect();
        requests
            .into_iter()
            .map(|request| request.join().expect("no panic"))
            .collect()
    });
    let total = clock.now().monotonic.saturating_sub(started);
    for (answer, sent, read) in &intervals {
        assert!(
            read.saturating_sub(*sent) >= LATENCY,
            "each request waits: {:?}",
            read.saturating_sub(*sent)
        );
        assert_eq!(answer.status, expected.status, "{}", answer.text());
        assert_eq!(answer.json(), expected.json());
    }
    let first_read = intervals.iter().map(|(_, _, read)| *read).min();
    let last_read = intervals.iter().map(|(_, _, read)| *read).max();
    let spread = last_read
        .zip(first_read)
        .map(|(last, first)| last.saturating_sub(first));
    assert!(
        spread < Some(LATENCY),
        "the answers arrive together, not one delay apart: {spread:?}"
    );
    assert!(total < LATENCY * 2, "the waits run side by side: {total:?}");

    let (after, sent, read) = timed(authority, DISCOVERY);
    assert!(
        read.saturating_sub(sent) < LATENCY,
        "a spent rule holds nothing: {:?}",
        read.saturating_sub(sent)
    );
    assert_eq!(after.json(), expected.json());
    let shown = server.call("GET", "/api/management/faults/slow-discovery", None, None);
    assert_eq!(shown.json()["remaining"], 0, "{}", shown.text());
}

/// A rule either holds requests or answers them with an error, so a latency rule that names any
/// part of an answer is refused, as is a latency outside 1 to 60000 milliseconds. Nothing is
/// stored.
#[test]
fn a_latency_rule_with_an_answer_or_out_of_range_is_refused() {
    let server = Instance::start(BIN, &[]);
    for (name, body, expected) in [
        (
            "with-status",
            json!({ "path": "/v1.0/users", "latencyMs": 100, "status": 503, "count": 1 }),
            "can't name --latency-ms with --status",
        ),
        (
            "with-body",
            json!({ "path": "/v1.0/users", "latencyMs": 100, "body": {}, "count": 1 }),
            "can't name --latency-ms with --body",
        ),
        (
            "with-header",
            json!({ "path": "/v1.0/users", "latencyMs": 100, "header": { "x-ms-a": "1" }, "count": 1 }),
            "can't name --latency-ms with --header",
        ),
        (
            "with-retry",
            json!({ "path": "/v1.0/users", "latencyMs": 100, "retryAfter": 1, "count": 1 }),
            "can't name --latency-ms with --retry-after",
        ),
        (
            "zero",
            json!({ "path": "/v1.0/users", "latencyMs": 0, "count": 1 }),
            "from 1 to 60000",
        ),
        (
            "too-long",
            json!({ "path": "/v1.0/users", "latencyMs": 60_001, "count": 1 }),
            "from 1 to 60000",
        ),
    ] {
        let answer = server.call(
            "PUT",
            &format!("/api/management/faults/{name}"),
            None,
            Some(&body.to_string()),
        );
        assert_eq!(answer.status, 400, "{name}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{name}");
        let message = answer.json()["error"]["message"]
            .as_str()
            .expect("a message")
            .to_owned();
        assert!(message.contains(expected), "{name}: {message}");
    }
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "both",
        "--path",
        "/v1.0/users",
        "--latency-ms",
        "100",
        "--status",
        "503",
        "--count",
        "1",
    ]);
    assert_ne!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("can't name --latency-ms with --status"),
        "{}",
        stderr(&output)
    );
    let listed = server.call("GET", "/api/management/faults", None, None);
    assert_eq!(listed.json(), json!([]), "{}", listed.text());
}

/// The shortest and the longest latency a rule takes, 1 and 60000 milliseconds, are stored as
/// given, from the command line and from the management API alike.
#[test]
fn a_latency_rule_takes_1_to_60000_milliseconds() {
    let server = Instance::start(BIN, &[]);
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "shortest",
        "--path",
        "/v1.0/users",
        "--latency-ms",
        "1",
        "--count",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let body = json!({ "path": "/v1.0/groups", "latencyMs": 60_000, "count": 1 });
    let answer = server.call(
        "PUT",
        "/api/management/faults/longest",
        None,
        Some(&body.to_string()),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());

    let listed = server.call("GET", "/api/management/faults", None, None);
    let latencies: Vec<(Value, Value)> = listed
        .json()
        .as_array()
        .expect("a list")
        .iter()
        .map(|rule| (rule["name"].clone(), rule["latencyMs"].clone()))
        .collect();
    assert_eq!(
        latencies,
        [
            (json!("longest"), json!(60_000)),
            (json!("shortest"), json!(1))
        ],
        "{}",
        listed.text()
    );
}

/// When two latency rules match a request, only the one whose name sorts first holds it and spends
/// one of its count, so their delays don't add up.
#[test]
fn only_the_first_named_of_two_latency_rules_holds_a_request() {
    let server = Instance::start(BIN, &[]);
    let authority = server.port("authority");
    let path = "/*/v2.0/.well-known/openid-configuration";
    for (name, latency) in [("slow-b", 60_000), ("slow-a", 1_500)] {
        let body = json!({ "host": "authority", "path": path, "latencyMs": latency, "count": 1 });
        let answer = server.call(
            "PUT",
            &format!("/api/management/faults/{name}"),
            None,
            Some(&body.to_string()),
        );
        assert_eq!(answer.status, 200, "{name}: {}", answer.text());
    }

    let (held, sent, read) = timed(authority, DISCOVERY);
    assert!(
        read.saturating_sub(sent) >= LATENCY,
        "the request waits: {:?}",
        read.saturating_sub(sent)
    );
    assert_eq!(held.status, 200, "{}", held.text());
    for (name, remaining) in [("slow-a", 0), ("slow-b", 1)] {
        let shown = server.call("GET", &format!("/api/management/faults/{name}"), None, None);
        assert_eq!(shown.json()["remaining"], remaining, "{name}");
    }
}

/// When a latency rule and an error rule both match a request, each spends one of its count: the
/// request waits the delay and then gets the error rule's answer. The delay is host time, so it
/// holds the request just as long while the service clock is stopped.
#[test]
fn a_request_both_kinds_of_rule_match_waits_and_then_gets_the_error() {
    let server = Instance::start(BIN, &[]);
    let authority = server.port("authority");
    let stopped = server.run(&["time", "stop"]);
    assert_eq!(stopped.status.code(), Some(0), "{}", stderr(&stopped));
    let path = "/*/v2.0/.well-known/openid-configuration";
    for (name, body) in [
        (
            "slow-discovery",
            json!({ "host": "authority", "path": path, "latencyMs": 1_500, "count": 2 }),
        ),
        (
            "discovery-unavailable",
            json!({ "host": "authority", "path": path, "status": 503,
                "body": { "error": "temporarily_unavailable" }, "count": 1 }),
        ),
    ] {
        let answer = server.call(
            "PUT",
            &format!("/api/management/faults/{name}"),
            None,
            Some(&body.to_string()),
        );
        assert_eq!(answer.status, 200, "{name}: {}", answer.text());
    }

    let (refused, sent, read) = timed(authority, DISCOVERY);
    assert!(
        read.saturating_sub(sent) >= LATENCY,
        "the request waits before the error: {:?}",
        read.saturating_sub(sent)
    );
    assert_eq!(refused.status, 503, "{}", refused.text());
    assert_eq!(
        refused.json(),
        json!({ "error": "temporarily_unavailable" })
    );
    let remaining = |name: &str| {
        let shown = server.call("GET", &format!("/api/management/faults/{name}"), None, None);
        shown.json()["remaining"].clone()
    };
    assert_eq!(remaining("slow-discovery"), 1);
    assert_eq!(remaining("discovery-unavailable"), 0);

    let (held, sent, read) = timed(authority, DISCOVERY);
    assert!(
        read.saturating_sub(sent) >= LATENCY,
        "the request waits with the clock stopped: {:?}",
        read.saturating_sub(sent)
    );
    assert_eq!(held.status, 200, "{}", held.text());
    assert_eq!(remaining("slow-discovery"), 0);
}

/// Sets a rule on the authority's discovery path with the fields of `rule`.
fn set_discovery_rule(server: &Instance, name: &str, mut rule: Value) {
    rule["host"] = json!("authority");
    rule["path"] = json!("/*/v2.0/.well-known/openid-configuration");
    let answer = server.call(
        "PUT",
        &format!("/api/management/faults/{name}"),
        None,
        Some(&rule.to_string()),
    );
    assert_eq!(answer.status, 200, "{name}: {}", answer.text());
}

/// Waits until the server is holding a request for the rule `name`, whose count was 1.
fn wait_until_spent(server: &Instance, name: &str) {
    let clock = azure_double_ambient::SystemClock::new();
    let started = clock.now().monotonic;
    loop {
        let shown = server.call("GET", &format!("/api/management/faults/{name}"), None, None);
        if shown.json()["remaining"] == 0 {
            return;
        }
        assert!(
            clock.now().monotonic.saturating_sub(started) < Duration::from_secs(30),
            "{name} was never spent: {}",
            shown.text()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// The request log's entries for the authority listener.
fn authority_log(server: &Instance) -> Vec<Value> {
    let listed = server.call("GET", "/api/management/requests?host=authority", None, None);
    listed.json().as_array().expect("a list").clone()
}

/// The log names what answered a held request, never its latency rule, and times it from arrival,
/// so its duration includes the delay.
#[test]
fn a_held_request_is_logged_under_its_route_with_the_delay_in_its_duration() {
    let server = Instance::start(BIN, &[]);
    let authority = server.port("authority");
    send(authority, "GET", DISCOVERY, &[], b"");
    set_discovery_rule(
        &server,
        "slow-discovery",
        json!({ "latencyMs": 1_500, "count": 1 }),
    );
    send(authority, "GET", DISCOVERY, &[], b"");

    let entries = authority_log(&server);
    assert_eq!(entries.len(), 2, "{entries:?}");
    let (unheld, held) = (&entries[0], &entries[1]);
    assert_eq!(held["answeredBy"], unheld["answeredBy"], "{held}");
    assert!(
        held["answeredBy"]
            .as_str()
            .is_some_and(|by| by.starts_with("route:")),
        "{held}"
    );
    assert!(held["durationMs"].as_u64() >= Some(1_500), "{held}");
}

/// A client that sends a whole request and closes its connection during the hold leaves no entry
/// in the request log, and its request has already spent one of the rule's count.
#[test]
fn a_held_request_its_client_abandons_is_not_logged_and_spends_the_count() {
    let server = Instance::start(BIN, &[]);
    let authority = server.port("authority");
    set_discovery_rule(
        &server,
        "slow-discovery",
        json!({ "latencyMs": 1_500, "count": 1 }),
    );
    let mut client = TcpStream::connect(("127.0.0.1", authority)).expect("the listener accepts");
    write!(
        client,
        "GET {DISCOVERY} HTTP/1.1\r\nHost: 127.0.0.1:{authority}\r\n\r\n"
    )
    .expect("the request is sent");
    wait_until_spent(&server, "slow-discovery");
    drop(client);

    // Past the end of the hold, when an entry for the abandoned request would be recorded.
    thread::sleep(LATENCY * 2);
    let entries = authority_log(&server);
    assert!(entries.is_empty(), "{entries:?}");
    let shown = server.call("GET", "/api/management/faults/slow-discovery", None, None);
    assert_eq!(shown.json()["remaining"], 0, "{}", shown.text());
}

/// The server looks for an error rule after the delay, so a held request gets no error when
/// another request spends the error rule's last count during the hold.
#[test]
fn a_held_request_gets_no_error_once_another_request_spends_the_last_count() {
    let server = Instance::start(BIN, &[]);
    let authority = server.port("authority");
    set_discovery_rule(
        &server,
        "slow-discovery",
        json!({ "latencyMs": 5_000, "count": 1 }),
    );
    set_discovery_rule(
        &server,
        "discovery-unavailable",
        json!({ "status": 503, "body": { "error": "temporarily_unavailable" }, "count": 1 }),
    );

    thread::scope(|scope| {
        let held = scope.spawn(|| send(authority, "GET", DISCOVERY, &[], b""));
        wait_until_spent(&server, "slow-discovery");
        let second = send(authority, "GET", DISCOVERY, &[], b"");
        assert_eq!(second.status, 503, "{}", second.text());
        let held = held.join().expect("no panic");
        assert_eq!(held.status, 200, "{}", held.text());
    });
}
