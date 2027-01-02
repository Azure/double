//! Fills a mailbox from a mail document and reads it back the way a harness does: the seed
//! imports with its defaults, what a mailbox exports imports back unchanged, and every unknown
//! field or bad value is refused with the path of the field to fix, without changing the mailbox.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_mail::{AddressSummary, Attachment, Draft, Imported, MailError, Mailbox, Problem};
use serde_json::{Map, Value, json};

const ALEX: &str = "alex.lee@contoso.example";
const BLAIR: &str = "blair.ng@contoso.example";
const SENDER: &str = "azure-noreply@contoso.example";
const SEED: &str = include_str!("seed/contoso.json");

/// The highest message id, 2^53 - 1: the highest whole number that every JSON reader reads
/// exactly.
const HIGHEST_ID: u64 = 9_007_199_254_740_991;

/// 2025-03-01T09:00:00Z and 2025-03-02T10:30:00Z, the seed's received times.
const MARCH_1: u64 = 1_740_819_600;
const MARCH_2: u64 = 1_740_911_400;

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

/// A mailbox on a clock stopped at `seconds` after the Unix epoch.
fn mailbox_at(seconds: u64) -> (Mailbox, ServiceClock) {
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock.set(at(seconds), None).expect("the clock is set");
    (Mailbox::with_clock(clock.clone()), clock)
}

fn object(document: &Value) -> &Map<String, Value> {
    document.as_object().expect("a JSON object")
}

fn seed() -> Value {
    serde_json::from_str(SEED).expect("the seed is JSON")
}

fn imported(mailbox: &Mailbox, document: &Value) -> Result<Imported, Problem> {
    mailbox.import(object(document))
}

fn ids(mailbox: &Mailbox, address: &str) -> Vec<u64> {
    mailbox
        .list(address, None, 100)
        .expect("the inbox lists")
        .messages
        .iter()
        .map(|message| message.id)
        .collect()
}

#[test]
fn the_seed_imports_with_its_defaults_and_reads_back() {
    let (mailbox, _) = mailbox_at(1_000);

    let stored = imported(&mailbox, &seed()).expect("the seed imports");

    assert_eq!(
        stored,
        Imported {
            inboxes: 2,
            messages: 2
        }
    );
    assert_eq!(
        mailbox.addresses(),
        [
            AddressSummary {
                address: ALEX.to_owned(),
                messages: 2,
                unread: 1
            },
            AddressSummary {
                address: BLAIR.to_owned(),
                messages: 0,
                unread: 0
            },
        ]
    );
    assert_eq!(ids(&mailbox, ALEX), [5, 1]);

    let welcome = mailbox.get(ALEX, 1).expect("the first message");
    assert_eq!(welcome.to, [ALEX], "a message with no 'to' is to the inbox");
    assert_eq!(welcome.cc, Vec::<String>::new());
    assert_eq!(welcome.source, "entra");
    assert!(welcome.read);
    assert_eq!(welcome.received_at, at(MARCH_1));
    assert_eq!(welcome.html, None);

    let alert = mailbox.get(ALEX, 5).expect("the alert");
    assert_eq!(alert.cc, [BLAIR]);
    assert_eq!(alert.subject, "Alert fired: high-cpu");
    assert_eq!(
        alert.html.as_deref(),
        Some("<p>The alert <b>high-cpu</b> fired.</p>")
    );
    assert_eq!(alert.source, "monitor");
    assert!(
        alert
            .related
            .as_deref()
            .is_some_and(|resource| resource.ends_with("/metricAlerts/high-cpu"))
    );
    assert_eq!(alert.received_at, at(MARCH_2));
    assert!(!alert.read);
}

#[test]
fn a_message_without_a_source_or_a_time_gets_the_seed_source_and_the_clock_at_import() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [{ "from": SENDER, "subject": "s", "text": "t" }]
    }] });

    imported(&mailbox, &document).expect("the document imports");

    let message = mailbox.get(ALEX, 1).expect("the message");
    assert_eq!(message.source, "seed");
    assert_eq!(message.received_at, at(1_000));
    assert!(!message.read);
}

#[test]
fn ids_continue_after_the_highest_id_in_the_document() {
    let (mailbox, _) = mailbox_at(1_000);
    imported(&mailbox, &seed()).expect("the seed imports");

    let alex = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered to Alex");
    let blair = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(BLAIR))
        .expect("delivered to Blair");

    assert_eq!(alex[0].id, 6);
    assert_eq!(blair[0].id, 1);
}

#[test]
fn an_import_never_gives_an_id_that_the_inbox_already_used() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..3 {
        mailbox
            .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
            .expect("delivered");
    }
    mailbox.delete(ALEX, 3).expect("the newest message goes");
    let exported = Value::Object(mailbox.document());

    imported(&mailbox, &exported).expect("the export imports back");
    let after_round_trip = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered");
    imported(&mailbox, &json!({ "inboxes": [{ "address": ALEX }] })).expect("an empty inbox");
    let after_empty_inbox = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered");

    assert_eq!(
        after_round_trip[0].id, 4,
        "id 3 went to a message that was deleted, in this mailbox"
    );
    assert_eq!(
        after_empty_inbox[0].id, 5,
        "an import with no messages keeps the ids the inbox used"
    );
    assert_eq!(ids(&mailbox, ALEX), [5]);
}

