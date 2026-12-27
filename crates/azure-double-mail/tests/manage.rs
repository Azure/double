//! Drives the mail system through its management operations, as the management API and the
//! `azure-double mail` commands do: list an inbox, show and read a message, delete it, list the
//! addresses, and import and export a mail document. The replies here are the JSON that the
//! generic management routes return for these operations. The tests call the provider in process,
//! so the server's own checks (for example of the request body and its headers) are in the
//! `azure-double` crate's `mail` tests.

use std::time::{Duration, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_mail::{Attachment, Draft, Mail, Mailbox};
use azure_double_provider::{Manage, ManagementError, Origins, Output, Provider, Reply};
use serde_json::{Map, Value, json};

const ALEX: &str = "alex.lee@contoso.example";
const BLAIR: &str = "blair.ng@contoso.example";
const CASEY: &str = "casey.diaz@contoso.example";
const DREW: &str = "drew.kim@contoso.example";
const SENDER: &str = "azure-noreply@contoso.example";
const SEED: &str = include_str!("seed/contoso.json");

/// 2025-03-01T09:00:00Z, when the clock starts.
const MARCH_1: u64 = 1_740_819_600;

/// A mail provider on a mailbox, and the handles a test uses to deliver as an emulator would.
struct Fixture {
    mail: Mail,
    mailbox: Mailbox,
    clock: ServiceClock,
}

fn fixture() -> Fixture {
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock
        .set(UNIX_EPOCH + Duration::from_secs(MARCH_1), None)
        .expect("the clock is set");
    let mailbox = Mailbox::with_clock(clock.clone());
    Fixture {
        mail: Mail::new(mailbox.clone()),
        mailbox,
        clock,
    }
}

impl Fixture {
    /// Delivers a message to `to` from the monitor, `minutes` after the clock started.
    fn send(&self, to: &str, subject: &str, minutes: u64) {
        self.clock
            .set(
                UNIX_EPOCH + Duration::from_secs(MARCH_1 + minutes * 60),
                None,
            )
            .expect("the clock is set");
        self.mailbox
            .deliver(Draft::new("monitor", SENDER, subject, format!("Body of {subject}")).to(to))
            .expect("delivered");
    }

    fn call(&self, operation: &'static str, input: &Value) -> Result<Reply, ManagementError> {
        let input: &Map<String, Value> = input.as_object().expect("the input is an object");
        self.mail.manage(&Manage {
            operation,
            input,
            if_match: None,
            origins: &Origins::default(),
        })
    }

    /// The items of a list reply, as the JSON the management API returns.
    fn list(&self, operation: &'static str, input: &Value) -> Vec<Value> {
        match self.call(operation, input) {
            Ok(Reply::List(records)) => records
                .into_iter()
                .map(|record| {
                    assert_eq!(record.version, None, "{operation} sends no etag");
                    Value::Object(record.fields)
                })
                .collect(),
            other => panic!("{operation} lists: {other:?}"),
        }
    }

    /// The item of an item reply, as the JSON the management API returns.
    fn item(&self, operation: &'static str, input: &Value) -> Value {
        match self.call(operation, input) {
            Ok(Reply::Item(record)) => {
                assert_eq!(record.version, None, "{operation} sends no etag");
                Value::Object(record.fields)
            }
            other => panic!("{operation} returns an item: {other:?}"),
        }
    }

    /// The error a call fails with.
    fn refusal(&self, operation: &'static str, input: &Value) -> ManagementError {
        match self.call(operation, input) {
            Err(error) => error,
            Ok(reply) => panic!("{operation} {input} succeeded: {reply:?}"),
        }
    }
}

fn ids(messages: &[Value]) -> Vec<u64> {
    messages
        .iter()
        .map(|message| message["id"].as_u64().expect("an id"))
        .collect()
}

#[test]
fn the_operations_are_the_mail_commands_over_the_management_api() {
    let declared: Vec<(String, String, &str)> = fixture()
        .mail
        .management()
        .iter()
        .map(|operation| {
            (
                operation.command(),
                operation.method.to_string(),
                operation.path,
            )
        })
        .collect();

    let expected = [
        ("azure-double mail list", "GET", "/mail/{address}/messages"),
        (
            "azure-double mail show",
            "GET",
            "/mail/{address}/messages/{id}",
        ),
        (
            "azure-double mail read",
            "POST",
            "/mail/{address}/messages/{id}/read",
        ),
        (
            "azure-double mail delete",
            "DELETE",
            "/mail/{address}/messages/{id}",
        ),
        ("azure-double mail address list", "GET", "/mail/addresses"),
        ("azure-double mail import", "POST", "/mail"),
        ("azure-double mail export", "GET", "/mail"),
    ];
    assert_eq!(
        declared,
        expected.map(|(command, method, path)| (command.to_owned(), method.to_owned(), path))
    );
}

#[test]
fn a_list_summarizes_each_message_newest_first_as_the_management_api_returns_it() {
    let fixture = fixture();
    fixture
        .mailbox
        .deliver(
            Draft::new("monitor", SENDER, "CPU is high", "The CPU is at 97%.")
                .to(ALEX)
                .cc(BLAIR)
                .related("/subscriptions/1/alerts/cpu"),
        )
        .expect("delivered");
    fixture.send(ALEX, "Second", 5);

    let messages = fixture.list("mail-list", &json!({ "address": ALEX }));

    assert_eq!(
        messages,
        [
            json!({
                "id": 2, "from": SENDER, "to": [ALEX], "subject": "Second",
                "receivedAt": "2025-03-01T09:05:00Z", "read": false, "source": "monitor"
            }),
            json!({
                "id": 1, "from": SENDER, "to": [ALEX], "subject": "CPU is high",
                "receivedAt": "2025-03-01T09:00:00Z", "read": false, "source": "monitor",
                "related": "/subscriptions/1/alerts/cpu"
            }),
        ]
    );
}

#[test]
fn a_list_pages_by_the_smallest_id_it_returned() {
    let fixture = fixture();
    for number in 1..=5 {
        fixture.send(ALEX, &format!("Message {number}"), number);
    }
    let inbox = |extra: Value| {
        let mut input = json!({ "address": ALEX });
        input
            .as_object_mut()
            .expect("an object")
            .extend(extra.as_object().expect("an object").clone());
        ids(&fixture.list("mail-list", &input))
    };

    assert_eq!(inbox(json!({ "limit": 2 })), [5, 4]);
    assert_eq!(inbox(json!({ "limit": 2, "before": 4 })), [3, 2]);
    assert_eq!(inbox(json!({ "limit": 2, "before": 2 })), [1]);
    assert_eq!(inbox(json!({ "before": 1 })), Vec::<u64>::new());
}

#[test]
fn a_list_holds_fifty_messages_unless_a_limit_says_otherwise() {
    let fixture = fixture();
    for number in 1..=60 {
        fixture.send(ALEX, &format!("Message {number}"), 0);
    }

    let page = ids(&fixture.list("mail-list", &json!({ "address": ALEX })));

    assert_eq!(page.len(), 50);
    assert_eq!((page[0], page[49]), (60, 11));
    let all = ids(&fixture.list("mail-list", &json!({ "address": ALEX, "limit": 200 })));
    assert_eq!(all.len(), 60);
}

#[test]
fn a_limit_or_cursor_out_of_range_is_refused_with_the_range() {
    let fixture = fixture();
    let cases = [
        (json!({ "address": ALEX, "limit": 0 }), "limit", "1 and 200"),
        (
            json!({ "address": ALEX, "limit": 201 }),
            "limit",
            "1 and 200",
        ),
        (
            json!({ "address": ALEX, "limit": -5 }),
            "limit",
            "1 and 200",
        ),
        (json!({ "address": ALEX, "before": 0 }), "before", "from 1"),
        (json!({ "address": ALEX, "before": -3 }), "before", "from 1"),
    ];
    for (input, name, fragment) in cases {
        let error = fixture.refusal("mail-list", &input);

        assert_eq!(
            (error.status.as_u16(), error.code),
            (400, "InvalidInput"),
            "{input}"
        );
        assert!(error.message.contains(name), "{input}: {error}");
        assert!(error.message.contains(fragment), "{input}: {error}");
    }
}

#[test]
fn an_address_without_an_inbox_lists_nothing_and_a_bad_address_is_refused() {
    let fixture = fixture();

    assert_eq!(
        fixture.list("mail-list", &json!({ "address": BLAIR })),
        Vec::<Value>::new()
    );

    let error = fixture.refusal("mail-list", &json!({ "address": "blair" }));
    assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
    assert_eq!(
        error.message,
        "The address 'blair' isn't an email address: it has no '@'. Use an address such as name@contoso.example."
    );
}

#[test]
fn show_returns_the_whole_message_and_leaves_out_what_it_lacks() {
    let fixture = fixture();
    fixture
        .mailbox
        .deliver(
            Draft::new("monitor", SENDER, "CPU is high", "The CPU is at 97%.")
                .to(ALEX)
                .cc(BLAIR)
                .html("<p>The CPU is at <b>97%</b>.</p>")
                .related("/subscriptions/1/alerts/cpu"),
        )
        .expect("delivered");
    fixture.send(ALEX, "Plain", 1);

    let rich = fixture.item(
        "mail-show",
        &json!({ "address": "  Alex.Lee@Contoso.Example ", "id": "1" }),
    );
    let plain = fixture.item("mail-show", &json!({ "address": ALEX, "id": "2" }));

    assert_eq!(
        rich,
        json!({
            "id": 1, "from": SENDER, "to": [ALEX], "cc": [BLAIR], "subject": "CPU is high",
            "text": "The CPU is at 97%.", "html": "<p>The CPU is at <b>97%</b>.</p>",
            "receivedAt": "2025-03-01T09:00:00Z", "read": false, "source": "monitor",
            "related": "/subscriptions/1/alerts/cpu"
        })
    );
    assert_eq!(
        plain,
        json!({
            "id": 2, "from": SENDER, "to": [ALEX], "cc": [], "subject": "Plain",
            "text": "Body of Plain", "receivedAt": "2025-03-01T09:01:00Z", "read": false,
            "source": "monitor"
        })
    );
}

#[test]
fn a_bcc_recipient_has_the_message_and_no_other_recipient_is_shown_a_bcc_address() {
    let fixture = fixture();
    fixture
        .mailbox
        .deliver(
            Draft::new("orders", SENDER, "Order 1001", "Your order shipped.")
                .to(ALEX)
                .to(BLAIR)
                .cc(CASEY)
                .bcc(DREW),
        )
        .expect("delivered");

    for address in [ALEX, BLAIR, CASEY, DREW] {
        let listed = fixture.list("mail-list", &json!({ "address": address }));
        assert_eq!(listed.len(), 1, "{address} has one copy");
        assert_eq!(listed[0]["subject"], "Order 1001", "{address}");
        let shown = fixture.item("mail-show", &json!({ "address": address, "id": "1" }));
        assert_eq!(shown["to"], json!([ALEX, BLAIR]), "{address}");
        assert_eq!(shown["cc"], json!([CASEY]), "{address}");
        if address == DREW {
            assert_eq!(shown["bcc"], json!([DREW]));
        } else {
            let read = fixture.item("mail-read", &json!({ "address": address, "id": "1" }));
            for reply in [&listed[0], &shown, &read] {
                assert_eq!(reply.get("bcc"), None, "{address}: {reply}");
                assert!(
                    !reply.to_string().contains(DREW),
                    "{address} is shown the bcc recipient: {reply}"
                );
            }
        }
    }
}

#[test]
fn show_returns_the_reply_to_addresses_the_headers_and_the_attachments_and_a_list_leaves_them_out()
{
    let fixture = fixture();
    fixture
        .mailbox
        .deliver(
            Draft::new("orders", SENDER, "Invoice 1001", "See the file.")
                .to(ALEX)
                .bcc(ALEX)
                .reply_to("support@contoso.example")
                .header("x-order-id", "1001")
                .attach(Attachment::new("invoice.txt", "text/plain", "Invoice 1001")),
        )
        .expect("delivered");

    let shown = fixture.item("mail-show", &json!({ "address": ALEX, "id": "1" }));
    let listed = fixture.list("mail-list", &json!({ "address": ALEX }));

    assert_eq!(
        shown,
        json!({
            "id": 1, "from": SENDER, "to": [ALEX], "cc": [], "bcc": [ALEX],
            "replyTo": ["support@contoso.example"], "subject": "Invoice 1001",
            "text": "See the file.",
            "headers": [{ "name": "x-order-id", "value": "1001" }],
            "attachments": [{
                "name": "invoice.txt", "contentType": "text/plain", "content": "SW52b2ljZSAxMDAx"
            }],
            "receivedAt": "2025-03-01T09:00:00Z", "read": false, "source": "orders"
        })
    );
    assert_eq!(
        listed,
        [json!({
            "id": 1, "from": SENDER, "to": [ALEX], "subject": "Invoice 1001",
            "receivedAt": "2025-03-01T09:00:00Z", "read": false, "source": "orders"
        })]
    );
}

#[test]
fn a_message_with_every_optional_field_has_the_fields_and_kinds_show_declares() {
    let fixture = fixture();
    fixture
        .mailbox
        .deliver(
            Draft::new("orders", SENDER, "Invoice 1001", "See the file.")
                .bcc(ALEX)
                .reply_to("support@contoso.example")
                .header("x-order-id", "1001")
                .attach(Attachment::new("invoice.txt", "text/plain", "Invoice 1001")),
        )
        .expect("delivered");
    let operations = fixture.mail.management();

    for id in ["mail-show", "mail-read"] {
        let operation = operations
            .iter()
            .find(|operation| operation.id == id)
            .expect("the operation is declared");
        let Output::Item(fields) = operation.output else {
            panic!("{id} declares no item");
        };
        let reply = fixture.item(id, &json!({ "address": ALEX, "id": "1" }));
        let object = reply.as_object().expect("a reply is an object");
        for name in ["bcc", "replyTo", "headers", "attachments"] {
            let field = fields
                .iter()
                .find(|field| field.name == name)
                .unwrap_or_else(|| panic!("{id} declares '{name}'"));
            assert!(!field.required, "{id}: '{name}' is optional");
            assert!(
                field.kind.accepts(&object[name]),
                "{id}: '{name}' is declared {} but the reply has {}",
                field.kind.name(),
                object[name]
            );
        }
        for name in object.keys() {
            assert!(
                fields.iter().any(|field| field.name == name),
                "{id}: the reply has '{name}', which the operation doesn't declare"
            );
        }
    }
}

#[test]
fn a_message_that_isnt_there_is_not_found_and_an_id_that_isnt_a_number_is_refused() {
    let fixture = fixture();
    fixture.send(ALEX, "Only", 0);

    for operation in ["mail-show", "mail-read", "mail-delete"] {
        let missing = fixture.refusal(operation, &json!({ "address": ALEX, "id": "7" }));
        assert_eq!(
            (missing.status.as_u16(), missing.code),
            (404, "NotFound"),
            "{operation}"
        );
        assert!(
            missing.message.contains(ALEX) && missing.message.contains("message 7"),
            "{operation}: {missing}"
        );
        let nowhere = fixture.refusal(operation, &json!({ "address": BLAIR, "id": "1" }));
        assert_eq!(nowhere.code, "NotFound", "{operation}");

        for id in ["abc", "-1", "0", "1.5", "", "99999999999999999999999"] {
            let bad = fixture.refusal(operation, &json!({ "address": ALEX, "id": id }));
            assert_eq!(
                (bad.status.as_u16(), bad.code),
                (400, "InvalidInput"),
                "{operation} {id:?}"
            );
            assert!(
                bad.message.contains("message id"),
                "{operation} {id:?}: {bad}"
            );
            assert!(
                bad.message.contains(&format!("'{id}'")),
                "{operation} {id:?}: {bad}"
            );
        }
    }
}

#[test]
fn read_marks_the_message_read_and_reading_again_changes_nothing() {
    let fixture = fixture();
    fixture.send(ALEX, "First", 0);
    fixture.send(ALEX, "Second", 1);

    for _ in 0..2 {
        let read = fixture.item("mail-read", &json!({ "address": ALEX, "id": "1" }));
        assert_eq!(read["id"], 1);
        assert_eq!(read["read"], true);
        assert_eq!(read["text"], "Body of First");
    }

    let listed = fixture.list("mail-list", &json!({ "address": ALEX }));
    assert_eq!(
        listed
            .iter()
            .map(|message| message["read"].clone())
            .collect::<Vec<_>>(),
        [json!(false), json!(true)]
    );
    assert_eq!(
        fixture.list("mail-address-list", &json!({})),
        [json!({ "address": ALEX, "messages": 2, "unread": 1 })]
    );
}

#[test]
fn delete_removes_the_message_and_deleting_again_is_not_found() {
    let fixture = fixture();
    fixture.send(ALEX, "First", 0);
    fixture.send(ALEX, "Second", 1);

    let deleted = fixture.call("mail-delete", &json!({ "address": ALEX, "id": "1" }));

    assert!(matches!(deleted, Ok(Reply::Nothing)), "{deleted:?}");
    assert_eq!(
        ids(&fixture.list("mail-list", &json!({ "address": ALEX }))),
        [2]
    );
    let again = fixture.refusal("mail-delete", &json!({ "address": ALEX, "id": "1" }));
    assert_eq!((again.status.as_u16(), again.code), (404, "NotFound"));
    assert_eq!(
        fixture
            .refusal("mail-show", &json!({ "address": ALEX, "id": "1" }))
            .code,
        "NotFound"
    );
}

#[test]
fn the_address_list_counts_each_inbox_in_address_order() {
    let fixture = fixture();
    fixture.send(BLAIR, "For Blair", 0);
    fixture.send(ALEX, "For Alex", 1);
    fixture.send(ALEX, "For Alex again", 2);
    fixture.item("mail-read", &json!({ "address": ALEX, "id": "2" }));

    assert_eq!(
        fixture.list("mail-address-list", &json!({})),
        [
            json!({ "address": ALEX, "messages": 2, "unread": 1 }),
            json!({ "address": BLAIR, "messages": 1, "unread": 1 }),
        ]
    );
}

#[test]
fn an_import_fills_the_inboxes_and_an_export_reads_them_back() {
    let fixture = fixture();
    let seed: Value = serde_json::from_str(SEED).expect("the seed is JSON");

    let stored = fixture.item("mail-import", &json!({ "document": seed }));

    assert_eq!(stored, json!({ "inboxes": 2, "messages": 2 }));
    assert_eq!(
        ids(&fixture.list("mail-list", &json!({ "address": ALEX }))),
        [5, 1]
    );
    let exported = fixture.item("mail-export", &json!({}));
    assert_eq!(
        exported,
        Value::Object(fixture.mailbox.document()),
        "the reply is the mail document itself, so 'mail export' output imports as it is"
    );
    let replayed = fixture.item("mail-import", &json!({ "document": exported }));
    assert_eq!(replayed, stored);
    assert_eq!(
        fixture.item("mail-export", &json!({})),
        exported,
        "the export imports back unchanged"
    );
}

#[test]
fn an_import_with_a_bad_field_is_refused_with_its_path_and_changes_nothing() {
    let fixture = fixture();
    fixture.send(ALEX, "Kept", 0);
    let document = json!({ "inboxes": [{ "address": BLAIR, "colour": "red" }] });

    let error = fixture.refusal("mail-import", &json!({ "document": document }));

    assert_eq!((error.status.as_u16(), error.code), (400, "InvalidInput"));
    assert_eq!(
        error.message,
        "inboxes[0].colour isn't a field of an inbox. An inbox has address and messages."
    );
    assert_eq!(
        fixture.list("mail-address-list", &json!({})),
        [json!({ "address": ALEX, "messages": 1, "unread": 1 })]
    );
}

#[test]
fn no_mail_operation_keeps_versions() {
    let mail = fixture().mail;
    let unversioned = mail.unversioned_operations();
    for operation in mail.management() {
        assert!(
            !operation.takes_if_match(!unversioned.contains(&operation.id)),
            "'{}' offers an If-Match check that nothing honors",
            operation.command()
        );
    }
}

#[test]
fn each_reply_has_the_fields_and_kinds_its_operation_declares() {
    let fixture = fixture();
    fixture
        .mailbox
        .deliver(
            Draft::new("monitor", SENDER, "CPU is high", "The CPU is at 97%.")
                .to(ALEX)
                .cc(BLAIR)
                .html("<p>The CPU is at <b>97%</b>.</p>")
                .related("/subscriptions/1/alerts/cpu"),
        )
        .expect("delivered");
    let calls = [
        ("mail-list", json!({ "address": ALEX })),
        ("mail-show", json!({ "address": ALEX, "id": "1" })),
        ("mail-read", json!({ "address": ALEX, "id": "1" })),
        ("mail-address-list", json!({})),
        ("mail-import", json!({ "document": { "inboxes": [] } })),
        ("mail-export", json!({})),
    ];
    let operations = fixture.mail.management();
    for (id, input) in calls {
        let operation = operations
            .iter()
            .find(|operation| operation.id == id)
            .expect("the operation is declared");
        let (Output::Item(fields) | Output::List(fields)) = operation.output else {
            panic!("{id} declares no output fields");
        };
        let replies: Vec<Value> = match fixture.call(id, &input) {
            Ok(Reply::Item(record)) => vec![Value::Object(record.fields)],
            Ok(Reply::List(records)) => records
                .into_iter()
                .map(|record| Value::Object(record.fields))
                .collect(),
            other => panic!("{id} replies with items: {other:?}"),
        };
        assert!(!replies.is_empty(), "{id} replied with nothing to check");

        for reply in replies {
            let object = reply.as_object().expect("a reply is an object");
            for field in fields {
                match object.get(field.name) {
                    Some(value) => assert!(
                        field.kind.accepts(value),
                        "{id}: '{}' is declared {} but the reply has {value}",
                        field.name,
                        field.kind.name()
                    ),
                    None => assert!(
                        !field.required,
                        "{id}: the required field '{}' is missing from {reply}",
                        field.name
                    ),
                }
            }
            for name in object.keys() {
                assert!(
                    fields.iter().any(|field| field.name == name),
                    "{id}: the reply has '{name}', which the operation doesn't declare"
                );
            }
        }
    }
}

#[test]
fn an_operation_the_provider_doesnt_declare_is_unknown() {
    let error = fixture().refusal("mail-purge", &json!({}));

    assert_eq!(
        (error.status.as_u16(), error.code),
        (404, "UnknownOperation")
    );
    assert!(error.message.contains("mail-purge"), "{error}");
}
