//! Listing the captured requests: filters, paging, and the size limits of an entry, through the
//! public API.

#[path = "support/watched.rs"]
mod watched;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_monitor::{
    ANSWERED_BY_LIMIT, Capture, Entry, Filter, Listing, METHOD_LIMIT, Monitor, Outcome, PATH_LIMIT,
    Page, StatusClass,
};
use azure_double_provider::Host;
use azure_double_provider::http::{Method, StatusCode};
use watched::{Exchange, Watched};

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn observe(
    monitor: &Watched,
    seconds: u64,
    host: Host,
    method: &Method,
    path: &str,
    outcome: Outcome,
) {
    monitor.observe(&Exchange {
        at: at(seconds),
        host,
        method,
        path,
        outcome,
        correlation_id: None,
    });
}

fn status(code: u16) -> Outcome {
    Outcome::Status(StatusCode::from_u16(code).expect("a valid status code"))
}

fn numbers(listing: &Listing) -> Vec<u64> {
    listing.entries.iter().map(Entry::sequence).collect()
}

fn sequences(monitor: &Watched, filter: &Filter) -> Vec<u64> {
    let page = Page {
        after: 0,
        limit: usize::MAX,
    };
    numbers(&monitor.list(filter, page))
}

/// A monitor holding one entry of each kind the filters tell apart, with sequences 1 to 6.
fn varied() -> Watched {
    let monitor = Watched::new();
    let get = Method::GET;
    let put = Method::PUT;
    observe(
        &monitor,
        100,
        Host::ResourceManager,
        &get,
        "/subscriptions/a",
        status(200),
    );
    observe(
        &monitor,
        200,
        Host::ResourceManager,
        &put,
        "/subscriptions/a/resourceGroups/g",
        status(201),
    );
    observe(&monitor, 300, Host::Graph, &get, "/v1.0/users", status(401));
    observe(&monitor, 400, Host::Graph, &get, "/v1.0/users", status(429));
    observe(
        &monitor,
        500,
        Host::KeyVault,
        &put,
        "/secrets/s",
        status(503),
    );
    observe(
        &monitor,
        600,
        Host::ResourceManager,
        &put,
        "/Subscriptions/a/Providers/p",
        Outcome::Aborted,
    );
    monitor
}

/// A capture that returns its entries newest first.
#[derive(Debug)]
struct Newest(Vec<Entry>);

impl Capture for Newest {
    fn capacity(&self) -> std::num::NonZeroUsize {
        std::num::NonZeroUsize::new(self.0.len().max(1)).expect("nonzero test capacity")
    }

    fn entries(&self) -> Vec<Entry> {
        self.0.iter().rev().cloned().collect()
    }
}

#[test]
fn a_listing_shows_the_capture_oldest_first_whatever_order_the_capture_returns_it_in() {
    let entries = (1..=4)
        .map(|sequence| Entry::new(sequence, at(sequence), Host::Graph, "GET", "/", status(200)))
        .collect();
    let monitor = Monitor::new(Arc::new(Newest(entries)));

    assert_eq!(
        numbers(&monitor.list(&Filter::default(), Page::default())),
        vec![1, 2, 3, 4]
    );
    assert_eq!(monitor.get(3).unwrap().at(), at(3));
    assert!(
        monitor.get(5).is_none(),
        "no request has had this sequence yet"
    );
}

#[test]
fn a_listing_shows_what_answered_each_request_and_how_long_the_answer_took() {
    let monitor = Watched::new();
    let get = Method::GET;

    monitor.observe_answered(
        &Exchange {
            at: at(1),
            host: Host::Graph,
            method: &get,
            path: "/v1.0/users",
            outcome: status(401),
            correlation_id: None,
        },
        "route users",
        Duration::from_millis(7),
    );

    let entry = monitor.get(1).unwrap();
    assert_eq!(entry.answered_by(), Some("route users"));
    assert_eq!(entry.took(), Some(Duration::from_millis(7)));
}