#[test]
fn an_import_can_give_an_id_to_a_different_message_than_the_one_that_had_it() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox
        .deliver(Draft::new("monitor", SENDER, "Original", "t").to(ALEX))
        .expect("delivered");
    let held_by_a_reader = mailbox.get(ALEX, 1).expect("the original");
    let replacement = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [{ "id": 1, "from": SENDER, "subject": "Replacement", "text": "t" }]
    }] });

    imported(&mailbox, &replacement).expect("the replacement imports");

    assert_eq!(held_by_a_reader.subject, "Original");
    assert_eq!(
        mailbox.get(ALEX, 1).expect("id 1").subject,
        "Replacement",
        "id 1 now names the message that the document gave it"
    );
    let next = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered");
    assert_eq!(next[0].id, 2, "a delivery still gets an id nobody used");
}

#[test]
fn an_export_has_no_deleted_ids_so_a_new_mailbox_that_imports_it_can_give_one_again() {
    let (mailbox, _) = mailbox_at(1_000);
    for _ in 0..3 {
        mailbox
            .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
            .expect("delivered");
    }
    mailbox.delete(ALEX, 3).expect("the newest message goes");
    let exported = Value::Object(mailbox.document());
    let (fresh, _) = mailbox_at(1_000);

    imported(&fresh, &exported).expect("the export imports");
    let next = fresh
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered");

    assert_eq!(
        next[0].id, 3,
        "the export holds messages 1 and 2 and no record that 3 was used"
    );
}

#[test]
fn an_import_keeps_a_message_address_in_the_case_written_with_the_surrounding_space_removed() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = json!({ "inboxes": [{
        "address": " ALEX.Lee@contoso.example ",
        "messages": [{
            "from": " Azure-NoReply@Contoso.Example ",
            "to": [" Alex.Lee@Contoso.Example"],
            "cc": ["Blair.Ng@Contoso.Example "],
            "subject": "s",
            "text": "t"
        }]
    }] });

    imported(&mailbox, &document).expect("the document imports");

    let message = mailbox.get(ALEX, 1).expect("found under the key");
    assert_eq!(message.from, "Azure-NoReply@Contoso.Example");
    assert_eq!(message.to, ["Alex.Lee@Contoso.Example"]);
    assert_eq!(message.cc, ["Blair.Ng@Contoso.Example"]);
}

#[test]
fn an_import_of_higher_ids_moves_the_next_id_up() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered");
    let replacement = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [{ "id": 40, "from": SENDER, "subject": "s", "text": "t" }]
    }] });

    imported(&mailbox, &replacement).expect("the replacement imports");
    let next = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered");

    assert_eq!(next[0].id, 41);
}

#[test]
fn an_import_replaces_the_inbox_of_each_address_it_lists_and_leaves_the_others() {
    let (mailbox, _) = mailbox_at(1_000);
    imported(&mailbox, &seed()).expect("the seed imports");
    mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(BLAIR))
        .expect("delivered to Blair");
    let replacement = json!({ "inboxes": [{
        "address": "ALEX.LEE@contoso.example",
        "messages": [{ "from": SENDER, "subject": "Only message", "text": "t" }]
    }] });

    imported(&mailbox, &replacement).expect("the replacement imports");

    assert_eq!(ids(&mailbox, ALEX), [1]);
    assert_eq!(
        mailbox.get(ALEX, 1).expect("the message").subject,
        "Only message"
    );
    assert_eq!(
        ids(&mailbox, BLAIR),
        [1],
        "the inbox it didn't list is as it was"
    );
}

#[test]
fn what_a_mailbox_exports_imports_back_unchanged() {
    let (mailbox, clock) = mailbox_at(MARCH_1);
    mailbox
        .deliver(
            Draft::new("monitor", SENDER, "Alert fired", "The alert fired.")
                .to(ALEX)
                .cc(BLAIR)
                .html("<p>The alert fired.</p>")
                .related("alerts/high-cpu"),
        )
        .expect("delivered");
    clock.set(at(MARCH_2), None).expect("the clock moves");
    mailbox
        .deliver(Draft::new("entra", SENDER, "Welcome", "Hello.").to(ALEX))
        .expect("delivered");
    mailbox
        .deliver(Draft::new("entra", SENDER, "Gone", "Soon deleted.").to(ALEX))
        .expect("delivered");
    mailbox
        .delete(ALEX, 2)
        .expect("a message is deleted, so ids have a gap");
    mailbox.mark_read(ALEX, 1).expect("a message is read");
    let exported = Value::Object(mailbox.document());

    let (copy, _) = mailbox_at(5_000);
    imported(&copy, &exported).expect("the export imports");

    assert_eq!(Value::Object(copy.document()), exported);
    assert_eq!(ids(&copy, ALEX), [3, 1]);
    assert_eq!(ids(&copy, BLAIR), [1]);
    for (address, id) in [(ALEX, 1), (ALEX, 3), (BLAIR, 1)] {
        assert_eq!(
            copy.get(address, id).expect("the copy"),
            mailbox.get(address, id).expect("the original")
        );
    }
}

