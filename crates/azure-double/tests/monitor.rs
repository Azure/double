//! Runs `azure-double start` and reads the monitor the way a person reviewing an instance does:
//! `azure-double monitor list` and `monitor show` for the requests, and `monitor activity-log
//! list` for the Activity Log events of Azure Resource Manager writes. The monitor reads the
//! request log, the one record of what listeners accepted, so these tests also read that log
//! through `request list` and `--request-log` and compare the two.

#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process, its commands, and the management routes"
)]
mod instance;

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use instance::{HANG_LIMIT, Instance, send};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// A sequence no instance reaches in a test run.
const NEVER_ASSIGNED: &str = "4000000000";
/// A path on the resource manager listener that no provider serves in this instance, so the server
/// answers it itself.
const UNSERVED: &str = "/subscriptions/00000000-0000-0000-0000-000000000001/resourcegroups";
/// An instant no host running these tests is set to.
const SELECTED: &str = "2030-01-02T03:04:05";

/// The requests the monitor lists for `listener`, oldest first.
fn listed(server: &Instance, listener: &str) -> Vec<Value> {
    rows(server.run_json(&["monitor", "list", "--listener", listener]))
}

/// The entries the request log lists for `listener`, oldest first.
fn logged(server: &Instance, listener: &str) -> Vec<Value> {
    rows(server.run_json(&["request", "list", "--host", listener]))
}

fn rows(value: Value) -> Vec<Value> {
    match value {
        Value::Array(rows) => rows,
        other => panic!("a list of rows: {other}"),
    }
}

/// How many times [`listed_until`] lists before it gives up, and how long it waits between them.
const LOOKS: u32 = 100;
const LOOK: Duration = Duration::from_millis(50);

/// Lists `listener`'s requests until at least `count` are there or [`LOOKS`] listings pass, and
/// returns what the last listing held.
fn listed_until(server: &Instance, listener: &str, count: usize) -> Vec<Value> {
    let mut rows = listed(server, listener);
    for _ in 0..LOOKS {
        if rows.len() >= count {
            break;
        }
        thread::sleep(LOOK);
        rows = listed(server, listener);
    }
    rows
}

/// A file in the temporary folder that removes itself when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        Self(env::temp_dir().join(format!(
            "azure-double-monitor-{name}-{}.jsonl",
            std::process::id()
        )))
    }

    fn path(&self) -> &str {
        self.0.to_str().expect("a UTF-8 path")
    }

    /// The JSON value of each line the file holds.
    fn lines(&self) -> Vec<Value> {
        fs::read_to_string(&self.0)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("a line of JSON"))
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// A listing with nothing to show is an empty list, as a JSON array and as the text a person reads.
#[test]
fn a_listing_with_nothing_to_show_is_empty() {
    let server = Instance::start(BIN, &[]);

    assert_eq!(listed(&server, "resourceManager"), Vec::<Value>::new());
    assert_eq!(
        server.run_json(&["monitor", "activity-log", "list"]),
        json!([])
    );

    let output = server.run(&["monitor", "list", "--listener", "resourceManager"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "No results.\n");
}

/// A request the monitor hasn't kept is a `NotFound` that says what to run instead, and an input it
/// can't read is an `InvalidInput` that names the input. Both are the same errors in the command
/// and in the management API.
#[test]
fn the_monitor_refuses_what_it_cannot_show_and_says_what_to_send() {
    let server = Instance::start(BIN, &[]);

    let output = server.run(&["monitor", "show", "--sequence", NEVER_ASSIGNED]);
    assert_eq!(output.status.code(), Some(1));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.starts_with("NotFound: ") && message.contains("azure-double monitor list"),
        "{message}"
    );

    let answer = server.call(
        "GET",
        &format!("/api/management/monitor/requests/{NEVER_ASSIGNED}"),
        None,
        None,
    );
    assert_eq!(answer.status, 404, "{}", answer.text());
    assert_eq!(answer.json()["error"]["code"], "NotFound");

    for (path, expected) in [
        ("/api/management/monitor/requests/abc", "sequence"),
        (
            "/api/management/monitor/requests?listener=nonesuch",
            "listener",
        ),
        (
            "/api/management/monitor/requests?statusClass=nonesuch",
            "statusClass",
        ),
        ("/api/management/monitor/requests?limit=0", "limit"),
        ("/api/management/monitor/requests?since=yesterday", "since"),
        (
            "/api/management/monitor/activity-log?until=tomorrow",
            "until",
        ),
    ] {
        let answer = server.call("GET", path, None, None);
        assert_eq!(answer.status, 400, "{path}: {}", answer.text());
        assert_eq!(answer.json()["error"]["code"], "InvalidInput", "{path}");
        let message = answer.json()["error"]["message"]
            .as_str()
            .expect("a message")
            .to_owned();
        assert!(message.contains(expected), "{path}: {message}");
    }
}

