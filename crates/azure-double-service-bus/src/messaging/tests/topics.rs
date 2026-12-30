//! Topics as a connection sees them: which subscriptions get a copy of a message, what a rule
//! does to the copy, and what the rule manager and a deleted entity answer.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use azure_double_amqp::serde_amqp::{Value, to_vec};
use azure_double_amqp::types::definitions::{AmqpError, ErrorCondition};
use azure_double_amqp::types::messaging::{
    Accepted, ApplicationProperties, Data, MessageId, Outcome, Properties,
};
use azure_double_amqp::types::primitives::{Binary, OrderedMap, SimpleValue, Symbol};
use azure_double_amqp::{Direction, Handler as _, Link, Message};
use azure_double_provider::Origins;
use azure_double_provider::http::StatusCode;
use azure_double_state::Precondition;
use serde_json::{Value as Json, json};

use super::{
    HOST, HOUR, Session, add_namespace, after_other, annotation, asking, assert_not_found,
    assert_refused_before, body_of, bus, cancel, field, identified, key, living, management, now,
    numbered, put, receiver, refusal, schedule, seconds, sender, session, with_action,
};
use crate::bus::{Bus, Contents, Entity, Namespace, Queue, Topic, TopicContents, entity_key};
use crate::management::map;
use crate::messages::{DESCRIPTION, LOCK_LOST, REASON};
use crate::namespaces::{delete_queue, put_queue};
use crate::rules::{Rule, from_arm};
use crate::topics::{delete_subscription, put_subscription, put_topic};

const EVENTS: &str = "/events";

fn rule(name: &str, properties: &Json) -> Rule {
    from_arm(name, properties, UNIX_EPOCH).unwrap()
}

fn sql(name: &str, filter: &str) -> Rule {
    rule(name, &json!({"sqlFilter": {"sqlExpression": filter}}))
}

fn acting(name: &str, filter: &str, action: &str) -> Rule {
    let properties = json!({
        "sqlFilter": {"sqlExpression": filter},
        "action": {"sqlExpression": action},
    });
    rule(name, &properties)
}

/// Adds the topic `events` to `orders`, which drops a repeated message ID for 20 seconds when
/// `duplicates`, with a subscription for each name and its rules.
fn add_topic(bus: &Bus, duplicates: bool, subscriptions: Vec<(&str, Vec<Rule>)>) {
    let topic = Topic {
        id: "/namespaces/orders/topics/events".to_owned(),
        name: "events".to_owned(),
        default_ttl: None,
        max_size_megabytes: 1024,
        requires_duplicate_detection: duplicates,
        duplicate_window: seconds(20),
        enable_batched_operations: true,
        support_ordering: true,
        created: UNIX_EPOCH,
        updated: UNIX_EPOCH,
    };
    bus.entities
        .put(
            &key(bus, "events"),
            Entity::Topic(TopicContents::new(topic)),
            Precondition::Absent,
        )
        .unwrap();
    for (name, rules) in subscriptions {
        add_subscription(bus, name, rules);
    }
}

/// Adds a subscription of `events` that locks for 30 seconds, delivers at most twice, and
/// dead-letters a message whose filter fails.
fn add_subscription(bus: &Bus, name: &str, rules: Vec<Rule>) {
    let mut contents = Contents::new(Queue {
        id: format!("/namespaces/orders/topics/events/subscriptions/{name}"),
        name: name.to_owned(),
        lock_duration: seconds(30),
        max_delivery_count: 2,
        dead_letter_on_expiry: false,
        requires_duplicate_detection: false,
        duplicate_window: seconds(0),
        default_ttl: None,
        dead_letter_on_filter_exceptions: true,
        enable_batched_operations: true,
        created: UNIX_EPOCH,
        updated: UNIX_EPOCH,
    });
    contents.rules = Arc::new(rules);
    bus.change_topic(&key(bus, "events"), |topic, _, _| {
        Arc::make_mut(&mut topic.subscriptions).insert(name.to_owned(), contents.clone());
    })
    .unwrap();
}

fn everything() -> Vec<Rule> {
    vec![Rule::default_rule(UNIX_EPOCH)]
}

fn subscription(name: &str) -> String {
    format!("{EVENTS}/Subscriptions/{name}")
}

/// A message with the body and ID `id` and the application properties `properties`.
fn carrying(id: &str, properties: Vec<(&str, SimpleValue)>) -> Message {
    let mut application = OrderedMap::new();
    for (name, value) in properties {
        application.insert(name.to_owned(), value);
    }
    let ids = Properties {
        message_id: Some(MessageId::String(id.to_owned())),
        ..Properties::default()
    };
    let mut bytes = to_vec(&ids).unwrap();
    bytes.extend(to_vec(&ApplicationProperties(application)).unwrap());
    bytes.extend(to_vec(&Data(Binary::from(id.as_bytes().to_vec()))).unwrap());
    Message::decode(&bytes).unwrap()
}

/// Each message a new connection receives and completes at `address`, in order.
fn drain(bus: &Arc<Bus>, address: &str) -> Vec<azure_double_amqp::Delivery> {
    let mut session = session(bus);
    let to = receiver(address);
    session.attach(&to).unwrap();
    let received = session.fetch(&to, 100);
    for delivery in &received {
        let outcome = session.settle(&to, &delivery.tag, Outcome::Accepted(Accepted {}));
        assert!(outcome.is_accepted());
    }
    received
}