#[test]
fn an_export_is_the_document_a_harness_writes() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox
        .deliver(Draft::new("monitor", SENDER, "Alert fired", "The alert fired.").to(ALEX))
        .expect("delivered");

    assert_eq!(
        Value::Object(mailbox.document()),
        json!({ "inboxes": [{
            "address": ALEX,
            "messages": [{
                "id": 1,
                "from": SENDER,
                "to": [ALEX],
                "cc": [],
                "subject": "Alert fired",
                "text": "The alert fired.",
                "receivedAt": "1970-01-01T00:16:40Z",
                "read": false,
                "source": "monitor"
            }]
        }] })
    );
}

/// An address whose name is `pairs` copies of 'İ' (U+0130), which lowercases to two characters,
/// so the address is `pairs + 16` characters as given and `2 * pairs + 16` in lowercase.
fn dotted(pairs: usize) -> String {
    format!("{}@contoso.example", "İ".repeat(pairs))
}

#[test]
fn the_longest_address_in_lowercase_exports_and_imports_back_under_the_key_a_delivery_returned() {
    let (mailbox, _) = mailbox_at(1_000);
    let deliveries = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(dotted(119)))
        .expect("254 characters in lowercase is accepted");
    let returned = deliveries[0].address.clone();
    let exported = mailbox.document();

    let (copy, _) = mailbox_at(2_000);
    copy.import(&exported)
        .expect("the export of the longest address imports");

    assert_eq!(copy.document(), exported);
    assert_eq!(copy.get(&returned, 1).expect("found by the key").id, 1);
    assert_eq!(copy.addresses()[0].address, returned);
}

#[test]
fn an_address_that_is_longer_than_the_limit_only_in_lowercase_is_refused_with_its_path() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = json!({ "inboxes": [{ "address": dotted(120) }] });

    let problem = imported(&mailbox, &document).expect_err("the address is refused");

    assert_eq!(problem.path, "inboxes[0].address");
    assert!(
        problem.message.contains("longer than 254 characters"),
        "{problem}"
    );
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn an_empty_mailbox_exports_an_empty_document() {
    let (mailbox, _) = mailbox_at(1_000);

    assert_eq!(Value::Object(mailbox.document()), json!({ "inboxes": [] }));
}

/// The seconds after the Unix epoch of 9999-12-31T23:59:59Z, the last whole second a message's
/// received time can hold.
const LAST_SECOND: u64 = 253_402_300_799;

/// 9999-12-31T23:59:59.9999999Z: the last instant of 9999 that both Windows (100 ns clock
/// resolution) and Linux (1 ns) hold exactly.
fn last_instant() -> SystemTime {
    UNIX_EPOCH + Duration::new(LAST_SECOND, 999_999_900)
}

/// A mailbox on a clock stopped at `instant`, which may be outside the years a message can hold.
fn mailbox_on(instant: SystemTime) -> Mailbox {
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock.set(instant, None).expect("the clock is set");
    Mailbox::with_clock(clock)
}

fn received_at(document: &Map<String, Value>) -> &Value {
    &document["inboxes"][0]["messages"][0]["receivedAt"]
}

#[test]
fn the_first_and_the_last_instant_a_message_can_hold_export_exactly_and_import_back() {
    let first = mailbox_on(UNIX_EPOCH);
    let last = mailbox_on(last_instant());
    first
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered at the first instant");
    last.deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect("delivered at the last instant");

    let exported_first = first.document();
    let exported_last = last.document();

    assert_eq!(received_at(&exported_first), "1970-01-01T00:00:00Z");
    assert_eq!(received_at(&exported_last), "9999-12-31T23:59:59.9999999Z");
    for exported in [exported_first, exported_last] {
        let copy = mailbox_at(1_000).0;
        copy.import(&exported).expect("the export imports");
        assert_eq!(copy.document(), exported);
    }
}

#[test]
fn a_delivery_while_the_clock_is_after_9999_is_refused_and_changes_nothing() {
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock.set(at(1_000), None).expect("the clock is set");
    let mailbox = Mailbox::with_clock(clock.clone());
    mailbox
        .deliver(Draft::new("monitor", SENDER, "Kept", "t").to(ALEX))
        .expect("delivered");
    let before = mailbox.document();
    clock
        .set(UNIX_EPOCH + Duration::new(LAST_SECOND + 1, 0), None)
        .expect("the clock is set to the first second of the year 10000");

    let refused = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX).cc(BLAIR))
        .expect_err("the clock is out of range");

    assert_eq!(refused, MailError::ClockOutOfRange);
    assert!(
        refused.to_string().contains("1970 through 9999"),
        "{refused}"
    );
    assert_eq!(mailbox.document(), before);
}

