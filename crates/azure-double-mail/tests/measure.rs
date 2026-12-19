//! Measures the mailbox at the sizes a test suite reaches, and checks that it gives the right
//! answers at those sizes: how long deliveries take, how long a deep page takes, and how long an
//! export and an import take and how large the export is.
//!
//! The tests print their timings to standard error, which `cargo test -- --nocapture` shows. They
//! assert correctness and no duration. No time budget and no production scale exists for the
//! mailbox, so there is nothing a duration could be checked against, and the sizes here are
//! the largest a test suite is expected to send, which is an assumption and not a limit: the
//! mailbox itself holds no cap on messages or inboxes.

use std::io::{self, Write};
use std::time::{Duration, Instant, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_mail::{Draft, Mailbox};

const SENDER: &str = "azure-noreply@contoso.example";
const RELATED: &str = "/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/rg-web/providers/Microsoft.Insights/metricAlerts/high-cpu";

/// The message counts of one inbox that the tests measure.
const INBOX_SIZES: [u64; 2] = [1_000, 10_000];

/// The inbox counts that the tests measure, with one message in each.
const ADDRESS_COUNTS: [u64; 1] = [1_000];

/// The service clock's instant in these tests, in seconds after the Unix epoch.
const CLOCK_SECONDS: u64 = 1_740_819_600;

fn mailbox() -> Mailbox {
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock
        .set(UNIX_EPOCH + Duration::from_secs(CLOCK_SECONDS), None)
        .expect("the clock is set");
    Mailbox::with_clock(clock)
}

fn alert(to: &str, number: u64) -> Draft {
    Draft::new(
        "monitor",
        SENDER,
        format!("Alert fired: high-cpu {number}"),
        "The alert rule high-cpu fired because the average CPU stayed above 90 percent.",
    )
    .html("<p>The alert rule <b>high-cpu</b> fired because the average CPU stayed above 90 percent.</p>")
    .to(to)
    .related(RELATED)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "A count of at most 10,000 converts to a float exactly."
)]
fn report(label: &str, count: u64, took: Duration) {
    let per = took.as_secs_f64() * 1_000_000.0 / count as f64;
    writeln!(
        io::stderr(),
        "measure: {label}: {count} in {:.1} ms, {per:.1} us each",
        took.as_secs_f64() * 1_000.0
    )
    .expect("standard error is writable");
}

#[expect(
    clippy::disallowed_methods,
    reason = "The measurement reports the real time that the mailbox's work took, and asserts none."
)]
fn timed<T>(label: &str, count: u64, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = work();
    report(label, count, start.elapsed());
    result
}

fn address(number: u64) -> String {
    format!("user{number}@contoso.example")
}

#[test]
fn deliveries_to_one_inbox_keep_every_message_in_order_at_the_sizes_a_suite_reaches() {
    for size in INBOX_SIZES {
        let mailbox = mailbox();
        timed("deliveries to one inbox", size, || {
            for number in 1..=size {
                mailbox
                    .deliver(alert(&address(1), number))
                    .expect("delivered");
            }
        });

        let page = mailbox.list(&address(1), None, 200).expect("lists");
        let newest: Vec<u64> = page.messages.iter().map(|message| message.id).collect();
        assert_eq!(newest, (size - 199..=size).rev().collect::<Vec<u64>>());
        assert!(page.more);
        assert_eq!(mailbox.addresses()[0].messages as u64, size);
    }
}

#[test]
fn deliveries_to_many_inboxes_keep_one_message_in_each_at_the_sizes_a_suite_reaches() {
    for count in ADDRESS_COUNTS {
        deliver_to_many_inboxes(count);
    }
}

fn deliver_to_many_inboxes(count: u64) {
    let mailbox = mailbox();
    timed("deliveries, each to a new inbox", count, || {
        for number in 1..=count {
            mailbox
                .deliver(alert(&address(number), number))
                .expect("delivered");
        }
    });

    let addresses = mailbox.addresses();
    assert_eq!(addresses.len() as u64, count);
    assert!(addresses.iter().all(|summary| summary.messages == 1));
}

#[test]
fn a_deep_page_returns_the_messages_below_its_cursor_at_the_sizes_a_suite_reaches() {
    const PAGES: u64 = 100;
    for size in INBOX_SIZES {
        let mailbox = mailbox();
        for number in 1..=size {
            mailbox
                .deliver(alert(&address(1), number))
                .expect("delivered");
        }

        timed("first page of 50", PAGES, || {
            for _ in 0..PAGES {
                let page = mailbox.list(&address(1), None, 50).expect("lists");
                assert_eq!(page.messages[0].id, size);
            }
        });
        timed("deepest page of 50, the 50 oldest", PAGES, || {
            for _ in 0..PAGES {
                let page = mailbox.list(&address(1), Some(51), 50).expect("lists");
                let ids: Vec<u64> = page.messages.iter().map(|message| message.id).collect();
                assert_eq!(ids, (1..=50).rev().collect::<Vec<u64>>());
                assert!(!page.more);
            }
        });
    }
}

#[test]
fn an_export_imports_back_unchanged_at_the_sizes_a_suite_reaches() {
    for size in INBOX_SIZES {
        let mailbox = mailbox();
        for number in 1..=size {
            mailbox
                .deliver(alert(&address(1), number))
                .expect("delivered");
        }

        let document = timed("export of one inbox", size, || mailbox.document());
        let text = timed("rendering the export as JSON text", size, || {
            serde_json::to_string(&document).expect("renders")
        });
        writeln!(
            io::stderr(),
            "measure: the export of {size} messages is {} bytes, {} bytes each",
            text.len(),
            text.len() as u64 / size
        )
        .expect("standard error is writable");

        let parsed: serde_json::Value = timed("parsing the export", size, || {
            serde_json::from_str(&text).expect("parses")
        });
        let target = self::mailbox();
        let stored = timed("import of one inbox", size, || {
            target
                .import(parsed.as_object().expect("an object"))
                .expect("imports")
        });

        assert_eq!(stored.messages as u64, size);
        assert_eq!(target.document(), document);
    }
}

#[test]
fn an_export_of_many_inboxes_imports_back_unchanged_at_the_sizes_a_suite_reaches() {
    for count in ADDRESS_COUNTS {
        exchange_many_inboxes(count);
    }
}

fn exchange_many_inboxes(count: u64) {
    let mailbox = mailbox();
    for number in 1..=count {
        mailbox
            .deliver(alert(&address(number), number))
            .expect("delivered");
    }

    let document = timed("export of many inboxes", count, || mailbox.document());
    let target = self::mailbox();
    let stored = timed("import of many inboxes", count, || {
        target.import(&document).expect("imports")
    });

    assert_eq!(stored.inboxes as u64, count);
    assert_eq!(target.document(), document);
}

/// The same measurements at ten times the inbox count. The time grows faster than the count, so
/// this takes tens of seconds in a debug build, and it runs when asked for with
/// `--include-ignored`.
#[test]
#[ignore = "measures 10,000 inboxes, which takes tens of seconds in a debug build"]
fn the_largest_count_of_inboxes_measured_delivers_and_exchanges_correctly() {
    deliver_to_many_inboxes(10_000);
    exchange_many_inboxes(10_000);
}
