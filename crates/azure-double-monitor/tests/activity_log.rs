//! The Activity Log is a projection of the Resource Manager writes a capture holds. These tests
//! fill a capture directly, as the server's recorder does, and read the events back.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwap;
use azure_double_monitor::{ActivityFilter, Capture, Entry, Filter, Monitor, Outcome, Page};
use azure_double_provider::Host;
use azure_double_provider::http::{Method, StatusCode};
use serde_json::{Value, json};

#[path = "support/watched.rs"]
mod watched;

use watched::{Exchange, Watched};

const SUBSCRIPTION: &str = "00000000-0000-0000-0000-000000000001";
const GROUP: &str = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1";
const ACCOUNT: &str = "/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1/providers/Microsoft.Storage/storageAccounts/acct1";

/// 2030-01-02T03:04:05.123456789Z.
fn stopped() -> SystemTime {
    at(1_893_553_445, 123_456_789)
}

fn at(seconds: u64, nanos: u32) -> SystemTime {
    UNIX_EPOCH + Duration::new(seconds, nanos)
}

fn status(code: u16) -> Outcome {
    Outcome::Status(StatusCode::from_u16(code).expect("a valid status code"))
}

/// A request that ended, as a server reports it to the monitor.
#[derive(Debug, Clone, Copy)]
struct Sent<'a> {
    host: Host,
    method: &'a str,
    path: &'a str,
    outcome: Outcome,
    at: SystemTime,
    correlation_id: Option<&'a str>,
}

impl<'a> Sent<'a> {
    /// A request to Resource Manager that ended with `code` at the stopped test time.
    fn arm(method: &'a str, path: &'a str, code: u16) -> Self {
        Self {
            host: Host::ResourceManager,
            method,
            path,
            outcome: status(code),
            at: stopped(),
            correlation_id: None,
        }
    }

    fn on(self, host: Host) -> Self {
        Self { host, ..self }
    }

    fn at(self, at: SystemTime) -> Self {
        Self { at, ..self }
    }

    fn aborted(self) -> Self {
        Self {
            outcome: Outcome::Aborted,
            ..self
        }
    }

    fn correlated(self, id: &'a str) -> Self {
        Self {
            correlation_id: Some(id),
            ..self
        }
    }

    fn observe_by(self, monitor: &Watched) {
        let method = Method::from_bytes(self.method.as_bytes()).expect("a valid method");
        monitor.observe(&Exchange {
            at: self.at,
            host: self.host,
            method: &method,
            path: self.path,
            outcome: self.outcome,
            correlation_id: self.correlation_id,
        });
    }
}

fn events_with(monitor: &Watched, filter: &ActivityFilter, page: Page) -> Vec<Value> {
    monitor.activity_log(filter, page).events
}

fn events(monitor: &Watched) -> Vec<Value> {
    events_with(monitor, &ActivityFilter::default(), Page::default())
}

/// The request sequences the events came from, in order.
fn sequences(events: &[Value]) -> Vec<u64> {
    events
        .iter()
        .map(|event| {
            event["properties"]["requestSequence"]
                .as_str()
                .and_then(|text| text.parse().ok())
                .expect("an event names its request sequence")
        })
        .collect()
}

fn localizable(value: &str) -> Value {
    json!({ "value": value, "localizedValue": value })
}

#[test]
fn a_resource_write_becomes_an_event_in_the_published_shape() {
    let monitor = Watched::new();

    Sent::arm("PUT", ACCOUNT, 201).observe_by(&monitor);

    let event_data_id = "00000000-0000-4000-8000-000000000001";
    let correlation_id = "00000000-0000-4000-a000-000000000001";
    assert_eq!(
        events(&monitor),
        vec![json!({
            "id": format!("{ACCOUNT}/events/{event_data_id}/ticks/640291502451234567"),
            "eventDataId": event_data_id,
            "correlationId": correlation_id,
            "operationId": correlation_id,
            "eventName": { "value": "EndRequest", "localizedValue": "End request" },
            "category": localizable("Administrative"),
            "level": "Informational",
            "status": localizable("Succeeded"),
            "subStatus": { "value": "Created", "localizedValue": "Created (HTTP Status Code: 201)" },
            "operationName": localizable("Microsoft.Storage/storageAccounts/write"),
            "resourceProviderName": localizable("Microsoft.Storage"),
            "resourceType": localizable("Microsoft.Storage/storageAccounts"),
            "resourceId": ACCOUNT,
            "resourceGroupName": "rg1",
            "subscriptionId": SUBSCRIPTION,
            "httpRequest": { "method": "PUT" },
            "properties": { "statusCode": "Created", "requestSequence": "1" },
            "eventTimestamp": "2030-01-02T03:04:05.1234567Z",
            "submissionTimestamp": "2030-01-02T03:04:05.1234567Z",
        })]
    );
}