#[test]
fn a_delivery_while_the_clock_is_before_1970_is_refused_and_changes_nothing() {
    let mailbox = mailbox_on(UNIX_EPOCH - Duration::from_secs(1));

    let refused = mailbox
        .deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX))
        .expect_err("the clock is out of range");

    assert_eq!(refused, MailError::ClockOutOfRange);
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn an_import_that_leaves_out_a_time_is_refused_with_its_path_while_the_clock_is_out_of_range() {
    let mailbox = mailbox_on(UNIX_EPOCH + Duration::new(LAST_SECOND + 1, 0));
    let document = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [
            { "from": SENDER, "subject": "Dated", "text": "t", "receivedAt": "2030-01-02T03:04:05Z" },
            { "from": SENDER, "subject": "Undated", "text": "t" }
        ]
    }] });

    let problem = imported(&mailbox, &document).expect_err("the second message has no time");

    assert_eq!(problem.path, "inboxes[0].messages[1].receivedAt");
    assert!(problem.message.contains("1970 through 9999"), "{problem}");
    assert_eq!(mailbox.addresses(), []);
    let dated = json!({ "inboxes": [{ "address": ALEX, "messages": [document["inboxes"][0]["messages"][0].clone()] }] });
    imported(&mailbox, &dated).expect("a message that gives its time imports on any clock");
}

#[test]
fn a_time_in_an_offset_is_exported_in_utc_and_one_past_9999_in_utc_is_refused() {
    let (mailbox, _) = mailbox_at(1_000);
    let with_time = |text: &str| {
        json!({ "inboxes": [{
            "address": ALEX,
            "messages": [{ "from": SENDER, "subject": "s", "text": "t", "receivedAt": text }]
        }] })
    };

    imported(&mailbox, &with_time("2030-01-02T05:04:05+02:00")).expect("an offset is accepted");
    assert_eq!(received_at(&mailbox.document()), "2030-01-02T03:04:05Z");
    imported(&mailbox, &with_time("9999-12-31T23:59:59.9999999+00:00"))
        .expect("the last instant is accepted in any spelling");
    assert_eq!(
        received_at(&mailbox.document()),
        "9999-12-31T23:59:59.9999999Z"
    );
    let kept = mailbox.document();

    for text in [
        "9999-12-31T23:59:59-00:01",
        "9999-12-31T23:59:59.9999999-23:59",
    ] {
        let problem = imported(&mailbox, &with_time(text)).expect_err("after 9999 in UTC");
        assert_eq!(problem.path, "inboxes[0].messages[0].receivedAt", "{text}");
        assert!(problem.message.contains("after 9999"), "{text}: {problem}");
        assert_eq!(
            mailbox.document(),
            kept,
            "{text}: the refusal changed the mailbox"
        );
    }
}

/// The document that each refusal below changes at one pointer.
fn base() -> Value {
    json!({ "inboxes": [{
        "address": ALEX,
        "messages": [
            { "from": SENDER, "subject": "First", "text": "t" },
            { "from": SENDER, "subject": "Second", "text": "t" }
        ]
    }] })
}

/// The document with `value` at `pointer`, or without the field at `pointer` if `value` is
/// `None`.
fn changed(pointer: &str, value: Option<Value>) -> Value {
    let mut document = base();
    let (parent, last) = pointer.rsplit_once('/').expect("a pointer");
    match document
        .pointer_mut(parent)
        .unwrap_or_else(|| panic!("{pointer} has a parent"))
    {
        Value::Object(fields) => match value {
            Some(value) => {
                fields.insert(last.to_owned(), value);
            }
            None => {
                fields.remove(last);
            }
        },
        Value::Array(items) => {
            items[last.parse::<usize>().expect("an index")] = value.expect("a value");
        }
        _ => panic!("{pointer} is in a container"),
    }
    document
}

/// A change to `base`: the pointer, the new value or `None` to remove the field, the path of the
/// problem the change causes, and a fragment of its message.
type Refusal = (String, Option<Value>, &'static str, &'static str);

/// The refusals for the document, its inboxes, and the first fields of its messages.
fn refusals_in_the_document_and_the_inboxes() -> Vec<Refusal> {
    let second = "/inboxes/0/messages/1";
    vec![
        ("/extra".into(), Some(json!(1)), "extra", "isn't a key"),
        ("/inboxes".into(), None, "inboxes", "is missing"),
        ("/inboxes".into(), Some(json!("x")), "inboxes", "array"),
        ("/inboxes/0".into(), Some(json!(5)), "inboxes[0]", "object"),
        (
            "/inboxes/0/colour".into(),
            Some(json!("red")),
            "inboxes[0].colour",
            "isn't a field of an inbox",
        ),
        (
            "/inboxes/0/address".into(),
            None,
            "inboxes[0].address",
            "is missing",
        ),
        (
            "/inboxes/0/address".into(),
            Some(json!(7)),
            "inboxes[0].address",
            "text",
        ),
        (
            "/inboxes/0/address".into(),
            Some(json!("alex")),
            "inboxes[0].address",
            "no '@'",
        ),
        (
            "/inboxes/0/messages".into(),
            Some(json!({})),
            "inboxes[0].messages",
            "array",
        ),
        (
            format!("{second}/importance"),
            Some(json!("high")),
            "inboxes[0].messages[1].importance",
            "isn't a field of a message",
        ),
    ]
}

