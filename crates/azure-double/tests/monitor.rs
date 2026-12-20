//! Runs `azure-double start` and reads the Activity Log the way a person reviewing an instance
//! does: `azure-double monitor activity-log list`, and the same operation through the management
//! API. The monitor reads the request log, so these tests also read that log through
//! `request list` to see which writes it holds.
//!
//! No provider in this build serves a Resource Manager write, so a write here is one the server
//! answers itself as unrouted. The unit tests in `requests.rs` cover a write that a route answers.

#[path = "support/child_process.rs"]
#[expect(dead_code, reason = "these tests read only the first line")]
mod child_process;
#[path = "support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests need only the process, its commands, and the management routes"
)]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use instance::{Instance, send};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

/// A path on the resource manager listener that no provider serves in this instance, so the server
/// answers it itself.
const UNSERVED: &str = "/subscriptions/00000000-0000-0000-0000-000000000001/resourcegroups";

/// A listing with nothing to show is an empty list, as a JSON array and as the text a person reads.
#[test]
fn an_activity_log_with_nothing_to_show_is_empty() {
    let server = Instance::start(BIN, &[]);

    assert_eq!(
        server.run_json(&["monitor", "activity-log", "list"]),
        json!([])
    );

    let output = server.run(&["monitor", "activity-log", "list"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "No results.\n");
}

/// An input the monitor can't read is an `InvalidInput` that names the input, in the command and in
/// the management API.
#[test]
fn the_activity_log_refuses_an_input_it_cannot_read_and_names_it() {
    let server = Instance::start(BIN, &[]);

    let output = server.run(&["monitor", "activity-log", "list", "--since", "yesterday"]);
    assert_eq!(output.status.code(), Some(1));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.starts_with("InvalidInput: ") && message.contains("since"),
        "{message}"
    );

    for (path, expected) in [
        (
            "/api/management/monitor/activity-log?since=yesterday",
            "since",
        ),
        (
            "/api/management/monitor/activity-log?until=tomorrow",
            "until",
        ),
        ("/api/management/monitor/activity-log?limit=0", "limit"),
        ("/api/management/monitor/activity-log?after=-1", "after"),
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

/// The monitor declares no second request list: the one list of requests is `request list`, so the
/// monitor's own request routes and commands are not served.
#[test]
fn the_request_list_is_request_list_and_the_monitor_adds_no_second_one() {
    let server = Instance::start(BIN, &[]);

    for path in [
        "/api/management/monitor/requests",
        "/api/management/monitor/requests/1",
    ] {
        let answer = server.call("GET", path, None, None);
        assert_eq!(answer.status, 404, "{path}: {}", answer.text());
    }
    let output = server.run(&["monitor", "list"]);
    assert_ne!(output.status.code(), Some(0));
}

/// A write that no provider serves is answered as unrouted, so it changed nothing. The request log
/// holds it, and the Activity Log shows no event for it. A read is no event either.
#[test]
fn a_write_no_provider_served_is_in_the_request_log_and_not_in_the_activity_log() {
    let server = Instance::start(BIN, &[]);

    for method in ["GET", "PUT", "PATCH", "DELETE"] {
        send(
            server.port("resourceManager"),
            method,
            &format!("{UNSERVED}/rg1"),
            &[],
            b"{}",
        );
    }

    let logged = server.run_json(&["request", "list", "--host", "resourceManager"]);
    let rows = logged.as_array().expect("a list of rows");
    assert_eq!(rows.len(), 4, "{logged}");
    assert!(
        rows.iter().all(|row| row["answeredBy"] == "unrouted"),
        "{logged}"
    );
    assert_eq!(
        server.run_json(&["monitor", "activity-log", "list"]),
        Value::Array(Vec::new())
    );
}