#[test]
fn a_request_the_capture_dropped_is_gone_and_later_sequences_keep_their_numbers() {
    let monitor = varied();

    monitor.forget_before(4);

    assert_eq!(sequences(&monitor, &Filter::default()), vec![4, 5, 6]);
    assert!(monitor.get(3).is_none(), "a dropped request is gone");
    assert_eq!(monitor.get(5).unwrap().at(), at(500));
}

#[test]
fn a_filter_by_listener_keeps_only_that_listener() {
    let filter = Filter {
        listener: Some(Host::Graph),
        ..Filter::default()
    };

    assert_eq!(sequences(&varied(), &filter), vec![3, 4]);
}

#[test]
fn a_filter_by_status_class_separates_each_class_and_aborted_requests() {
    let monitor = varied();
    let by = |class| {
        sequences(
            &monitor,
            &Filter {
                status_class: Some(class),
                ..Filter::default()
            },
        )
    };

    assert_eq!(by(StatusClass::Success), vec![1, 2]);
    assert_eq!(by(StatusClass::ClientError), vec![3, 4]);
    assert_eq!(by(StatusClass::ServerError), vec![5]);
    assert_eq!(by(StatusClass::Aborted), vec![6]);
    assert_eq!(by(StatusClass::Redirection), Vec::<u64>::new());
    assert_eq!(by(StatusClass::Informational), Vec::<u64>::new());
}

#[test]
fn status_classes_are_named_and_read_by_name() {
    for class in StatusClass::ALL {
        assert_eq!(StatusClass::from_name(class.name()), Some(class));
    }
    assert_eq!(
        StatusClass::from_name("4XX"),
        Some(StatusClass::ClientError)
    );
    assert_eq!(
        StatusClass::from_name("Aborted"),
        Some(StatusClass::Aborted)
    );
    assert_eq!(StatusClass::from_name("6xx"), None);
}

#[test]
fn a_filter_by_method_keeps_only_that_method() {
    let filter = Filter {
        method: Some(Method::PUT),
        ..Filter::default()
    };

    assert_eq!(sequences(&varied(), &filter), vec![2, 5, 6]);
}

#[test]
fn a_filter_by_path_prefix_ignores_letter_case() {
    let monitor = varied();
    let by = |prefix: &str| {
        sequences(
            &monitor,
            &Filter {
                path_prefix: Some(prefix.to_owned()),
                ..Filter::default()
            },
        )
    };

    assert_eq!(by("/subscriptions/a"), vec![1, 2, 6]);
    assert_eq!(by("/SUBSCRIPTIONS/A/resourcegroups"), vec![2]);
    assert_eq!(by("/v1.0"), vec![3, 4]);
    assert_eq!(
        by("/subscriptions/a/resourceGroups/g/providers"),
        Vec::<u64>::new()
    );
    assert_eq!(by(""), vec![1, 2, 3, 4, 5, 6]);
}

#[test]
fn a_filter_by_time_includes_both_ends_of_the_range() {
    let monitor = varied();
    let by = |since, until| {
        sequences(
            &monitor,
            &Filter {
                since,
                until,
                ..Filter::default()
            },
        )
    };

    assert_eq!(by(Some(at(300)), Some(at(500))), vec![3, 4, 5]);
    assert_eq!(by(Some(at(301)), None), vec![4, 5, 6]);
    assert_eq!(by(None, Some(at(299))), vec![1, 2]);
    assert_eq!(by(Some(at(700)), None), Vec::<u64>::new());
}

#[test]
fn a_filter_with_several_fields_keeps_only_entries_that_match_all() {
    let filter = Filter {
        listener: Some(Host::ResourceManager),
        method: Some(Method::PUT),
        status_class: Some(StatusClass::Success),
        since: Some(at(150)),
        ..Filter::default()
    };

    assert_eq!(sequences(&varied(), &filter), vec![2]);
}