/// The refusals for the fields of a message.
fn refusals_in_the_messages() -> Vec<Refusal> {
    let message = "/inboxes/0/messages/0";
    vec![
        (
            format!("{message}/from"),
            None,
            "inboxes[0].messages[0].from",
            "is missing",
        ),
        (
            format!("{message}/from"),
            Some(json!("nobody")),
            "inboxes[0].messages[0].from",
            "no '@'",
        ),
        (
            format!("{message}/subject"),
            None,
            "inboxes[0].messages[0].subject",
            "is missing",
        ),
        (
            format!("{message}/subject"),
            Some(json!(3)),
            "inboxes[0].messages[0].subject",
            "text",
        ),
        (
            format!("{message}/text"),
            None,
            "inboxes[0].messages[0].text",
            "is missing",
        ),
        (
            format!("{message}/html"),
            Some(json!(5)),
            "inboxes[0].messages[0].html",
            "text",
        ),
        (
            format!("{message}/related"),
            Some(json!(5)),
            "inboxes[0].messages[0].related",
            "text",
        ),
        (
            format!("{message}/to"),
            Some(json!(ALEX)),
            "inboxes[0].messages[0].to",
            "array",
        ),
        (
            format!("{message}/to"),
            Some(json!(["bad"])),
            "inboxes[0].messages[0].to[0]",
            "no '@'",
        ),
        (
            format!("{message}/to"),
            Some(json!([5])),
            "inboxes[0].messages[0].to[0]",
            "text",
        ),
        (
            format!("{message}/to"),
            Some(json!([])),
            "inboxes[0].messages[0].to",
            "no recipients",
        ),
        (
            format!("{message}/cc"),
            Some(json!(["Blair <b@contoso.example>"])),
            "inboxes[0].messages[0].cc[0]",
            "can't have",
        ),
    ]
}

/// The refusals for the flag, the id, the time, and the source of a message.
fn refusals_in_the_message_details() -> Vec<Refusal> {
    let message = "/inboxes/0/messages/0";
    let second = "/inboxes/0/messages/1";
    vec![
        (
            format!("{message}/read"),
            Some(json!("yes")),
            "inboxes[0].messages[0].read",
            "true or false",
        ),
        (
            format!("{message}/id"),
            Some(json!(0)),
            "inboxes[0].messages[0].id",
            "positive whole number",
        ),
        (
            format!("{message}/id"),
            Some(json!("1")),
            "inboxes[0].messages[0].id",
            "positive whole number",
        ),
        (
            format!("{second}/id"),
            Some(json!(1)),
            "inboxes[0].messages[1].id",
            "greater than",
        ),
        (
            format!("{message}/receivedAt"),
            Some(json!("yesterday")),
            "inboxes[0].messages[0].receivedAt",
            "RFC 3339",
        ),
        (
            format!("{message}/receivedAt"),
            Some(json!("1969-12-31T23:59:59Z")),
            "inboxes[0].messages[0].receivedAt",
            "before 1970",
        ),
        (
            format!("{message}/source"),
            Some(json!(" ")),
            "inboxes[0].messages[0].source",
            "empty",
        ),
    ]
}

#[test]
fn an_import_whose_generated_id_would_pass_the_highest_id_is_refused_with_its_path() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [
            { "id": HIGHEST_ID, "from": SENDER, "subject": "Last", "text": "t" },
            { "from": SENDER, "subject": "No id left", "text": "t" }
        ]
    }] });

    let problem = imported(&mailbox, &document).expect_err("the second message has no id to get");

    assert_eq!(problem.path, "inboxes[0].messages[1].id");
    assert!(problem.message.contains("9007199254740991"), "{problem}");
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn the_highest_id_imports_and_exports_back_and_the_id_after_it_is_refused() {
    let (mailbox, _) = mailbox_at(1_000);
    let last = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [{ "id": HIGHEST_ID, "from": SENDER, "subject": "Last", "text": "t" }]
    }] });
    imported(&mailbox, &last).expect("the highest id imports");
    let exported = Value::Object(mailbox.document());

    let (copy, _) = mailbox_at(2_000);
    imported(&copy, &exported).expect("the export imports back");
    assert_eq!(Value::Object(copy.document()), exported);
    assert_eq!(exported["inboxes"][0]["messages"][0]["id"], HIGHEST_ID);

    let past = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [{ "id": HIGHEST_ID + 1, "from": SENDER, "subject": "Past", "text": "t" }]
    }] });
    let problem = imported(&mailbox, &past).expect_err("the next id is refused");
    assert_eq!(problem.path, "inboxes[0].messages[0].id");
    assert!(problem.message.contains("9007199254740991"), "{problem}");
}

#[test]
fn a_delivery_after_the_highest_id_is_refused_and_the_export_stays_readable() {
    let (mailbox, _) = mailbox_at(1_000);
    let before_last = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [{ "id": HIGHEST_ID - 1, "from": SENDER, "subject": "Next to last", "text": "t" }]
    }] });
    imported(&mailbox, &before_last).expect("the document imports");
    let draft = || Draft::new("monitor", SENDER, "s", "t").to(ALEX);

    let last = mailbox.deliver(draft()).expect("the highest id is free");
    let refused = mailbox.deliver(draft());

    assert_eq!(last[0].id, HIGHEST_ID);
    assert!(
        matches!(refused, Err(MailError::NoIdLeft { ref address }) if address == ALEX),
        "{refused:?}"
    );
    let exported = Value::Object(mailbox.document());
    let (copy, _) = mailbox_at(2_000);
    imported(&copy, &exported).expect("every id in the export is one that an import takes");
    assert_eq!(Value::Object(copy.document()), exported);
}