fn bodies(bus: &Arc<Bus>, address: &str) -> Vec<String> {
    drain(bus, address).iter().map(body_of).collect()
}

fn assert_no_messages<T>(messages: &[T]) {
    assert_eq!(messages.len(), 0);
}

fn publish(bus: &Arc<Bus>, messages: Vec<Message>) {
    let mut session = session(bus);
    let from = sender(EVENTS);
    session.attach(&from).unwrap();
    for message in messages {
        assert!(session.transfer(&from, message).is_accepted());
    }
}

fn application(delivery: &azure_double_amqp::Delivery, name: &str) -> Option<SimpleValue> {
    let message = Message::decode(&delivery.message.bare).unwrap();
    message.application_properties?.0.get(name).cloned()
}

fn text(value: &str) -> SimpleValue {
    SimpleValue::String(value.to_owned())
}

#[test]
fn each_subscription_numbers_and_locks_its_own_copy() {
    let bus = bus();
    add_topic(&bus, false, vec![("audit", everything())]);
    publish(&bus, vec![identified("first", b"first")]);
    add_subscription(&bus, "billing", everything());
    publish(&bus, vec![identified("second", b"second")]);

    let audit = drain(&bus, &subscription("audit"));
    let audit: Vec<_> = audit.iter().map(numbered).collect();
    assert_eq!(audit, [("first".to_owned(), 1), ("second".to_owned(), 2)]);
    let late = drain(&bus, &subscription("billing"));
    assert_eq!(late.len(), 1);
    assert_eq!(numbered(&late[0]), ("second".to_owned(), 1));
    assert_eq!(
        annotation(&late[0], "x-opt-enqueue-sequence-number"),
        Value::Long(2)
    );
}

#[test]
fn a_copy_is_settled_only_through_its_own_subscription() {
    let bus = bus();
    add_topic(
        &bus,
        false,
        vec![("audit", everything()), ("billing", everything())],
    );
    publish(&bus, vec![identified("first", b"first")]);
    let mut session = session(&bus);
    let audit = Link::new(0, 1, Direction::ToClient, Some(subscription("audit")));
    let billing = Link::new(0, 2, Direction::ToClient, Some(subscription("billing")));
    for link in [&audit, &billing] {
        session.attach(link).unwrap();
    }
    let held = session.fetch(&audit, 1).remove(0);
    let other = session.fetch(&billing, 1).remove(0);
    assert_ne!(held.tag, other.tag);

    let (condition, _) =
        refusal(session.settle(&billing, &held.tag, Outcome::Accepted(Accepted {})));
    assert_eq!(condition, ErrorCondition::Custom(Symbol::from(LOCK_LOST)));
    for (link, copy) in [(&audit, &held), (&billing, &other)] {
        let settled = session.settle(link, &copy.tag, Outcome::Accepted(Accepted {}));
        assert!(settled.is_accepted());
    }
}

#[test]
fn a_correlation_filter_selects_by_every_property_it_names() {
    let bus = bus();
    let both = json!({"correlationFilter": {"label": null, "messageId": "red-large",
        "properties": {"color": "red", "size": "large"}}});
    add_topic(&bus, false, vec![("s", vec![rule("both", &both)])]);
    let message =
        |id, color, size| carrying(id, vec![("color", text(color)), ("size", text(size))]);
    publish(
        &bus,
        vec![
            message("red-large", "red", "large"),
            message("red-large", "red", "small"),
            message("other", "red", "large"),
            carrying("red-large", vec![("color", text("red"))]),
        ],
    );
    assert_eq!(bodies(&bus, &subscription("s")), ["red-large"]);
}

/// A `char`, bytes, and a `ulong` over the largest `long` are compared, listed and copied as the
/// client sent them.
#[test]
fn a_correlation_filter_tells_values_of_every_type_apart() {
    let over = |more: u64| SimpleValue::Ulong((1 << 63) + more);
    let bytes = |byte: u8| SimpleValue::Binary(Binary::from(vec![byte]));
    for (wanted, other) in [
        (SimpleValue::Char('A'), SimpleValue::Char('B')),
        (over(1), over(2)),
        (bytes(1), bytes(2)),
    ] {
        let bus = bus();
        add_topic(&bus, false, vec![("s", vec![])]);
        let node = management(&subscription("s"), 2);
        let mut manager = session(&bus);
        manager.attach(&node).unwrap();
        let description = map(vec![
            (
                "correlation-filter",
                map(vec![(
                    "properties",
                    map(vec![("grade", Value::from(wanted.clone()))]),
                )]),
            ),
            (
                "sql-rule-action",
                map(vec![(
                    "expression",
                    Value::String("SET copy = grade".to_owned()),
                )]),
            ),
        ]);
        let request = asking(
            "add-rule",
            vec![
                ("rule-name", Value::String("graded".to_owned())),
                ("rule-description", description),
            ],
        );
        assert_eq!(manager.request(&node, &request).unwrap().code, 200);
        let listed = manager.request(&node, &list_rules(0, 100)).unwrap();
        let shown = format!("{:?}", listed.body);
        assert!(
            shown.contains(&format!("{:?}", Value::from(wanted.clone()))),
            "{shown}"
        );

        publish(
            &bus,
            vec![
                carrying("other", vec![("grade", other)]),
                carrying("wanted", vec![("grade", wanted.clone())]),
            ],
        );
        let received = drain(&bus, &subscription("s"));
        assert_eq!(received.iter().map(body_of).collect::<Vec<_>>(), ["wanted"]);
        assert_eq!(application(&received[0], "copy"), Some(wanted));
    }
}