#[test]
fn the_correlation_id_a_response_carried_names_the_event_and_its_operation() {
    let monitor = Watched::new();
    let carried = "9b2d6c52-0000-4000-8000-000000000042";

    Sent::arm("PUT", ACCOUNT, 200)
        .correlated(carried)
        .observe_by(&monitor);

    let events = events(&monitor);
    assert_eq!(events[0]["correlationId"], carried);
    assert_eq!(events[0]["operationId"], carried);
    assert_eq!(
        events[0]["eventDataId"],
        "00000000-0000-4000-8000-000000000001"
    );
}

/// What a Resource Manager write projects to.
struct Shape<'a> {
    method: &'a str,
    path: &'a str,
    operation: &'a str,
    provider: &'a str,
    resource_type: &'a str,
    resource_id: &'a str,
    group: Option<&'a str>,
}

#[test]
fn each_write_shape_names_its_operation_provider_type_and_scope() {
    let subscription = SUBSCRIPTION;
    let vm = format!(
        "/subscriptions/{subscription}/resourceGroups/rg1/providers/Microsoft.Compute/virtualMachines/vm1"
    );
    let lock = format!("{vm}/providers/Microsoft.Authorization/locks/lock1");
    let policy = format!(
        "/subscriptions/{subscription}/providers/Microsoft.Authorization/policyAssignments/pa1"
    );
    let container = format!("{ACCOUNT}/blobServices/default/containers/c1");
    let shouting = format!(
        "/SUBSCRIPTIONS/{subscription}/RESOURCEGROUPS/Rg1/PROVIDERS/Microsoft.Storage/storageAccounts/acct1"
    );
    let named_like_resource_manager = format!(
        "/subscriptions/{subscription}/resourceGroups/Rg1/providers/Microsoft.Storage/storageAccounts/acct1"
    );
    let group_type = "Microsoft.Resources/subscriptions/resourceGroups";
    let cases = [
        Shape {
            method: "PUT",
            path: GROUP,
            operation: "Microsoft.Resources/subscriptions/resourceGroups/write",
            provider: "Microsoft.Resources",
            resource_type: group_type,
            resource_id: GROUP,
            group: Some("rg1"),
        },
        Shape {
            method: "DELETE",
            path: GROUP,
            operation: "Microsoft.Resources/subscriptions/resourceGroups/delete",
            provider: "Microsoft.Resources",
            resource_type: group_type,
            resource_id: GROUP,
            group: Some("rg1"),
        },
        Shape {
            method: "PATCH",
            path: ACCOUNT,
            operation: "Microsoft.Storage/storageAccounts/write",
            provider: "Microsoft.Storage",
            resource_type: "Microsoft.Storage/storageAccounts",
            resource_id: ACCOUNT,
            group: Some("rg1"),
        },
        Shape {
            method: "DELETE",
            path: &container,
            operation: "Microsoft.Storage/storageAccounts/blobServices/containers/delete",
            provider: "Microsoft.Storage",
            resource_type: "Microsoft.Storage/storageAccounts/blobServices/containers",
            resource_id: &container,
            group: Some("rg1"),
        },
        Shape {
            method: "PUT",
            path: &lock,
            operation: "Microsoft.Authorization/locks/write",
            provider: "Microsoft.Authorization",
            resource_type: "Microsoft.Authorization/locks",
            resource_id: &lock,
            group: Some("rg1"),
        },
        Shape {
            method: "PUT",
            path: &policy,
            operation: "Microsoft.Authorization/policyAssignments/write",
            provider: "Microsoft.Authorization",
            resource_type: "Microsoft.Authorization/policyAssignments",
            resource_id: &policy,
            group: None,
        },
        Shape {
            method: "PUT",
            path: &shouting,
            operation: "Microsoft.Storage/storageAccounts/write",
            provider: "Microsoft.Storage",
            resource_type: "Microsoft.Storage/storageAccounts",
            resource_id: &named_like_resource_manager,
            group: Some("Rg1"),
        },
    ];

    for shape in &cases {
        assert_projects_as(shape);
    }
}