#[test]
fn a_delivery_the_highest_id_refuses_reaches_no_other_inbox() {
    let (mailbox, _) = mailbox_at(1_000);
    let at_the_end = json!({ "inboxes": [{
        "address": BLAIR,
        "messages": [{ "id": HIGHEST_ID, "from": SENDER, "subject": "Last", "text": "t" }]
    }] });
    imported(&mailbox, &at_the_end).expect("Blair's inbox imports");

    let refused = mailbox.deliver(Draft::new("monitor", SENDER, "s", "t").to(ALEX).cc(BLAIR));

    assert!(
        matches!(refused, Err(MailError::NoIdLeft { .. })),
        "{refused:?}"
    );
    assert_eq!(ids(&mailbox, ALEX), Vec::<u64>::new());
    assert_eq!(ids(&mailbox, BLAIR), [HIGHEST_ID]);
    assert_eq!(mailbox.addresses().len(), 1, "Alex has no inbox");
}

#[test]
fn every_unknown_field_and_bad_value_is_refused_with_the_path_to_fix_and_changes_nothing() {
    let cases = [
        refusals_in_the_document_and_the_inboxes(),
        refusals_in_the_messages(),
        refusals_in_the_message_details(),
        refusals_in_the_message_extras(),
    ]
    .concat();
    for (pointer, value, path, fragment) in cases {
        let (mailbox, _) = mailbox_at(1_000);
        let document = changed(&pointer, value);

        let problem = imported(&mailbox, &document).expect_err(&format!("{pointer} is refused"));

        assert_eq!(problem.path, path, "{pointer}: {problem}");
        assert!(problem.message.contains(path), "{pointer}: {problem}");
        assert!(problem.message.contains(fragment), "{pointer}: {problem}");
        assert_eq!(mailbox.addresses(), [], "{pointer} changed the mailbox");
    }
}

#[test]
fn a_long_value_of_the_wrong_kind_is_named_and_not_repeated() {
    let (mailbox, _) = mailbox_at(1_000);
    let content = "A".repeat(4_000);
    let file = json!({ "name": "invoice.txt", "contentType": "text/plain", "content": content });
    let attachments = "/inboxes/0/messages/0/attachments";
    let bytes = vec![73; 4_000];
    let cases = [
        (
            changed(attachments, Some(file)),
            "inboxes[0].messages[0].attachments is a long object, which isn't an array. Write a list with one object for each of the message's attachments.",
        ),
        (
            changed(
                attachments,
                Some(
                    json!([{ "name": "invoice.txt", "contentType": "text/plain", "content": bytes }]),
                ),
            ),
            "inboxes[0].messages[0].attachments[0].content is a long array, which isn't text. Write it as a JSON string.",
        ),
        (
            changed(attachments, Some(json!([content]))),
            "inboxes[0].messages[0].attachments[0] is a long text, which isn't an object. Write an attachment as an object.",
        ),
    ];

    for (document, message) in cases {
        let problem = imported(&mailbox, &document).expect_err("the value is refused");

        assert_eq!(problem.message, message);
    }
}

#[test]
fn base64_with_line_breaks_is_refused_with_the_form_to_write() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = changed(
        "/inboxes/0/messages/0/attachments",
        Some(json!([{
            "name": "invoice.txt", "contentType": "text/plain", "content": "SW52b2lj\nZSAxMDAx"
        }])),
    );

    let problem = imported(&mailbox, &document).expect_err("the line break is refused");

    assert_eq!(
        problem.message,
        "inboxes[0].messages[0].attachments[0].content isn't Base64. Write the file's bytes in Base64 with padding and no line breaks, such as SW52b2ljZSAxMDAx."
    );
}

#[test]
fn the_message_for_an_unknown_field_says_which_fields_there_are() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = changed("/inboxes/0/messages/1/importance", Some(json!("high")));

    let problem = imported(&mailbox, &document).expect_err("importance is refused");

    assert_eq!(
        problem.message,
        "inboxes[0].messages[1].importance isn't a field of a message. A message has id, from, to, cc, bcc, replyTo, subject, text, html, headers, attachments, receivedAt, read, source, and related."
    );
}

#[test]
fn the_message_for_an_unknown_field_of_a_header_or_an_attachment_says_which_fields_there_are() {
    let (mailbox, _) = mailbox_at(1_000);
    let header = changed(
        "/inboxes/0/messages/0/headers",
        Some(json!([{ "name": "x-order-id", "value": "1001", "folded": true }])),
    );
    let attachment = changed(
        "/inboxes/0/messages/0/attachments",
        Some(json!([{ "name": "a.txt", "contentType": "text/plain", "content": "", "size": 0 }])),
    );

    assert_eq!(
        imported(&mailbox, &header)
            .expect_err("folded is refused")
            .message,
        "inboxes[0].messages[0].headers[0].folded isn't a field of a header. A header has name and value."
    );
    assert_eq!(
        imported(&mailbox, &attachment)
            .expect_err("size is refused")
            .message,
        "inboxes[0].messages[0].attachments[0].size isn't a field of an attachment. An attachment has name, contentType, and content."
    );
}

