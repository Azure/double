use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_amqp::serde_amqp::{Value, to_vec};
use azure_double_amqp::types::definitions::{AmqpError, Error, ErrorCondition, Fields, LinkError};
use azure_double_amqp::types::messaging::AmqpSequence;
use azure_double_amqp::types::messaging::annotations::OwnedKey;
use azure_double_amqp::types::messaging::{
    Accepted, AmqpValue, ApplicationProperties, Data, Header, MessageAnnotations, MessageId,
    Modified, Outcome, Properties, Rejected, Released,
};
use azure_double_amqp::types::primitives::{
    Array, Binary, OrderedMap, SimpleValue, Symbol, Timestamp, Uuid,
};
use azure_double_amqp::{
    Delivery, Direction, Handler as _, Link, Message, Response, Status, TOKEN_TYPES,
};
use azure_double_provider::resources::{Admission, Resources};
use azure_double_state::{Precondition, Store};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use ring::hmac;
use serde_json::json;

use super::{BATCH_FORMAT, DEAD_LETTER, Session};
use crate::bus::{Bus, Contents, Entity, Namespace, Queue, State, Stored, entity_key};
use crate::management::{MESSAGE_NOT_FOUND, map};
use crate::messages::{DESCRIPTION, LOCK_LOST, REASON, guid_order};
use crate::namespaces::{delete_queue, put_queue};

mod topics;
mod wire;

const START: SystemTime = UNIX_EPOCH;
const HOST: &str = "orders.service-bus.azure-double.localhost";
const HOUR: u64 = 3600;

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

/// A bus with a stopped clock and the namespaces `orders` and `billing`, whose keys are their
/// names followed by `-primary` and `-secondary`. Each has the queues `new` and `old`, with a
/// lock of 30 seconds and at most two deliveries.
fn bus() -> Arc<Bus> {
    let clock = ServiceClock::new();
    clock.stop(None).unwrap();
    clock.set(START, None).unwrap();
    let mut bus = Bus::new(clock, Resources::default(), 7);
    Arc::get_mut(&mut bus).unwrap().entities = Store::with_yield_point(interleave);
    for name in ["orders", "billing"] {
        add_namespace(&bus, name, "first");
        for queue in ["new", "old"] {
            add_queue(&bus, name, queue);
        }
    }
    bus
}

/// Creates the namespace `name` with the operation `operation`, which no other namespace has.
fn add_namespace(bus: &Bus, name: &str, operation: &str) {
    let namespace = Namespace {
        id: format!("/namespaces/{name}"),
        name: name.to_owned(),
        location: "westus".to_owned(),
        sku: "Standard".to_owned(),
        tags: serde_json::Value::Null,
        keys: [format!("{name}-primary"), format!("{name}-secondary")],
        operation: operation.to_owned(),
        created: START,
        updated: START,
        admission: Admission::default(),
    };
    bus.namespaces
        .put(name, namespace, Precondition::Absent)
        .unwrap();
}

/// The store key of the queue or topic `entity` of the namespace `orders`.
fn key(bus: &Bus, entity: &str) -> String {
    entity_key(&bus.namespace("orders").unwrap(), entity)
}

fn add_queue(bus: &Bus, namespace: &str, name: &str) {
    let queue = Queue {
        id: format!("/namespaces/{namespace}/queues/{name}"),
        name: name.to_owned(),
        lock_duration: seconds(30),
        max_delivery_count: 2,
        dead_letter_on_expiry: true,
        requires_duplicate_detection: true,
        duplicate_window: seconds(20),
        default_ttl: None,
        dead_letter_on_filter_exceptions: false,
        enable_batched_operations: true,
        created: UNIX_EPOCH,
        updated: UNIX_EPOCH,
    };
    bus.entities
        .put(
            &entity_key(&bus.namespace(namespace).unwrap(), name),
            Entity::Queue(Contents::new(queue)),
            Precondition::Absent,
        )
        .unwrap();
}

/// Every queue, in the order of its key.
fn queues(bus: &Bus) -> Vec<Contents> {
    let entities = bus.entities.snapshot();
    let queues = entities
        .iter()
        .filter_map(|(_, entry)| match &*entry.value {
            Entity::Queue(contents) => Some(contents.clone()),
            Entity::Topic(_) => None,
        });
    queues.collect()
}

/// Every message of every queue, in the order of its queue and its sequence number.
fn messages(bus: &Bus) -> Vec<Arc<Stored>> {
    let queues = queues(bus);
    let messages = queues.iter().flat_map(|queue| queue.messages.values());
    messages.cloned().collect()
}

/// How many message IDs the queues remember to detect duplicates.
fn remembered(bus: &Bus) -> usize {
    queues(bus).iter().map(|queue| queue.seen.len()).sum()
}

type Action = Box<dyn FnMut()>;

