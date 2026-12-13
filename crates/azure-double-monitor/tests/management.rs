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

fn list(monitor: &Monitor, input: &Value) -> Vec<Map<String, Value>> {
    rows(run(monitor, "azure-double monitor list", input))
}

fn activity(monitor: &Monitor, input: &Value) -> Vec<Map<String, Value>> {
    rows(run(
        monitor,
        "azure-double monitor activity-log list",
        input,
    ))
}

fn show(monitor: &Monitor, sequence: &str) -> Result<Reply, ManagementError> {
    run(
        monitor,
        "azure-double monitor show",
        &json!({ "sequence": sequence }),
    )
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

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("an object: {other}"),
    }
}

#[test]
fn the_monitor_declares_three_read_only_commands() {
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
        [
            (
                "azure-double monitor activity-log list",
                "GET",
                "/monitor/activity-log"
            ),
            ("azure-double monitor list", "GET", "/monitor/requests"),
            (
                "azure-double monitor show",
                "GET",
                "/monitor/requests/{sequence}"
            ),
        ]
        .map(|(command, method, path)| (
            command.to_owned(),
            method.to_owned(),
            path.to_owned()
        ))
    );
    assert_eq!(
        operation(&monitor, "azure-double monitor show").capture("/monitor/requests/7"),
        Some(vec![("sequence", "7")])
    );
}

#[test]
fn listing_shows_each_request_oldest_first_with_what_the_monitor_kept() {
    let monitor = observed();

    assert_eq!(
        list(&monitor, &json!({})),
        [
            json!({
                "sequence": 1,
                "time": "2030-01-02T03:04:05.0000000Z",
                "host": "resourceManager",
                "method": "PUT",
                "path": GROUP,
                "outcome": "status",
                "status": 201,
                "correlationId": "11111111-1111-4111-8111-111111111111",
            }),
            json!({
                "sequence": 2,
                "time": "2030-01-02T03:04:15.0000000Z",
                "host": "keyVault",
                "method": "GET",
                "path": "/secrets/db",
                "outcome": "status",
                "status": 404,
            }),
            json!({
                "sequence": 3,
                "time": "2030-01-02T03:04:25.0000000Z",
                "host": "portal",
                "method": "GET",
                "path": "/api/status",
                "outcome": "aborted",
            }),
            json!({
                "sequence": 4,
                "time": "2030-01-02T03:04:35.0000000Z",
                "host": "resourceManager",
                "method": "GET",
                "path": "/subscriptions",
                "outcome": "status",
                "status": 200,
            }),
            json!({
                "sequence": 5,
                "time": "2030-01-02T03:04:45.0000000Z",
                "host": "resourceManager",
                "method": "DELETE",
                "path": GROUP,
                "outcome": "status",
                "status": 500,
            }),
        ]
        .map(object)
    );
}

#[test]
fn an_empty_monitor_lists_nothing() {
    let monitor = Watched::new();

    assert_eq!(list(&monitor, &json!({})), Vec::<Map<String, Value>>::new());
    assert_eq!(
        activity(&monitor, &json!({})),
        Vec::<Map<String, Value>>::new()
    );
}

#[test]
fn each_input_narrows_the_listing_and_together_they_narrow_it_to_what_every_one_allows() {
    let monitor = observed();
    let group_prefix = GROUP.to_uppercase();
    let cases = [
        (json!({}), vec![1, 2, 3, 4, 5]),
        (json!({ "listener": "resourceManager" }), vec![1, 4, 5]),
        (json!({ "listener": "KEYVAULT" }), vec![2]),
        (json!({ "statusClass": "2xx" }), vec![1, 4]),
        (json!({ "statusClass": "4xx" }), vec![2]),
        (json!({ "statusClass": "5xx" }), vec![5]),
        (json!({ "statusClass": "aborted" }), vec![3]),
        (json!({ "statusClass": "ABORTED" }), vec![3]),
        (json!({ "statusClass": "3xx" }), vec![]),
        (json!({ "method": "GET" }), vec![2, 3, 4]),
        (json!({ "method": "delete" }), vec![5]),
        (json!({ "pathPrefix": group_prefix }), vec![1, 5]),
        (json!({ "pathPrefix": "/api/" }), vec![3]),
        (json!({ "pathPrefix": "/nowhere" }), vec![]),
        (json!({ "since": "2030-01-02T03:04:25Z" }), vec![3, 4, 5]),
        (json!({ "until": "2030-01-02T03:04:25Z" }), vec![1, 2, 3]),
        (
            json!({ "since": "2030-01-02T03:04:15Z", "until": "2030-01-02T03:04:35Z" }),
            vec![2, 3, 4],
        ),
        (
            json!({ "since": "2030-01-02T05:04:25+02:00" }),
            vec![3, 4, 5],
        ),
        (
            json!({ "since": "2030-01-02T03:04:25.0000001Z" }),
            vec![4, 5],
        ),
        (
            json!({
                "listener": "resourceManager",
                "statusClass": "5xx",
                "method": "DELETE",
                "pathPrefix": "/subscriptions/",
                "since": "2030-01-02T03:04:45Z",
            }),
            vec![5],
        ),
        (
            json!({ "listener": "resourceManager", "statusClass": "aborted" }),
            vec![],
        ),
    ];

    for (input, expected) in cases {
        assert_eq!(sequences(&list(&monitor, &input)), expected, "{input}");
    }
}