#[test]
fn each_rule_with_an_action_gives_a_copy_of_its_own() {
    let bus = bus();
    let rules = vec![
        sql("plain", "size > 1"),
        sql("same", "size > 2"),
        acting("double", "size > 1", "SET size = size * 2; REMOVE color"),
        acting("never", "size > 100", "SET size = 0"),
    ];
    add_topic(&bus, false, vec![("s", rules), ("raw", everything())]);
    let sent = vec![("size", SimpleValue::Int(3)), ("color", text("red"))];
    publish(&bus, vec![carrying("m", sent)]);

    let copies = drain(&bus, &subscription("s"));
    let read = |name| -> Vec<_> { copies.iter().map(|copy| application(copy, name)).collect() };
    assert_eq!(read("RuleName"), [None, Some(text("double"))]);
    assert_eq!(read("color"), [Some(text("red")), None]);
    assert_eq!(read("size")[0], Some(SimpleValue::Int(3)));
    assert_eq!(read("size")[1], Some(SimpleValue::Int(6)));
    assert_eq!(body_of(&copies[1]), "m");
    // The change is the subscription's alone.
    let raw = drain(&bus, &subscription("raw"));
    assert_eq!(application(&raw[0], "size"), Some(SimpleValue::Int(3)));
}

#[test]
fn an_action_that_sets_a_system_property_keeps_the_rest_of_the_message() {
    let bus = bus();
    let rules = vec![acting("label", "1=1", "SET sys.Label = 'new'")];
    add_topic(&bus, false, vec![("s", rules)]);
    let ids = Properties {
        message_id: Some(MessageId::Ulong(7)),
        correlation_id: Some(MessageId::Ulong(8)),
        ..Properties::default()
    };
    let bytes = [
        to_vec(&ids).unwrap(),
        to_vec(&Data(Binary::from(b"work".to_vec()))).unwrap(),
    ]
    .concat();
    publish(&bus, vec![Message::decode(&bytes).unwrap()]);

    let copies = drain(&bus, &subscription("s"));
    assert_eq!(copies.len(), 1);
    assert_eq!(body_of(&copies[0]), "work");
    let copy = Message::decode(&copies[0].message.bare).unwrap();
    let properties = copy.properties.unwrap();
    assert_eq!(properties.subject.as_deref(), Some("new"));
    assert_eq!(properties.message_id, Some(MessageId::Ulong(7)));
    assert_eq!(properties.correlation_id, Some(MessageId::Ulong(8)));
}

#[test]
fn a_filter_that_fails_dead_letters_only_when_the_subscription_says_so() {
    let bus = bus();
    let failing = || vec![sql("divide", "1 / zero = 1")];
    add_topic(
        &bus,
        false,
        vec![("keeps", failing()), ("drops", failing())],
    );
    bus.change(&format!("{}/drops", key(&bus, "events")), |contents, _| {
        Arc::make_mut(&mut contents.queue).dead_letter_on_filter_exceptions = false;
    })
    .unwrap();
    publish(
        &bus,
        vec![carrying("m", vec![("zero", SimpleValue::Int(0))])],
    );

    for name in ["keeps", "drops"] {
        assert_no_messages(&bodies(&bus, &subscription(name)));
    }
    let dead = |name| drain(&bus, &format!("{}/$deadletterqueue", subscription(name)));
    let kept = dead("keeps");
    assert_eq!(kept.len(), 1);
    assert_eq!(application(&kept[0], REASON), Some(text("FilterException")));
    assert_eq!(
        application(&kept[0], DESCRIPTION),
        Some(text("Attempted to divide by zero."))
    );
    assert_no_messages(&dead("drops"));
}

#[test]
fn a_scheduled_message_reaches_the_subscriptions_that_exist_when_it_is_due() {
    let bus = bus();
    add_topic(&bus, false, vec![("early", everything())]);
    let mut session = session(&bus);
    let node = management(EVENTS, 2);
    session.attach(&node).unwrap();
    let scheduled = session
        .request(&node, &schedule(&[("kept", 60), ("cancelled", 60)]))
        .unwrap();
    assert_eq!(scheduled.code, 200);
    assert_eq!(session.request(&node, &cancel(&[2])).unwrap().code, 200);
    assert_not_found(&session.request(&node, &cancel(&[99])).unwrap());
    assert_no_messages(&bodies(&bus, &subscription("early")));

    add_subscription(&bus, "late", everything());
    now(&bus, 60);
    for name in ["early", "late"] {
        assert_eq!(bodies(&bus, &subscription(name)), ["kept"]);
    }
}

