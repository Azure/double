//! The monitor's management operations: the request view and the Activity Log, read with
//! `azure-double monitor list`, `monitor show`, and `monitor activity-log list`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_monitor::{ActivityFilter, Monitor, Outcome, Page};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Host, Manage, ManagementError, Operation, Origins, Output, Provider, Reply,
};
use serde_json::{Map, Value, json};

#[path = "support/watched.rs"]
mod watched;

use watched::{Exchange, Watched};

const SUBSCRIPTION: &str = "00000000-0000-0000-0000-000000000001";
const GROUP: &str = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1";

/// 2030-01-02T03:04:05Z plus `seconds`.
fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_893_553_445 + seconds)
}

fn observe(
    monitor: &Watched,
    host: Host,
    method: &str,
    path: &str,
    outcome: Outcome,
    seconds: u64,
    correlation_id: Option<&str>,
) {
    let method = Method::from_bytes(method.as_bytes()).expect("a valid method");
    monitor.observe(&Exchange {
        at: at(seconds),
        host,
        method: &method,
        path,
        outcome,
        correlation_id,
    });
}

fn status(code: u16) -> Outcome {
    Outcome::Status(StatusCode::from_u16(code).expect("a valid status code"))
}

/// Five requests, ten seconds apart, that differ in every way a filter looks at: a resource
/// group created (sequence 1), a vault secret that isn't there (2), a portal request the client
/// abandoned (3), a subscription read (4) and the resource group deleted with an error (5).
fn observed() -> Watched {
    let monitor = Watched::new();
    observe(
        &monitor,
        Host::ResourceManager,
        "PUT",
        GROUP,
        status(201),
        0,
        Some("11111111-1111-4111-8111-111111111111"),
    );
    observe(
        &monitor,
        Host::KeyVault,
        "GET",
        "/secrets/db",
        status(404),
        10,
        None,
    );
    observe(
        &monitor,
        Host::Portal,
        "GET",
        "/api/status",
        Outcome::Aborted,
        20,
        None,
    );
    observe(
        &monitor,
        Host::ResourceManager,
        "GET",
        "/subscriptions",
        status(200),
        30,
        None,
    );
    observe(
        &monitor,
        Host::ResourceManager,
        "DELETE",
        GROUP,
        status(500),
        40,
        None,
    );
    monitor
}

fn operation(monitor: &Monitor, command: &str) -> Operation {
    monitor
        .management()
        .into_iter()
        .find(|operation| operation.command() == command)
        .unwrap_or_else(|| panic!("the monitor declares no '{command}'"))
}

fn run(monitor: &Monitor, command: &str, input: &Value) -> Result<Reply, ManagementError> {
    let operation = operation(monitor, command);
    let input: Map<String, Value> = input.as_object().expect("input is an object").clone();
    monitor.manage(&Manage {
        operation: operation.id,
        input: &input,
        if_match: None,
        origins: &Origins::default(),
    })
}

fn rows(reply: Result<Reply, ManagementError>) -> Vec<Map<String, Value>> {
    match reply {
        Ok(Reply::List(records)) => records
            .into_iter()
            .map(|record| {
                assert_eq!(record.version, None, "the monitor's items have no version");
                record.fields
            })
            .collect(),
        other => panic!("a list: {other:?}"),
    }
}

fn activity(monitor: &Monitor, input: &Value) -> Vec<Map<String, Value>> {
    rows(run(
        monitor,
        "azure-double monitor activity-log list",
        input,
    ))
}

fn sequences(rows: &[Map<String, Value>]) -> Vec<u64> {
    rows.iter()
        .map(|row| {
            row.get("sequence")
                .and_then(Value::as_u64)
                .or_else(|| {
                    row.get("properties")?
                        .get("requestSequence")?
                        .as_str()?
                        .parse()
                        .ok()
                })
                .expect("a row names its sequence")
        })
        .collect()
}

fn refused(reply: Result<Reply, ManagementError>) -> ManagementError {
    match reply {
        Err(error) => error,
        Ok(reply) => panic!("the call should be refused: {reply:?}"),
    }
}

#[test]
fn the_monitor_declares_one_read_only_command() {
    let monitor = Watched::new();

    let mut commands: Vec<(String, String, String)> = monitor
        .management()
        .iter()
        .map(|operation| {
            assert!(!operation.changes_state(), "{}", operation.command());
            (
                operation.command(),
                operation.method.to_string(),
                operation.path.to_owned(),
            )
        })
        .collect();
    commands.sort();

    assert_eq!(
        commands,
        [(
            "azure-double monitor activity-log list".to_owned(),
            "GET".to_owned(),
            "/monitor/activity-log".to_owned()
        )],
        "the request list is `azure-double request list`, so the monitor declares no second one"
    );
}

