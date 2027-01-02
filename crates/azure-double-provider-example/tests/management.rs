//! Checks the management API that the example provider's declarations produce.
//!
//! Each test runs the `azure-double-example` executable, which adds the example provider the way
//! `azure-double` adds its providers, and uses it over HTTP and through the generated commands, as
//! a person or an agent does.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "../../azure-double/tests/support/child.rs"]
mod child;
#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use child::{Child, HANG_LIMIT};
use serde_json::{Value, json};
use socket2::{Domain, Protocol, Socket, Type};

#[path = "../../azure-double/tests/support/markdown_tables.rs"]
mod markdown_tables;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
const FAULT_BIN: &str = env!("CARGO_BIN_EXE_azure-double-example-with-faults");
/// The path under which the portal listener serves the management API.
const PREFIX: &str = "/api/management";
/// The listeners `start` runs, by their names in its readiness report.
const HOSTS: [&str; 5] = [
    "portal",
    "resourceManager",
    "authority",
    "graph",
    "keyVault",
];

/// One change or read, written once as a command line and once as the HTTP request that the
/// command sends.
struct Step {
    args: &'static [&'static str],
    method: &'static str,
    path: &'static str,
    if_match: Option<&'static str>,
    body: Option<&'static str>,
}

/// Uses every management operation the plain example binary declares and leaves one item behind.
const STEPS: [Step; 23] = [
    Step {
        args: &[
            "example", "item", "set", "--name", "alpha", "--value", "blue",
        ],
        method: "PUT",
        path: "/api/management/example/items/alpha",
        if_match: None,
        body: Some(r#"{"value":"blue"}"#),
    },
    Step {
        args: &["example", "item", "show", "--name", "alpha"],
        method: "GET",
        path: "/api/management/example/items/alpha",
        if_match: None,
        body: None,
    },
    Step {
        args: &["example", "item", "list"],
        method: "GET",
        path: "/api/management/example/items",
        if_match: None,
        body: None,
    },
    Step {
        args: &[
            "example",
            "item",
            "set",
            "--name",
            "alpha",
            "--value",
            "green",
            "--if-match",
            "1",
        ],
        method: "PUT",
        path: "/api/management/example/items/alpha",
        if_match: Some("\"1\""),
        body: Some(r#"{"value":"green"}"#),
    },
    Step {
        args: &[
            "example",
            "item",
            "import",
            "--items",
            "tests/management/items.json",
        ],
        method: "POST",
        path: "/api/management/example/items",
        if_match: None,
        body: Some(r#"{"items":{"beta":"red"}}"#),
    },
    Step {
        args: &[
            "example",
            "item",
            "delete",
            "--name",
            "beta",
            "--if-match",
            "3",
        ],
        method: "DELETE",
        path: "/api/management/example/items/beta",
        if_match: Some("\"3\""),
        body: Some("{}"),
    },
    Step {
        args: &["example", "item", "list"],
        method: "GET",
        path: "/api/management/example/items",
        if_match: None,
        body: None,
    },
    // No request reaches the Graph listener here, so both instances list the same empty log.
    Step {
        args: &["request", "list", "--host", "graph"],
        method: "GET",
        path: "/api/management/requests?host=graph",
        if_match: None,
        body: None,
    },
    // Each instance's first request is the operation listing `declared_commands` reads.
    Step {
        args: &["request", "show", "--sequence", "1"],
        method: "GET",
        path: "/api/management/requests/1",
        if_match: None,
        body: None,
    },
    // The Activity Log lists no event: no Resource Manager write has happened.
    Step {
        args: &["monitor", "activity-log", "list"],
        method: "GET",
        path: "/api/management/monitor/activity-log",
        if_match: None,
        body: None,
    },
    // Each instance keeps its own service clock, which `steady_time` compares.
    Step {
        args: &["time", "stop"],
        method: "POST",
        path: "/api/management/time/stop",
        if_match: None,
        body: Some("{}"),
    },
    Step {
        args: &["time", "set", "--instant", "2030-01-02T03:04:05.000Z"],
        method: "PUT",
        path: "/api/management/time",
        if_match: None,
        body: Some(r#"{"instant":"2030-01-02T03:04:05.000Z"}"#),
    },
    Step {
        args: &["time", "show"],
        method: "GET",
        path: "/api/management/time",
        if_match: None,
        body: None,
    },
    Step {
        args: &["time", "run"],
        method: "POST",
        path: "/api/management/time/run",
        if_match: None,
        body: Some("{}"),
    },
    Step {
        args: &["time", "synchronize"],
        method: "POST",
        path: "/api/management/time/synchronize",
        if_match: None,
        body: Some("{}"),
    },
    // Every instance starts each flag from its declaration, so both instances list the same flags.
    Step {
        args: &["flag", "list"],
        method: "GET",
        path: "/api/management/flags",
        if_match: None,
        body: None,
    },
    Step {
        args: &["flag", "set", "--name", "test", "--on", "true"],
        method: "PUT",
        path: "/api/management/flags/test",
        if_match: None,
        body: Some(r#"{"on":true}"#),
    },
    Step {
        args: &["flag", "show", "--name", "test"],
        method: "GET",
        path: "/api/management/flags/test",
        if_match: None,
        body: None,
    },
    Step {
        args: &[
            "flag",
            "set",
            "--name",
            "test",
            "--on",
            "false",
            "--if-match",
            "2",
        ],
        method: "PUT",
        path: "/api/management/flags/test",
        if_match: Some("\"2\""),
        body: Some(r#"{"on":false}"#),
    },
    Step {
        args: &["service", "show"],
        method: "GET",
        path: "/api/management/service",
        if_match: None,
        body: None,
    },
    Step {
        args: &["service", "list"],
        method: "GET",
        path: "/api/management/services",
        if_match: None,
        body: None,
    },
    Step {
        args: &["resource", "list"],
        method: "GET",
        path: "/api/management/resources",
        if_match: None,
        body: None,
    },
    Step {
        args: &["resource", "search", "--query", "time"],
        method: "GET",
        path: "/api/management/search?query=time",
        if_match: None,
        body: None,
    },
];

/// Each declared operation works over HTTP alone, and its command prints, with `--output json`,
/// the JSON the API returns.
#[test]
fn api_without_portal_or_cli() {
    let api = Server::start();
    let cli = Server::start();
    let declared = declared_commands(&api);
    assert_eq!(
        declared_commands(&cli),
        declared,
        "both instances declare the same"
    );
    let mut exercised = BTreeSet::new();
    for step in &STEPS {
        let answer = api.call(step.method, step.path, step.if_match, step.body);
        assert!(
            matches!(answer.status, 200 | 204),
            "{} {}: {}",
            step.method,
            step.path,
            answer.text()
        );
        let output = cli.run(&[step.args, &["--output", "json"]].concat());
        let printed = String::from_utf8(output.stdout).expect("UTF-8");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{:?}: {stderr}", step.args);
        if answer.status == 204 {
            assert_eq!(answer.body, b"");
            assert_eq!(printed, "", "{:?}", step.args);
        } else {
            let printed: Value = serde_json::from_str(&printed)
                .unwrap_or_else(|error| panic!("{:?} printed {printed:?}: {error}", step.args));
            let (printed, answered) = if step.path.starts_with("/api/management/time") {
                (steady_time(step, printed), steady_time(step, answer.json()))
            } else if step.path.starts_with("/api/management/requests/") {
                (steady_request(printed), steady_request(answer.json()))
            } else {
                (printed, answer.json())
            };
            assert_eq!(printed, answered, "{:?}", step.args);
        }
        exercised.insert(command_of(step.args));
    }
    assert_eq!(exercised, declared, "every declared operation is exercised");
    let listed = api.call("GET", "/api/management/example/items", None, None);
    assert_eq!(
        listed.json(),
        json!([{ "name": "alpha", "value": "green", "tags": ["green"], "etag": "\"2\"" }])
    );
}

/// A service clock reading with its instant kept only after `step` puts the clock at a set
/// instant, since every other reading depends on when each instance answers.
fn steady_time(step: &Step, mut reading: Value) -> Value {
    if !matches!(step.args, ["time", "set" | "show", ..]) {
        reading["instant"] = Value::Null;
    }
    reading
}

/// A request log entry without its arrival time and duration, which depend on when each instance
/// answered.
fn steady_request(mut entry: Value) -> Value {
    entry["time"] = Value::Null;
    entry["durationMs"] = Value::Null;
    entry
}

/// One way an operation fails, sent once over HTTP and once as a command line.
struct Failure {
    args: &'static [&'static str],
    method: &'static str,
    path: &'static str,
    if_match: Option<&'static str>,
    body: Option<&'static str>,
    status: u16,
    code: &'static str,
    /// Text the message must contain: the next step it tells the reader to take.
    next_step: &'static str,
}

const FAILURES: [Failure; 12] = [
    Failure {
        args: &[
            "example",
            "item",
            "set",
            "--name",
            "alpha",
            "--if-match",
            "2",
        ],
        method: "PUT",
        path: "/api/management/example/items/alpha",
        if_match: Some("\"2\""),
        body: Some("{}"),
        status: 400,
        code: "InvalidInput",
        next_step: "--value",
    },
    Failure {
        args: &["example", "item", "show", "--name", "bad name!"],
        method: "GET",
        path: "/api/management/example/items/bad%20name!",
        if_match: None,
        body: None,
        status: 400,
        code: "InvalidInput",
        next_step: "letters, digits, and hyphens",
    },
    Failure {
        args: &[
            "example",
            "item",
            "set",
            "--name",
            "bad name!",
            "--value",
            "x",
        ],
        method: "PUT",
        path: "/api/management/example/items/bad%20name!",
        if_match: None,
        body: Some(r#"{"value":"x"}"#),
        status: 400,
        code: "InvalidInput",
        next_step: "letters, digits, and hyphens",
    },
    Failure {
        args: &["example", "item", "delete", "--name", "bad name!"],
        method: "DELETE",
        path: "/api/management/example/items/bad%20name!",
        if_match: None,
        body: Some("{}"),
        status: 400,
        code: "InvalidInput",
        next_step: "letters, digits, and hyphens",
    },
    Failure {
        args: &[
            "example",
            "item",
            "set",
            "--name",
            "alpha",
            "--value",
            "x",
            "--if-match",
            "abc",
        ],
        method: "PUT",
        path: "/api/management/example/items/alpha",
        if_match: Some("abc"),
        body: Some(r#"{"value":"x"}"#),
        status: 400,
        code: "InvalidInput",
        next_step: "If-Match",
    },
    Failure {
        args: &["example", "item", "show", "--name", "ghost"],
        method: "GET",
        path: "/api/management/example/items/ghost",
        if_match: None,
        body: None,
        status: 404,
        code: "NotFound",
        next_step: "azure-double example item list",
    },
    Failure {
        args: &["example", "item", "delete", "--name", "ghost"],
        method: "DELETE",
        path: "/api/management/example/items/ghost",
        if_match: None,
        body: Some("{}"),
        status: 404,
        code: "NotFound",
        next_step: "azure-double example item list",
    },
    Failure {
        args: &[
            "example",
            "item",
            "set",
            "--name",
            "ghost",
            "--value",
            "x",
            "--if-match",
            "1",
        ],
        method: "PUT",
        path: "/api/management/example/items/ghost",
        if_match: Some("\"1\""),
        body: Some(r#"{"value":"x"}"#),
        status: 412,
        code: "PreconditionFailed",
        next_step: "without If-Match",
    },
    Failure {
        args: &[
            "example",
            "item",
            "delete",
            "--name",
            "alpha",
            "--if-match",
            "1",
        ],
        method: "DELETE",
        path: "/api/management/example/items/alpha",
        if_match: Some("\"1\""),
        body: Some("{}"),
        status: 412,
        code: "PreconditionFailed",
        next_step: "--if-match 2",
    },
    Failure {
        args: &["example", "item", "set", "--name", "alpha", "--value", "x"],
        method: "PUT",
        path: "/api/management/example/items/alpha",
        if_match: None,
        body: Some(r#"{"value":"x"}"#),
        status: 428,
        code: "VersionRequired",
        next_step: "--if-match 2",
    },
    Failure {
        args: &[
            "example",
            "item",
            "import",
            "--items",
            "tests/management/taken.json",
        ],
        method: "POST",
        path: "/api/management/example/items",
        if_match: None,
        body: Some(r#"{"items":{"alpha":"x"}}"#),
        status: 409,
        code: "AlreadyExists",
        next_step: "azure-double example item set --name alpha --value <text> --if-match 2",
    },
    Failure {
        args: &[
            "example",
            "item",
            "import",
            "--items",
            "tests/management/not-an-object.json",
        ],
        method: "POST",
        path: "/api/management/example/items",
        if_match: None,
        body: Some(r#"{"items":["beta"]}"#),
        status: 400,
        code: "InvalidInput",
        next_step: "--items <file>",
    },
];

/// Invalid input, a missing item, and a stale version each get a stable code and a message that
/// says what to do next, the same over HTTP and on the command line, and change nothing.
#[test]
fn actionable_errors() {
    let server = Server::start();
    for (args, if_match) in [
        (&["--value", "blue"][..], None),
        (&["--value", "green"], Some("\"1\"")),
    ] {
        let body = json!({ "value": args[1] }).to_string();
        let answer = server.call(
            "PUT",
            "/api/management/example/items/alpha",
            if_match,
            Some(&body),
        );
        assert_eq!(answer.status, 200, "{}", answer.text());
    }
    let mut failures = FAILURES
        .iter()
        .map(|failure| failure.code)
        .collect::<BTreeSet<_>>();
    for failure in &FAILURES {
        let answer = server.call(failure.method, failure.path, failure.if_match, failure.body);
        let context = format!("{} {}: {}", failure.method, failure.path, answer.text());
        assert_eq!(answer.status, failure.status, "{context}");
        assert!(
            answer.head.contains("content-type: application/json"),
            "{context}"
        );
        assert!(answer.head.contains("cache-control: no-store"), "{context}");
        assert!(
            answer.head.contains("x-content-type-options: nosniff"),
            "{context}"
        );
        let error = answer.json();
        assert_eq!(error["error"]["code"], failure.code, "{context}");
        let message = error["error"]["message"].as_str().expect("a message");
        assert!(message.contains(failure.next_step), "{context}");

        let output = server.run(failure.args);
        assert_eq!(output.status.code(), Some(1), "{:?}", failure.args);
        assert_eq!(output.stdout, b"", "{:?}", failure.args);
        assert_eq!(
            String::from_utf8(output.stderr).expect("UTF-8"),
            format!("{}: {message}\n", failure.code),
            "{:?}",
            failure.args
        );
        let output = server.run(&[failure.args, &["--output", "json"]].concat());
        assert_eq!(output.status.code(), Some(1), "{:?}", failure.args);
        let printed: Value = serde_json::from_slice(&output.stderr).expect("a JSON error");
        assert_eq!(printed, error, "{:?}", failure.args);
        failures.remove(failure.code);
    }
    assert!(failures.is_empty());

    // A `GET` reads its fields from the query string, so a parameter it doesn't declare is refused.
    let with_faults = Server::start_with(FAULT_BIN);
    for (server, path) in [
        (&server, "/api/management/example/items?colour=red"),
        (&with_faults, "/api/management/faults?colour=red"),
    ] {
        let answer = server.call("GET", path, None, None);
        assert_eq!(answer.status, 400, "{path}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{path}");
        assert!(
            answer.text().contains("colour"),
            "{path}: {}",
            answer.text()
        );
    }

    // An option no operation declares is a usage error, like any other command's.
    let output = server.run(&["example", "item", "list", "--colour", "red"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(output.stderr).expect("UTF-8"),
        "Unexpected argument \"--colour\". Run 'azure-double example item list --help' for usage.\n"
    );

    let item = server.call("GET", "/api/management/example/items/alpha", None, None);
    assert_eq!(
        item.json(),
        json!({ "name": "alpha", "value": "green", "tags": ["green"], "etag": "\"2\"" })
    );
}

/// A body or a method that an operation doesn't take, which only an HTTP client can send, is refused
/// with what the path takes, and changes nothing.
#[test]
fn a_body_or_method_the_path_does_not_take_is_refused() {
    let server = Server::start();
    let answer = server.call(
        "PUT",
        "/api/management/example/items/alpha",
        None,
        Some(r#"{"value":"blue"}"#),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());

    // A value of the wrong kind, an undeclared field, a field the path already gives, and a body
    // that isn't a JSON object.
    for (body, next_step) in [
        (r#"{"value":5}"#, "must be a string, not a number"),
        (r#"{"value":null}"#, "must be a string, not null"),
        (r#"{"value":true}"#, "must be a string, not a Boolean"),
        (r#"{"value":"x","colour":"red"}"#, "colour"),
        (
            r#"{"name":"beta","value":"x"}"#,
            "comes from the path, /api/management/example/items/{name}, so leave it out of the body",
        ),
        ("[1]", "JSON object"),
        (
            r#"{"value":"#,
            "Send a JSON object, such as {\"value\":\"text\"}.",
        ),
    ] {
        let answer = server.call(
            "PUT",
            "/api/management/example/items/alpha",
            Some("\"1\""),
            Some(body),
        );
        assert_eq!(answer.status, 400, "{body}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{body}");
        let message = answer.json()["error"]["message"]
            .as_str()
            .map(str::to_owned);
        assert!(
            message.is_some_and(|message| message.contains(next_step)),
            "{body}: {}",
            answer.text()
        );
    }

    // An operation without body fields says so.
    let answer = server.call(
        "DELETE",
        "/api/management/example/items/alpha",
        Some("\"1\""),
        Some(r#"{"value":"x"}"#),
    );
    assert_eq!(answer.status, 400, "{}", answer.text());
    let error = answer.json();
    assert_eq!(error["error"]["code"], "InvalidInput");
    let message = error["error"]["message"].as_str().expect("a message");
    assert!(message.contains("Its body fields are: none."), "{message}");

    // A path that exists answers a method it doesn't have with the methods it does.
    let answer = server.call("PATCH", "/api/management/example/items/alpha", None, None);
    assert_eq!(answer.status, 405, "{}", answer.text());
    let error = answer.json();
    assert_eq!(error["error"]["code"], "MethodNotAllowed");
    let message = error["error"]["message"].as_str().expect("a message");
    let allow = answer
        .header("allow")
        .expect("an Allow header")
        .to_ascii_uppercase();
    let mut methods = allow.split(", ").collect::<Vec<_>>();
    methods.sort_unstable();
    assert_eq!(methods, ["DELETE", "GET", "PUT"]);
    assert!(
        message.starts_with(&format!("This path answers {allow} only.")),
        "{message}"
    );

    let item = server.call("GET", "/api/management/example/items/alpha", None, None);
    assert_eq!(
        item.json(),
        json!({ "name": "alpha", "value": "blue", "tags": ["blue"], "etag": "\"1\"" })
    );
}

/// A document field's command reads JSON from the file it names, from standard input for `-`, or
/// from the value itself when it starts with `{`. A file it can't read or parse, or inline JSON it
/// can't parse, is a usage error that sends nothing.
#[test]
fn documents_come_from_a_file_or_standard_input() {
    let help =
        String::from_utf8(run(&["example", "item", "import", "--help"]).stdout).expect("UTF-8");
    assert!(help.contains("--items <file>"), "{help}");
    assert!(help.contains("- for standard input"), "{help}");

    let usage = "Run 'azure-double example item import --help' for usage.\n";
    for (file, problem) in [
        (
            "tests/management/missing.json",
            "--items needs a readable JSON file (",
        ),
        (
            "tests/management/not-json.txt",
            "--items needs a JSON file (expected",
        ),
    ] {
        let output = run(&["example", "item", "import", "--items", file]);
        let stderr = String::from_utf8(output.stderr).expect("UTF-8");
        assert_eq!(output.status.code(), Some(2), "{file}: {stderr}");
        assert_eq!(output.stdout, b"", "{file}");
        assert!(stderr.starts_with(problem), "{file}: {stderr}");
        assert!(
            stderr.ends_with(&format!(", not \"{file}\". {usage}")),
            "{stderr}"
        );
    }

    let server = Server::start();
    let portal = server.ready["endpoints"]["portal"]
        .as_str()
        .expect("a portal endpoint")
        .to_owned();
    let mut child = Command::new(BIN)
        .args([
            "example", "item", "import", "--items", "-", "--portal", &portal,
        ])
        .args(["--output", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("azure-double-example starts");
    child
        .stdin
        .take()
        .expect("standard input is piped")
        .write_all(br#"{"gamma":"gold","delta":"teal"}"#)
        .expect("the command reads standard input");
    let output = child.wait_with_output().expect("the command finishes");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let listed = server.call("GET", "/api/management/example/items", None, None);
    assert_eq!(printed, listed.json());
    assert_eq!(
        listed.json(),
        json!([
            { "name": "delta", "value": "teal", "tags": ["teal"], "etag": "\"1\"" },
            { "name": "gamma", "value": "gold", "tags": ["gold"], "etag": "\"2\"" },
        ])
    );

    // A value that starts with `{` is the JSON itself.
    let output = server.run(&[
        "example",
        "item",
        "import",
        "--items",
        r#" {"epsilon":"plum"}"#,
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let shown = server.call("GET", "/api/management/example/items/epsilon", None, None);
    assert_eq!(shown.json()["value"], "plum", "{}", shown.text());
    let output = run(&["example", "item", "import", "--items", "{epsilon}"]);
    let stderr = String::from_utf8(output.stderr).expect("UTF-8");
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.starts_with("--items needs valid JSON (key must be a string"),
        "{stderr}"
    );
}

/// Two clients change the same item from the same read version: the first change wins, the other
/// gets a precondition error that names the current version, and the item holds only the first.
#[test]
fn conditional_write() {
    let server = Server::start();
    let alpha = "/api/management/example/items/alpha";
    let created = server.call("PUT", alpha, None, Some(r#"{"value":"blue"}"#));
    assert_eq!(created.json()["etag"], "\"1\"");
    assert_eq!(created.header("etag"), Some("\"1\""));

    // HTTP first, then the command line, both from version 1.
    let first = server.call("PUT", alpha, Some("\"1\""), Some(r#"{"value":"green"}"#));
    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(first.header("etag"), Some("\"2\""));
    let second = set(&server, "alpha", "red", "1");
    assert_eq!(second.status.code(), Some(1));
    let stderr = String::from_utf8(second.stderr).expect("UTF-8");
    assert!(stderr.starts_with("PreconditionFailed: "), "{stderr}");
    assert!(
        stderr.contains("version 2") && stderr.contains("--if-match 2"),
        "{stderr}"
    );
    let read = server.call("GET", alpha, None, None);
    assert_eq!(
        read.json(),
        json!({ "name": "alpha", "value": "green", "tags": ["green"], "etag": "\"2\"" })
    );

    // The command line first, then HTTP, both from version 3.
    let beta = "/api/management/example/items/beta";
    let created = server.call("PUT", beta, None, Some(r#"{"value":"one"}"#));
    assert_eq!(created.header("etag"), Some("\"3\""));
    let first = set(&server, "beta", "two", "3");
    assert_eq!(
        first.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = server.call("PUT", beta, Some("\"3\""), Some(r#"{"value":"three"}"#));
    assert_eq!(second.status, 412, "{}", second.text());
    let message = second.json()["error"]["message"].clone();
    assert!(
        message
            .as_str()
            .is_some_and(|text| text.contains("version 4")),
        "{message}"
    );
    let read = server.call("GET", beta, None, None);
    assert_eq!(
        read.json(),
        json!({ "name": "beta", "value": "two", "tags": ["two"], "etag": "\"4\"" })
    );

    // Eight writers race from the same read version, and exactly one wins.
    let gamma = "/api/management/example/items/gamma";
    let created = server.call("PUT", gamma, None, Some(r#"{"value":"start"}"#));
    assert_eq!(created.header("etag"), Some("\"5\""));
    let port = server.port("portal");
    let writers: Vec<_> = (0..8)
        .map(|writer| {
            thread::spawn(move || {
                let body = format!(r#"{{"value":"writer-{writer}"}}"#);
                (
                    writer,
                    call(port, "PUT", gamma, Some("\"5\""), Some(&body)).status,
                )
            })
        })
        .collect();
    let results: Vec<(i32, u16)> = writers
        .into_iter()
        .map(|writer| writer.join().expect("the writer finishes"))
        .collect();
    let winners: Vec<i32> = results
        .iter()
        .filter(|(_, status)| *status == 200)
        .map(|(writer, _)| *writer)
        .collect();
    assert_eq!(winners.len(), 1, "{results:?}");
    assert!(
        results
            .iter()
            .all(|(_, status)| matches!(status, 200 | 412)),
        "{results:?}"
    );
    let read = server.call("GET", gamma, None, None);
    assert_eq!(read.json()["value"], format!("writer-{}", winners[0]));
    assert_eq!(read.json()["etag"], "\"6\"");
}

/// An operation that keeps no versions says so, and offers no check it can't honor: the listing
/// marks it, its command and its help leave `--if-match` out, and a request that sends
/// `If-Match` to it, even `*`, gets `400 InvalidInput` that names the operation and changes
/// nothing. An operation that does keep versions, and each read, are marked the other way.
#[test]
fn an_operation_without_versions_takes_no_if_match() {
    let server = Server::start();
    let listed = operations(&server);
    for operation in &listed {
        let command = operation["command"].as_str().expect("a command");
        let versioned = operation["versioned"]
            .as_bool()
            .unwrap_or_else(|| panic!("{command} says whether it keeps versions"));
        if operation["changesState"] == false {
            assert!(!versioned, "{command} reads, so it takes no If-Match");
        }
    }
    let without_versions: Vec<&str> = listed
        .iter()
        .filter(|operation| operation["changesState"] == true && operation["versioned"] == false)
        .map(|operation| operation["command"].as_str().expect("a command"))
        .collect();
    assert_eq!(without_versions, ["azure-double example item import"]);
    let versioned: Vec<&str> = listed
        .iter()
        .filter(|operation| operation["versioned"] == true)
        .map(|operation| operation["command"].as_str().expect("a command"))
        .collect();
    assert!(versioned.contains(&"azure-double example item set"));
    assert!(versioned.contains(&"azure-double example item delete"));

    // The help of the command that keeps no versions leaves the option out; the help of one
    // that keeps them offers it.
    let help =
        String::from_utf8(run(&["example", "item", "import", "--help"]).stdout).expect("UTF-8");
    assert!(!help.contains("--if-match"), "{help}");
    let help = String::from_utf8(run(&["example", "item", "set", "--help"]).stdout).expect("UTF-8");
    assert!(help.contains("--if-match <etag>"), "{help}");

    // The command refuses the option as it refuses any option it doesn't have.
    let output = server.run(&[
        "example",
        "item",
        "import",
        "--items",
        r#"{"zeta":"ash"}"#,
        "--if-match",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(output.stdout, b"");
    let stderr = String::from_utf8(output.stderr).expect("UTF-8");
    assert!(
        stderr.starts_with("Unexpected argument \"--if-match\". "),
        "{stderr}"
    );

    // The API refuses the header, whatever it holds, before it creates anything.
    let items = "/api/management/example/items";
    for header in ["\"1\"", "1", "*"] {
        let answer = server.call(
            "POST",
            items,
            Some(header),
            Some(r#"{"items":{"zeta":"ash"}}"#),
        );
        assert_eq!(answer.status, 400, "{header}: {}", answer.text());
        assert_eq!(answer.header("etag"), None, "{header}");
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{header}");
        let message = answer.json()["error"]["message"].clone();
        assert!(
            message.as_str().is_some_and(|text| text
                .starts_with("'azure-double example item import' keeps no versions")
                && text.contains("takes no If-Match")),
            "{header}: {message}"
        );
    }
    let read = server.call("GET", items, None, None);
    assert_eq!(read.json(), json!([]), "a refused request changed nothing");
    let created = server.call("POST", items, None, Some(r#"{"items":{"zeta":"ash"}}"#));
    assert_eq!(created.status, 200, "{}", created.text());
}

/// Runs `azure-double example item set` from the version `if_match`.
fn set(server: &Server, name: &str, value: &str, if_match: &str) -> Output {
    let args = [
        "example",
        "item",
        "set",
        "--name",
        name,
        "--value",
        value,
        "--if-match",
        if_match,
    ];
    server.run(&args)
}

/// Management paths belong to the portal listener only. On an emulated service's listener a
/// management path is an ordinary unknown path, and on the portal the management API and a
/// provider's emulated route with the same tail answer separately.
#[test]
fn routes_stay_apart() {
    let server = Server::start();
    for host in &HOSTS[1..] {
        let port = server.port(host);
        for (method, path, body) in [
            ("GET", PREFIX, None),
            ("GET", "/api/management/example/items/alpha", None),
            (
                "PUT",
                "/api/management/example/items/alpha",
                Some(r#"{"value":"x"}"#),
            ),
            ("DELETE", "/api/management/example/items/alpha", Some("{}")),
        ] {
            let unknown_path = path.replacen(PREFIX, "/no-such-service", 1);
            for path in [path, unknown_path.as_str()] {
                let answer = call(port, method, path, None, body);
                assert_eq!(
                    (answer.status, answer.json()),
                    (
                        501,
                        json!({
                            "error": {
                                "code": "NotImplemented",
                                "message": format!("Azure Double doesn't emulate {method} {path}."),
                            }
                        })
                    ),
                    "{host} answers {method} {path} as it answers any unknown path"
                );
            }
        }
    }

    let emulated = server.call(
        "GET",
        "/example/items/alpha?api-version=2026-01-01",
        None,
        None,
    );
    assert_eq!(emulated.status, 200, "{}", emulated.text());
    assert_eq!(emulated.json(), json!({ "name": "alpha" }));
    let managed = server.call("GET", "/api/management/example/items/alpha", None, None);
    assert_eq!(managed.status, 404, "{}", managed.text());
    assert_eq!(managed.json()["error"]["code"], "NotFound");

    for operation in operations(&server) {
        let path = operation["path"].as_str().expect("a path");
        assert!(path.starts_with("/api/management/"), "{operation}");
    }
}

/// A state change from a page on another origin, or a request addressed to a host name other than
/// a loopback name, is refused with a message that says why, and nothing changes.
#[test]
fn other_origins_refused() {
    let server = Server::start();
    let port = server.port("portal");
    let portal = format!("http://127.0.0.1:{port}");
    let other_port = format!("http://127.0.0.1:{}", port.wrapping_add(1));
    let rebound = format!("attacker.example:{port}");
    let rebound_origin = format!("http://attacker.example:{port}");
    let alpha = "/api/management/example/items/alpha";
    let created = server.call("PUT", alpha, None, Some(r#"{"value":"blue"}"#));
    assert_eq!(created.status, 200, "{}", created.text());

    let json = ("Content-Type", "application/json");
    let version = ("If-Match", "\"1\"");
    let origin = |value| [json, version, ("Origin", value)];
    let refusals: [(&str, &[Header<'_>], &str); 11] = [
        ("PUT", &origin("http://attacker.example"), "OriginRefused"),
        ("PUT", &origin(&other_port), "OriginRefused"),
        ("PUT", &origin("null"), "OriginRefused"),
        (
            "PUT",
            &[
                json,
                version,
                ("Origin", &portal),
                ("Sec-Fetch-Site", "same-site"),
            ],
            "OriginRefused",
        ),
        (
            "PUT",
            &[json, version, ("Sec-Fetch-Site", "cross-site")],
            "OriginRefused",
        ),
        (
            "DELETE",
            &origin("http://attacker.example"),
            "OriginRefused",
        ),
        (
            "PUT",
            &[
                json,
                version,
                ("Host", &rebound),
                ("Origin", &rebound_origin),
            ],
            "HostRefused",
        ),
        ("GET", &[("Host", &rebound)], "HostRefused"),
        (
            "PUT",
            &[("Content-Type", "text/plain"), version],
            "UnsupportedContentType",
        ),
        (
            "PUT",
            &[
                ("Content-Type", "application/x-www-form-urlencoded"),
                version,
            ],
            "UnsupportedContentType",
        ),
        ("PUT", &[version], "UnsupportedContentType"),
    ];
    for (method, headers, code) in refusals {
        let answer = send(port, method, alpha, headers, br#"{"value":"changed"}"#);
        let context = format!("{method} {headers:?}: {}", answer.text());
        let (status, next_step) = match code {
            "UnsupportedContentType" => (415, "application/json"),
            _ => (403, portal.as_str()),
        };
        assert_eq!(answer.status, status, "{context}");
        assert_eq!(answer.json()["error"]["code"], code, "{context}");
        let message = answer.json()["error"]["message"].clone();
        assert!(
            message
                .as_str()
                .is_some_and(|text| text.contains(next_step)),
            "{context}"
        );
    }
    let read = server.call("GET", alpha, None, None);
    assert_eq!(
        read.json(),
        json!({ "name": "alpha", "value": "blue", "tags": ["blue"], "etag": "\"1\"" })
    );
    own_pages_get_through(port, alpha);
}

/// The portal's own pages send the portal's origin, by either loopback name, and get through.
fn own_pages_get_through(port: u16, path: &str) {
    for (name, value, etag) in [
        ("127.0.0.1", "portal", "\"1\""),
        ("localhost", "local", "\"2\""),
    ] {
        let host = format!("{name}:{port}");
        let origin = format!("http://{host}");
        let body = json!({ "value": value }).to_string();
        let headers = [
            ("Content-Type", "application/json"),
            ("If-Match", etag),
            ("Host", &host),
            ("Origin", &origin),
            ("Sec-Fetch-Site", "same-origin"),
        ];
        let answer = send(port, "PUT", path, &headers, body.as_bytes());
        assert_eq!(answer.status, 200, "{origin}: {}", answer.text());
        assert_eq!(answer.json()["value"], value);
    }
}

/// An HTTP header, as a name and a value.
type Header<'a> = (&'a str, &'a str);

/// A management request whose body arrives after its headers gets the error answer, even when the
/// server answers without using the body. Closing the connection with the body unread would reset
/// it before the client reads the answer.
#[test]
fn a_late_body_to_a_management_route_gets_the_error_answer() {
    let server = Server::start();
    let port = server.port("portal");
    let rebound = format!("attacker.example:{port}");
    let json = ("Content-Type", "application/json");
    let cases: [(&str, &str, &[Header<'_>], &str); 7] = [
        (
            "PUT",
            "/api/management/example/items/alpha",
            &[json, ("Origin", "http://attacker.example")],
            "HTTP/1.1 403 Forbidden",
        ),
        (
            "PUT",
            "/api/management/example/items/%FF",
            &[json],
            "HTTP/1.1 400 Bad Request",
        ),
        (
            "PUT",
            "/api/management/no-such/operation",
            &[json],
            "HTTP/1.1 404 Not Found",
        ),
        ("POST", PREFIX, &[json], "HTTP/1.1 405 Method Not Allowed"),
        (
            "PUT",
            "/api/management/example/items/alpha",
            &[("Content-Type", "text/plain")],
            "HTTP/1.1 415 Unsupported Media Type",
        ),
        (
            "PUT",
            "/api/management/example/items/alpha",
            &[json, ("Host", &rebound)],
            "HTTP/1.1 403 Forbidden",
        ),
        (
            "GET",
            "/api/management/example/items/alpha",
            &[json],
            "HTTP/1.1 404 Not Found",
        ),
    ];
    let mut answers = Vec::new();
    for (method, path, headers, _) in cases {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
        stream
            .set_read_timeout(Some(HANG_LIMIT))
            .expect("the timeout is valid");
        let body = br#"{"value":"late"}"#;
        let mut lines = vec![format!("{method} {path} HTTP/1.1")];
        if !headers.iter().any(|(name, _)| *name == "Host") {
            lines.push(format!("Host: 127.0.0.1:{port}"));
        }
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
        thread::sleep(Duration::from_millis(300));
        stream.write_all(body).expect("the body is sent");
        let mut response = Vec::new();
        let answer = match stream.read_to_end(&mut response) {
            Ok(_) => String::from_utf8_lossy(&response)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned(),
            Err(error) => format!("no answer: {error}"),
        };
        answers.push(format!("{method} {path} {headers:?}: {answer}"));
    }
    let expected: Vec<_> = cases
        .iter()
        .map(|(method, path, headers, status)| format!("{method} {path} {headers:?}: {status}"))
        .collect();
    assert_eq!(answers, expected);
}

/// An operation whose provider declares a 32 MiB body limit reads a body over 16 MiB and refuses
/// one over 32 MiB, and an operation that declares none keeps the 16 MiB limit.
#[test]
fn only_the_operation_that_declares_a_larger_body_limit_reads_a_larger_body() {
    const MIB: usize = 1024 * 1024;
    let server = Server::start();
    // Spaces after a JSON object leave its value as it is, so they set the body's size.
    let padded = |body: &str, size: usize| format!("{body}{}", " ".repeat(size - body.len()));
    let import = r#"{"items":{"alpha":"blue"}}"#;
    let set = r#"{"value":"blue"}"#;

    let body = padded(set, 16 * MIB + 1);
    let answer = server.call(
        "PUT",
        "/api/management/example/items/beta",
        None,
        Some(&body),
    );
    assert_eq!(answer.status, 413, "{}", answer.text());
    assert_eq!(answer.json()["error"]["code"], "TooLarge");
    assert!(
        answer.text().contains("larger than 16 MiB"),
        "{}",
        answer.text()
    );

    let body = padded(import, 32 * MIB + 1);
    let answer = server.call("POST", "/api/management/example/items", None, Some(&body));
    assert_eq!(answer.status, 413, "{}", answer.text());
    assert!(
        answer.text().contains("larger than 32 MiB"),
        "{}",
        answer.text()
    );

    let body = padded(import, 16 * MIB + 1);
    let answer = server.call("POST", "/api/management/example/items", None, Some(&body));
    assert_eq!(answer.status, 200, "{}", answer.text());
}

/// An operation that declares a larger body limit asks for an announced body up to that limit
/// with `100 Continue`, and answers 413 to a larger one before the client sends it.
#[test]
fn a_larger_operation_limit_applies_to_a_client_that_waits_for_100_continue() {
    const MIB: usize = 1024 * 1024;
    let server = Server::start();
    let port = server.port("portal");

    for (length, expected) in [
        (16 * MIB + 1, "HTTP/1.1 100"),
        (32 * MIB, "HTTP/1.1 100"),
        (32 * MIB + 1, "HTTP/1.1 413"),
    ] {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
        stream
            .set_read_timeout(Some(HANG_LIMIT))
            .expect("the timeout is valid");
        let head = format!(
            "POST /api/management/example/items HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Content-Type: application/json\r\nContent-Length: {length}\r\n\
             Expect: 100-continue\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).expect("the head is sent");
        let mut status_line = [0; 12];
        stream
            .read_exact(&mut status_line)
            .expect("the listener answers before the body");
        assert_eq!(
            String::from_utf8_lossy(&status_line),
            expected,
            "{length} bytes"
        );
    }
}

/// Every listener listens on the loopback address only, the management API answers there, and no
/// other address of this machine reaches it.
#[test]
fn loopback_only() {
    let server = Server::start();
    let ports: BTreeSet<u16> = HOSTS.into_iter().map(|host| server.port(host)).collect();
    let listing = server.call("GET", PREFIX, None, None);
    assert_eq!(listing.status, 200, "{}", listing.text());
    // The example and service clock declare five operations each, flags declare three, the
    // request log two, the service report four, and the Activity Log one.
    assert_eq!(operations(&server).len(), 20);

    if let Some(listening) = listening_sockets(server.child.id()) {
        let addresses: BTreeSet<SocketAddr> = listening.into_iter().collect();
        let expected: BTreeSet<SocketAddr> = ports
            .iter()
            .map(|port| SocketAddr::from(([127, 0, 0, 1], *port)))
            .collect();
        assert_eq!(
            addresses, expected,
            "the process listens on these sockets only"
        );
    }
    if let Some(address) = outward_address() {
        for port in &ports {
            let reached = TcpStream::connect_timeout(
                &SocketAddr::new(address, *port),
                Duration::from_secs(2),
            );
            assert!(reached.is_err(), "{address}:{port} reached a listener");
        }
    }
}

/// The checked-in management reference matches what the declarations generate, and names every
/// operation with its HTTP request and its command.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn reference_page() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("management-reference.md");
    let output = run(&["management", "reference"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = String::from_utf8(output.stdout).expect("UTF-8");
    if env::var_os("UPDATE_REFERENCE").is_some() {
        fs::write(&file, &generated).expect("the reference is written");
    }
    let saved = fs::read_to_string(&file)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        saved == generated,
        "{} is stale. Regenerate it with UPDATE_REFERENCE=1 cargo test -p azure-double-provider-example --test management reference_page, and commit the result.",
        file.display()
    );

    let server = Server::start();
    for operation in operations(&server) {
        let command = operation["command"].as_str().expect("a command");
        let request = format!(
            "{} {}",
            operation["method"].as_str().expect("a method"),
            operation["path"].as_str().expect("a path")
        );
        assert!(generated.contains(&format!("`{command}`")), "{command}");
        assert!(generated.contains(&format!("`{request}`")), "{request}");
    }
    let output = run(&["management", "reference", "--output", "json"]);
    assert_eq!(output.status.code(), Some(0));
    let printed: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(printed, server.call("GET", PREFIX, None, None).json());
}

/// Every row of every table in the generated reference has as many cells as its header, as
/// GitHub splits them, so an option such as `--on <true|false>` keeps its row's columns.
#[test]
fn reference_tables_keep_their_columns() {
    let output = run(&["management", "reference"]);
    assert_eq!(output.status.code(), Some(0));
    let generated = String::from_utf8(output.stdout).expect("UTF-8");

    let uneven = markdown_tables::uneven_rows(&generated);

    assert!(uneven.is_empty(), "{uneven:#?}");
}

/// Without `--output json`, a command prints text for a person: one line for each field of an
/// item, or a table of a list.
#[test]
fn commands_print_text_by_default() {
    let server = Server::start();
    let output = server.run(&[
        "example", "item", "set", "--name", "alpha", "--value", "blue",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8"),
        "name   alpha\nvalue  blue\netag   \"1\"\n\ntags:\n  [\n    \"blue\"\n  ]\n"
    );
    let output = server.run(&[
        "example",
        "item",
        "set",
        "--name",
        "beta",
        "--value",
        "light red",
    ]);
    assert_eq!(output.status.code(), Some(0));
    let output = server.run(&["example", "item", "list"]);
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8"),
        "NAME   VALUE      ETAG\nalpha  blue       \"1\"\nbeta   light red  \"2\"\n"
    );
    let output = server.run(&[
        "example",
        "item",
        "delete",
        "--name",
        "beta",
        "--if-match",
        "\"2\"",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"");
}

/// The command-line help lists the generated commands, and each command explains its options.
#[test]
fn help_lists_the_generated_commands() {
    let help = String::from_utf8(run(&["--help"]).stdout).expect("UTF-8");
    for command in [
        "example item list",
        "example item show",
        "example item set",
        "example item delete",
    ] {
        assert!(
            help.lines()
                .any(|line| line.trim_start().starts_with(command)),
            "{command}: {help}"
        );
    }
    let output = run(&["example", "item", "set", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("UTF-8");
    for option in [
        "--name <text>",
        "--value <text>",
        "--if-match <etag>",
        "--portal <url>",
        "--output json",
        "PUT /api/management/example/items/{name}",
    ] {
        assert!(help.contains(option), "{option}: {help}");
    }
    let output = run(&["example", "item", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8(output.stdout).expect("UTF-8");
    assert!(help.contains("example item delete"), "{help}");
}

/// A command with no running instance to call says how to start one.
#[test]
fn a_command_without_a_running_instance_says_how_to_start_one() {
    let (_reservation, url) = unused_portal();
    let output = run(&["example", "item", "list", "--portal", &url]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).expect("UTF-8");
    assert!(stderr.starts_with("Unreachable: "), "{stderr}");
    assert!(
        stderr.contains(&url) && stderr.contains("azure-double start"),
        "{stderr}"
    );

    let output = run(&[
        "example",
        "item",
        "list",
        "--portal",
        "http://192.0.2.1:7400/",
    ]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).expect("UTF-8");
    assert!(stderr.contains("loopback"), "{stderr}");
}

/// The error body that a rule answers the IMDS token path with. Microsoft documents IMDS's `410
/// Gone` without a body, so this is the test's own, in the `error` and `error_description` shape
/// of IMDS's documented token errors:
/// <https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference>.
const IMDS_GONE: &str =
    r#"{"error":"updating","error_description":"IMDS is going through updates."}"#;

/// A fault rule answers before any provider route: the first request on the IMDS token path gets
/// the rule's `410 Gone`, and once the count runs out the provider's route answers `200`.
#[test]
fn a_fault_rule_answers_before_the_provider_route() {
    let server = Server::start_with(FAULT_BIN);
    let output = server.run(&[
        "fault",
        "set",
        "--name",
        "imds",
        "--host",
        "resourceManager",
        "--path",
        "/metadata/identity/oauth2/token",
        "--status",
        "410",
        "--body",
        IMDS_GONE,
        "--count",
        "1",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = "/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https%3A%2F%2Fvault.azure.net";
    let port = server.port("resourceManager");
    let gone = send(port, "GET", path, &[("Metadata", "true")], b"");
    assert_eq!(gone.status, 410, "{}", gone.text());
    assert_eq!(
        gone.json(),
        serde_json::from_str::<Value>(IMDS_GONE).expect("JSON")
    );
    let token = send(port, "GET", path, &[("Metadata", "true")], b"");
    assert_eq!(token.status, 200, "{}", token.text());
    assert_eq!(token.body, b"example token");
}

/// The commands the instance declares, without the leading `azure-double`.
fn declared_commands(server: &Server) -> BTreeSet<String> {
    operations(server)
        .iter()
        .map(|operation| {
            let command = operation["command"].as_str().expect("a command");
            command
                .strip_prefix("azure-double ")
                .expect("commands start with azure-double")
                .to_owned()
        })
        .collect()
}

/// The command words of a command line, before its first option.
fn command_of(args: &[&str]) -> String {
    args.iter()
        .take_while(|arg| !arg.starts_with("--"))
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The operations listed by `GET /api/management`.
fn operations(server: &Server) -> Vec<Value> {
    let listing = server.call("GET", PREFIX, None, None);
    assert_eq!(listing.status, 200, "{}", listing.text());
    listing.json()["operations"]
        .as_array()
        .cloned()
        .expect("an operations array")
}

fn run(args: &[&str]) -> Output {
    run_with(BIN, args)
}

fn run_with(bin: &str, args: &[&str]) -> Output {
    Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double-example starts")
}

/// Reserves an OS-assigned loopback port until the returned socket is dropped.
/// The socket never listens, so the real CLI gets connection refused.
fn unused_portal() -> (Socket, String) {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))
        .expect("create the portal reservation socket");
    socket
        .bind(&SocketAddr::from(([127, 0, 0, 1], 0)).into())
        .expect("reserve an ephemeral loopback port");
    let address = socket
        .local_addr()
        .expect("read the reserved address")
        .as_socket()
        .expect("an IPv4 socket address");
    (socket, format!("http://{address}/"))
}

#[test]
fn unused_portal_stays_reserved_without_listening() {
    let (_reservation, url) = unused_portal();
    let address: SocketAddr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .parse()
        .expect("a loopback socket address in the portal URL");
    let bind = std::net::TcpListener::bind(address);
    assert!(
        matches!(&bind, Err(error) if error.kind() == std::io::ErrorKind::AddrInUse),
        "the fixture must still own its advertised address: {bind:?}"
    );
    let error = TcpStream::connect(address).expect_err("the reservation must not listen");
    assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
}

/// The example provider lives in its own crate and its executable passes only its declarations,
/// yet the status report lists it as running, as it lists a provider of the product.
#[test]
fn status_lists_the_example_provider_from_its_own_crate() {
    let server = Server::start();

    let status = server.call("GET", "/api/status", None, None).json();

    let running = status["providers"]["running"]
        .as_array()
        .unwrap_or_else(|| panic!("status lists the running services: {status}"));
    let example = running
        .iter()
        .find(|service| service["name"] == "example")
        .unwrap_or_else(|| panic!("status lists the example service: {status}"));
    assert_eq!(example["reason"], "asked", "{status}");
    assert!(
        example["hosts"]
            .as_array()
            .is_some_and(|hosts| hosts.contains(&json!("portal"))),
        "{status}"
    );
    let answer = server.call("GET", "/example/v1.0/echo/served", None, None);
    assert_eq!(answer.status, 200, "{}", answer.text());
}

// Not `Instance`: these tests read the process ID and send their own `Host` header.
/// An instance started by a test, with the JSON object from its first line. Dropping it kills
/// and reaps the process.
struct Server {
    child: Child,
    ready: Value,
    bin: &'static str,
}

impl Server {
    fn start() -> Self {
        Self::start_with(BIN)
    }

    fn start_with(bin: &'static str) -> Self {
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
        let mut child = Child::spawn(unseeded::command(bin).args(&args));
        let ready = child.ready();
        Self { child, ready, bin }
    }

    /// Reads the port from the exact advertised URL, independently of the socket's bind address.
    fn port(&self, host: &str) -> u16 {
        let endpoint = &self.ready["endpoints"][host];
        let prefix = if host == "portal" {
            "http://127.0.0.1:"
        } else {
            "http://localhost:"
        };
        endpoint
            .as_str()
            .and_then(|url| url.strip_prefix(prefix))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{host} advertised {endpoint}; expected {prefix}<port>/"))
    }

    fn call(&self, method: &str, path: &str, if_match: Option<&str>, body: Option<&str>) -> Answer {
        call(self.port("portal"), method, path, if_match, body)
    }

    /// Runs a generated command against this instance.
    fn run(&self, args: &[&str]) -> Output {
        let portal = self.ready["endpoints"]["portal"]
            .as_str()
            .expect("a portal endpoint");
        run_with(self.bin, &[args, &["--portal", portal]].concat())
    }
}

/// A response: the status code, the lowercase header block, and the body.
#[derive(Debug)]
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

    fn header(&self, name: &str) -> Option<&str> {
        self.head
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
    }
}

/// Calls the management API the way a script does: JSON when there is a body, and `If-Match` when
/// the caller read a version.
fn call(port: u16, method: &str, path: &str, if_match: Option<&str>, body: Option<&str>) -> Answer {
    let mut headers = vec![("Accept", "application/json")];
    if body.is_some() {
        headers.push(("Content-Type", "application/json"));
    }
    if let Some(version) = if_match {
        headers.push(("If-Match", version));
    }
    send(
        port,
        method,
        path,
        &headers,
        body.unwrap_or_default().as_bytes(),
    )
}

/// Sends one HTTP/1.1 request with these headers, adding `Host` unless they set it.
fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut lines = vec![format!("{method} {path} HTTP/1.1")];
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        lines.push(format!("Host: 127.0.0.1:{port}"));
    }
    lines.extend(
        headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}")),
    );
    lines.push(format!("Content-Length: {}", body.len()));
    lines.push("Connection: close\r\n\r\n".to_owned());
    let head = lines.join("\r\n");
    stream.write_all(head.as_bytes()).expect("the head is sent");
    stream.write_all(body).expect("the body is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the listener answers");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a header block");
    let head = String::from_utf8(response[..end].to_vec())
        .expect("text")
        .to_lowercase();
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

/// An address of this machine other than loopback, if it has one: the address it would send from
/// to a documentation address. Connecting a UDP socket sends nothing.
fn outward_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}

/// The TCP sockets the process listens on, read from the operating system.
#[cfg(target_os = "linux")]
fn listening_sockets(pid: u32) -> Option<Vec<SocketAddr>> {
    let mut inodes = BTreeSet::new();
    for entry in fs::read_dir(format!("/proc/{pid}/fd")).ok()? {
        let target = fs::read_link(entry.ok()?.path()).ok()?;
        if let Some(inode) = target
            .to_str()
            .and_then(|link| link.strip_prefix("socket:[")?.strip_suffix(']'))
        {
            inodes.insert(inode.to_owned());
        }
    }
    let mut listening = Vec::new();
    for (table, v6) in [("tcp", false), ("tcp6", true)] {
        let text = fs::read_to_string(format!("/proc/{pid}/net/{table}")).unwrap_or_default();
        for line in text.lines().skip(1) {
            let columns: Vec<&str> = line.split_whitespace().collect();
            // Column 3 is the state, where 0A is LISTEN, and column 9 is the socket's inode.
            if columns.len() > 9 && columns[3] == "0A" && inodes.contains(columns[9]) {
                listening.push(proc_address(columns[1], v6));
            }
        }
    }
    Some(listening)
}

/// Reads an address from `/proc/net/tcp`, written as hexadecimal words in host byte order and a
/// hexadecimal port.
#[cfg(target_os = "linux")]
fn proc_address(text: &str, v6: bool) -> SocketAddr {
    let (address, port) = text.split_once(':').expect("address:port");
    let port = u16::from_str_radix(port, 16).expect("a hexadecimal port");
    let words: Vec<u32> = (0..address.len() / 8)
        .map(|word| u32::from_str_radix(&address[word * 8..word * 8 + 8], 16).expect("hexadecimal"))
        .collect();
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let ip = if v6 {
        IpAddr::from(<[u8; 16]>::try_from(bytes).expect("16 bytes"))
    } else {
        IpAddr::from(<[u8; 4]>::try_from(bytes).expect("4 bytes"))
    };
    SocketAddr::new(ip, port)
}

/// The TCP sockets the process listens on, read from `netstat`.
#[cfg(windows)]
fn listening_sockets(pid: u32) -> Option<Vec<SocketAddr>> {
    let mut listening = Vec::new();
    for protocol in ["TCP", "TCPv6"] {
        let output = Command::new("netstat")
            .args(["-a", "-n", "-o", "-p", protocol])
            .output()
            .ok()?;
        listening.extend(netstat_listening(&output.stdout, pid));
    }
    Some(listening)
}

#[cfg(windows)]
fn netstat_listening(output: &[u8], pid: u32) -> Vec<SocketAddr> {
    let pid = pid.to_string();
    String::from_utf8_lossy(output)
        .lines()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            (columns.len() == 5 && columns[3] == "LISTENING" && columns[4] == pid)
                .then(|| columns[1].parse().expect("an address"))
        })
        .collect()
}

#[cfg(not(any(target_os = "linux", windows)))]
fn listening_sockets(_pid: u32) -> Option<Vec<SocketAddr>> {
    None
}