#[test]
fn a_topics_message_is_canceled_once() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    let node = management(EVENTS, 2);
    session.attach(&node).unwrap();
    let request = schedule(&[("canceled", 60)]);
    assert_eq!(session.request(&node, &request).unwrap().code, 200);
    assert_eq!(session.request(&node, &cancel(&[1])).unwrap().code, 200);
    assert_not_found(&session.request(&node, &cancel(&[1])).unwrap());
    assert_refused_before(&session.request(&node, &cancel(&[1])).unwrap(), 1);
    now(&bus, 60);
    assert_refused_before(&session.request(&node, &cancel(&[1])).unwrap(), 1);
    assert_no_messages(&bodies(&bus, &subscription("s")));
}

#[test]
fn a_topic_cancels_no_number_that_a_refused_cancel_named() {
    // The number 5 is of a message that was sent active, and the topic gave no message 99.
    for (numbers, bad) in [(&[1, 99][..], 99), (&[5, 1], 5), (&[1, 1], 1), (&[1, 2], 2)] {
        let bus = bus();
        add_topic(&bus, false, vec![("s", everything())]);
        let mut session = session(&bus);
        let node = management(EVENTS, 2);
        session.attach(&node).unwrap();
        let request = schedule(&[("1", 60), ("2", 60), ("3", 60), ("4", 60)]);
        assert_eq!(session.request(&node, &request).unwrap().code, 200);
        publish(&bus, vec![carrying("active", Vec::new())]);
        assert_eq!(session.request(&node, &cancel(&[2])).unwrap().code, 200);
        assert_not_found(&session.request(&node, &cancel(numbers)).unwrap());
        for number in numbers {
            let refused = session.request(&node, &cancel(&[*number])).unwrap();
            assert_refused_before(&refused, *number);
        }
        // This refusal leaves the other number free.
        let refused = session.request(&node, &cancel(&[3, bad])).unwrap();
        assert_refused_before(&refused, bad);
        assert_eq!(session.request(&node, &cancel(&[3, 4])).unwrap().code, 200);
        now(&bus, 60);
        assert_eq!(bodies(&bus, &subscription("s")), ["active", "1"]);
    }
}

#[test]
fn a_topic_finds_no_scheduled_message_after_its_time() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    let node = management(EVENTS, 2);
    session.attach(&node).unwrap();
    let scheduled = session.request(&node, &schedule(&[("due", 60)])).unwrap();
    assert_eq!(scheduled.code, 200);
    now(&bus, 60);

    assert_not_found(&session.request(&node, &cancel(&[1])).unwrap());
    assert_eq!(bodies(&bus, &subscription("s")), ["due"]);
}

#[test]
fn a_subscription_schedules_and_cancels_nothing() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    let node = management(&subscription("s"), 2);
    session.attach(&node).unwrap();
    for request in [schedule(&[("m", 60)]), cancel(&[1])] {
        let answer = session.request(&node, &request).unwrap();
        assert_eq!(answer.code, 500);
        assert_eq!(
            answer.description.as_deref(),
            Some("The service was unable to process the request; please retry the operation.")
        );
    }
}

#[test]
fn an_action_that_sets_no_time_to_live_dead_letters_its_copy() {
    let bus = bus();
    let rules = vec![acting("ttl", "1=1", "SET sys.TimeToLive = 'garbage'")];
    add_topic(&bus, false, vec![("s", rules)]);
    publish(&bus, vec![carrying("m", Vec::new())]);

    assert_no_messages(&bodies(&bus, &subscription("s")));
    let dead = drain(&bus, &format!("{}/$deadletterqueue", subscription("s")));
    assert_eq!(dead.len(), 1);
    assert_eq!(application(&dead[0], "RuleName"), Some(text("ttl")));
    assert_eq!(
        application(&dead[0], REASON),
        Some(text("RuleActionException"))
    );
    assert_eq!(
        application(&dead[0], DESCRIPTION),
        Some(text("String was not recognized as a valid TimeSpan."))
    );
}

#[test]
fn a_rules_name_replaces_the_messages_and_an_actions_name_replaces_the_rules() {
    let bus = bus();
    let rules = |action| vec![acting("r", "1=1", action)];
    let subscriptions = vec![
        ("rule", rules("SET a = 1")),
        ("action", rules("SET RuleName = 'mine'")),
    ];
    add_topic(&bus, false, subscriptions);
    publish(
        &bus,
        vec![carrying("m", vec![("RuleName", text("theirs"))])],
    );

    for (name, expected) in [("rule", "r"), ("action", "mine")] {
        let copies = drain(&bus, &subscription(name));
        assert_eq!(copies.len(), 1);
        assert_eq!(application(&copies[0], "RuleName"), Some(text(expected)));
    }
}

#[test]
fn a_topic_drops_a_repeated_message_id_for_every_subscription() {
    let bus = bus();
    add_topic(&bus, true, vec![("a", everything()), ("b", everything())]);
    publish(&bus, vec![identified("One", b"1"), identified("one", b"2")]);
    now(&bus, 21);
    publish(&bus, vec![identified("one", b"3")]);
    for name in ["a", "b"] {
        assert_eq!(bodies(&bus, &subscription(name)), ["1", "3"]);
    }
}

#[test]
fn an_expired_copy_is_dropped_from_a_subscription_that_keeps_none() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    publish(&bus, vec![living(identified("m", b"m"), 10)]);
    now(&bus, 11);
    assert_no_messages(&bodies(&bus, &subscription("s")));
    let dead = format!("{}/$deadletterqueue", subscription("s"));
    assert_no_messages(&bodies(&bus, &dead));
}