#[test]
fn pages_follow_a_cursor_and_the_last_page_has_no_next() {
    let monitor = Watched::new();
    let get = Method::GET;
    for second in 1..=25 {
        observe(&monitor, second, Host::Graph, &get, "/", status(200));
    }

    let first = monitor.list(
        &Filter::default(),
        Page {
            after: 0,
            limit: 10,
        },
    );
    let second = monitor.list(
        &Filter::default(),
        Page {
            after: first.next.unwrap(),
            limit: 10,
        },
    );
    let third = monitor.list(
        &Filter::default(),
        Page {
            after: second.next.unwrap(),
            limit: 10,
        },
    );

    assert_eq!(numbers(&first), (1..=10).collect::<Vec<_>>());
    assert_eq!(first.next, Some(10));
    assert_eq!(numbers(&second), (11..=20).collect::<Vec<_>>());
    assert_eq!(second.next, Some(20));
    assert_eq!(numbers(&third), (21..=25).collect::<Vec<_>>());
    assert_eq!(third.next, None);
}

#[test]
fn a_page_that_ends_exactly_at_the_last_match_has_no_next() {
    let monitor = varied();

    let page = monitor.list(&Filter::default(), Page { after: 0, limit: 6 });

    assert_eq!(page.entries.len(), 6);
    assert_eq!(page.next, None);
}

#[test]
fn paging_applies_the_filter_before_it_counts() {
    let monitor = varied();
    let filter = Filter {
        listener: Some(Host::ResourceManager),
        ..Filter::default()
    };

    let first = monitor.list(&filter, Page { after: 0, limit: 2 });
    let second = monitor.list(
        &filter,
        Page {
            after: first.next.unwrap(),
            limit: 2,
        },
    );

    assert_eq!(numbers(&first), vec![1, 2]);
    assert_eq!(first.next, Some(2));
    assert_eq!(numbers(&second), vec![6]);
    assert_eq!(second.next, None);
}

#[test]
fn a_page_limit_of_zero_lists_one_entry() {
    let monitor = varied();

    let page = monitor.list(&Filter::default(), Page { after: 0, limit: 0 });

    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.next, Some(1));
}

#[test]
fn paging_across_requests_the_capture_dropped_repeats_none_and_skips_only_the_dropped() {
    let monitor = varied();
    let first = monitor.list(&Filter::default(), Page { after: 0, limit: 2 });

    monitor.forget_before(5);
    let second = monitor.list(
        &Filter::default(),
        Page {
            after: first.next.unwrap(),
            limit: 2,
        },
    );

    assert_eq!(numbers(&first), vec![1, 2]);
    assert_eq!(
        numbers(&second),
        vec![5, 6],
        "the reader sees a gap from 2 to 5, never a repeat"
    );
}

#[test]
fn an_entry_keeps_bounded_text() {
    let long_method = "M".repeat(METHOD_LIMIT + 1);
    let long_path = format!("/{}", "é".repeat(PATH_LIMIT));
    let long_answerer = format!("route {}", "é".repeat(ANSWERED_BY_LIMIT));

    let entry = Entry::new(1, at(1), Host::Graph, &long_method, &long_path, status(200))
        .answered(&long_answerer, Duration::from_millis(3));

    assert_eq!(entry.method(), "OTHER");
    assert!(entry.path().len() <= PATH_LIMIT);
    assert!(entry.path().starts_with("/é"));
    assert!(entry.answered_by().unwrap().len() <= ANSWERED_BY_LIMIT);
    assert!(entry.answered_by().unwrap().starts_with("route é"));
}

#[test]
fn an_entry_drops_the_query_from_its_path() {
    let entry = Entry::new(
        1,
        at(1),
        Host::ResourceManager,
        "GET",
        "/subscriptions/a?api-version=1&sig=secret",
        status(200),
    );

    assert_eq!(entry.path(), "/subscriptions/a");
}

#[test]
fn a_correlation_id_is_a_guid_in_lowercase_or_nothing() {
    let monitor = Watched::new();
    let get = Method::GET;

    monitor.observe(&Exchange {
        at: at(1),
        host: Host::Graph,
        method: &get,
        path: "/",
        outcome: status(200),
        correlation_id: Some("9B2D6C52-0000-4000-8000-000000000042"),
    });
    observe(&monitor, 2, Host::Graph, &get, "/", status(200));

    assert_eq!(
        monitor.get(1).unwrap().correlation_id().as_deref(),
        Some("9b2d6c52-0000-4000-8000-000000000042")
    );
    assert_eq!(monitor.get(2).unwrap().correlation_id(), None);
}