thread_local! {
    /// What this thread runs at each point of a write where another request could come between.
    static BETWEEN: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn interleave() {
    if let Some(mut action) = BETWEEN.take() {
        action();
        // What the action itself writes runs nothing.
        BETWEEN.set(Some(action));
    }
}

/// Runs `request` with `action` at each point where another request could come between.
fn with_action<T>(action: impl FnMut() + 'static, request: impl FnOnce() -> T) -> T {
    BETWEEN.set(Some(Box::new(action)));
    let result = request();
    BETWEEN.set(None);
    result
}

/// Runs `request` with `other` once, just before the first write of `request`.
fn after_other<T>(other: impl FnOnce() + 'static, request: impl FnOnce() -> T) -> T {
    let mut other = Some(other);
    let action = move || {
        if let Some(other) = other.take() {
            other();
        }
    };
    with_action(action, request)
}

/// The numbers of messages in the queues that another request could see while `request` runs.
fn counts_during<T>(bus: &Arc<Bus>, request: impl FnOnce() -> T) -> Vec<usize> {
    let counts = Rc::new(RefCell::new(Vec::new()));
    let (seen, bus) = (Rc::clone(&counts), Arc::clone(bus));
    with_action(
        move || seen.borrow_mut().push(messages(&bus).len()),
        request,
    );
    counts.take()
}

/// The status of putting a signature over `resource`, made with `key`, that expires `expiry`
/// seconds after [`START`].
fn put(session: &mut Session, resource: &str, key: &str, expiry: u64) -> i32 {
    put_for(session, resource, resource, key, expiry).code
}

/// Puts a token signed for `resource` on `$cbs` for the node `audience`.
fn put_for(
    session: &mut Session,
    resource: &str,
    audience: &str,
    key: &str,
    expiry: u64,
) -> Status {
    let encode = |text: &str| utf8_percent_encode(text, NON_ALPHANUMERIC).to_string();
    let resource = encode(resource);
    let key = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
    let signature = hmac::sign(&key, format!("{resource}\n{expiry}").as_bytes());
    let signature = encode(&STANDARD.encode(signature));
    let token = format!(
        "SharedAccessSignature sr={resource}&sig={signature}&se={expiry}&skn=RootManageSharedAccessKey"
    );
    session.authorize(TOKEN_TYPES[0], &token, audience)
}

/// A connection to `orders` whose signature covers the whole namespace.
fn session(bus: &Arc<Bus>) -> Session {
    let mut session = Session::new(Arc::clone(bus));
    session.open(Some(HOST)).unwrap();
    let status = put(
        &mut session,
        &format!("sb://{HOST}/"),
        "orders-primary",
        HOUR,
    );
    assert_eq!(status, 202);
    session
}

fn sender(queue: &str) -> Link {
    Link::new(0, 0, Direction::FromClient, Some(queue.to_owned()))
}

fn receiver(queue: &str) -> Link {
    Link::new(0, 1, Direction::ToClient, Some(queue.to_owned()))
}

fn message() -> Message {
    Message::decode(&to_vec(&Data(Binary::from(b"work".to_vec()))).unwrap()).unwrap()
}

/// The condition and the description of a rejected outcome.
fn refusal(outcome: Outcome) -> (ErrorCondition, String) {
    let Outcome::Rejected(rejected) = outcome else {
        panic!("the outcome isn't a rejection: {outcome:?}");
    };
    let error = rejected.error.unwrap();
    (error.condition, error.description.unwrap_or_default())
}

#[test]
fn a_session_receiver_is_refused_rather_than_served_as_an_ordinary_one() {
    let mut session = session(&bus());
    let mut link = receiver("/new");
    link.filters = vec!["com.microsoft:session-filter".to_owned()];
    assert_eq!(
        session.attach(&link).unwrap_err().condition,
        AmqpError::NotAllowed.into()
    );
    assert_eq!(
        session.attach(&receiver("/missing")).unwrap_err().condition,
        AmqpError::NotFound.into()
    );
    session.attach(&receiver("/new")).unwrap();
}

#[test]
fn a_token_put_for_a_missing_entity_grants_nothing() {
    let mut session = Session::new(bus());
    session.open(Some(HOST)).unwrap();
    let resource = format!("sb://{HOST}/");
    let audience = format!("amqps://{HOST}:5671/missing");
    let status = put_for(&mut session, &resource, &audience, "orders-primary", HOUR);
    assert_eq!(status.code, 404);
    assert_eq!(
        session.attach(&receiver("/new")).unwrap_err().condition,
        AmqpError::UnauthorizedAccess.into()
    );
    let audience = format!("amqps://{HOST}:5671/new");
    let status = put_for(&mut session, &resource, &audience, "orders-primary", HOUR);
    assert_eq!(status.code, 202);
    session.attach(&receiver("/new")).unwrap();
}

#[test]
fn either_key_signs_until_the_signature_expires() {
    let bus = bus();
    let mut session = Session::new(Arc::clone(&bus));
    session.open(Some(HOST)).unwrap();
    let resource = format!("sb://{HOST}/");
    assert_eq!(put(&mut session, &resource, "orders-primary", HOUR), 202);
    assert_eq!(put(&mut session, &resource, "orders-secondary", HOUR), 202);
    assert_eq!(put(&mut session, &resource, "billing-primary", HOUR), 401);
    bus.clock.set(START + seconds(HOUR), None).unwrap();
    assert_eq!(put(&mut session, &resource, "orders-primary", HOUR), 401);
}

#[test]
fn a_signature_for_another_namespace_is_refused() {
    let mut session = Session::new(bus());
    session.open(Some(HOST)).unwrap();
    let billing = HOST.replace("orders", "billing");
    let status = put(
        &mut session,
        &format!("sb://{billing}/"),
        "billing-primary",
        HOUR,
    );
    assert_eq!(status, 401);
    assert_eq!(
        session.attach(&sender("/new")).unwrap_err().condition,
        AmqpError::UnauthorizedAccess.into()
    );
}

#[test]
fn a_signature_for_one_queue_opens_no_other() {
    let mut session = Session::new(bus());
    session.open(Some(HOST)).unwrap();
    let key = "orders-primary";
    assert_eq!(
        put(&mut session, &format!("sb://{HOST}/New"), key, HOUR),
        202
    );
    session.attach(&sender("/new")).unwrap();
    assert_eq!(
        session.attach(&receiver("/old")).unwrap_err().condition,
        AmqpError::UnauthorizedAccess.into()
    );
    assert_eq!(
        put(&mut session, &format!("sb://{HOST}/old"), key, HOUR),
        202
    );
    session.attach(&receiver("/old")).unwrap();
    session.attach(&sender("/new")).unwrap();
}

/// A message with the body `body` and the message ID `id`.
fn identified(id: &str, body: &[u8]) -> Message {
    let properties = Properties {
        message_id: Some(MessageId::String(id.to_owned())),
        ..Properties::default()
    };
    let mut bytes = to_vec(&properties).unwrap();
    bytes.extend(to_vec(&Data(Binary::from(body.to_vec()))).unwrap());
    Message::decode(&bytes).unwrap()
}

#[test]
fn a_partition_key_is_refused_by_name_and_not_stored() {
    let bus = bus();
    let mut session = session(&bus);
    let link = sender("/new");
    session.attach(&link).unwrap();
    let mut annotations = OrderedMap::new();
    annotations.insert(
        OwnedKey::Symbol(Symbol::from("x-opt-partition-key")),
        Value::String("key".to_owned()),
    );
    let mut keyed = message();
    keyed.annotations = Some(MessageAnnotations(annotations));
    let (condition, description) = refusal(session.transfer(&link, keyed));
    assert_eq!(condition, AmqpError::NotImplemented.into());
    assert!(description.contains("x-opt-partition-key"), "{description}");
    assert_eq!(messages(&bus).len(), 0);
}

#[test]
fn a_batch_stores_each_of_its_messages_in_order() {
    let bus = bus();
    let mut session = session(&bus);
    let (from, to) = (sender("/new"), receiver("/new"));
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    let mut payload = Vec::new();
    for id in ["first", "second"] {
        let inner = identified(id, id.as_bytes());
        payload.extend(to_vec(&Data(Binary::from(inner.bare().to_vec()))).unwrap());
    }
    let mut batch = Message::decode(&payload).unwrap();
    batch.format = 0x8001_3700;
    assert!(session.transfer(&from, batch).is_accepted());
    let deliveries = session.fetch(&to, 10);
    let bodies: Vec<_> = deliveries.iter().map(body_of).collect();
    assert_eq!(bodies, ["first", "second"]);
}

#[test]
fn a_duplicate_inside_the_window_is_dropped_whatever_its_case() {
    let bus = bus();
    let mut session = session(&bus);
    let (from, to) = (sender("/new"), receiver("/new"));
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    for id in ["same", "SAME"] {
        assert!(
            session
                .transfer(&from, identified(id, b"one"))
                .is_accepted()
        );
    }
    assert_eq!(session.fetch(&to, 10).len(), 1);
    bus.clock.set(START + seconds(21), None).unwrap();
    assert!(
        session
            .transfer(&from, identified("same", b"two"))
            .is_accepted()
    );
    assert_eq!(session.fetch(&to, 10).len(), 1);
}

#[test]
fn an_expired_message_moves_to_the_dead_letter_queue_with_its_reason() {
    let bus = bus();
    let mut session = session(&bus);
    let link = sender("/new");
    session.attach(&link).unwrap();
    let mut expiring = message();
    expiring.header = Some(Header {
        ttl: Some(3000),
        ..Header::default()
    });
    assert!(session.transfer(&link, expiring).is_accepted());
    bus.clock.set(START + seconds(6), None).unwrap();
    let main = Link::new(0, 1, Direction::ToClient, Some("/new".to_owned()));
    let dead = Link::new(
        0,
        2,
        Direction::ToClient,
        Some("/new/$DeadLetterQueue".to_owned()),
    );
    session.attach(&main).unwrap();
    session.attach(&dead).unwrap();
    assert_eq!(session.fetch(&main, 10), []);
    let deliveries = session.fetch(&dead, 10);
    assert_eq!(deliveries.len(), 1);
    let letter = Message::decode(&deliveries[0].message.bare).unwrap();
    let properties = letter.application_properties.unwrap();
    assert_eq!(
        properties.0.get("DeadLetterReason"),
        Some(&SimpleValue::String("TTLExpiredException".to_owned()))
    );
}

#[test]
fn a_message_isnt_stored_in_a_deleted_queue() {
    let bus = bus();
    let mut session = session(&bus);
    let link = sender("/new");
    session.attach(&link).unwrap();
    bus.entities
        .delete(&key(&bus, "new"), Precondition::None)
        .unwrap();
    let (condition, _) = refusal(session.transfer(&link, message()));
    assert_eq!(condition, AmqpError::NotFound.into());
    assert_eq!(messages(&bus).len(), 0);
}

#[test]
fn a_link_does_not_reach_a_queue_that_was_created_again_with_the_same_name() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0).tag;
    for link in [&from, &to, &node] {
        session.check(link).unwrap();
    }
    let namespace = bus.namespace("orders").unwrap();
    delete_queue(&bus, &namespace, "new");
    add_queue(&bus, "orders", "new");
    let (mut other, other_from, other_to, _) = attached(&bus);
    assert!(other.transfer(&other_from, message()).is_accepted());

    // Each call comes before the connection asks whether the link's queue still exists.
    let (condition, _) = refusal(session.transfer(&from, message()));
    assert_eq!(condition, AmqpError::NotFound.into());
    assert_eq!(session.fetch(&to, 10), []);
    for outcome in [
        Outcome::Accepted(Accepted {}),
        Outcome::Released(Released {}),
    ] {
        let (condition, _) = refusal(session.settle(&to, &held, outcome));
        assert_eq!(condition, AmqpError::NotFound.into());
    }
    let status = ("disposition-status", Value::String("completed".to_owned()));
    let fields = vec![("lock-tokens", guids(&[&held])), status];
    let completed = session.request(&node, &asking("update-disposition", fields));
    assert_eq!(completed.unwrap().code, 404);
    let peeked = session.request(&node, &peek(0, 1)).unwrap();
    assert_eq!(peeked.code, 404);
    for link in [&from, &to, &node] {
        let ended = session.check(link).unwrap_err();
        assert_eq!(ended.condition, AmqpError::NotFound.into());
    }
    assert_eq!(other.fetch(&other_to, 10).len(), 1);
}

#[test]
fn a_send_that_a_new_queue_of_the_same_name_overtakes_fails() {
    let bus = bus();
    let (mut session, from, _, _) = attached(&bus);
    let recreate = || {
        let bus = Arc::clone(&bus);
        move || {
            let namespace = bus.namespace("orders").unwrap();
            delete_queue(&bus, &namespace, "new");
            add_queue(&bus, "orders", "new");
        }
    };
    let sent = after_other(recreate(), || session.transfer(&from, message()));
    assert_eq!(refusal(sent).0, AmqpError::NotFound.into());

    let (mut session, _, _, node) = attached(&bus);
    let request = schedule(&[("later", 60)]);
    let answer = after_other(recreate(), || session.request(&node, &request));
    assert_eq!(answer.unwrap().code, 404);
    assert_eq!(messages(&bus).len(), 0);
}

#[test]
fn a_message_stops_being_delivered_at_the_queues_limit() {
    let bus = bus();
    let mut session = session(&bus);
    let (from, to) = (sender("/new"), receiver("/new"));
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    for earlier in 0..2 {
        let deliveries = session.fetch(&to, 10);
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].message.header.delivery_count, earlier);
        assert_eq!(session.fetch(&to, 10), []);
        bus.clock.set(bus.clock.now() + seconds(30), None).unwrap();
    }
    assert_eq!(session.fetch(&to, 10), []);
}

#[test]
fn a_message_is_completed_only_while_its_lock_is_held() {
    let bus = bus();
    let mut session = session(&bus);
    let (from, to) = (sender("/new"), receiver("/new"));
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    let expired = session.fetch(&to, 1).remove(0).tag;
    bus.clock.set(START + seconds(30), None).unwrap();
    let (condition, _) = refusal(session.settle(&to, &expired, Outcome::Accepted(Accepted {})));
    assert_eq!(condition, ErrorCondition::Custom(Symbol::from(LOCK_LOST)));
    let held = session.fetch(&to, 1).remove(0);
    assert_eq!(held.message.header.delivery_count, 1);
    bus.clock.set(START + seconds(59), None).unwrap();
    let completed = session.settle(&to, &held.tag, Outcome::Accepted(Accepted {}));
    assert!(completed.is_accepted());
    assert_eq!(messages(&bus).len(), 0);
}

#[test]
fn an_abandoned_message_reaches_the_dead_letter_queue_at_the_limit() {
    let bus = bus();
    let mut session = session(&bus);
    let (from, to) = (sender("/new"), receiver("/new"));
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    for count in 0..2 {
        let held = session.fetch(&to, 1).remove(0);
        assert_eq!(held.message.header.delivery_count, count);
        let abandon = Modified {
            delivery_failed: None,
            undeliverable_here: None,
            message_annotations: None,
        };
        let outcome = session.settle(&to, &held.tag, Outcome::Modified(abandon));
        assert!(!matches!(outcome, Outcome::Rejected(_)));
    }
    assert_eq!(session.fetch(&to, 1), []);
    let dead = Link::new(
        0,
        2,
        Direction::ToClient,
        Some("/new/$deadletterqueue".to_owned()),
    );
    session.attach(&dead).unwrap();
    let letter = session.fetch(&dead, 1).remove(0);
    assert_eq!(letter.message.header.delivery_count, 2);
}

#[test]
fn a_released_message_returns_without_a_counted_delivery() {
    let bus = bus();
    let mut session = session(&bus);
    let (from, to) = (sender("/new"), receiver("/new"));
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    for _ in 0..3 {
        let held = session.fetch(&to, 1).remove(0);
        assert_eq!(held.message.header.delivery_count, 0);
        let outcome = session.settle(&to, &held.tag, Outcome::Released(Released {}));
        assert!(matches!(outcome, Outcome::Released(_)));
    }
    let held = session.fetch(&to, 1).remove(0);
    assert_eq!(held.message.header.delivery_count, 0);
}

#[test]
fn a_bare_rejection_dead_letters_without_a_reason() {
    let bus = bus();
    let mut session = session(&bus);
    let (from, to) = (sender("/new"), receiver("/new"));
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let bare = Outcome::Rejected(Rejected { error: None });
    assert_eq!(session.settle(&to, &held.tag, bare.clone()), bare);
    assert_eq!(session.fetch(&to, 1), []);
    let dead = Link::new(
        0,
        2,
        Direction::ToClient,
        Some("/new/$deadletterqueue".to_owned()),
    );
    session.attach(&dead).unwrap();
    let letter = session.fetch(&dead, 1).remove(0);
    let annotations = letter.message.annotations.unwrap().0;
    let state = OwnedKey::Symbol(Symbol::from("x-opt-message-state"));
    assert_eq!(annotations.get(&state), Some(&Value::Int(0)));
    let bare = Outcome::Rejected(Rejected { error: None });
    let (condition, _) = refusal(session.settle(&dead, &letter.tag, bare));
    assert_eq!(condition, AmqpError::NotAllowed.into());
}