/// A role assignment at subscription scope and at resource group scope is an event whose resource
/// type is the role assignment, in the scope the path names.
#[test]
fn a_role_assignment_write_is_an_event_in_its_scope() {
    let subscription_role = format!(
        "/subscriptions/{SUBSCRIPTION}/providers/Microsoft.Authorization/roleAssignments/ra1"
    );
    let group_role = format!(
        "/subscriptions/{SUBSCRIPTION}/resourceGroups/rg1/providers/Microsoft.Authorization/roleAssignments/ra2"
    );
    let role_type = "Microsoft.Authorization/roleAssignments";
    for shape in [
        Shape {
            method: "PUT",
            path: &subscription_role,
            operation: "Microsoft.Authorization/roleAssignments/write",
            provider: "Microsoft.Authorization",
            resource_type: role_type,
            resource_id: &subscription_role,
            group: None,
        },
        Shape {
            method: "DELETE",
            path: &group_role,
            operation: "Microsoft.Authorization/roleAssignments/delete",
            provider: "Microsoft.Authorization",
            resource_type: role_type,
            resource_id: &group_role,
            group: Some("rg1"),
        },
    ] {
        assert_projects_as(&shape);
    }
}

/// Sends the write `shape` describes to a new monitor and checks the one event it becomes.
fn assert_projects_as(shape: &Shape<'_>) {
    let monitor = Watched::new();
    Sent::arm(shape.method, shape.path, 200).observe_by(&monitor);

    let events = events(&monitor);
    let which = format!("{} {}", shape.method, shape.path);
    assert_eq!(events.len(), 1, "{which}");
    let event = &events[0];
    assert_eq!(
        event["operationName"],
        localizable(shape.operation),
        "{which}"
    );
    assert_eq!(
        event["resourceProviderName"],
        localizable(shape.provider),
        "{which}"
    );
    assert_eq!(
        event["resourceType"],
        localizable(shape.resource_type),
        "{which}"
    );
    assert_eq!(event["resourceId"], shape.resource_id, "{which}");
    assert_eq!(event["subscriptionId"], SUBSCRIPTION, "{which}");
    match shape.group {
        Some(group) => assert_eq!(event["resourceGroupName"], group, "{which}"),
        None => assert!(event.get("resourceGroupName").is_none(), "{which}"),
    }
}

#[test]
fn only_a_resource_manager_write_that_ended_in_a_status_becomes_an_event() {
    let monitor = Watched::new();
    let list_keys = format!("{ACCOUNT}/listKeys");
    let bare_subscription = format!("/subscriptions/{SUBSCRIPTION}");
    let no_type = format!("{GROUP}/providers/Microsoft.Storage");
    let no_name = format!("{GROUP}/providers/Microsoft.Storage/storageAccounts");
    let not_written = [
        Sent::arm("GET", ACCOUNT, 200),
        Sent::arm("HEAD", ACCOUNT, 200),
        Sent::arm("POST", &list_keys, 200),
        Sent::arm("PUT", &bare_subscription, 200),
        Sent::arm("PUT", &no_type, 200),
        Sent::arm("PUT", &no_name, 200),
        Sent::arm("PUT", "/healthz", 200),
        Sent::arm(
            "PUT",
            "/providers/Microsoft.Management/managementGroups/mg",
            200,
        ),
        Sent::arm("PUT", ACCOUNT, 200).on(Host::KeyVault),
        Sent::arm("PUT", ACCOUNT, 200).on(Host::Graph),
        Sent::arm("PUT", ACCOUNT, 200).aborted(),
    ];

    for sent in not_written {
        sent.observe_by(&monitor);
    }
    Sent::arm("PUT", ACCOUNT, 200).observe_by(&monitor);

    let events = events(&monitor);
    assert_eq!(events.len(), 1);
    assert_eq!(sequences(&events), vec![not_written.len() as u64 + 1]);
    // The request view is a separate API and still lists every request.
    let listed = monitor.list(&Filter::default(), Page::default());
    assert_eq!(listed.entries.len(), not_written.len() + 1);
}