/// A request that a listener answers is listed with the listener, the method, the path without its
/// query, the status, what answered it, and how long the answer took, and `monitor show` gives the
/// same request by its sequence. The request log lists the same request, so the two views read one
/// record.
#[test]
fn a_request_a_listener_answers_is_listed_with_its_status_and_what_answered_it() {
    let server = Instance::start(BIN, &[]);

    let answer = send(
        server.port("resourceManager"),
        "GET",
        &format!("{UNSERVED}?api-version=2020-01-01"),
        &[],
        b"",
    );

    let rows = listed(&server, "resourceManager");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row["host"], "resourceManager", "{row}");
    assert_eq!(row["method"], "GET", "{row}");
    assert_eq!(row["path"], UNSERVED, "{row}");
    assert_eq!(row["outcome"], "status", "{row}");
    assert_eq!(row["status"], answer.status, "{row}");
    assert_eq!(row["answeredBy"], "unrouted", "{row}");
    assert!(row["durationMs"].as_u64().is_some(), "{row}");

    let sequence = row["sequence"].to_string();
    assert_eq!(
        &server.run_json(&["monitor", "show", "--sequence", &sequence]),
        row
    );

    let entries = logged(&server, "resourceManager");
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0]["path"], UNSERVED);
    assert_eq!(entries[0]["status"], answer.status);
    assert_eq!(entries[0]["answeredBy"], "unrouted");
}

/// The monitor lists the requests the management API answers, like every other request, so the
/// listing a person ran a moment ago is in the next listing.
#[test]
fn a_management_request_is_listed_like_any_other() {
    let server = Instance::start(BIN, &[]);
    server.run_json(&["monitor", "list", "--listener", "portal"]);

    let rows = listed(&server, "portal");

    assert!(
        rows.iter().any(|row| row["method"] == "GET"
            && row["path"] == "/api/management/monitor/requests"
            && row["status"] == 200),
        "{rows:?}"
    );
}

/// The monitor dates a request by the service clock, the one every provider reads, so a test that
/// sets the clock sees its requests at the time it set. The request log keeps the host's clock, as
/// it always has.
#[test]
fn the_monitor_dates_a_request_by_the_service_clock_and_the_request_log_by_the_host() {
    let server = Instance::start(BIN, &[]);
    server.run_json(&["time", "stop"]);
    server.run_json(&["time", "set", "--instant", &format!("{SELECTED}Z")]);

    send(server.port("resourceManager"), "GET", UNSERVED, &[], b"");

    let rows = listed(&server, "resourceManager");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let time = rows[0]["time"].as_str().expect("a time");
    assert!(time.starts_with(SELECTED), "{time}");
    let entries = logged(&server, "resourceManager");
    assert_eq!(entries.len(), 1, "{entries:?}");
    let logged_time = entries[0]["time"].as_str().expect("a time");
    assert!(!logged_time.starts_with("2030"), "{logged_time}");
}

/// How many requests the half-close test sends to each listener.
const HALF_CLOSED: usize = 20;

/// Sends a whole request and half-closes the connection's write side at once, then reads until
/// the server closes.
fn send_and_half_close(port: u16, path: &str) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes())
        .expect("the request is sent");
    stream
        .shutdown(Shutdown::Write)
        .expect("the write side closes");
    let _ = stream.read_to_end(&mut Vec::new());
}