#[test]
fn a_delivery_settled_on_send_carries_no_lock_token() {
    let bus = bus();
    let mut session = session(&bus);
    let from = sender("/new");
    let mut to = receiver("/new");
    to.settled_on_send = true;
    session.attach(&from).unwrap();
    session.attach(&to).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    let delivery = session.fetch(&to, 1).remove(0);
    assert_eq!(delivery.tag, 1_i64.to_be_bytes());
    assert_eq!(messages(&bus).len(), 0);
}

#[test]
fn a_number_that_names_no_deferred_or_scheduled_message_is_not_found() {
    let bus = bus();
    let mut session = session(&bus);
    let from = sender("/new");
    let node = Link::new(
        0,
        2,
        Direction::FromClient,
        Some("/new/$management".to_owned()),
    );
    session.attach(&from).unwrap();
    session.attach(&node).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    for number in [1, 99] {
        for request in [receive_deferred(&[number], 1), cancel(&[number])] {
            let response = session.request(&node, &request).unwrap();
            assert_not_found(&response);
        }
    }
    assert_eq!(messages(&bus).len(), 1);
}

/// A connection to `orders` with a sender (handle 0), a receiver (1) and a `$management` link (2)
/// attached to the queue `new`.
fn attached(bus: &Arc<Bus>) -> (Session, Link, Link, Link) {
    let mut session = session(bus);
    let (from, to, node) = (sender("/new"), receiver("/new"), management("/new", 2));
    for link in [&from, &to, &node] {
        session.attach(link).unwrap();
    }
    (session, from, to, node)
}

fn management(queue: &str, handle: u32) -> Link {
    let address = format!("{queue}/$management");
    Link::new(0, handle, Direction::FromClient, Some(address))
}

/// A receiver, attached with the handle 9, of the dead-letter queue of `new`.
fn dead_letters(session: &mut Session) -> Link {
    let address = "/new/$deadletterqueue".to_owned();
    let link = Link::new(0, 9, Direction::ToClient, Some(address));
    session.attach(&link).unwrap();
    link
}

/// Changes the settings of the queue `new`.
fn change_queue(bus: &Bus, change: impl Fn(&mut Queue)) {
    bus.change(&key(bus, "new"), |contents, _| {
        change(Arc::make_mut(&mut contents.queue));
    })
    .unwrap();
}

/// A `$management` request of `operation` whose body is a map of `fields`.
fn asking(operation: &str, fields: Vec<(&str, Value)>) -> Message {
    let mut application = OrderedMap::new();
    application.insert(
        "operation".to_owned(),
        SimpleValue::String(format!("com.microsoft:{operation}")),
    );
    let mut payload = to_vec(&ApplicationProperties(application)).unwrap();
    payload.extend(to_vec(&AmqpValue(map(fields))).unwrap());
    Message::decode(&payload).unwrap()
}

fn longs(numbers: &[i64]) -> Value {
    Value::Array(Array::from(
        numbers.iter().copied().map(Value::Long).collect::<Vec<_>>(),
    ))
}

/// The lock tokens as the released .NET client sends them, read from delivery tags.
fn guids(tags: &[&[u8]]) -> Value {
    let guid = |tag: &&[u8]| {
        let bytes: [u8; 16] = guid_order(tag).try_into().unwrap();
        Value::Uuid(Uuid::from(bytes))
    };
    Value::Array(Array::from(tags.iter().map(guid).collect::<Vec<_>>()))
}

fn field(response: &Response, name: &str) -> Value {
    let Value::Map(map) = &response.body else {
        panic!("the response has no map: {response:?}");
    };
    map.get(&Value::String(name.to_owned())).unwrap().clone()
}

/// The messages that a response to a peek or a deferred receive carries.
fn carried(response: &Response) -> Vec<Message> {
    let Value::List(items) = field(response, "messages") else {
        panic!("the messages aren't a list: {response:?}");
    };
    let message = |item: &Value| {
        let Value::Map(item) = item else {
            panic!("the item isn't a map: {item:?}");
        };
        let Some(Value::Binary(bytes)) = item.get(&Value::String("message".to_owned())) else {
            panic!("the item has no message");
        };
        Message::decode(bytes).unwrap()
    };
    items.iter().map(message).collect()
}

fn receive_deferred(numbers: &[i64], mode: u8) -> Message {
    asking(
        "receive-by-sequence-number",
        vec![
            ("sequence-numbers", longs(numbers)),
            ("receiver-settle-mode", Value::Ubyte(mode)),
        ],
    )
}

fn peek(from: i64, count: i32) -> Message {
    asking(
        "peek-message",
        vec![
            ("from-sequence-number", Value::Long(from)),
            ("message-count", Value::Int(count)),
        ],
    )
}

/// `message` with the scheduled enqueue time [`START`] plus `after` seconds.
fn due(mut message: Message, after: u64) -> Message {
    let mut annotations = OrderedMap::new();
    let millis = i64::try_from(after * 1000).unwrap();
    annotations.insert(
        OwnedKey::Symbol(Symbol::from("x-opt-scheduled-enqueue-time")),
        Value::Timestamp(Timestamp::from_milliseconds(millis)),
    );
    message.annotations = Some(MessageAnnotations(annotations));
    message
}

/// `message` with a time to live of `after` seconds.
fn living(mut message: Message, after: u32) -> Message {
    message.header = Some(Header {
        ttl: Some(after * 1000),
        ..Header::default()
    });
    message
}

/// A schedule request for messages, each an ID with its due second.
fn schedule(messages: &[(&str, u64)]) -> Message {
    let item = |(id, after): &(&str, u64)| {
        let scheduled = due(identified(id, id.as_bytes()), *after);
        let mut bytes = to_vec(&scheduled.annotations).unwrap();
        bytes.extend_from_slice(scheduled.bare());
        map(vec![("message", Value::Binary(Binary::from(bytes)))])
    };
    asking(
        "schedule-message",
        vec![("messages", Value::List(messages.iter().map(item).collect()))],
    )
}

fn annotation(delivery: &Delivery, name: &str) -> Value {
    let annotations = &delivery.message.annotations.as_ref().unwrap().0;
    let value = annotations.get(&OwnedKey::Symbol(Symbol::from(name)));
    value.unwrap().clone()
}

/// The body and the sequence number of a delivery.
fn numbered(delivery: &Delivery) -> (String, i64) {
    let Value::Long(sequence) = annotation(delivery, "x-opt-sequence-number") else {
        panic!("the sequence number isn't a long");
    };
    (body_of(delivery), sequence)
}

fn body_of(delivery: &Delivery) -> String {
    let message = Message::decode(&delivery.message.bare).unwrap();
    String::from_utf8(message.data()[0].clone()).unwrap()
}

fn modified(undeliverable_here: Option<bool>, changes: Vec<(&str, Value)>) -> Outcome {
    let mut fields = OrderedMap::new();
    for (name, value) in changes {
        fields.insert(Symbol::from(name), value);
    }
    Outcome::Modified(Modified {
        delivery_failed: None,
        undeliverable_here,
        message_annotations: Some(fields),
    })
}

/// Sends messages with the bodies `ids` and defers each. They have the numbers from 1.
fn defer_each(session: &mut Session, from: &Link, to: &Link, ids: &[&str]) {
    for id in ids {
        let sent = session.transfer(from, identified(id, id.as_bytes()));
        assert!(sent.is_accepted());
        let held = session.fetch(to, 1).remove(0);
        let outcome = session.settle(to, &held.tag, modified(Some(true), Vec::new()));
        assert!(matches!(outcome, Outcome::Modified(_)));
    }
}

fn now(bus: &Bus, after: u64) {
    bus.clock.set(START + seconds(after), None).unwrap();
}

#[test]
fn a_deferred_receive_with_one_bad_number_takes_no_message() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    defer_each(&mut session, &from, &to, &["one", "two"]);
    for mode in [0, 1] {
        for numbers in [&[1, 2, 99][..], &[99, 1]] {
            let refused = session
                .request(&node, &receive_deferred(numbers, mode))
                .unwrap();
            assert_not_found(&refused);
        }
    }
    let received = session
        .request(&node, &receive_deferred(&[1, 2], 1))
        .unwrap();
    assert_eq!(received.code, 200);
    let received = carried(&received);
    assert_eq!(received.len(), 2);
    for message in received {
        assert_eq!(message.header.unwrap().delivery_count, 1);
    }
}

#[test]
fn a_deferred_receive_that_settles_on_send_removes_each_message() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    defer_each(&mut session, &from, &to, &["one", "two"]);
    let received = session
        .request(&node, &receive_deferred(&[2, 1], 0))
        .unwrap();
    let bodies: Vec<_> = carried(&received)
        .iter()
        .map(|message| message.data()[0].clone())
        .collect();
    assert_eq!(bodies, [b"two".to_vec(), b"one".to_vec()]);
    assert!(messages(&bus).is_empty());
}

#[test]
fn a_deferred_message_expires_when_a_client_asks_for_it() {
    for dead_letter_on_expiry in [true, false] {
        let bus = bus();
        change_queue(&bus, |queue| {
            queue.dead_letter_on_expiry = dead_letter_on_expiry;
        });
        let (mut session, from, to, node) = attached(&bus);
        assert!(session.transfer(&from, living(message(), 5)).is_accepted());
        let held = session.fetch(&to, 1).remove(0);
        session.settle(&to, &held.tag, modified(Some(true), Vec::new()));
        now(&bus, 6);
        assert_eq!(session.fetch(&to, 1), []);
        let peeked = session.request(&node, &peek(0, 10)).unwrap();
        assert_eq!(carried(&peeked).len(), 1);
        let refused = session.request(&node, &receive_deferred(&[1], 1)).unwrap();
        assert_not_found(&refused);
        let dead = dead_letters(&mut session);
        let letters = session.fetch(&dead, 10).len();
        assert_eq!(letters, usize::from(dead_letter_on_expiry));
    }
}

#[test]
fn an_expired_deferred_message_expires_wherever_a_refused_request_names_it() {
    for numbers in [&[1, 2][..], &[2, 1], &[99, 1], &[1, 99]] {
        let bus = bus();
        change_queue(&bus, |queue| queue.dead_letter_on_expiry = true);
        let (mut session, from, to, node) = attached(&bus);
        assert!(session.transfer(&from, living(message(), 5)).is_accepted());
        let held = session.fetch(&to, 1).remove(0);
        session.settle(&to, &held.tag, modified(Some(true), Vec::new()));
        defer_each(&mut session, &from, &to, &["kept"]);
        now(&bus, 6);
        let refused = session
            .request(&node, &receive_deferred(numbers, 0))
            .unwrap();
        assert_not_found(&refused);
        let dead = dead_letters(&mut session);
        let letters: Vec<_> = session.fetch(&dead, 10).iter().map(numbered).collect();
        assert_eq!(letters.len(), 1, "{numbers:?}");
        assert_eq!(letters[0].1, 1, "{numbers:?}");
        let kept = session.request(&node, &receive_deferred(&[2], 1)).unwrap();
        assert_eq!(kept.code, 200, "{numbers:?}");
    }
}