#[test]
fn a_write_that_did_not_succeed_is_a_failed_event_with_its_status() {
    // (status, event status, level, sub-status, localized sub-status)
    let cases = [
        (
            200,
            "Succeeded",
            "Informational",
            "OK",
            "OK (HTTP Status Code: 200)",
        ),
        (
            204,
            "Succeeded",
            "Informational",
            "NoContent",
            "No Content (HTTP Status Code: 204)",
        ),
        (
            404,
            "Failed",
            "Error",
            "NotFound",
            "Not Found (HTTP Status Code: 404)",
        ),
        (
            409,
            "Failed",
            "Error",
            "Conflict",
            "Conflict (HTTP Status Code: 409)",
        ),
        (
            429,
            "Failed",
            "Error",
            "TooManyRequests",
            "Too Many Requests (HTTP Status Code: 429)",
        ),
        (
            500,
            "Failed",
            "Error",
            "InternalServerError",
            "Internal Server Error (HTTP Status Code: 500)",
        ),
        (599, "Failed", "Error", "599", "HTTP Status Code: 599"),
    ];

    for (code, outcome, level, sub_status, localized) in cases {
        let monitor = Watched::new();
        Sent::arm("PUT", ACCOUNT, code).observe_by(&monitor);

        let events = events(&monitor);
        let event = &events[0];
        assert_eq!(event["status"], localizable(outcome), "status {code}");
        assert_eq!(event["level"], level, "status {code}");
        assert_eq!(
            event["subStatus"],
            json!({ "value": sub_status, "localizedValue": localized }),
            "status {code}"
        );
        assert_eq!(
            event["properties"]["statusCode"], sub_status,
            "status {code}"
        );
    }
}

#[test]
fn an_accepted_write_stays_in_the_request_log_without_a_terminal_event() {
    let monitor = Watched::new();
    Sent::arm("PUT", ACCOUNT, 200).observe_by(&monitor);
    Sent::arm("PATCH", ACCOUNT, 202).observe_by(&monitor);
    Sent::arm("DELETE", ACCOUNT, 204).observe_by(&monitor);

    assert_eq!(
        monitor.get(2).expect("the accepted request").status(),
        Some(StatusCode::ACCEPTED)
    );
    let page = |after| {
        let listing = monitor.activity_log(&ActivityFilter::default(), Page { after, limit: 1 });
        (sequences(&listing.events), listing.next)
    };
    assert_eq!(page(0), (vec![1], Some(1)));
    assert_eq!(page(1), (vec![3], None));
}

#[test]
fn event_times_are_the_service_time_to_a_tenth_of_a_microsecond() {
    // (service time, timestamp, ticks since 0001-01-01)
    let cases = [
        (
            UNIX_EPOCH,
            "1970-01-01T00:00:00.0000000Z",
            "621355968000000000",
        ),
        (
            UNIX_EPOCH - Duration::from_secs(1),
            "1969-12-31T23:59:59.0000000Z",
            "621355967990000000",
        ),
        (
            at(1_709_251_199, 999_999_999),
            "2024-02-29T23:59:59.9999999Z",
            "638448479999999999",
        ),
        (
            stopped(),
            "2030-01-02T03:04:05.1234567Z",
            "640291502451234567",
        ),
    ];

    for (time, timestamp, ticks) in cases {
        let monitor = Watched::new();
        Sent::arm("PUT", ACCOUNT, 200).at(time).observe_by(&monitor);

        let events = events(&monitor);
        assert_eq!(events[0]["eventTimestamp"], timestamp);
        assert_eq!(events[0]["submissionTimestamp"], timestamp);
        let id = events[0]["id"].as_str().expect("an event has an id");
        assert!(id.ends_with(&format!("/ticks/{ticks}")), "{id}");
    }
}