/// The refusals for the hidden recipients, the reply-to addresses, the headers, and the
/// attachments of a message.
fn refusals_in_the_message_extras() -> Vec<Refusal> {
    let message = "/inboxes/0/messages/0";
    let file = |fields: Value| Some(json!([fields]));
    vec![
        (
            format!("{message}/bcc"),
            Some(json!(["drew"])),
            "inboxes[0].messages[0].bcc[0]",
            "no '@'",
        ),
        (
            format!("{message}/bcc"),
            Some(json!("drew@contoso.example")),
            "inboxes[0].messages[0].bcc",
            "isn't an array",
        ),
        (
            format!("{message}/replyTo"),
            Some(json!(["Support <support@contoso.example>"])),
            "inboxes[0].messages[0].replyTo[0]",
            "can't have",
        ),
        (
            format!("{message}/headers"),
            Some(json!({ "x-order-id": "1001" })),
            "inboxes[0].messages[0].headers",
            "isn't an array",
        ),
        (
            format!("{message}/headers"),
            Some(json!(["x-order-id: 1001"])),
            "inboxes[0].messages[0].headers[0]",
            "Write a header as an object",
        ),
        (
            format!("{message}/headers"),
            Some(json!([{ "name": " ", "value": "1001" }])),
            "inboxes[0].messages[0].headers[0].name",
            "is empty",
        ),
        (
            format!("{message}/headers"),
            Some(json!([{ "name": "x-order-id" }])),
            "inboxes[0].messages[0].headers[0].value",
            "is missing",
        ),
        (
            format!("{message}/headers"),
            Some(json!([{ "name": "x-order-id", "value": 1001 }])),
            "inboxes[0].messages[0].headers[0].value",
            "isn't text",
        ),
        (
            format!("{message}/attachments"),
            Some(json!("invoice.txt")),
            "inboxes[0].messages[0].attachments",
            "isn't an array",
        ),
        (
            format!("{message}/attachments"),
            file(json!({ "name": "", "contentType": "text/plain", "content": "" })),
            "inboxes[0].messages[0].attachments[0].name",
            "is empty",
        ),
        (
            format!("{message}/attachments"),
            file(json!({ "name": "invoice.txt", "content": "" })),
            "inboxes[0].messages[0].attachments[0].contentType",
            "is missing",
        ),
        (
            format!("{message}/attachments"),
            file(json!({ "name": "invoice.txt", "contentType": "text/plain" })),
            "inboxes[0].messages[0].attachments[0].content",
            "is missing",
        ),
        (
            format!("{message}/attachments"),
            file(
                json!({ "name": "invoice.txt", "contentType": "text/plain", "content": "Invoice 1001" }),
            ),
            "inboxes[0].messages[0].attachments[0].content",
            "isn't Base64. Write the file's bytes in Base64 with padding and no line breaks, such as SW52b2ljZSAxMDAx.",
        ),
    ]
}

#[test]
fn a_document_gives_a_message_its_bcc_reply_to_headers_and_attachments() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = json!({ "inboxes": [{
        "address": ALEX,
        "messages": [{
            "from": SENDER,
            "to": [],
            "bcc": [" Alex.Lee@Contoso.Example "],
            "replyTo": ["support@contoso.example"],
            "subject": "Invoice",
            "text": "t",
            "headers": [{ "name": "x-order-id", "value": "1001" }],
            "attachments": [{
                "name": "invoice.txt",
                "contentType": "text/plain",
                "content": "SW52b2ljZSAxMDAx"
            }]
        }]
    }] });

    imported(&mailbox, &document).expect("the document imports");

    let message = mailbox.get(ALEX, 1).expect("the message is in the inbox");
    assert_eq!(message.to, Vec::<String>::new());
    assert_eq!(message.bcc, ["Alex.Lee@Contoso.Example"]);
    assert_eq!(message.reply_to, ["support@contoso.example"]);
    assert_eq!(
        message.headers,
        [("x-order-id".to_owned(), "1001".to_owned())]
    );
    assert_eq!(
        message.attachments,
        [Attachment::new("invoice.txt", "text/plain", "Invoice 1001")]
    );
}

#[test]
fn an_export_writes_the_optional_fields_only_for_a_message_that_has_them() {
    let (mailbox, _) = mailbox_at(1_000);
    mailbox
        .deliver(
            Draft::new("orders", SENDER, "Invoice", "See the file.")
                .to(ALEX)
                .bcc(BLAIR)
                .reply_to("support@contoso.example")
                .header("x-order-id", "1001")
                .attach(Attachment::new("invoice.txt", "text/plain", "Invoice 1001")),
        )
        .expect("delivered");

    let exported = Value::Object(mailbox.document());

    let shared = json!({
        "id": 1,
        "from": SENDER,
        "to": [ALEX],
        "cc": [],
        "replyTo": ["support@contoso.example"],
        "subject": "Invoice",
        "text": "See the file.",
        "headers": [{ "name": "x-order-id", "value": "1001" }],
        "attachments": [{
            "name": "invoice.txt",
            "contentType": "text/plain",
            "content": "SW52b2ljZSAxMDAx"
        }],
        "receivedAt": "1970-01-01T00:16:40Z",
        "read": false,
        "source": "orders"
    });
    let mut hidden = shared.clone();
    hidden["bcc"] = json!([BLAIR]);
    assert_eq!(
        exported,
        json!({ "inboxes": [
            { "address": ALEX, "messages": [shared] },
            { "address": BLAIR, "messages": [hidden] }
        ] })
    );
    let visible = serde_json::to_string(&exported["inboxes"][0]).expect("JSON");
    assert_eq!(visible.matches(BLAIR).count(), 0, "{visible}");
}