fn add_rule(name: &str, expression: &str) -> Message {
    let filter = map(vec![("expression", Value::String(expression.to_owned()))]);
    asking(
        "add-rule",
        vec![
            ("rule-name", Value::String(name.to_owned())),
            ("rule-description", map(vec![("sql-filter", filter)])),
        ],
    )
}

/// A setting that the rule would not have is refused, as Resource Manager refuses it.
#[test]
fn the_rule_manager_refuses_a_setting_it_does_not_apply() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", vec![])]);
    let mut session = session(&bus);
    let node = management(&subscription("s"), 2);
    session.attach(&node).unwrap();
    let text = |text: &str| Value::String(text.to_owned());
    let sql = || map(vec![("expression", text("1=1"))]);
    let to = || map(vec![("to", text("x"))]);
    for description in [
        vec![("sql-filter", text("1=1"))],
        vec![("sql-filter", sql()), ("correlation-filter", to())],
        vec![("sql-filter", sql()), ("other", text("x"))],
        vec![
            ("sql-filter", sql()),
            ("sql-rule-action", text("SET a = 1")),
        ],
        vec![(
            "correlation-filter",
            map(vec![("to", text("x")), ("label", Value::Int(5))]),
        )],
        vec![(
            "correlation-filter",
            map(vec![("to", text("x")), ("subject", text("y"))]),
        )],
        vec![
            ("sql-filter", sql()),
            (
                "sql-rule-action",
                map(vec![
                    ("expression", text("SET a = 1")),
                    ("parameters", map(vec![("@a", Value::Int(1))])),
                ]),
            ),
        ],
    ] {
        let shown = format!("{description:?}");
        let request = asking(
            "add-rule",
            vec![
                ("rule-name", text("r")),
                ("rule-description", map(description)),
            ],
        );
        let answer = session.request(&node, &request).unwrap();
        assert_eq!(answer.code, 500, "{shown}");
    }
    let listed = session.request(&node, &list_rules(0, 100)).unwrap();
    assert_eq!(listed.code, 204);
}

fn remove_rule(name: &str) -> Message {
    asking(
        "remove-rule",
        vec![("rule-name", Value::String(name.to_owned()))],
    )
}

fn list_rules(skip: i32, top: i32) -> Message {
    asking(
        "enumerate-rules",
        vec![("skip", Value::Int(skip)), ("top", Value::Int(top))],
    )
}

#[test]
fn the_rule_manager_adds_lists_and_removes_rules() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    let node = management(&subscription("s"), 2);
    session.attach(&node).unwrap();
    let mut code = |request: &Message| session.request(&node, request).unwrap().code;
    assert_eq!(code(&add_rule("Red", "color = 'red'")), 200);
    assert_eq!(code(&add_rule("red", "1=1")), 409);
    assert_eq!(code(&add_rule("broken", "color = ")), 500);
    assert_eq!(code(&remove_rule("missing")), 404);
    assert_eq!(code(&remove_rule("$default")), 200);
    assert_eq!(code(&list_rules(1, 100)), 204);

    let listed = session.request(&node, &list_rules(0, 100)).unwrap();
    let Value::List(listed) = field(&listed, "rules") else {
        panic!("the rules aren't a list");
    };
    assert_eq!(listed.len(), 1);
    publish(
        &bus,
        vec![
            carrying("red", vec![("color", text("red"))]),
            carrying("blue", vec![("color", text("blue"))]),
        ],
    );
    assert_eq!(bodies(&bus, &subscription("s")), ["red"]);
}

#[test]
fn only_a_subscription_serves_rule_requests() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    for (handle, address) in [(2, "/new"), (3, EVENTS)] {
        let node = management(address, handle);
        session.attach(&node).unwrap();
        for request in [add_rule("r", "1=1"), remove_rule("r"), list_rules(0, 1)] {
            let answer = session.request(&node, &request).unwrap();
            assert_eq!(answer.code, 501, "{address}");
        }
    }
}

#[test]
fn a_link_that_no_entity_serves_is_refused() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    let mut refused = |link: Link| session.attach(&link).unwrap_err().condition;
    let not_found = || AmqpError::NotFound.into();
    assert_eq!(refused(receiver(EVENTS)), not_found());
    assert_eq!(refused(receiver(&subscription("missing"))), not_found());
    assert_eq!(refused(receiver("/new/Subscriptions/s")), not_found());
    assert_eq!(
        refused(sender(&subscription("s"))),
        AmqpError::NotAllowed.into()
    );
}

#[test]
fn a_link_to_a_deleted_topic_ends() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    let (from, to) = (sender(EVENTS), receiver(&subscription("s")));
    for link in [&from, &to] {
        session.attach(link).unwrap();
        session.check(link).unwrap();
    }
    now(&bus, HOUR / 2);
    bus.entities
        .delete(&key(&bus, "events"), Precondition::None)
        .unwrap();
    for link in [&from, &to] {
        let ended = session.check(link).unwrap_err();
        assert_eq!(ended.condition, AmqpError::NotFound.into());
    }
}