#[test]
fn a_filter_keeps_only_the_events_that_match_every_field_it_sets() {
    let monitor = Watched::new();
    let first =
        "/subscriptions/aaaa/resourceGroups/rg1/providers/Microsoft.Storage/storageAccounts/a";
    let second =
        "/subscriptions/aaaa/resourceGroups/rg2/providers/Microsoft.Storage/storageAccounts/b";
    let third =
        "/subscriptions/bbbb/resourceGroups/rg1/providers/Microsoft.Storage/storageAccounts/c";
    Sent::arm("PUT", first, 200)
        .at(at(100, 0))
        .observe_by(&monitor);
    Sent::arm("PUT", second, 200)
        .at(at(200, 0))
        .observe_by(&monitor);
    Sent::arm("PUT", third, 200)
        .at(at(300, 0))
        .observe_by(&monitor);

    let by = |filter: ActivityFilter| sequences(&events_with(&monitor, &filter, Page::default()));
    let subscription = |name: &str| ActivityFilter {
        subscription_id: Some(name.to_owned()),
        ..ActivityFilter::default()
    };

    assert_eq!(by(subscription("AAAA")), vec![1, 2]);
    assert_eq!(by(subscription("bbbb")), vec![3]);
    assert_eq!(by(subscription("cccc")), Vec::<u64>::new());
    assert_eq!(
        by(ActivityFilter {
            resource_group: Some("RG1".to_owned()),
            ..ActivityFilter::default()
        }),
        vec![1, 3]
    );
    assert_eq!(
        by(ActivityFilter {
            since: Some(at(200, 0)),
            until: Some(at(200, 0)),
            ..ActivityFilter::default()
        }),
        vec![2]
    );
    assert_eq!(
        by(ActivityFilter {
            subscription_id: Some("aaaa".to_owned()),
            resource_group: Some("rg1".to_owned()),
            // 100 ns is the finest step a `SystemTime` keeps on every platform.
            since: Some(at(100, 100)),
            ..ActivityFilter::default()
        }),
        Vec::<u64>::new()
    );
}

#[test]
fn pages_follow_the_request_sequence_across_reads_that_are_not_events() {
    let monitor = Watched::new();
    for _ in 0..3 {
        Sent::arm("PUT", ACCOUNT, 200).observe_by(&monitor);
        Sent::arm("GET", ACCOUNT, 200).observe_by(&monitor);
    }
    let page = |after, limit| {
        let listing = monitor.activity_log(&ActivityFilter::default(), Page { after, limit });
        (sequences(&listing.events), listing.next)
    };

    assert_eq!(page(0, 2), (vec![1, 3], Some(3)));
    assert_eq!(page(3, 2), (vec![5], None));
    assert_eq!(page(0, 3), (vec![1, 3, 5], None));
    assert_eq!(page(0, 0), (vec![1], Some(1)));
    assert_eq!(page(5, 10), (Vec::<u64>::new(), None));
}

#[test]
fn an_event_holds_nothing_a_client_sent_beyond_the_path_and_method() {
    let monitor = Watched::new();

    let signed = format!("{ACCOUNT}?sig=SECRET-QUERY-SIGNATURE");
    Sent::arm("PUT", &signed, 200).observe_by(&monitor);

    let events = events(&monitor);
    assert_eq!(events.len(), 1);
    let text = serde_json::to_string(&events).expect("events render");
    assert!(!text.contains("SECRET"), "{text}");
    for field in [
        "caller",
        "claims",
        "authorization",
        "tenantId",
        "clientIpAddress",
    ] {
        assert!(!text.contains(field), "an event names {field}: {text}");
    }
}

#[test]
fn an_event_carries_neither_what_answered_the_write_nor_how_long_the_answer_took() {
    let monitor = Watched::new();
    let method = Method::PUT;

    monitor.observe_answered(
        &Exchange {
            host: Host::ResourceManager,
            method: &method,
            path: ACCOUNT,
            outcome: status(200),
            at: stopped(),
            correlation_id: None,
        },
        "route:storage-accounts",
        Duration::from_millis(42),
    );

    let events = events(&monitor);
    assert_eq!(events.len(), 1);
    let text = serde_json::to_string(&events).expect("events render");
    for detail in ["route:storage-accounts", "answeredBy", "durationMs", "42"] {
        assert!(!text.contains(detail), "an event shows {detail}: {text}");
    }
}

#[test]
fn a_write_that_no_provider_answered_is_not_an_event() {
    let monitor = Watched::new();
    let method = Method::PUT;
    let answer = |by: &str| {
        monitor.observe_answered(
            &Exchange {
                host: Host::ResourceManager,
                method: &method,
                path: ACCOUNT,
                outcome: status(404),
                at: stopped(),
                correlation_id: None,
            },
            by,
            Duration::from_millis(1),
        );
    };

    answer("unrouted");
    answer("misdirected");
    answer("route:storage-accounts");
    answer("fault:slow");

    assert_eq!(sequences(&events(&monitor)), vec![3, 4]);
}