#[test]
fn an_export_with_every_optional_field_imports_back_unchanged() {
    let (mailbox, _) = mailbox_at(MARCH_1);
    mailbox
        .deliver(
            Draft::new("orders", SENDER, "Invoice", "See the file.")
                .to(ALEX)
                .bcc(BLAIR)
                .bcc("drew.kim@contoso.example")
                .reply_to("support@contoso.example")
                .header("x-order-id", "1001")
                .header("x-order-id", "1002")
                .attach(Attachment::new("invoice.txt", "text/plain", "Invoice 1001"))
                .attach(Attachment::new("empty.bin", "", Vec::new()))
                .attach(Attachment::new(
                    "bytes.bin",
                    "application/octet-stream",
                    vec![0, 159, 255, 10],
                )),
        )
        .expect("delivered");
    mailbox
        .deliver(Draft::new("orders", SENDER, "Hidden", "t").bcc(BLAIR))
        .expect("a draft with only a bcc recipient is delivered");
    let exported = Value::Object(mailbox.document());

    let (copy, _) = mailbox_at(5_000);
    imported(&copy, &exported).expect("the export imports");

    assert_eq!(Value::Object(copy.document()), exported);
    for (address, id) in [(ALEX, 1), (BLAIR, 1), (BLAIR, 2)] {
        assert_eq!(
            copy.get(address, id).expect("the copy"),
            mailbox.get(address, id).expect("the original")
        );
    }
}

#[test]
fn a_message_with_no_to_no_cc_and_no_bcc_address_is_refused() {
    let (mailbox, _) = mailbox_at(1_000);
    let document = changed("/inboxes/0/messages/0/to", Some(json!([])));
    let document = {
        let mut document = document;
        document["inboxes"][0]["messages"][0]["bcc"] = json!([]);
        document
    };

    let problem = imported(&mailbox, &document).expect_err("the message has no recipients");

    assert_eq!(problem.path, "inboxes[0].messages[0].to");
    assert!(
        problem.message.contains("'cc' and 'bcc' add no one"),
        "{problem}"
    );
}

#[test]
fn an_address_listed_twice_in_any_case_is_refused_at_its_second_listing() {
    let (mailbox, _) = mailbox_at(1_000);
    let mut document = base();
    document["inboxes"]
        .as_array_mut()
        .expect("an array")
        .push(json!({ "address": "ALEX.Lee@contoso.example" }));

    let problem = imported(&mailbox, &document).expect_err("the duplicate is refused");

    assert_eq!(problem.path, "inboxes[1].address");
    assert!(problem.message.contains("inboxes[0]"), "{problem}");
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn a_document_with_a_good_inbox_and_a_bad_one_imports_neither() {
    let (mailbox, _) = mailbox_at(1_000);
    let mut document = base();
    document["inboxes"]
        .as_array_mut()
        .expect("an array")
        .push(json!({ "address": BLAIR, "colour": "red" }));

    let problem = imported(&mailbox, &document).expect_err("the second inbox is refused");

    assert_eq!(problem.path, "inboxes[1].colour");
    assert_eq!(mailbox.addresses(), []);
}

#[test]
fn a_refused_import_of_several_inboxes_leaves_every_inbox_that_was_there_as_it_was() {
    let (mailbox, _) = mailbox_at(1_000);
    for to in [ALEX, ALEX, BLAIR] {
        mailbox
            .deliver(Draft::new("monitor", SENDER, "Kept", "t").to(to))
            .expect("delivered");
    }
    mailbox.mark_read(ALEX, 2).expect("a message is read");
    let before = mailbox.document();
    let good = |address: &str| {
        json!({ "address": address, "messages": [
            { "from": SENDER, "subject": "Replacement", "text": "t" }
        ] })
    };
    let bad = json!({ "address": "sam@contoso.example", "colour": "red" });

    for (order, inboxes) in [
        (
            "the bad inbox last",
            vec![good(ALEX), good(BLAIR), bad.clone()],
        ),
        (
            "the bad inbox first",
            vec![bad.clone(), good(ALEX), good(BLAIR)],
        ),
        ("the bad inbox between", vec![good(ALEX), bad, good(BLAIR)]),
    ] {
        let document = json!({ "inboxes": inboxes });

        let problem = imported(&mailbox, &document).expect_err("one inbox is refused");

        assert!(problem.path.ends_with(".colour"), "{order}: {problem}");
        assert_eq!(
            mailbox.document(),
            before,
            "{order}: the refused import changed an inbox that was there"
        );
    }
}