/// A client that sends a whole request and half-closes its side at once leaves exactly one row for
/// each request. A row is a status when the server produced one and aborted when the connection
/// ended first, and the request log, its API, and its file hold the rows with a status and none of
/// the aborted ones. The Microsoft Graph listener's route works on the blocking pool, so the
/// server usually finds the connection closed before it has an answer.
#[test]
fn a_client_that_half_closes_right_after_a_whole_request_leaves_exactly_one_row() {
    let file = Scratch::new("half-closed");
    let server = Instance::start(BIN, &["--request-log", file.path()]);

    for (listener, path) in [
        ("resourceManager", "/half-closed"),
        ("graph", "/v1.0/users"),
    ] {
        let port = server.port(listener);
        for _ in 0..HALF_CLOSED {
            send_and_half_close(port, path);
        }

        let rows = listed_until(&server, listener, HALF_CLOSED);
        assert_eq!(rows.len(), HALF_CLOSED, "{listener}: {rows:?}");
        let sequences: Vec<u64> = rows
            .iter()
            .map(|row| row["sequence"].as_u64().expect("a sequence"))
            .collect();
        assert!(
            sequences.windows(2).all(|pair| pair[0] < pair[1]),
            "{listener}: one sequence for each row, oldest first: {sequences:?}"
        );
        assert!(
            rows.iter().all(|row| row["path"] == path),
            "{listener}: {rows:?}"
        );

        let answered: Vec<&Value> = rows
            .iter()
            .filter(|row| row["outcome"] == "status")
            .collect();
        for row in &rows {
            assert!(
                row["outcome"] == "status" || row["outcome"] == "aborted",
                "{listener}: {row}"
            );
            assert_eq!(
                row["status"].is_null(),
                row["outcome"] == "aborted",
                "{listener}: an aborted row has no status and an answered one has: {row}"
            );
        }

        let entries = logged(&server, listener);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry["status"].clone())
                .collect::<Vec<_>>(),
            answered
                .iter()
                .map(|row| row["status"].clone())
                .collect::<Vec<_>>(),
            "{listener}: the request log holds the answered rows and no others"
        );
        let lines: Vec<Value> = file
            .lines()
            .into_iter()
            .filter(|line| line["host"] == listener)
            .collect();
        assert_eq!(
            lines.len(),
            answered.len(),
            "{listener}: the file holds the answered rows and no others"
        );
        for line in &lines {
            assert!(
                line.get("outcome").is_none() && line["status"].is_u64(),
                "{listener}: {line}"
            );
        }
    }
}

/// Nothing a client sends other than the method and the path reaches the monitor: not a header, a
/// query value, or a body, in any listing, show, or Activity Log event, nor in the request log it
/// reads.
#[test]
fn no_header_query_value_or_body_is_retrievable_through_any_view() {
    let file = Scratch::new("secrets");
    let server = Instance::start(BIN, &["--request-log", file.path()]);
    let secrets = [
        "HEADER-SECRET-7f3a",
        "COOKIE-SECRET-91bc",
        "QUERY-SECRET-5d2e",
        "BODY-SECRET-c04f",
    ];

    send(
        server.port("graph"),
        "GET",
        "/v1.0/users?sig=QUERY-SECRET-5d2e",
        &[
            ("Authorization", "Bearer HEADER-SECRET-7f3a"),
            ("Cookie", "session=COOKIE-SECRET-91bc"),
        ],
        b"",
    );
    send(
        server.port("resourceManager"),
        "PUT",
        &format!("{UNSERVED}/rg1?api-version=2020-01-01&sig=QUERY-SECRET-5d2e"),
        &[("Authorization", "Bearer HEADER-SECRET-7f3a")],
        br#"{"properties":{"password":"BODY-SECRET-c04f"}}"#,
    );

    let mut seen = String::new();
    for listener in ["graph", "resourceManager", "portal"] {
        let rows = listed(&server, listener);
        for row in &rows {
            let sequence = row["sequence"].to_string();
            seen.push_str(
                &server
                    .run_json(&["monitor", "show", "--sequence", &sequence])
                    .to_string(),
            );
        }
        seen.push_str(&Value::Array(rows).to_string());
        seen.push_str(&Value::Array(logged(&server, listener)).to_string());
    }
    let events = server.run_json(&["monitor", "activity-log", "list"]);
    assert_eq!(events.as_array().map(Vec::len), Some(1), "{events}");
    seen.push_str(&events.to_string());
    seen.push_str(&fs::read_to_string(&file.0).expect("the request log file"));

    for secret in secrets {
        assert!(!seen.contains(secret), "{secret} is retrievable: {seen}");
    }
}

/// A write to a resource manager path is an Activity Log event with the operation it names and the
/// status the server produced, and a read is none.
#[test]
fn the_activity_log_projects_a_resource_manager_write_from_the_request_log() {
    let server = Instance::start(BIN, &[]);

    send(
        server.port("resourceManager"),
        "GET",
        &format!("{UNSERVED}/rg1"),
        &[],
        b"",
    );
    send(
        server.port("resourceManager"),
        "PUT",
        &format!("{UNSERVED}/rg1"),
        &[],
        b"{}",
    );

    let events = rows(server.run_json(&["monitor", "activity-log", "list"]));
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        events[0]["operationName"]["value"],
        "Microsoft.Resources/subscriptions/resourceGroups/write"
    );
    assert_eq!(events[0]["status"]["value"], "Failed", "{}", events[0]);
}