#[test]
fn a_lock_token_settles_only_a_message_of_the_links_queue() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let old = Link::new(0, 5, Direction::ToClient, Some("/old".to_owned()));
    session.attach(&old).unwrap();
    let dead = dead_letters(&mut session);
    for link in [&old, &dead] {
        let (condition, _) =
            refusal(session.settle(link, &held.tag, Outcome::Accepted(Accepted {})));
        assert_eq!(condition, ErrorCondition::Custom(Symbol::from(LOCK_LOST)));
    }
    let node = management("/old", 6);
    session.attach(&node).unwrap();
    let tokens = || ("lock-tokens", guids(&[&held.tag]));
    let status = ("disposition-status", Value::String("completed".to_owned()));
    for request in [
        asking("update-disposition", vec![tokens(), status]),
        asking("renew-lock", vec![tokens()]),
    ] {
        assert_eq!(session.request(&node, &request).unwrap().code, 410);
    }
    assert_eq!(messages(&bus).len(), 1);
    let second = Link::new(0, 7, Direction::ToClient, Some("/new".to_owned()));
    session.attach(&second).unwrap();
    let completed = session.settle(&second, &held.tag, Outcome::Accepted(Accepted {}));
    assert!(completed.is_accepted());
    assert!(messages(&bus).is_empty());
}

#[test]
fn a_scheduled_messages_time_to_live_counts_from_its_scheduled_time() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    let sent = living(due(message(), 10), 5);
    assert!(session.transfer(&from, sent).is_accepted());
    now(&bus, 9);
    assert_eq!(session.fetch(&to, 1), []);
    now(&bus, 14);
    let held = session.fetch(&to, 1).remove(0);
    assert_eq!(annotation(&held, "x-opt-message-state"), Value::Int(2));
    assert_eq!(numbered(&held).1, 2);
    session.settle(&to, &held.tag, Outcome::Released(Released {}));
    now(&bus, 15);
    assert_eq!(session.fetch(&to, 1), []);
    let dead = dead_letters(&mut session);
    assert_eq!(session.fetch(&dead, 1).len(), 1);
}

#[test]
fn a_message_expires_after_the_life_its_properties_give_it() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    let time = |millis| Some(Timestamp::from_milliseconds(millis));
    for (creation, expiry) in [
        (time(1_000_000), time(1_003_000)),
        (None, time(3000)),
        (None, time(i64::MAX)),
        (time(9), time(i64::MIN)),
    ] {
        let mut sent = message();
        sent.properties = Some(Properties {
            creation_time: creation,
            absolute_expiry_time: expiry,
            ..Properties::default()
        });
        assert!(session.transfer(&from, sent).is_accepted());
    }
    let held = |session: &mut Session| -> Vec<i64> {
        let deliveries = session.fetch(&to, 10);
        for delivery in &deliveries {
            session.settle(&to, &delivery.tag, Outcome::Released(Released {}));
        }
        deliveries
            .iter()
            .map(|delivery| numbered(delivery).1)
            .collect()
    };
    now(&bus, 2);
    assert_eq!(held(&mut session), [1, 2, 3]);
    now(&bus, 3);
    assert_eq!(held(&mut session), [3]);
}

#[test]
fn a_locked_message_expires_when_its_lock_ends() {
    let bus = bus();
    change_queue(&bus, |queue| queue.dead_letter_on_expiry = false);
    let (mut session, from, to, _) = attached(&bus);
    for _ in 0..2 {
        assert!(session.transfer(&from, living(message(), 5)).is_accepted());
    }
    let held = session.fetch(&to, 2);
    now(&bus, 7);
    let completed = session.settle(&to, &held[0].tag, Outcome::Accepted(Accepted {}));
    assert!(completed.is_accepted());
    let abandoned = session.settle(&to, &held[1].tag, modified(None, Vec::new()));
    assert!(matches!(abandoned, Outcome::Modified(_)));
    assert_eq!(session.fetch(&to, 2), []);
    let dead = dead_letters(&mut session);
    assert_eq!(session.fetch(&dead, 2), []);
    assert!(messages(&bus).is_empty());
}

#[test]
fn a_peek_shows_an_expired_message_until_a_receive_drops_it() {
    let bus = bus();
    change_queue(&bus, |queue| queue.dead_letter_on_expiry = false);
    let (mut session, from, to, node) = attached(&bus);
    assert!(session.transfer(&from, living(message(), 3)).is_accepted());
    now(&bus, 6);
    let peeked = session.request(&node, &peek(0, 10)).unwrap();
    assert_eq!(carried(&peeked).len(), 1);
    assert_eq!(session.fetch(&to, 1), []);
    assert_eq!(session.request(&node, &peek(0, 10)).unwrap().code, 204);
}

#[test]
fn a_batch_with_one_refused_message_stores_none() {
    let bus = bus();
    let (mut session, from, _, node) = attached(&bus);
    let good = identified("good", b"good").bare().to_vec();
    let mut keyed = OrderedMap::new();
    keyed.insert(
        OwnedKey::Symbol(Symbol::from("x-opt-partition-key")),
        Value::String("key".to_owned()),
    );
    let mut refused = to_vec(&MessageAnnotations(keyed)).unwrap();
    refused.extend_from_slice(&good);
    for bad in [refused, vec![0xff]] {
        let mut payload = Vec::new();
        for inner in [&good, &bad] {
            payload.extend(to_vec(&Data(Binary::from(inner.clone()))).unwrap());
        }
        let mut batch = Message::decode(&payload).unwrap();
        batch.format = 0x8001_3700;
        refusal(session.transfer(&from, batch));
        let items = [&good, &bad].map(|inner| {
            map(vec![(
                "message",
                Value::Binary(Binary::from(inner.clone())),
            )])
        });
        let request = asking(
            "schedule-message",
            vec![("messages", Value::List(items.to_vec()))],
        );
        assert!(session.request(&node, &request).unwrap().code >= 400);
        assert!(messages(&bus).is_empty());
        assert_eq!(remembered(&bus), 0);
    }
    let mut empty = Message::decode(&to_vec(&AmqpValue(Value::Null)).unwrap()).unwrap();
    empty.format = 0x8001_3700;
    refusal(session.transfer(&from, empty));
}

#[test]
fn a_mixed_case_management_address_reaches_the_dead_letter_queue() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let bare = Outcome::Rejected(Rejected { error: None });
    assert_eq!(session.settle(&to, &held.tag, bare.clone()), bare);
    let address = "/new/$DeadLetterQueue/$Management/".to_owned();
    let node = Link::new(0, 5, Direction::FromClient, Some(address));
    session.attach(&node).unwrap();
    let peeked = session.request(&node, &peek(0, 1)).unwrap();
    assert_eq!(carried(&peeked).len(), 1);
    let sending = Link::new(
        0,
        6,
        Direction::FromClient,
        Some("/new/$deadletterqueue".to_owned()),
    );
    let refused = session.attach(&sending).unwrap_err();
    assert_eq!(refused.condition, AmqpError::NotImplemented.into());
}

#[test]
fn due_messages_are_numbered_by_their_scheduled_times_before_later_sends() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    let request = schedule(&[("last", 9), ("first", 3), ("next", 6)]);
    let scheduled = session.request(&node, &request).unwrap();
    assert_eq!(field(&scheduled, "sequence-numbers"), longs(&[1, 2, 3]));
    now(&bus, 10);
    let sent = session.transfer(&from, identified("sent", b"sent"));
    assert!(sent.is_accepted());
    let deliveries = session.fetch(&to, 10);
    let received: Vec<_> = deliveries.iter().map(numbered).collect();
    let expected = [("first", 4), ("next", 5), ("last", 6), ("sent", 7)];
    assert_eq!(
        received,
        expected.map(|(id, number)| (id.to_owned(), number))
    );
    assert_eq!(
        annotation(&deliveries[0], "x-opt-enqueued-time"),
        Value::Timestamp(Timestamp::from_milliseconds(3000))
    );
}