#[test]
fn an_empty_monitor_lists_nothing() {
    let monitor = Watched::new();

    assert_eq!(
        activity(&monitor, &json!({})),
        Vec::<Map<String, Value>>::new()
    );
}

#[test]
fn the_activity_log_lists_the_writes_as_events_the_rust_api_returns() {
    let monitor = observed();

    let events = activity(&monitor, &json!({}));

    assert_eq!(sequences(&events), vec![1, 5]);
    let from_api: Vec<Value> = monitor
        .activity_log(&ActivityFilter::default(), Page::default())
        .events;
    assert_eq!(
        events
            .iter()
            .cloned()
            .map(Value::Object)
            .collect::<Vec<_>>(),
        from_api
    );
    assert_eq!(events[0]["status"]["value"], "Succeeded");
    assert_eq!(
        events[0]["operationName"]["value"],
        "Microsoft.Resources/subscriptions/resourceGroups/write"
    );
    assert_eq!(
        events[0]["correlationId"],
        "11111111-1111-4111-8111-111111111111"
    );
    assert_eq!(events[1]["status"]["value"], "Failed");
    assert_eq!(events[1]["level"], "Error");
    assert_eq!(events[1]["resourceGroupName"], "rg1");
}

#[test]
fn each_activity_log_input_narrows_the_events() {
    let monitor = Watched::new();
    let other = "/subscriptions/00000000-0000-0000-0000-000000000002/resourceGroups/rg2/providers/Microsoft.Storage/storageAccounts/b";
    let first = format!("{GROUP}/providers/Microsoft.Storage/storageAccounts/a");
    observe(
        &monitor,
        Host::ResourceManager,
        "PUT",
        &first,
        status(200),
        0,
        None,
    );
    observe(
        &monitor,
        Host::ResourceManager,
        "PUT",
        other,
        status(200),
        10,
        None,
    );
    observe(
        &monitor,
        Host::ResourceManager,
        "GET",
        &first,
        status(200),
        15,
        None,
    );
    observe(
        &monitor,
        Host::ResourceManager,
        "DELETE",
        &first,
        status(200),
        20,
        None,
    );
    let events = |input: Value| sequences(&activity(&monitor, &input));

    assert_eq!(events(json!({})), vec![1, 2, 4]);
    assert_eq!(
        events(json!({ "subscriptionId": SUBSCRIPTION })),
        vec![1, 4]
    );
    assert_eq!(
        events(json!({ "subscriptionId": "00000000-0000-0000-0000-000000000002" })),
        vec![2]
    );
    assert_eq!(events(json!({ "resourceGroupName": "RG1" })), vec![1, 4]);
    assert_eq!(events(json!({ "resourceGroupName": "rg2" })), vec![2]);
    assert_eq!(
        events(json!({ "since": "2030-01-02T03:04:15Z" })),
        vec![2, 4]
    );
    assert_eq!(
        events(json!({ "until": "2030-01-02T03:04:15Z" })),
        vec![1, 2]
    );
    assert_eq!(events(json!({ "after": 1, "limit": 1 })), vec![2]);
    assert_eq!(events(json!({ "after": 2 })), vec![4]);
    assert_eq!(
        events(json!({ "subscriptionId": SUBSCRIPTION, "resourceGroupName": "rg2" })),
        Vec::<u64>::new()
    );
}

#[test]
fn an_activity_log_input_the_monitor_cannot_read_is_refused_and_names_the_input() {
    let monitor = observed();
    let cases = [
        ("since", json!({ "since": "yesterday" })),
        ("until", json!({ "until": "soon" })),
        ("after", json!({ "after": -1 })),
        ("limit", json!({ "limit": 0 })),
    ];

    for (named, input) in cases {
        let error = refused(run(
            &monitor,
            "azure-double monitor activity-log list",
            &input,
        ));
        assert_eq!(error.status, StatusCode::BAD_REQUEST, "{input}");
        assert_eq!(error.code, "InvalidInput", "{input}");
        assert!(error.message.contains(named), "{input}: {}", error.message);
    }
}