#[test]
fn a_page_starts_after_a_sequence_and_holds_at_most_a_limit() {
    let monitor = observed();
    let page = |input: Value| sequences(&list(&monitor, &input));

    assert_eq!(page(json!({ "limit": 2 })), vec![1, 2]);
    assert_eq!(page(json!({ "after": 2, "limit": 2 })), vec![3, 4]);
    assert_eq!(page(json!({ "after": 4, "limit": 2 })), vec![5]);
    assert_eq!(page(json!({ "after": 5 })), Vec::<u64>::new());
    assert_eq!(page(json!({ "after": 0 })), vec![1, 2, 3, 4, 5]);
    assert_eq!(
        page(json!({ "statusClass": "2xx", "after": 1, "limit": 1 })),
        vec![4]
    );
}

#[test]
fn a_listing_without_a_limit_holds_a_page_of_a_thousand() {
    let monitor = Watched::new();
    for _ in 0..1_005 {
        observe(
            &monitor,
            Host::Portal,
            "GET",
            "/api/status",
            status(200),
            0,
            None,
        );
    }

    let first = sequences(&list(&monitor, &json!({})));
    assert_eq!(
        (first.first(), first.last(), first.len()),
        (Some(&1), Some(&1_000), 1_000)
    );
    let rest = sequences(&list(&monitor, &json!({ "after": 1_000 })));
    assert_eq!(rest, vec![1_001, 1_002, 1_003, 1_004, 1_005]);
}

#[test]
fn an_input_the_monitor_cannot_read_is_refused_and_names_the_input() {
    let monitor = observed();
    let cases = [
        ("listener", json!({ "listener": "nowhere" })),
        ("resourceManager", json!({ "listener": "nowhere" })),
        ("statusClass", json!({ "statusClass": "6xx" })),
        ("aborted", json!({ "statusClass": "6xx" })),
        ("method", json!({ "method": "NOT A METHOD" })),
        ("since", json!({ "since": "yesterday" })),
        ("since", json!({ "since": "2030-01-02" })),
        ("until", json!({ "until": "2030-01-02T03:04:25" })),
        ("until", json!({ "until": "" })),
        ("after", json!({ "after": -1 })),
        ("limit", json!({ "limit": 0 })),
        ("limit", json!({ "limit": -5 })),
    ];

    for (named, input) in cases {
        let error = refused(run(&monitor, "azure-double monitor list", &input));
        assert_eq!(error.status, StatusCode::BAD_REQUEST, "{input}");
        assert_eq!(error.code, "InvalidInput", "{input}");
        assert!(error.message.contains(named), "{input}: {}", error.message);
    }
}

#[test]
fn show_returns_one_request_by_its_sequence() {
    let monitor = observed();

    for (sequence, listed) in (1..=5).zip(list(&monitor, &json!({}))) {
        match show(&monitor, &sequence.to_string()) {
            Ok(Reply::Item(record)) => {
                assert_eq!(record.fields, listed);
                assert_eq!(record.version, None);
            }
            other => panic!("one item: {other:?}"),
        }
    }
}