/// Attaches a sender and a receiver of the queue `new`, a receiver of each of the subscriptions `s`
/// and `other` of `events`, and a sender to `events`, in this order.
fn attach_to_all(session: &mut Session) -> [Link; 5] {
    let subscriptions = ["s", "other"].map(subscription);
    let links = [
        (Direction::FromClient, "/new"),
        (Direction::ToClient, "/new"),
        (Direction::ToClient, &subscriptions[0]),
        (Direction::ToClient, &subscriptions[1]),
        (Direction::FromClient, EVENTS),
    ];
    let mut handle = 10;
    links.map(|(direction, address)| {
        handle += 1;
        let link = Link::new(0, handle, direction, Some(address.to_owned()));
        session.attach(&link).unwrap();
        session.check(&link).unwrap();
        link
    })
}

#[test]
fn a_link_ends_with_its_queue_or_its_subscription_alone() {
    let bus = bus();
    add_topic(
        &bus,
        false,
        vec![("s", everything()), ("other", everything())],
    );
    let mut session = session(&bus);
    let links = attach_to_all(&mut session);
    let namespace = bus.namespace("orders").unwrap();
    delete_queue(&bus, &namespace, "new");
    delete_subscription(&bus, &namespace, "events", "s");
    let ended = links.map(|link| session.check(&link).is_err());
    assert_eq!(ended, [true, true, true, false, false]);
}

/// The status of an update of the subscription `a` that sets `maxDeliveryCount` to `count`.
fn update(bus: &Bus, count: u32) -> StatusCode {
    let namespace = bus.namespace("orders").unwrap();
    let body = json!({"properties": {
        "lockDuration": "PT30S",
        "maxDeliveryCount": count,
        "deadLetteringOnFilterEvaluationExceptions": true
    }});
    let body = body.to_string();
    let origins = Origins::default();
    put_subscription(bus, &namespace, "events", "a", body.as_bytes(), &origins).status()
}

#[test]
fn an_update_that_a_new_receiver_overtakes_is_refused() {
    let bus = bus();
    add_topic(&bus, false, vec![("a", everything())]);
    assert_eq!(update(&bus, 2), StatusCode::OK);
    let session = Rc::new(RefCell::new(session(&bus)));
    let to = receiver(&subscription("a"));
    let (other, link) = (Rc::clone(&session), to.clone());
    let status = after_other(
        move || other.borrow_mut().attach(&link).unwrap(),
        || update(&bus, 3),
    );
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    session.borrow_mut().check(&to).unwrap();
}

#[test]
fn a_receiver_that_an_update_overtakes_gets_the_new_settings() {
    let bus = bus();
    add_topic(&bus, false, vec![("a", everything())]);
    assert_eq!(update(&bus, 2), StatusCode::OK);
    let session = session(&bus);
    // The update comes after the attach found the subscription, and before it counts as a receiver.
    let mut node = session.node_of(&receiver(&subscription("a"))).unwrap();
    assert_eq!(update(&bus, 3), StatusCode::OK);
    bus.receive_from(&mut node).unwrap();
    assert!(bus.ended(&node).is_none());
    assert_eq!(update(&bus, 4), StatusCode::NOT_IMPLEMENTED);
}

#[test]
fn an_update_that_changes_a_subscription_in_use_is_refused() {
    let bus = bus();
    add_topic(&bus, false, vec![("a", everything()), ("b", everything())]);
    // Every setting has the value that Resource Manager gives it from here on.
    assert_eq!(update(&bus, 2), StatusCode::OK);
    publish(&bus, vec![identified("held", b"work")]);
    let mut session = session(&bus);
    let to = receiver(&subscription("a"));
    let other = Link::new(0, 2, Direction::ToClient, Some(subscription("b")));
    let dead = Link::new(
        0,
        3,
        Direction::ToClient,
        Some(format!("{}/$deadletterqueue", subscription("a"))),
    );
    for link in [&to, &other] {
        session.attach(link).unwrap();
    }
    let held = session.fetch(&to, 1).remove(0);

    // The same settings change nothing, so the update succeeds.
    assert_eq!(update(&bus, 2), StatusCode::OK);
    assert_eq!(update(&bus, 3), StatusCode::NOT_IMPLEMENTED);
    session.check(&to).unwrap();
    let completed = session.settle(&to, &held.tag, Outcome::Accepted(Accepted {}));
    assert!(completed.is_accepted());

    // The receiver holds no lock now, but its link is open.
    assert_eq!(update(&bus, 3), StatusCode::NOT_IMPLEMENTED);
    // The lock of a closed link stays until it ends.
    publish(&bus, vec![identified("left", b"work")]);
    assert_eq!(session.fetch(&to, 1).len(), 1);
    session.detach(&to);
    assert_eq!(update(&bus, 3), StatusCode::NOT_IMPLEMENTED);
    session.attach(&dead).unwrap();
    bus.clock.set(bus.clock.now() + seconds(30), None).unwrap();
    assert_eq!(update(&bus, 3), StatusCode::NOT_IMPLEMENTED);
    session.detach(&dead);
    // The receiver of another subscription doesn't matter.
    assert_eq!(update(&bus, 3), StatusCode::OK);
    session.check(&other).unwrap();
}

