//! Runs `azure-double start` and sets fault rules the way a test harness does: `azure-double fault
//! set` makes the next requests on a Microsoft Graph path answer `429 Too Many Requests` with the
//! throttling error Microsoft Graph documents, until the rule's count runs out.
//!
//! The error's shape comes from Microsoft Graph's throttling guidance:
//! <https://learn.microsoft.com/en-us/graph/throttling#sample-response>.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
/// Riley Reader's object ID in the harness seed.
const RILEY: &str = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
/// An unsigned access token whose `oid` claim is Riley's object ID. Fault rules read the claim
/// without checking the signature, because they decide which response to fake, not who may call.
const RILEY_TOKEN: &str = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJvaWQiOiJkZWQyZGVmYi1jMmJmLTQ3MTEtOGU2MC0zNDczZjczZTNiNmEiLCJ0aWQiOiI5NjEwNWJlYS03NjY2LTQxNjUtOGU0ZS0yMjA0MDdhZGRiOWIifQ.";
/// An unsigned access token whose `oid` claim is Alex's object ID.
const ALEX_TOKEN: &str = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJvaWQiOiI0ZDc0M2RiMC0xZjQzLTQ5NTctYTZmMi05Nzk1OTUyNGEwZDkiLCJ0aWQiOiI5NjEwNWJlYS03NjY2LTQxNjUtOGU0ZS0yMjA0MDdhZGRiOWIifQ.";

/// Checks that `answer` is the throttling error from Microsoft Graph's sample response, with this
/// `Retry-After`.
fn assert_throttled(answer: &Answer, retry_after: &str) {
    assert_eq!(answer.status, 429, "{}", answer.text());
    assert_eq!(answer.header("retry-after"), Some(retry_after));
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
fn send_like_the_graph_retry_handler(server: &Server, path: &str) -> Vec<Answer> {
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
    let server = Server::start();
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
        assert_throttled(answer, "1");
    }
    let last = &absorbed[3];
    assert!(!RETRIED.contains(&last.status), "{}", last.text());

    let seen = send_like_the_graph_retry_handler(&server, "/v1.0/groups");
    assert_eq!(seen.len(), 4, "the first request and 3 retries");
    for answer in &seen {
        assert_throttled(answer, "1");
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
    let server = Server::start();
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

    assert_throttled(&server.graph("GET", "/v1.0/users?$top=1", None), "7");
    assert_throttled(&server.graph("GET", "/V1.0/Users", None), "7");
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
    let server = Server::start();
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
        "0",
    );
    let again = server.graph("POST", "/v1.0/users/abc/memberOf", Some(&riley));
    assert_ne!(again.status, 429, "{}", again.text());
}

/// A rule changes only at the version that was read. Each throttled request changes the rule, so
/// a change made from a version read before the request fails too, and its message names the
/// version to send.
#[test]
fn rules_change_only_at_the_version_you_read() {
    let server = Server::start();
    let body = r#"{"path":"/v1.0/me","count":1,"retryAfter":1}"#;
    let created = server.call("PUT", "/api/management/faults/me", None, Some(body));
    assert_eq!(created.status, 200, "{}", created.text());
    let first = created.header("etag").expect("an ETag").to_owned();

    let again = server.call("PUT", "/api/management/faults/me", None, Some(body));
    assert_eq!(again.status, 428, "{}", again.text());
    assert_eq!(again.json()["error"]["code"], "VersionRequired");

    assert_throttled(&server.graph("GET", "/v1.0/me", None), "1");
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
    let server = Server::start();
    for (name, body, expected) in [
        (
            "arm",
            json!({ "host": "resourceManager", "path": "/subscriptions", "count": 1, "retryAfter": 1 }),
            "--host graph",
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
            "GET, POST, PUT, PATCH, or DELETE",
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

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// An instance started by a test, with the endpoints from its first line. Dropping it kills and
/// reaps the process.
struct Server {
    child: Child,
    endpoints: Value,
}

impl Server {
    fn start() -> Self {
        let mut args = vec!["start"];
        for option in [
            "--portal-port",
            "--resource-manager-port",
            "--authority-port",
            "--graph-port",
            "--key-vault-port",
        ] {
            args.extend([option, "0"]);
        }
        args.extend(["--output", "json"]);
        let mut child = Command::new(BIN)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                panic!("the server printed no first line ({other:?}); standard error: {stderr}");
            }
        };
        let ready: Value =
            serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        Self {
            child,
            endpoints: ready["endpoints"].clone(),
        }
    }

    fn endpoint(&self, host: &str) -> &str {
        self.endpoints[host]
            .as_str()
            .unwrap_or_else(|| panic!("an endpoint for {host}: {}", self.endpoints))
    }

    /// Reads the advertised HTTP port; the raw client still connects to IPv4 loopback.
    fn port(&self, host: &str) -> u16 {
        let endpoint = self.endpoint(host);
        let prefix = if host == "portal" {
            "http://127.0.0.1:"
        } else {
            "http://localhost:"
        };
        endpoint
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{host} advertised {endpoint}; expected {prefix}<port>/"))
    }

    /// Sends a request to the listener of `host`.
    fn send(&self, host: &str, method: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        send(self.port(host), method, path, headers, b"")
    }

    /// Calls Microsoft Graph the way a client does, with an `Authorization` header when it has a
    /// token.
    fn graph(&self, method: &str, path: &str, authorization: Option<&str>) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if let Some(authorization) = authorization {
            headers.push(("Authorization", authorization));
        }
        self.send("graph", method, path, &headers)
    }

    /// Calls the management API the way a script does.
    fn call(&self, method: &str, path: &str, if_match: Option<&str>, body: Option<&str>) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        if let Some(version) = if_match {
            headers.push(("If-Match", version));
        }
        send(
            self.port("portal"),
            method,
            path,
            &headers,
            body.unwrap_or_default().as_bytes(),
        )
    }

    /// Runs a generated command against this instance.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .args(["--portal", self.endpoint("portal")])
            .stdin(Stdio::null())
            .output()
            .expect("azure-double runs")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A response: the status code, the header block, and the body.
struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {}", self.text()))
    }

    fn text(&self) -> String {
        format!("{}\n\n{}", self.head, String::from_utf8_lossy(&self.body))
    }

    /// The value of the header `name`, which is lowercase.
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (field, value) = line.split_once(':')?;
            field.eq_ignore_ascii_case(name).then_some(value.trim())
        })
    }
}

/// Sends one HTTP/1.1 request with these headers and a `Host` header.
fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut lines = vec![
        format!("{method} {path} HTTP/1.1"),
        format!("Host: 127.0.0.1:{port}"),
    ];
    lines.extend(
        headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}")),
    );
    lines.push(format!("Content-Length: {}", body.len()));
    lines.push("Connection: close\r\n\r\n".to_owned());
    stream
        .write_all(lines.join("\r\n").as_bytes())
        .expect("the head is sent");
    stream.write_all(body).expect("the body is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the listener answers");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a header block");
    let head = String::from_utf8(response[..end].to_vec()).expect("text");
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status code");
    Answer {
        status,
        head,
        body: response[end + 4..].to_vec(),
    }
}