#[test]
fn a_message_scheduled_for_the_past_is_active_at_once() {
    let bus = bus();
    now(&bus, 60);
    let (mut session, from, to, _) = attached(&bus);
    assert!(session.transfer(&from, due(message(), 5)).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    assert_eq!(numbered(&held).1, 1);
    assert_eq!(annotation(&held, "x-opt-message-state"), Value::Int(0));
}

#[test]
fn a_schedule_without_a_timestamp_is_refused_and_stores_nothing() {
    let bus = bus();
    let (mut session, from, _, node) = attached(&bus);
    let mut wrong = due(message(), 5);
    let annotations = &mut wrong.annotations.as_mut().unwrap().0;
    let name = OwnedKey::Symbol(Symbol::from("x-opt-scheduled-enqueue-time"));
    annotations.insert(name, Value::Long(5000));
    let encoded = |message: &Message| {
        let mut bytes = to_vec(&message.annotations).unwrap();
        bytes.extend_from_slice(message.bare());
        bytes
    };
    let item = |message: &Message| {
        map(vec![(
            "message",
            Value::Binary(Binary::from(encoded(message))),
        )])
    };
    let good = item(&due(message(), 5));
    let mut plain = due(message(), 5);
    plain.annotations = Some(MessageAnnotations::default());
    for (bad, code) in [(item(&wrong), 501), (item(&plain), 400)] {
        let messages = Value::List(vec![good.clone(), bad]);
        let request = asking("schedule-message", vec![("messages", messages)]);
        let refused = session.request(&node, &request).unwrap();
        assert_eq!(refused.code, code);
        let description = refused.description.unwrap();
        assert!(description.contains("x-opt-scheduled-enqueue-time"));
    }
    let mut sections = Vec::new();
    for inner in [due(message(), 5), wrong.clone()] {
        sections.extend(to_vec(&Data(Binary::from(encoded(&inner)))).unwrap());
    }
    let mut batch = Message::decode(&sections).unwrap();
    batch.format = BATCH_FORMAT;
    for sent in [wrong, batch] {
        let (condition, description) = refusal(session.transfer(&from, sent));
        assert_eq!(condition, AmqpError::NotImplemented.into());
        assert!(description.contains("x-opt-scheduled-enqueue-time"));
    }
    assert!(messages(&bus).is_empty());
}

fn cancel(numbers: &[i64]) -> Message {
    asking(
        "cancel-scheduled-message",
        vec![("sequence-numbers", longs(numbers))],
    )
}

#[test]
fn a_cancel_removes_every_message_it_names_or_none() {
    let bus = bus();
    let (mut session, _, to, node) = attached(&bus);
    let request = schedule(&[("one", 5), ("two", 5), ("three", 5), ("four", 5)]);
    session.request(&node, &request).unwrap();
    let refused = session.request(&node, &cancel(&[1, 2, 99])).unwrap();
    assert_not_found(&refused);
    assert_eq!(messages(&bus).len(), 4);
    assert_eq!(session.request(&node, &cancel(&[3, 4])).unwrap().code, 200);
    now(&bus, 6);
    let bodies: Vec<_> = session.fetch(&to, 10).iter().map(numbered).collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!((&*bodies[0].0, &*bodies[1].0), ("one", "two"));
}

/// Checks that `answer` says that a number names no message the request can take.
fn assert_not_found(answer: &Response) {
    assert_eq!(answer.code, 500);
    assert_eq!(answer.condition.as_deref(), Some(MESSAGE_NOT_FOUND));
    let description = "Messages not found. One or more sequence numbers missing.";
    assert_eq!(answer.description.as_deref(), Some(description));
}

/// Checks that `answer` refuses a cancel because an earlier refused one named `sequence`.
fn assert_refused_before(answer: &Response, sequence: i64) {
    assert_eq!(answer.code, 400);
    assert_eq!(answer.condition.as_deref(), Some("amqp:not-allowed"));
    let description = format!(
        "The scheduled message with SequenceNumber = {sequence} is already being cancelled."
    );
    assert_eq!(answer.description, Some(description));
}

#[test]
fn a_second_cancel_of_a_message_succeeds_until_its_scheduled_time() {
    let bus = bus();
    let (mut session, _, to, node) = attached(&bus);
    let request = schedule(&[("canceled", 5), ("mixed", 5), ("kept", 5)]);
    session.request(&node, &request).unwrap();
    for numbers in [&[1][..], &[1], &[1, 2], &[2, 1]] {
        let canceled = session.request(&node, &cancel(numbers)).unwrap();
        assert_eq!(canceled.code, 200, "{numbers:?}");
    }
    let dead = management("/new/$deadletterqueue", 5);
    session.attach(&dead).unwrap();
    assert_not_found(&session.request(&dead, &cancel(&[1])).unwrap());
    now(&bus, 5);
    // The number 3 is of a message that came due, which a cancel leaves in the queue.
    assert_eq!(session.request(&node, &cancel(&[3])).unwrap().code, 200);
    assert_not_found(&session.request(&node, &cancel(&[1])).unwrap());
    for numbers in [&[1][..], &[3, 1]] {
        let refused = session.request(&node, &cancel(numbers)).unwrap();
        assert_refused_before(&refused, 1);
    }
    assert_eq!(session.request(&node, &cancel(&[3])).unwrap().code, 200);
    assert_eq!(session.fetch(&to, 10).len(), 1);
}

#[test]
fn a_queue_cancels_no_number_that_a_refused_cancel_named() {
    // The number 6 is of a message that was sent active, and the queue gave no message 99.
    for (numbers, bad) in [
        (&[1, 99][..], 99),
        (&[99, 1], 99),
        (&[1, 6], 6),
        (&[1, 1], 1),
        (&[2, 1, 99], 99),
    ] {
        let bus = bus();
        let (mut session, from, to, node) = attached(&bus);
        let bodies = [("1", 5), ("2", 5), ("3", 5), ("4", 5), ("5", 5)];
        session.request(&node, &schedule(&bodies)).unwrap();
        assert!(session.transfer(&from, message()).is_accepted());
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
        now(&bus, 5);
        assert_eq!(session.fetch(&to, 10).len(), 3, "{numbers:?}");
    }
}

#[test]
fn a_queue_created_again_forgets_each_cancel() {
    let bus = bus();
    let (mut session, _, _, node) = attached(&bus);
    session.request(&node, &schedule(&[("one", 5)])).unwrap();
    assert_eq!(session.request(&node, &cancel(&[1])).unwrap().code, 200);
    assert_not_found(&session.request(&node, &cancel(&[2])).unwrap());
    delete_queue(&bus, &bus.namespace("orders").unwrap(), "new");
    add_queue(&bus, "orders", "new");
    let (mut session, _, _, node) = attached(&bus);
    for number in [1, 2] {
        assert_not_found(&session.request(&node, &cancel(&[number])).unwrap());
    }
}

#[test]
fn a_cancel_after_the_scheduled_time_succeeds_and_leaves_the_message() {
    let bus = bus();
    let (mut session, _, to, node) = attached(&bus);
    session.request(&node, &schedule(&[("due", 5)])).unwrap();
    now(&bus, 15);
    assert_eq!(session.request(&node, &cancel(&[1])).unwrap().code, 200);
    let held = session.fetch(&to, 1).remove(0);
    assert_eq!(numbered(&held), ("due".to_owned(), 2));
    // The number the message has now isn't the one it was scheduled with.
    assert_not_found(&session.request(&node, &cancel(&[2])).unwrap());
}

#[test]
fn a_dead_letter_queue_schedules_nothing() {
    let bus = bus();
    let (mut session, _, to, node) = attached(&bus);
    let dead = management("/new/$deadletterqueue", 5);
    session.attach(&dead).unwrap();
    let request = schedule(&[("due", 5)]);
    assert_eq!(session.request(&dead, &request).unwrap().code, 501);
    assert!(messages(&bus).is_empty());
    session.request(&node, &request).unwrap();
    assert_not_found(&session.request(&dead, &cancel(&[1])).unwrap());
    now(&bus, 5);
    assert_eq!(session.fetch(&to, 1).len(), 1);
}

#[test]
fn a_settlement_changes_properties_of_every_simple_type_and_keeps_the_body() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    let sequence = AmqpSequence(vec![Value::Int(1), Value::Int(2)]);
    let body = to_vec(&sequence).unwrap();
    let sent = Message::decode(&body).unwrap();
    assert!(session.transfer(&from, sent).is_accepted());
    let time = Timestamp::from_milliseconds(7);
    let uuid = Uuid::from([7; 16]);
    let changes = [
        ("double", Value::from(1.5_f64), SimpleValue::from(1.5_f64)),
        ("int", Value::Int(7), SimpleValue::Int(7)),
        ("ubyte", Value::Ubyte(7), SimpleValue::Ubyte(7)),
        ("short", Value::Short(7), SimpleValue::Short(7)),
        ("char", Value::Char('x'), SimpleValue::Char('x')),
        (
            "time",
            Value::Timestamp(time.clone()),
            SimpleValue::Timestamp(time),
        ),
        ("uuid", Value::Uuid(uuid.clone()), SimpleValue::Uuid(uuid)),
        (
            "binary",
            Value::Binary(Binary::from(vec![7])),
            SimpleValue::Binary(Binary::from(vec![7])),
        ),
        ("null", Value::Null, SimpleValue::Null),
    ];
    let held = session.fetch(&to, 1).remove(0);
    let fields = changes
        .iter()
        .map(|(name, value, _)| (*name, value.clone()))
        .collect();
    session.settle(&to, &held.tag, modified(None, fields));
    let again = session.fetch(&to, 1).remove(0);
    assert!(again.message.bare.ends_with(&body));
    let redelivered = Message::decode(&again.message.bare).unwrap();
    let properties = redelivered.application_properties.unwrap().0;
    for (name, _, value) in &changes {
        assert_eq!(properties.get(*name), Some(value), "{name}");
    }
    let list = vec![("list", Value::List(Vec::new()))];
    let (condition, _) = refusal(session.settle(&to, &again.tag, modified(None, list)));
    assert_eq!(condition, AmqpError::InvalidField.into());
}

#[test]
fn a_receiver_gets_the_header_fields_the_sender_set() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    let mut sent = living(message(), 60);
    let header = sent.header.as_mut().unwrap();
    header.durable = true;
    header.priority = 7.into();
    assert!(session.transfer(&from, sent).is_accepted());
    let received = session.fetch(&to, 1).remove(0).message.header;
    assert!(received.durable);
    assert_eq!(received.priority, 7.into());
    assert_eq!(received.ttl, Some(60_000));
}

#[test]
fn a_peek_stops_at_its_size_limit_and_continues_after_the_last_message() {
    let bus = bus();
    let (mut session, from, _, node) = attached(&bus);
    let large = vec![b'x'; 200 * 1024];
    for id in 0..8 {
        let sent = session.transfer(&from, identified(&id.to_string(), &large));
        assert!(sent.is_accepted());
    }
    let mut next = 0;
    let mut pages = Vec::new();
    loop {
        let response = session.request(&node, &peek(next, 100)).unwrap();
        if response.code == 204 {
            break;
        }
        let page = i64::try_from(carried(&response).len()).unwrap();
        next = next.max(1) + page;
        pages.push(page);
    }
    assert_eq!(pages, [5, 3]);
    let one = session.request(&node, &peek(3, 1)).unwrap();
    assert_eq!(carried(&one).len(), 1);
}

#[test]
fn a_queue_forgets_message_ids_after_the_duplicate_window() {
    let bus = bus();
    let (mut session, from, _, _) = attached(&bus);
    for id in 0..255 {
        session.transfer(&from, identified(&format!("early-{id}"), b""));
    }
    assert_eq!(remembered(&bus), 255);
    now(&bus, 21);
    session.transfer(&from, identified("late", b""));
    assert_eq!(remembered(&bus), 1);
}

#[test]
fn a_queue_forgets_message_ids_when_an_activation_takes_the_next_number() {
    let bus = bus();
    let (mut session, from, _, node) = attached(&bus);
    let scheduled = session.request(&node, &schedule(&[("scheduled", 5)]));
    assert_eq!(scheduled.unwrap().code, 200);
    for id in 0..254 {
        session.transfer(&from, identified(&format!("early-{id}"), b""));
    }
    assert_eq!(remembered(&bus), 255);
    now(&bus, 21);
    session.transfer(&from, identified("late", b""));
    assert_eq!(remembered(&bus), 1);
}

#[test]
fn a_dropped_duplicate_uses_a_sequence_number() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    for id in ["same", "same", "SAME", "other"] {
        assert!(
            session
                .transfer(&from, identified(id, id.as_bytes()))
                .is_accepted()
        );
    }
    let received: Vec<_> = session.fetch(&to, 10).iter().map(numbered).collect();
    assert_eq!(received, [("same".to_owned(), 1), ("other".to_owned(), 4)]);
}

#[test]
fn concurrent_duplicates_store_one_message() {
    for round in 0..50 {
        let bus = bus();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let mut session = session(&bus);
                    let from = sender("/new");
                    session.attach(&from).unwrap();
                    assert!(
                        session
                            .transfer(&from, identified("same", b""))
                            .is_accepted()
                    );
                });
            }
        });
        assert_eq!(messages(&bus).len(), 1, "round {round}");
    }
}