#[test]
fn a_link_does_not_reach_an_entity_that_was_created_again_with_the_same_name() {
    let bus = bus();
    let all = || vec![("s", everything()), ("other", everything())];
    add_topic(&bus, false, all());
    let mut session = session(&bus);
    let links = attach_to_all(&mut session);
    let manager = Link::new(
        0,
        20,
        Direction::FromClient,
        Some(format!("{}/$management", subscription("s"))),
    );
    session.attach(&manager).unwrap();
    let namespace = bus.namespace("orders").unwrap();
    delete_queue(&bus, &namespace, "new");
    bus.entities
        .delete(&key(&bus, "events"), Precondition::None)
        .unwrap();
    assert_eq!(create_queue(&bus, &namespace, "new"), StatusCode::OK);
    add_topic(&bus, false, all());

    // Each call comes before the connection asks whether the link's entity still exists.
    for link in [&links[0], &links[4]] {
        let (condition, _) = refusal(session.transfer(link, identified("old", b"old")));
        assert_eq!(condition, AmqpError::NotFound.into());
    }
    session.request(&manager, &remove_rule("$Default")).unwrap();
    send(&bus, "new", "kept");
    publish(&bus, vec![identified("kept", b"kept")]);
    for link in &links[1..4] {
        assert_eq!(session.fetch(link, 10).len(), 0);
    }
    for link in links.iter().chain([&manager]) {
        let ended = session.check(link).unwrap_err();
        assert_eq!(ended.condition, AmqpError::NotFound.into());
    }
    for address in ["/new", &subscription("s"), &subscription("other")] {
        assert_eq!(drain(&bus, address).len(), 1, "{address}");
    }
}

#[test]
fn a_send_that_a_new_topic_of_the_same_name_overtakes_fails() {
    let bus = bus();
    add_topic(&bus, false, vec![("s", everything())]);
    let mut session = session(&bus);
    let from = Link::new(0, 11, Direction::FromClient, Some(EVENTS.to_owned()));
    session.attach(&from).unwrap();
    let other = Arc::clone(&bus);
    let sent = after_other(
        move || {
            let events = key(&other, "events");
            other.entities.delete(&events, Precondition::None).unwrap();
            add_topic(&other, false, vec![("s", everything())]);
        },
        || session.transfer(&from, identified("old", b"old")),
    );
    assert_eq!(refusal(sent).0, AmqpError::NotFound.into());
    assert_eq!(drain(&bus, &subscription("s")).len(), 0);
}

#[test]
fn a_link_ends_with_its_namespace_also_when_the_same_names_are_created_again() {
    let bus = bus();
    add_topic(
        &bus,
        false,
        vec![("s", everything()), ("other", everything())],
    );
    let mut session = session(&bus);
    let links = attach_to_all(&mut session);
    bus.delete_namespace(&bus.namespace("orders").unwrap());
    add_namespace(&bus, "orders", "second");
    let recreated = bus.namespace("orders").unwrap();
    assert_eq!(create_queue(&bus, &recreated, "new"), StatusCode::OK);
    add_topic(
        &bus,
        false,
        vec![("s", everything()), ("other", everything())],
    );
    let ended = links.map(|link| session.check(&link).is_err());
    assert_eq!(ended, [true; 5]);
}

#[test]
fn a_new_link_on_an_open_connection_needs_a_signature_of_the_recreated_namespace() {
    let bus = bus();
    let mut session = session(&bus);
    let resource = format!("sb://{HOST}/");
    let old = bus.namespace("orders").unwrap();
    assert_eq!(create_queue(&bus, &old, "kept"), StatusCode::OK);
    session.attach(&sender("/kept")).unwrap();
    bus.delete_namespace(&old);
    let gone = session.attach(&receiver("/kept")).unwrap_err();
    assert_eq!(gone.condition, AmqpError::NotFound.into());

    let new = Namespace {
        keys: ["new-primary".to_owned(), "new-secondary".to_owned()],
        operation: "second".to_owned(),
        ..Namespace::clone(&old)
    };
    bus.namespaces
        .put("orders", new, Precondition::Absent)
        .unwrap();
    let recreated = bus.namespace("orders").unwrap();
    assert_eq!(create_queue(&bus, &recreated, "kept"), StatusCode::OK);
    let links = [sender("/kept"), receiver("/kept"), management("/kept", 2)];
    for link in &links {
        let refused = session.attach(link).unwrap_err();
        assert_eq!(refused.condition, AmqpError::UnauthorizedAccess.into());
    }
    assert_eq!(put(&mut session, &resource, "orders-primary", HOUR), 401);
    assert!(session.attach(&links[0]).is_err());

    let queue = format!("sb://{HOST}/kept");
    assert_eq!(put(&mut session, &queue, "new-primary", HOUR), 202);
    for link in &links {
        session.attach(link).unwrap();
    }
    let other = session.attach(&sender("/other")).unwrap_err();
    assert_eq!(other.condition, AmqpError::UnauthorizedAccess.into());
}

/// Creates a topic named `name` in `namespace` as Resource Manager does, and returns the status.
fn create_topic(bus: &Bus, namespace: &Namespace, name: &str) -> StatusCode {
    put_topic(bus, namespace, name, b"{}").status()
}

/// Creates a queue named `name` in `namespace` as Resource Manager does, and returns the status.
fn create_queue(bus: &Bus, namespace: &Namespace, name: &str) -> StatusCode {
    put_queue(bus, namespace, name, b"{}").status()
}