/// The service clock of a Linux host reads to the nanosecond, and the monitor prints a time to
/// 100 nanoseconds. A time the monitor printed must still select the request it belongs to, both
/// as the start and as the end of a range.
#[test]
fn a_time_the_monitor_printed_selects_the_request_it_belongs_to() {
    let monitor = Watched::new();
    let path = format!("{GROUP}/providers/Microsoft.Storage/storageAccounts/a");
    for (method, seconds) in [("GET", 0), ("PUT", 10)] {
        let method = Method::from_bytes(method.as_bytes()).expect("a valid method");
        monitor.observe(&Exchange {
            at: UNIX_EPOCH + Duration::new(1_893_553_445 + seconds, 123_456_789),
            host: Host::ResourceManager,
            method: &method,
            path: &path,
            outcome: status(200),
            correlation_id: None,
        });
    }

    let events = activity(&monitor, &json!({}));
    assert_eq!(events[0]["eventTimestamp"], "2030-01-02T03:04:15.1234567Z");
    let time = events[0]["eventTimestamp"].clone();
    assert_eq!(
        sequences(&activity(
            &monitor,
            &json!({ "since": time, "until": time })
        )),
        vec![2]
    );
}

#[test]
fn a_time_outside_years_1601_to_9999_is_refused_and_one_inside_them_is_compared() {
    let monitor = observed();
    let all = vec![1, 5];
    let none = Vec::<u64>::new();

    for (input, expected) in [
        (json!({ "since": "1601-01-01T00:00:00Z" }), all.clone()),
        (json!({ "since": "9999-12-31T23:59:59Z" }), none.clone()),
        (json!({ "until": "1601-01-01T00:00:00Z" }), none),
        (json!({ "until": "9999-12-31T23:59:59Z" }), all),
    ] {
        assert_eq!(sequences(&activity(&monitor, &input)), expected, "{input}");
    }
    for (named, input) in [
        ("since", json!({ "since": "0001-01-01T00:00:00Z" })),
        ("since", json!({ "since": "1600-12-31T23:59:59Z" })),
        ("until", json!({ "until": "0001-01-01T00:00:00Z" })),
        ("until", json!({ "until": "9999-12-31T23:59:59-05:00" })),
    ] {
        let error = refused(run(
            &monitor,
            "azure-double monitor activity-log list",
            &input,
        ));
        assert_eq!(error.code, "InvalidInput", "{input}");
        assert!(error.message.contains(named), "{input}: {}", error.message);
    }
}

#[test]
fn the_command_lists_no_event_for_a_write_no_provider_answered_or_one_the_recorder_dropped() {
    let monitor = Watched::new();
    let put = Method::PUT;
    let path = format!("{GROUP}/providers/Microsoft.Storage/storageAccounts/a");
    for by in ["route:storage", "unrouted", "route:storage"] {
        monitor.observe_answered(
            &Exchange {
                at: at(0),
                host: Host::ResourceManager,
                method: &put,
                path: &path,
                outcome: status(200),
                correlation_id: None,
            },
            by,
            Duration::from_millis(1),
        );
    }
    assert_eq!(sequences(&activity(&monitor, &json!({}))), vec![1, 3]);

    // A read wraps into the first request's slot. It isn't an Activity Log event either.
    for _ in 0..998 {
        observe(
            &monitor,
            Host::ResourceManager,
            "GET",
            &path,
            status(200),
            0,
            None,
        );
    }
    monitor.forget_before(2);

    assert_eq!(sequences(&activity(&monitor, &json!({}))), vec![3]);
}

#[test]
fn a_reply_carries_the_fields_its_operation_declares() {
    let monitor = observed();
    let mut replies = Vec::new();
    let command = "azure-double monitor activity-log list";
    let operation = operation(&monitor, command);
    for row in rows(run(&monitor, command, &json!({}))) {
        replies.push((operation.clone(), row));
    }
    assert_eq!(replies.len(), 2);

    for (operation, row) in replies {
        let (Output::List(fields) | Output::Item(fields)) = operation.output else {
            panic!("{} returns nothing", operation.command());
        };
        for key in row.keys() {
            assert!(
                fields.iter().any(|field| field.name == key),
                "{} returns '{key}', which it doesn't declare",
                operation.command()
            );
        }
        for field in fields.iter().filter(|field| field.required) {
            assert!(
                row.contains_key(field.name),
                "{} leaves out the required '{}': {row:?}",
                operation.command(),
                field.name
            );
        }
        for field in fields {
            if let Some(value) = row.get(field.name) {
                assert!(
                    field.kind.accepts(value),
                    "{} '{}' is {value}, not a {}",
                    operation.command(),
                    field.name,
                    field.kind.name()
                );
            }
        }
    }
}