#[test]
fn a_malformed_management_request_is_refused_and_changes_nothing() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let text = |text: &str| Value::String(text.to_owned());
    let tokens = || ("lock-tokens", guids(&[&held.tag]));
    let mixed = Value::List(vec![Value::Long(1), text("2")]);
    let status = || ("disposition-status", text("completed"));
    let suspended = || ("disposition-status", text("suspended"));
    for (operation, fields) in [
        ("peek-message", vec![]),
        (
            "peek-message",
            vec![("from-sequence-number", Value::Long(0))],
        ),
        (
            "peek-message",
            vec![
                ("from-sequence-number", text("0")),
                ("message-count", Value::Int(1)),
            ],
        ),
        (
            "peek-message",
            vec![
                ("from-sequence-number", Value::Long(0)),
                ("message-count", Value::Int(0)),
            ],
        ),
        ("schedule-message", vec![]),
        (
            "schedule-message",
            vec![("messages", Value::List(Vec::new()))],
        ),
        ("cancel-scheduled-message", vec![]),
        (
            "cancel-scheduled-message",
            vec![("sequence-numbers", mixed.clone())],
        ),
        (
            "cancel-scheduled-message",
            vec![("sequence-numbers", Value::List(Vec::new()))],
        ),
        ("renew-lock", vec![]),
        ("renew-lock", vec![("lock-tokens", mixed.clone())]),
        (
            "receive-by-sequence-number",
            vec![("sequence-numbers", longs(&[1]))],
        ),
        (
            "receive-by-sequence-number",
            vec![
                ("sequence-numbers", longs(&[1])),
                ("receiver-settle-mode", Value::Ubyte(2)),
            ],
        ),
        (
            "receive-by-sequence-number",
            vec![
                ("sequence-numbers", mixed),
                ("receiver-settle-mode", Value::Ubyte(1)),
            ],
        ),
        ("update-disposition", vec![status()]),
        ("update-disposition", vec![tokens()]),
        (
            "update-disposition",
            vec![tokens(), ("disposition-status", text("gone"))],
        ),
        (
            "update-disposition",
            vec![tokens(), status(), ("properties-to-modify", text("x"))],
        ),
        (
            "update-disposition",
            vec![tokens(), suspended(), ("deadletter-reason", Value::Long(1))],
        ),
        (
            "update-disposition",
            vec![
                tokens(),
                suspended(),
                ("deadletter-description", Value::Long(1)),
            ],
        ),
    ] {
        let shown = format!("{operation} {fields:?}");
        let refused = session.request(&node, &asking(operation, fields)).unwrap();
        assert_eq!(refused.code, 400, "{shown}");
        assert!(refused.description.is_some(), "{shown}");
    }
    let completed = session.settle(&to, &held.tag, Outcome::Accepted(Accepted {}));
    assert!(completed.is_accepted());
}

#[test]
fn a_management_field_that_would_have_no_effect_is_refused_and_changes_nothing() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let text = |text: &str| Value::String(text.to_owned());
    let settling = |status: &str, name: &'static str, value: Value| {
        let fields = vec![
            ("lock-tokens", guids(&[&held.tag])),
            ("disposition-status", text(status)),
            (name, value),
        ];
        ("update-disposition", fields)
    };
    let mut bytes = to_vec(&due(message(), 5).annotations).unwrap();
    bytes.extend_from_slice(message().bare());
    let scheduling = |name: &'static str| {
        let item = vec![
            ("message", Value::Binary(Binary::from(bytes.clone()))),
            (name, text("a")),
        ];
        let messages = Value::List(vec![map(item)]);
        ("schedule-message", vec![("messages", messages)])
    };
    let peeking = |name: &'static str, value: Value| {
        let fields = vec![
            ("from-sequence-number", Value::Long(0)),
            ("message-count", Value::Int(1)),
            (name, value),
        ];
        ("peek-message", fields)
    };
    let receiving = vec![
        ("sequence-numbers", longs(&[1])),
        ("receiver-settle-mode", Value::Uint(1)),
        ("session-id", text("a")),
    ];
    let properties = map(vec![("note", text("again"))]);
    for ((operation, fields), named) in [
        (peeking("session-id", text("a")), "session-id"),
        (
            peeking("omit-message-body", Value::Bool(true)),
            "omit-message-body",
        ),
        (("receive-by-sequence-number", receiving), "session-id"),
        (scheduling("partition-key"), "partition-key"),
        (scheduling("via-partition-key"), "via-partition-key"),
        (
            settling("completed", "properties-to-modify", properties),
            "properties-to-modify",
        ),
        (
            settling("completed", "deadletter-reason", text("a")),
            "deadletter-reason",
        ),
        (
            settling("abandoned", "deadletter-description", text("a")),
            "deadletter-description",
        ),
    ] {
        let refused = session.request(&node, &asking(operation, fields)).unwrap();
        assert_eq!(refused.code, 501, "{operation} {named}");
        assert!(refused.description.unwrap().contains(named));
    }
    assert_eq!(messages(&bus).len(), 1);
    let completed = session.settle(&to, &held.tag, Outcome::Accepted(Accepted {}));
    assert!(completed.is_accepted());
}

/// The released JavaScript and Java clients settle a deferred message with its session ID.
#[test]
fn a_deferred_message_with_a_session_id_settles_with_it() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    let group = Properties {
        group_id: Some("s1".to_owned()),
        ..Properties::default()
    };
    let mut payload = to_vec(&group).unwrap();
    payload.extend_from_slice(message().bare());
    let sent = Message::decode(&payload).unwrap();
    assert!(session.transfer(&from, sent).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let deferred = Outcome::Modified(Modified {
        delivery_failed: None,
        undeliverable_here: Some(true),
        message_annotations: None,
    });
    session.settle(&to, &held.tag, deferred);
    let received = session.request(&node, &receive_deferred(&[1], 1)).unwrap();
    let Value::List(items) = field(&received, "messages") else {
        panic!("no messages");
    };
    let Value::Map(item) = &items[0] else {
        panic!("no item");
    };
    let text = |text: &str| Value::String(text.to_owned());
    let token = item.get(&text("lock-token")).unwrap().clone();
    let request = asking(
        "update-disposition",
        vec![
            ("lock-tokens", Value::Array(Array::from(vec![token]))),
            ("disposition-status", text("completed")),
            ("session-id", text("s1")),
        ],
    );
    assert_eq!(session.request(&node, &request).unwrap().code, 200);
    assert!(messages(&bus).is_empty());
}

#[test]
fn a_management_request_can_name_its_fields_with_symbols() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let text = |text: &str| Value::String(text.to_owned());
    let mut fields = OrderedMap::new();
    for (name, value) in [
        ("lock-tokens", guids(&[&held.tag])),
        ("disposition-status", text("suspended")),
        ("deadletter-reason", text("Unreadable")),
    ] {
        fields.insert(Value::Symbol(Symbol::from(name)), value);
    }
    let mut request = asking("update-disposition", Vec::new());
    let mut payload = to_vec(&request.application_properties).unwrap();
    payload.extend(to_vec(&AmqpValue(Value::Map(fields))).unwrap());
    request = Message::decode(&payload).unwrap();
    assert_eq!(session.request(&node, &request).unwrap().code, 200);
    let dead = dead_letters(&mut session);
    let letter = session.fetch(&dead, 1).remove(0);
    let letter = Message::decode(&letter.message.bare).unwrap();
    let properties = letter.application_properties.unwrap().0;
    assert_eq!(
        properties.get("DeadLetterReason"),
        Some(&SimpleValue::String("Unreadable".to_owned()))
    );
}

#[test]
fn a_dead_letter_reason_or_description_that_isnt_text_is_refused_and_keeps_the_lock() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    let rejecting = |name: &str, value: Value| {
        let mut info = Fields::new();
        info.insert(Symbol::from(name), value);
        let condition = ErrorCondition::Custom(Symbol::from(DEAD_LETTER));
        Outcome::Rejected(Rejected {
            error: Some(Error::new(condition, None, Some(info))),
        })
    };
    for name in [REASON, DESCRIPTION] {
        let outcome = rejecting(name, Value::Long(1));
        let (condition, description) = refusal(session.settle(&to, &held.tag, outcome));
        assert_eq!(condition, AmqpError::InvalidField.into());
        assert!(description.contains(name));
    }
    assert!(messages(&bus)[0].lock.is_some());
    let absent = rejecting(REASON, Value::Null);
    let confirmed = Outcome::Rejected(Rejected { error: None });
    assert_eq!(session.settle(&to, &held.tag, absent), confirmed);
    let dead = dead_letters(&mut session);
    assert_eq!(session.fetch(&dead, 1).len(), 1);
}

#[test]
fn a_renewal_or_settlement_with_one_lost_lock_changes_no_message() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    now(&bus, 10);
    let lost = [7; 16];
    let tokens = |tags: &[&[u8]]| ("lock-tokens", guids(tags));
    let status = |status: &str| ("disposition-status", Value::String(status.to_owned()));
    let renew = |tags: &[&[u8]]| asking("renew-lock", vec![tokens(tags)]);
    let both: [&[u8]; 2] = [&held.tag, &lost];
    assert_eq!(session.request(&node, &renew(&both)).unwrap().code, 410);
    for settlement in ["completed", "defered", "suspended"] {
        let request = asking(
            "update-disposition",
            vec![tokens(&both), status(settlement)],
        );
        assert_eq!(session.request(&node, &request).unwrap().code, 410);
    }
    let locked = |bus: &Bus| {
        let messages = messages(bus);
        messages[0].lock.as_ref().map(|lock| lock.until)
    };
    assert_eq!(locked(&bus), Some(START + seconds(30)));
    let renewed = session.request(&node, &renew(&[&held.tag])).unwrap();
    assert_eq!(
        field(&renewed, "expirations"),
        Value::Array(Array::from(vec![Value::Timestamp(
            Timestamp::from_milliseconds(40_000)
        )]))
    );
    assert_eq!(locked(&bus), Some(START + seconds(40)));
    let request = asking(
        "update-disposition",
        vec![tokens(&[&held.tag]), status("completed")],
    );
    assert_eq!(session.request(&node, &request).unwrap().code, 200);
    assert!(messages(&bus).is_empty());
}

