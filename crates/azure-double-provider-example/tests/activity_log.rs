//! Drives a Resource Manager write that a provider serves through the built example executable
//! and reads its event with `azure-double monitor activity-log list`, the way a person reviewing an
//! instance does. The monitor reads the request log, so the test also reads that log with
//! `request list` to see which writes it holds.
//!
//! The example executable is the only built binary with a provider that serves a Resource Manager
//! write, so these tests live in this crate. A write that no route serves, or that a route on
//! another listener serves, is in the request log and is not in the Activity Log.

#[path = "../../azure-double/tests/support/child_process.rs"]
#[expect(dead_code, reason = "these tests read only the first line")]
mod child_process;
#[path = "../../azure-double/tests/support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests use only part of the shared instance helper"
)]
mod instance;
#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use instance::{Instance, send};
use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
const SUBSCRIPTION: &str = "00000000-0000-0000-0000-000000000001";

fn events(server: &Instance) -> Vec<Value> {
    match server.run_json(&["monitor", "activity-log", "list"]) {
        Value::Array(events) => events,
        other => panic!("a list of events: {other}"),
    }
}

/// A write the example provider serves is one event, with the operation, provider, resource type,
/// and scope of the write, and the request log shows the provider answered it.
#[test]
fn a_write_the_provider_served_is_an_event_in_the_activity_log() {
    let server = Instance::start(BIN, &[]);
    let path =
        format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/Demo-Group?api-version=2021-04-01");

    let answer = send(server.port("resourceManager"), "PUT", &path, &[], b"{}");
    assert_eq!(answer.status, 200, "{}", answer.text());

    let events = events(&server);
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(
        event["operationName"]["value"],
        "Microsoft.Resources/subscriptions/resourceGroups/write"
    );
    assert_eq!(
        event["resourceProviderName"]["value"],
        "Microsoft.Resources"
    );
    assert_eq!(
        event["resourceType"]["value"],
        "Microsoft.Resources/subscriptions/resourceGroups"
    );
    assert_eq!(event["subscriptionId"], SUBSCRIPTION);
    assert_eq!(event["resourceGroupName"], "Demo-Group");
    assert_eq!(event["status"]["value"], "Succeeded");

    let logged = server.run_json(&["request", "list", "--host", "resourceManager"]);
    let rows = logged.as_array().expect("a list of rows");
    assert_eq!(rows.len(), 1, "{logged}");
    assert_eq!(
        rows[0]["answeredBy"], "route:resource-group-put",
        "{logged}"
    );
}

/// A write that no route serves (`unrouted`) is in the request log and is no Activity Log event,
/// whether the path is unknown or another listener serves it, and the next write a provider serves
/// is the one event. A write the listener answers as `misdirected` is in `shared_port.rs`, which
/// has an HTTPS client.
#[test]
fn an_unrouted_write_is_no_event() {
    let server = Instance::start(BIN, &[]);
    let port = server.port("resourceManager");

    let unrouted = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/rg1/providers/Microsoft.Nothing/things/t"
    );
    assert_eq!(send(port, "PUT", &unrouted, &[], b"{}").status, 501);
    // The example's item route is on the Portal listener, so this listener has no route for it.
    assert_eq!(
        send(port, "PUT", "/example/items/x", &[], b"{}").status,
        501
    );

    let logged = server.run_json(&["request", "list", "--host", "resourceManager"]);
    let answered: Vec<&str> = logged
        .as_array()
        .expect("a list of rows")
        .iter()
        .map(|row| row["answeredBy"].as_str().expect("answeredBy"))
        .collect();
    assert_eq!(answered, ["unrouted", "unrouted"], "{logged}");
    assert_eq!(events(&server), Vec::<Value>::new());

    let path = format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/rg2");
    assert_eq!(send(port, "PUT", &path, &[], b"{}").status, 200);
    assert_eq!(events(&server).len(), 1);
}