#[test]
fn an_event_keeps_its_request_sequence_after_the_recorder_drops_earlier_requests() {
    let monitor = Watched::new();
    for _ in 0..4 {
        Sent::arm("PUT", ACCOUNT, 200).observe_by(&monitor);
    }
    for _ in 0..997 {
        Sent::arm("GET", ACCOUNT, 200).observe_by(&monitor);
    }
    Sent::arm("PUT", ACCOUNT, 200).observe_by(&monitor);
    monitor.forget_before(3);

    assert_eq!(page_of(&monitor, 0, 1), (vec![3], Some(3)));
    assert_eq!(page_of(&monitor, 3, 1), (vec![4], Some(4)));
    assert_eq!(page_of(&monitor, 4, 1), (vec![1002], None));
    assert_eq!(page_of(&monitor, 1002, 1), (vec![], None));
}

/// Snapshots of the recorder, including sequences reserved but not yet published. Updating the
/// snapshot explicitly controls what the reader sees without threads, sleeps, or file I/O.
#[derive(Debug, Default)]
struct Snapshot(ArcSwap<Vec<Entry>>);

impl Snapshot {
    fn publish(&self, sequences: impl IntoIterator<Item = u64>) {
        self.0.store(Arc::new(
            sequences
                .into_iter()
                .map(|sequence| {
                    Entry::new(
                        sequence,
                        stopped(),
                        Host::ResourceManager,
                        "PUT",
                        ACCOUNT,
                        status(200),
                    )
                })
                .collect(),
        ));
    }
}

impl Capture for Snapshot {
    fn capacity(&self) -> std::num::NonZeroUsize {
        std::num::NonZeroUsize::new(1000).expect("nonzero test capacity")
    }

    fn entries(&self) -> Vec<Entry> {
        Vec::clone(&self.0.load())
    }
}

fn page_of(monitor: &Monitor, after: u64, limit: usize) -> (Vec<u64>, Option<u64>) {
    let listing = monitor.activity_log(&ActivityFilter::default(), Page { after, limit });
    (sequences(&listing.events), listing.next)
}

#[test]
fn a_page_stops_before_a_pending_request_then_resumes_in_sequence() {
    let capture = Arc::new(Snapshot::default());
    let monitor = Monitor::new(Arc::clone(&capture) as Arc<dyn Capture>);
    capture.publish([1, 2, 4, 5]);

    assert_eq!(page_of(&monitor, 0, 1), (vec![1], Some(1)));
    assert_eq!(page_of(&monitor, 1, 1), (vec![2], None));
    assert_eq!(page_of(&monitor, 2, 1), (vec![], None));
    assert_eq!(page_of(&monitor, 0, 10), (vec![1, 2], None));

    capture.publish(1..=5);
    assert_eq!(page_of(&monitor, 2, 1), (vec![3], Some(3)));
    assert_eq!(page_of(&monitor, 3, 2), (vec![4, 5], None));
}

#[test]
fn only_a_newer_entry_in_the_same_slot_closes_an_unpublished_gap() {
    let capture = Arc::new(Snapshot::default());
    let monitor = Monitor::new(Arc::clone(&capture) as Arc<dyn Capture>);
    // Sequence 1 is already superseded, even though the rest of this first lap is pending.
    capture.publish([2, 1001, 1004]);
    assert_eq!(page_of(&monitor, 0, 2), (vec![2], None));
    // Sequence 3 can still publish: a higher sequence by itself did not close that slot.
    capture.publish([2, 3, 1001, 1004]);
    assert_eq!(page_of(&monitor, 2, 2), (vec![3], None));
}

#[test]
fn a_fresh_recorder_starts_paging_again_at_one() {
    let monitor = Watched::new();
    assert_eq!(page_of(&monitor, 0, 2), (vec![], None));
    Sent::arm("PUT", ACCOUNT, 200).observe_by(&monitor);
    assert_eq!(page_of(&monitor, 1002, 2), (vec![], None));
    assert_eq!(page_of(&monitor, 0, 2), (vec![1], None));
}