#[test]
fn a_management_disposition_defers_and_dead_letters_with_its_properties() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    defer_each(&mut session, &from, &to, &["one"]);
    let text = |text: &str| Value::String(text.to_owned());
    let take = |session: &mut Session, node: &Link| {
        let received = session.request(node, &receive_deferred(&[1], 1)).unwrap();
        let Value::List(items) = field(&received, "messages") else {
            panic!("no messages");
        };
        let Value::Map(item) = &items[0] else {
            panic!("no item");
        };
        item.get(&text("lock-token")).unwrap().clone()
    };
    let repeated = map(vec![("note", text("again"))]);
    let settle = |token: Value, status: &str| {
        let (reason, description) = match status {
            "suspended" => (text("Unreadable"), text("It isn't JSON.")),
            _ => (Value::Null, Value::Null),
        };
        asking(
            "update-disposition",
            vec![
                ("lock-tokens", Value::Array(Array::from(vec![token]))),
                ("disposition-status", text(status)),
                ("deadletter-reason", reason),
                ("deadletter-description", description),
                ("properties-to-modify", repeated.clone()),
            ],
        )
    };
    let token = take(&mut session, &node);
    assert_eq!(
        session
            .request(&node, &settle(token, "defered"))
            .unwrap()
            .code,
        200
    );
    let token = take(&mut session, &node);
    assert_eq!(
        session
            .request(&node, &settle(token, "suspended"))
            .unwrap()
            .code,
        200
    );
    let dead = dead_letters(&mut session);
    let letter = session.fetch(&dead, 1).remove(0);
    let letter = Message::decode(&letter.message.bare).unwrap();
    let properties = letter.application_properties.unwrap().0;
    for (name, value) in [
        ("note", "again"),
        ("DeadLetterReason", "Unreadable"),
        ("DeadLetterErrorDescription", "It isn't JSON."),
    ] {
        assert_eq!(
            properties.get(name),
            Some(&SimpleValue::String(value.to_owned()))
        );
    }
}

#[test]
fn a_released_deferred_message_stays_deferred() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    defer_each(&mut session, &from, &to, &["one"]);
    let received = session.request(&node, &receive_deferred(&[1], 1)).unwrap();
    assert_eq!(received.code, 200);
    now(&bus, 30);
    assert_eq!(session.fetch(&to, 1), []);
    let again = session.request(&node, &receive_deferred(&[1], 1)).unwrap();
    assert_eq!(
        carried(&again)[0].header.as_ref().unwrap().delivery_count,
        2
    );
}

#[test]
fn the_largest_header_life_stands_for_a_longer_absolute_expiry_time() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    let mut sent = message();
    sent.header = Some(Header {
        ttl: Some(u32::MAX),
        ..Header::default()
    });
    let largest = u64::from(u32::MAX) / 1000;
    let expiry = i64::try_from((largest + HOUR) * 1000).unwrap();
    sent.properties = Some(Properties {
        creation_time: Some(Timestamp::from_milliseconds(0)),
        absolute_expiry_time: Some(Timestamp::from_milliseconds(expiry)),
        ..Properties::default()
    });
    assert!(session.transfer(&from, sent).is_accepted());
    now(&bus, largest + HOUR - 1);
    let held = session.fetch(&to, 1).remove(0);
    session.settle(&to, &held.tag, Outcome::Released(Released {}));
    now(&bus, largest + HOUR);
    assert_eq!(session.fetch(&to, 1), []);
}

/// Sends two messages and returns their lock tokens.
fn hold_two(session: &mut Session, from: &Link, to: &Link) -> [Vec<u8>; 2] {
    for id in ["one", "two"] {
        assert!(session.transfer(from, identified(id, b"")).is_accepted());
    }
    let held = session.fetch(to, 2);
    [held[0].tag.clone(), held[1].tag.clone()]
}

fn renew(tags: &[&[u8]]) -> Message {
    asking("renew-lock", vec![("lock-tokens", guids(tags))])
}

fn complete(tags: &[&[u8]]) -> Message {
    let status = Value::String("completed".to_owned());
    asking(
        "update-disposition",
        vec![("lock-tokens", guids(tags)), ("disposition-status", status)],
    )
}

/// Answers `request` on the `$management` node of `new` over a connection of its own.
fn ask_once(bus: &Arc<Bus>, request: Message, code: i32) -> impl FnOnce() + use<> {
    let bus = Arc::clone(bus);
    move || {
        let (mut session, _, _, node) = attached(&bus);
        assert_eq!(session.request(&node, &request).unwrap().code, code);
    }
}

#[test]
fn a_renewal_that_comes_between_loses_no_lock() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    let [one, two] = hold_two(&mut session, &from, &to);
    now(&bus, 10);
    let renewal = ask_once(&bus, renew(&[&one]), 200);
    let renewed = after_other(renewal, || session.request(&node, &renew(&[&one])));
    assert_eq!(renewed.unwrap().code, 200);
    let renewal = ask_once(&bus, renew(&[&one]), 200);
    let accepted = Outcome::Accepted(Accepted {});
    let settled = after_other(renewal, || session.settle(&to, &one, accepted));
    assert!(settled.is_accepted(), "{settled:?}");
    let renewal = ask_once(&bus, renew(&[&two]), 200);
    let deferral = modified(Some(true), Vec::new());
    let settled = after_other(renewal, || session.settle(&to, &two, deferral));
    assert!(matches!(settled, Outcome::Modified(_)), "{settled:?}");
    assert_eq!(messages(&bus).len(), 1);
}

#[test]
fn a_settlement_that_comes_between_leaves_one_winner() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    let [one, _] = hold_two(&mut session, &from, &to);
    let completion = ask_once(&bus, complete(&[&one]), 200);
    let accepted = Outcome::Accepted(Accepted {});
    let settled = after_other(completion, || session.settle(&to, &one, accepted));
    let (condition, _) = refusal(settled);
    assert_eq!(condition, ErrorCondition::Custom(Symbol::from(LOCK_LOST)));
}

#[test]
fn a_request_for_two_messages_changes_none_after_another_takes_the_second() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    let [one, two] = hold_two(&mut session, &from, &to);
    let completion = ask_once(&bus, complete(&[&two]), 200);
    let refused = after_other(completion, || {
        session.request(&node, &complete(&[&one, &two]))
    });
    assert_eq!(refused.unwrap().code, 410);
    let accepted = Outcome::Accepted(Accepted {});
    assert!(session.settle(&to, &one, accepted).is_accepted());

    let request = schedule(&[("first", 10), ("second", 5)]);
    let scheduled = session.request(&node, &request).unwrap();
    assert_eq!(field(&scheduled, "sequence-numbers"), longs(&[3, 4]));
    let receipt = {
        let bus = Arc::clone(&bus);
        move || {
            now(&bus, 5);
            let (mut session, _, to, _) = attached(&bus);
            let second = session.fetch(&to, 1).remove(0);
            let accepted = Outcome::Accepted(Accepted {});
            assert!(session.settle(&to, &second.tag, accepted).is_accepted());
        }
    };
    let refused = after_other(receipt, || session.request(&node, &cancel(&[3, 4])));
    assert_not_found(&refused.unwrap());
    let left: Vec<_> = messages(&bus).iter().map(|left| left.sequence).collect();
    assert_eq!(left, [3]);
}

#[test]
fn a_renewal_of_two_locks_extends_none_after_another_request_takes_one() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    let [one, two] = hold_two(&mut session, &from, &to);
    now(&bus, 10);
    let completion = ask_once(&bus, complete(&[&two]), 200);
    let refused = after_other(completion, || session.request(&node, &renew(&[&one, &two])));
    assert_eq!(refused.unwrap().code, 410);
    let until = messages(&bus)[0].lock.as_ref().unwrap().until;
    assert_eq!(until, START + seconds(30));
}

#[test]
fn another_request_sees_all_or_none_of_the_messages_a_request_names() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    let whole = |counts: Vec<usize>| {
        assert_ne!(counts, [] as [usize; 0]);
        assert!(
            counts.iter().all(|count| [0, 2].contains(count)),
            "{counts:?}"
        );
    };
    let mut payload = Vec::new();
    for id in ["one", "two"] {
        let inner = identified(id, b"").bare().to_vec();
        payload.extend(to_vec(&Data(Binary::from(inner))).unwrap());
    }
    let mut batch = Message::decode(&payload).unwrap();
    batch.format = 0x8001_3700;
    whole(counts_during(&bus, || session.transfer(&from, batch)));
    for held in session.fetch(&to, 2) {
        session.settle(&to, &held.tag, modified(Some(true), Vec::new()));
    }
    let request = receive_deferred(&[1, 2], 0);
    whole(counts_during(&bus, || session.request(&node, &request)));
    assert!(messages(&bus).is_empty());
    let request = schedule(&[("first", 5), ("second", 5)]);
    whole(counts_during(&bus, || session.request(&node, &request)));
    let request = cancel(&[3, 4]);
    whole(counts_during(&bus, || session.request(&node, &request)));
    assert!(messages(&bus).is_empty());
}

#[test]
fn a_message_is_in_the_queue_while_its_scheduled_time_takes_effect() {
    let bus = bus();
    let (mut session, from, _, node) = attached(&bus);
    assert!(session.transfer(&from, due(message(), 5)).is_accepted());
    now(&bus, 5);
    let counts = counts_during(&bus, || session.request(&node, &peek(0, 1)));
    assert_ne!(counts, [] as [usize; 0]);
    assert!(counts.iter().all(|count| *count == 1), "{counts:?}");
}

#[test]
fn a_queue_created_during_the_delete_of_an_earlier_one_keeps_its_messages() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    assert!(
        session
            .transfer(&from, identified("same", b""))
            .is_accepted()
    );
    let create = {
        let bus = Arc::clone(&bus);
        move || {
            if !bus.has_entity("orders", "new") {
                add_queue(&bus, "orders", "new");
                let (mut session, from, _, _) = attached(&bus);
                session.transfer(&from, identified("same", b"new"));
            }
        }
    };
    let namespace = bus.namespace("orders").unwrap();
    with_action(create.clone(), || delete_queue(&bus, &namespace, "new"));
    create();
    let old = session.transfer(&from, identified("other", b"old"));
    assert_eq!(refusal(old).0, AmqpError::NotFound.into());
    assert_eq!(session.fetch(&to, 10).len(), 0);
    let (mut session, from, to, _) = attached(&bus);
    let sent = session.transfer(&from, identified("same", b"again"));
    assert!(sent.is_accepted());
    let received: Vec<_> = session.fetch(&to, 10).iter().map(numbered).collect();
    assert_eq!(received, [("new".to_owned(), 1)]);
}

#[test]
fn a_repeated_number_receives_its_deferred_message_once() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    defer_each(&mut session, &from, &to, &["one", "two"]);
    let request = receive_deferred(&[2, 2, 1, 2], 1);
    let received = session.request(&node, &request).unwrap();
    assert_eq!(received.code, 200);
    let bodies: Vec<_> = carried(&received)
        .iter()
        .map(|message| message.data()[0].clone())
        .collect();
    assert_eq!(bodies, [b"two".to_vec(), b"one".to_vec()]);
}

#[test]
fn a_signature_for_a_node_opens_only_that_node() {
    let nodes = [
        "/new",
        "/new/$management",
        "/new/$deadletterqueue",
        "/new/$deadletterqueue/$management",
        "/old/$management",
        "/old/$deadletterqueue",
    ];
    let bus = bus();
    for signed in nodes {
        let mut session = Session::new(Arc::clone(&bus));
        session.open(Some(HOST)).unwrap();
        let resource = format!("sb://{HOST}{signed}/").replace("$dead", "$Dead");
        assert_eq!(put(&mut session, &resource, "orders-primary", HOUR), 202);
        for (handle, address) in (0..).zip(nodes) {
            let direction = if address.ends_with("$management") {
                Direction::FromClient
            } else {
                Direction::ToClient
            };
            let link = Link::new(0, handle, direction, Some(address.to_owned()));
            // A signature for the queue also opens the queue's nodes.
            let opens = address == signed || (signed == "/new" && address.starts_with(signed));
            let attached = session.attach(&link);
            assert_eq!(attached.is_ok(), opens, "{signed} for {address}");
            if let Err(refused) = attached {
                assert_eq!(refused.condition, AmqpError::UnauthorizedAccess.into());
            }
        }
    }
}