#[test]
fn show_refuses_a_request_the_monitor_does_not_have_and_a_sequence_that_is_not_one() {
    let monitor = Watched::new();
    for _ in 0..3 {
        observe(
            &monitor,
            Host::Portal,
            "GET",
            "/api/status",
            status(200),
            0,
            None,
        );
    }
    // The recorder drops its oldest request to keep its size.
    monitor.forget_before(2);

    for missing in ["1", "4", "0", "18446744073709551615"] {
        let error = refused(show(&monitor, missing));
        assert_eq!(error.status, StatusCode::NOT_FOUND, "{missing}");
        assert_eq!(error.code, "NotFound", "{missing}");
        assert!(error.message.contains(missing), "{}", error.message);
    }
    for kept in ["2", "3"] {
        assert!(matches!(show(&monitor, kept), Ok(Reply::Item(_))), "{kept}");
    }
    for unreadable in ["abc", "-1", "+2", "1.5", "", "99999999999999999999", " 2"] {
        let error = refused(show(&monitor, unreadable));
        assert_eq!(error.status, StatusCode::BAD_REQUEST, "{unreadable:?}");
        assert_eq!(error.code, "InvalidInput", "{unreadable:?}");
        assert!(error.message.contains("sequence"), "{}", error.message);
    }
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

    let printed = list(&monitor, &json!({}));
    assert_eq!(printed[0]["time"], "2030-01-02T03:04:05.1234567Z");
    let time = printed[0]["time"].clone();
    assert_eq!(
        sequences(&list(&monitor, &json!({ "since": time, "until": time }))),
        vec![1]
    );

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
    let all = vec![1, 2, 3, 4, 5];
    let none = Vec::<u64>::new();

    for (input, expected) in [
        (json!({ "since": "1601-01-01T00:00:00Z" }), all.clone()),
        (json!({ "since": "9999-12-31T23:59:59Z" }), none.clone()),
        (json!({ "until": "1601-01-01T00:00:00Z" }), none),
        (json!({ "until": "9999-12-31T23:59:59Z" }), all),
    ] {
        assert_eq!(sequences(&list(&monitor, &input)), expected, "{input}");
    }
    for (named, input) in [
        ("since", json!({ "since": "0001-01-01T00:00:00Z" })),
        ("since", json!({ "since": "1600-12-31T23:59:59Z" })),
        ("until", json!({ "until": "0001-01-01T00:00:00Z" })),
        ("until", json!({ "until": "9999-12-31T23:59:59-05:00" })),
    ] {
        let error = refused(run(&monitor, "azure-double monitor list", &input));
        assert_eq!(error.code, "InvalidInput", "{input}");
        assert!(error.message.contains(named), "{input}: {}", error.message);
    }
}

#[test]
fn a_list_row_shows_what_answered_the_request_and_how_long_it_took_but_not_for_an_aborted_one() {
    let monitor = Watched::new();
    let get = Method::GET;
    let exchange = |outcome| Exchange {
        host: Host::Graph,
        method: &get,
        path: "/v1.0/users",
        outcome,
        at: at(0),
        correlation_id: None,
    };
    monitor.observe_answered(
        &exchange(status(401)),
        "route:graph-users",
        Duration::from_millis(7),
    );
    monitor.observe(&exchange(Outcome::Aborted));

    let rows = list(&monitor, &json!({}));

    assert_eq!(rows[0]["answeredBy"], "route:graph-users");
    assert_eq!(rows[0]["durationMs"], 7);
    assert!(!rows[1].contains_key("answeredBy"), "{:?}", rows[1]);
    assert!(!rows[1].contains_key("durationMs"), "{:?}", rows[1]);
    assert_eq!(rows[1]["outcome"], "aborted");
}

#[test]
fn a_reply_carries_the_fields_its_operation_declares() {
    let monitor = observed();
    let mut replies = Vec::new();
    for command in [
        "azure-double monitor list",
        "azure-double monitor activity-log list",
    ] {
        let operation = operation(&monitor, command);
        for row in rows(run(&monitor, command, &json!({}))) {
            replies.push((operation.clone(), row));
        }
    }
    let shown = show(&monitor, "3").expect("request 3 is kept");
    let Reply::Item(record) = shown else {
        panic!("one item: {shown:?}");
    };
    replies.push((
        operation(&monitor, "azure-double monitor show"),
        record.fields,
    ));
    assert_eq!(replies.len(), 5 + 2 + 1);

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