/// Sends a message with the ID `id` to the entity `name` of `orders`.
fn send(bus: &Arc<Bus>, name: &str, id: &str) {
    let mut session = session(bus);
    let from = sender(&format!("/{name}"));
    session.attach(&from).unwrap();
    let outcome = session.transfer(&from, identified(id, id.as_bytes()));
    assert!(outcome.is_accepted());
}

/// Runs `first` before the first write of `second`, and checks at every later write of `second`
/// that no other request can see the entity that `second` creates, as one could then use it.
fn loses_its_name(
    bus: &Arc<Bus>,
    first: impl FnOnce(&Arc<Bus>) + 'static,
    is_visible: impl Fn(&Bus) -> bool + 'static,
    second: impl FnOnce() -> StatusCode,
) {
    let other = Arc::clone(bus);
    let mut first = Some(first);
    let refused = with_action(
        move || {
            if let Some(first) = first.take() {
                first(&other);
            }
            assert!(!is_visible(&other));
        },
        second,
    );
    assert_eq!(refused, StatusCode::BAD_REQUEST);
}

#[test]
fn a_queue_keeps_its_name_and_messages_when_a_topic_is_created_at_the_same_time() {
    let bus = bus();
    let namespace = bus.namespace("orders").unwrap();
    let (at_first, at_check) = (Arc::clone(&namespace), Arc::clone(&namespace));
    loses_its_name(
        &bus,
        move |bus| {
            assert_eq!(create_queue(bus, &at_first, "shared"), StatusCode::OK);
            send(bus, "shared", "kept");
        },
        move |bus| bus.topic(&at_check, "shared").is_some(),
        || create_topic(&bus, &namespace, "shared"),
    );
    assert!(bus.topic(&namespace, "shared").is_none());
    assert_eq!(bodies(&bus, "/shared"), ["kept"]);
}

#[test]
fn a_topic_keeps_its_name_when_a_queue_is_created_at_the_same_time() {
    let bus = bus();
    let namespace = bus.namespace("orders").unwrap();
    let (at_first, at_check) = (Arc::clone(&namespace), Arc::clone(&namespace));
    loses_its_name(
        &bus,
        move |bus| assert_eq!(create_topic(bus, &at_first, "shared"), StatusCode::OK),
        move |bus| bus.queue(&at_check, "shared").is_some(),
        || create_queue(&bus, &namespace, "shared"),
    );
    assert!(bus.queue(&namespace, "shared").is_none());
    assert!(bus.topic(&namespace, "shared").is_some());
}

#[test]
fn a_namespace_created_during_the_delete_of_an_earlier_one_keeps_its_queues_and_topics() {
    let bus = bus();
    let namespace = bus.namespace("orders").unwrap();
    assert_eq!(create_topic(&bus, &namespace, "events"), StatusCode::OK);
    let other = Arc::clone(&bus);
    after_other(
        move || {
            add_namespace(&other, "orders", "second");
            let namespace = other.namespace("orders").unwrap();
            assert_eq!(create_queue(&other, &namespace, "old"), StatusCode::OK);
            assert_eq!(create_topic(&other, &namespace, "events"), StatusCode::OK);
            send(&other, "old", "kept");
        },
        || bus.delete_namespace(&namespace),
    );
    let recreated = bus.namespace("orders").unwrap();
    assert_eq!(recreated.operation, "second");
    assert!(bus.topic(&recreated, "events").is_some());
    assert!(bus.queue(&recreated, "new").is_none());
    assert_eq!(bodies(&bus, "/old"), ["kept"]);
    let earlier = entity_key(&namespace, "");
    let entities = bus.entities.snapshot();
    assert!(!entities.iter().any(|(key, _)| key.starts_with(&earlier)));
}

#[test]
fn a_create_leaves_a_name_alone_that_other_requests_deleted_and_may_create_again() {
    let bus = bus();
    let namespace = bus.namespace("orders").unwrap();
    let key = entity_key(&namespace, "shared");
    assert_eq!(create_queue(&bus, &namespace, "shared"), StatusCode::OK);
    delete_queue(&bus, &namespace, "shared");
    let other = Arc::clone(&bus);
    let kept = after_other(
        move || {
            let namespace = other.namespace("orders").unwrap();
            create_queue(&other, &namespace, "shared");
        },
        || bus.keeps(&key),
    );
    assert!(kept);
    assert_eq!(create_queue(&bus, &namespace, "shared"), StatusCode::OK);
    send(&bus, "shared", "kept");
    assert!(bus.keeps(&key));
    assert_eq!(bodies(&bus, "/shared"), ["kept"]);
}

#[test]
fn a_queue_or_topic_created_during_the_delete_of_its_namespace_is_gone_with_it() {
    for create in [create_queue, create_topic] {
        let bus = bus();
        let namespace = bus.namespace("orders").unwrap();
        let (other, deleted) = (Arc::clone(&bus), Arc::clone(&namespace));
        let status = after_other(
            move || other.delete_namespace(&deleted),
            || create(&bus, &namespace, "late"),
        );
        assert_eq!(status, StatusCode::NOT_FOUND);
        add_namespace(&bus, "orders", "second");
        assert!(!bus.has_entity("orders", "late"));
        assert!(bus.entities.get(&entity_key(&namespace, "late")).is_none());
    }
}