#[test]
fn a_signature_for_a_missing_queue_is_not_found() {
    let mut session = Session::new(bus());
    session.open(Some(HOST)).unwrap();
    for (path, key, code) in [
        ("missing", "orders-primary", 404),
        ("missing/$management", "orders-primary", 404),
        ("missing", "billing-primary", 401),
        ("New/$management", "orders-primary", 202),
    ] {
        let resource = format!("sb://{HOST}/{path}");
        assert_eq!(put(&mut session, &resource, key, HOUR), code, "{path}");
    }
}

/// Puts the queue `new` of `orders` with the settings that it has and the lock duration and the
/// delivery limit given.
fn update(bus: &Bus, lock: &str, count: u32) {
    let namespace = bus.namespace("orders").unwrap();
    let body = json!({"properties": {
        "lockDuration": lock,
        "maxDeliveryCount": count,
        "deadLetteringOnMessageExpiration": true,
        "requiresDuplicateDetection": true,
        "duplicateDetectionHistoryTimeWindow": "PT20S"
    }});
    let updated = put_queue(bus, &namespace, "new", body.to_string().as_bytes());
    assert_eq!(updated.status(), 200);
}

#[test]
fn an_update_of_a_queue_to_the_same_settings_keeps_its_locks_and_links() {
    let bus = bus();
    let (mut session, from, to, node) = attached(&bus);
    assert!(session.transfer(&from, message()).is_accepted());
    let held = session.fetch(&to, 1).remove(0);
    update(&bus, "PT30S", 2);
    for link in [&from, &to, &node] {
        session.check(link).unwrap();
    }
    now(&bus, 29);
    let completed = session.settle(&to, &held.tag, Outcome::Accepted(Accepted {}));
    assert!(completed.is_accepted());
    assert!(messages(&bus).is_empty());
}

#[test]
fn an_update_that_changes_a_queue_ends_its_locks_and_receivers() {
    for (lock, count) in [("PT1M", 2), ("PT30S", 3)] {
        let bus = bus();
        let (mut session, from, to, node) = attached(&bus);
        let dead = dead_letters(&mut session);
        for id in ["held", "waiting"] {
            assert!(
                session
                    .transfer(&from, identified(id, b"work"))
                    .is_accepted()
            );
        }
        let held = session.fetch(&to, 1).remove(0);
        update(&bus, lock, count);
        for link in [&to, &dead] {
            let ended = session.check(link).unwrap_err();
            assert_eq!(
                ended.condition,
                ErrorCondition::LinkError(LinkError::DetachForced)
            );
            // A fetch that comes before the detach takes no message.
            assert_eq!(session.fetch(link, 1), []);
        }
        for link in [&from, &node] {
            session.check(link).unwrap();
        }
        let completed = session.settle(&to, &held.tag, Outcome::Accepted(Accepted {}));
        assert!(!completed.is_accepted());
        session.attach(&to).unwrap();
        let again = session.fetch(&to, 2);
        let received: Vec<_> = again
            .iter()
            .map(|taken| (numbered(taken).1, taken.message.header.delivery_count))
            .collect();
        assert_eq!(received, [(1, 0), (2, 0)], "{lock} {count}");
    }
}

#[test]
fn an_update_that_changes_a_queue_ends_the_lock_of_a_deferred_and_of_a_dead_letter_message() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    for id in ["deferred", "dead"] {
        assert!(
            session
                .transfer(&from, identified(id, b"work"))
                .is_accepted()
        );
    }
    let deferred = session.fetch(&to, 1).remove(0);
    session.settle(&to, &deferred.tag, modified(Some(true), Vec::new()));
    let rejected = session.fetch(&to, 1).remove(0);
    session.settle(
        &to,
        &rejected.tag,
        Outcome::Rejected(Rejected { error: None }),
    );
    let dead = dead_letters(&mut session);
    assert_eq!(session.fetch(&dead, 1).len(), 1);
    let node = session.node_of(&to).unwrap();
    let number = numbered(&deferred).1;
    assert_eq!(
        bus.receive_deferred(&node, &[number], false)
            .unwrap()
            .ok()
            .unwrap()
            .len(),
        1
    );
    assert!(messages(&bus).iter().all(|message| message.lock.is_some()));
    update(&bus, "PT1M", 2);
    let kept = messages(&bus);
    assert!(kept.iter().all(|message| message.lock.is_none()));
    assert!(kept.iter().any(|message| message.state == State::Deferred));
    assert!(kept.iter().any(|message| message.dead));
}

#[test]
fn a_higher_delivery_limit_does_not_bring_back_a_message_that_used_up_the_old_one() {
    for expires in [false, true] {
        let bus = bus();
        let (mut session, from, to, _) = attached(&bus);
        update(&bus, "PT1M", 1);
        session.attach(&to).unwrap();
        assert!(session.transfer(&from, message()).is_accepted());
        let only = session.fetch(&to, 1).remove(0);
        if expires {
            now(&bus, 60);
        } else {
            session.settle(&to, &only.tag, modified(None, Vec::new()));
        }
        update(&bus, "PT1M", 5);
        session.attach(&to).unwrap();
        assert_eq!(session.fetch(&to, 1), []);
        let dead = dead_letters(&mut session);
        assert_eq!(session.fetch(&dead, 1).len(), 1);
    }
}

#[test]
fn a_lowered_delivery_limit_allows_one_more_delivery() {
    for expires in [false, true] {
        let bus = bus();
        let (mut session, from, to, _) = attached(&bus);
        update(&bus, "PT1M", 4);
        session.attach(&to).unwrap();
        assert!(session.transfer(&from, message()).is_accepted());
        for _ in 0..2 {
            let failed = session.fetch(&to, 1).remove(0);
            session.settle(&to, &failed.tag, modified(None, Vec::new()));
        }
        update(&bus, "PT1M", 1);
        session.attach(&to).unwrap();
        let last = session.fetch(&to, 1).remove(0);
        assert_eq!(last.message.header.delivery_count, 2);
        if expires {
            now(&bus, 60);
        } else {
            session.settle(&to, &last.tag, modified(None, Vec::new()));
            assert!(messages(&bus)[0].dead);
        }
        assert_eq!(session.fetch(&to, 1), []);
        let dead = dead_letters(&mut session);
        let moved = session.fetch(&dead, 1).remove(0);
        assert_eq!(moved.message.header.delivery_count, 3);
    }
}

#[test]
fn a_lock_lasts_for_the_duration_that_an_update_sets() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    update(&bus, "PT1M", 2);
    session.attach(&to).unwrap();
    assert!(session.transfer(&from, message()).is_accepted());
    assert_eq!(session.fetch(&to, 1).len(), 1);
    now(&bus, 59);
    assert_eq!(session.fetch(&to, 1), []);
    now(&bus, 60);
    assert_eq!(session.fetch(&to, 1).len(), 1);
}

#[test]
fn a_send_during_an_update_of_the_queue_is_kept() {
    let bus = bus();
    let (mut session, from, to, _) = attached(&bus);
    let other = Arc::clone(&bus);
    let sent = move || assert!(session.transfer(&from, message()).is_accepted());
    after_other(sent, || update(&other, "PT1M", 3));
    assert_eq!(messages(&bus).len(), 1);
    let namespace = bus.namespace("orders").unwrap();
    assert_eq!(bus.queue(&namespace, "new").unwrap().max_delivery_count, 3);
    let mut second = self::session(&bus);
    second.attach(&to).unwrap();
    assert_eq!(second.fetch(&to, 1).len(), 1);
}

#[test]
fn an_abandon_of_a_held_and_a_lost_lock_unlocks_the_held_message() {
    let text = |text: &str| Value::String(text.to_owned());
    for held_first in [true, false] {
        for status in ["abandoned", "completed", "defered", "suspended"] {
            let bus = bus();
            let (mut session, from, to, node) = attached(&bus);
            assert!(
                session
                    .transfer(&from, identified("lost", b"work"))
                    .is_accepted()
            );
            let lost = session.fetch(&to, 1).remove(0);
            now(&bus, 15);
            assert!(
                session
                    .transfer(&from, identified("held", b"work"))
                    .is_accepted()
            );
            let held = session.fetch(&to, 1).remove(0);
            now(&bus, 30);
            let tokens = if held_first {
                guids(&[&held.tag, &lost.tag])
            } else {
                guids(&[&lost.tag, &held.tag])
            };
            let fields = vec![
                ("lock-tokens", tokens),
                ("disposition-status", text(status)),
            ];
            let answer = session
                .request(&node, &asking("update-disposition", fields))
                .unwrap();
            let message = messages(&bus)
                .into_iter()
                .find(|message| message.sequence == numbered(&held).1)
                .unwrap();
            if status == "abandoned" {
                assert_eq!(answer.code, 200);
                assert!(message.lock.is_none());
                assert_eq!(message.deliveries, 0);
            } else {
                assert_eq!(answer.code, 410, "{status}");
                assert!(message.lock.is_some(), "{status}");
                assert_eq!(message.deliveries, 0, "{status}");
            }
        }
    }
}

#[test]
fn a_token_for_a_node_of_a_missing_entity_names_the_node() {
    let mut session = Session::new(bus());
    session.open(Some(HOST)).unwrap();
    let namespace = format!("sb://{HOST}/");
    for (audience, description) in [
        (
            format!("amqps://{HOST}:5671/missing-topic"),
            format!("The messaging entity 'sb://{HOST}/missing-topic' could not be found."),
        ),
        (
            format!("amqps://{HOST}/missing-topic/Subscriptions/s/$management"),
            format!(
                "The messaging entity 'sb://{HOST}/missing-topic/Subscriptions/s/$management' could not be found."
            ),
        ),
    ] {
        let status = put_for(&mut session, &namespace, &audience, "orders-primary", HOUR);
        assert_eq!(status.code, 404, "{audience}");
        assert_eq!(status.description.as_deref(), Some(description.as_str()));
    }
    for audience in [format!("amqps://{HOST}/new"), format!("amqps://{HOST}/")] {
        let status = put_for(&mut session, &namespace, &audience, "orders-primary", HOUR);
        assert_eq!(status.code, 202, "{audience}");
    }
    let refused = put_for(
        &mut session,
        &namespace,
        &format!("amqps://{HOST}/missing-topic"),
        "billing-primary",
        HOUR,
    );
    assert_eq!(refused.code, 401);
}
