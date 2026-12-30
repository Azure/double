use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use azure_double_amqp::serde_amqp::Value;
use azure_double_amqp::types::definitions::{AmqpError, Error, ErrorCondition, LinkError};
use azure_double_amqp::types::messaging::annotations::OwnedKey;
use azure_double_amqp::types::messaging::{ApplicationProperties, Outcome, Properties};
use azure_double_amqp::types::primitives::{OrderedMap, SimpleValue, Symbol};
use azure_double_amqp::{Direction, Handler as _, Link, Message, Outgoing, Status, TOKEN_TYPES};
use azure_double_state::Precondition;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;

use super::{
    BATCH_FORMAT, IDEMPOTENT, MAX_BASIC_MESSAGE_SIZE, OWNER_LEVEL, PARTITION_KEY, SELECTOR,
    Session, partition_of,
};
use crate::hubs::fixture::{KEY, event_hub, hubs};
use crate::hubs::{Group, Hubs, group_key};
use crate::management::MANAGEMENT;

/// The address of partition 0 through `$Default`.
const FIRST: &str = "telemetry/ConsumerGroups/$Default/Partitions/0";
const EARLIEST: &str = "amqp.annotation.x-opt-offset > -1";
const LATEST: &str = "amqp.annotation.x-opt-offset > @latest";

/// A shared access signature for `path` in the namespace `orders`, which expires `lifetime` seconds
/// from now.
fn token(hubs: &Hubs, path: &str, lifetime: u64) -> String {
    let now = hubs.clock.now().duration_since(UNIX_EPOCH).unwrap();
    let expiry = now.as_secs() + lifetime;
    let resource = format!("sb%3A%2F%2Forders.localhost%2F{}", path.replace('/', "%2F"));
    let key = hmac::Key::new(hmac::HMAC_SHA256, KEY.as_bytes());
    let signed = hmac::sign(&key, format!("{resource}\n{expiry}").as_bytes());
    let signature: String = STANDARD
        .encode(signed.as_ref())
        .replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D");
    format!(
        "SharedAccessSignature sr={resource}&sig={signature}&se={expiry}&skn=RootManageSharedAccessKey"
    )
}

/// Puts the shared access signature `token` on `$cbs`.
fn put(session: &mut Session, token: &str) {
    let answer = session.tokens.put(TOKEN_TYPES[0], token);
    assert_eq!(answer, Status::new(200, "OK"));
}

/// A connection with a signature for `path` that lasts an hour.
fn session(hubs: &Arc<Hubs>, path: &str) -> Session {
    let mut session = Session::new(Arc::clone(hubs));
    let opened = azure_double_amqp::Handler::open(&mut session, Some("orders.localhost"));
    opened.unwrap();
    put(&mut session, &token(hubs, path, 3600));
    session
}

fn sender(handle: u32, address: &str) -> Link {
    Link::new(0, handle, Direction::FromClient, Some(address.to_owned()))
}

fn receiver(handle: u32, address: &str, selector: &str, level: Option<i64>) -> Link {
    let mut link = Link::new(0, handle, Direction::ToClient, Some(address.to_owned()));
    link.filters = vec![SELECTOR.to_owned()];
    link.filter_values = vec![Value::String(selector.to_owned())];
    link.properties = level
        .map(|level| (OWNER_LEVEL.to_owned(), Value::Long(level)))
        .into_iter()
        .collect();
    link
}

/// The data section of `bytes`: the descriptor 0x75, and a vbin32.
fn data(bytes: &[u8]) -> Vec<u8> {
    let mut section = vec![0x00, 0x53, 0x75, 0xb0];
    section.extend(u32::try_from(bytes.len()).unwrap().to_be_bytes());
    section.extend(bytes);
    section
}

/// The message annotations section of an event with the partition key `key`.
fn keyed(key: &str) -> Vec<u8> {
    let mut value = vec![0xa1, u8::try_from(key.len()).unwrap()];
    value.extend(key.bytes());
    annotated(PARTITION_KEY, &value)
}

/// A message annotations section with the annotation `name`, a symbol, whose encoded value is
/// `value`.
fn annotated(name: &str, value: &[u8]) -> Vec<u8> {
    let mut map = vec![0xa3, u8::try_from(name.len()).unwrap()];
    map.extend(name.bytes());
    map.extend(value);
    let mut section = vec![
        0x00,
        0x53,
        0x72,
        0xc1,
        u8::try_from(map.len() + 1).unwrap(),
        2,
    ];
    section.extend(map);
    section
}

fn message(format: u32, payload: &[u8]) -> Message {
    let mut message = Message::decode(payload).expect("the message decodes");
    message.format = format;
    message
}

fn event(text: &str) -> Message {
    message(0, &data(text.as_bytes()))
}

/// The error that rejects a message, or `None` when it's accepted.
fn refusal(outcome: Outcome) -> Option<Error> {
    match outcome {
        Outcome::Accepted(_) => None,
        Outcome::Rejected(rejected) => Some(rejected.error.expect("an error")),
        other => panic!("{other:?}"),
    }
}

fn is(error: &Error, condition: impl Into<ErrorCondition>) -> bool {
    error.condition == condition.into()
}

/// The bodies and sequence numbers of the events the receiver `link` gets.
fn read(session: &mut Session, link: &Link) -> Vec<(String, i64)> {
    let name = OwnedKey::Symbol(Symbol::from("x-opt-sequence-number"));
    session
        .fetch(link, 100)
        .into_iter()
        .map(|delivery| {
            let message = Message::decode(&delivery.message.bare).unwrap();
            let body = String::from_utf8(message.data()[0].clone()).unwrap();
            match delivery.message.annotations.unwrap().0.get(&name) {
                Some(Value::Long(sequence)) => (body, *sequence),
                other => panic!("{other:?}"),
            }
        })
        .collect()
}

fn bodies(session: &mut Session, link: &Link) -> Vec<String> {
    read(session, link)
        .into_iter()
        .map(|(body, _)| body)
        .collect()
}

#[test]
fn a_batch_reaches_the_partition_of_its_key_in_order() {
    let hubs = hubs("Standard");
    let hub = event_hub(&hubs, "telemetry", 4);
    let mut session = session(&hubs, "telemetry");
    let link = sender(0, "telemetry");
    session.attach(&link).expect("the sender attaches");
    let mut batch = keyed("device-1");
    batch.extend(data(&data(b"one")));
    batch.extend(data(&data(b"two")));
    assert_eq!(
        refusal(session.transfer(&link, message(BATCH_FORMAT, &batch))),
        None
    );
    // The FNV-1a hash of the key is 1 modulo 4.
    let partition = 1;
    for id in 0..4 {
        let address = format!("telemetry/ConsumerGroups/$Default/Partitions/{id}");
        let link = receiver(id + 1, &address, EARLIEST, None);
        session.attach(&link).expect("the receiver attaches");
        let expected = if id == partition {
            vec![("one".to_owned(), 0), ("two".to_owned(), 1)]
        } else {
            Vec::new()
        };
        assert_eq!(read(&mut session, &link), expected, "{id}");
    }
    let stored = hubs.log(&hub, partition);
    assert!(
        stored
            .from(0)
            .all(|event| event.partition_key.as_deref() == Some("device-1"))
    );
}

/// How many events each of the `partitions` partitions of `event_hub` holds.
fn counts<const PARTITIONS: usize>(session: &mut Session, event_hub: &str) -> [usize; PARTITIONS] {
    std::array::from_fn(|id| {
        let address = format!("{event_hub}/ConsumerGroups/$Default/Partitions/{id}");
        let link = receiver(100, &address, EARLIEST, None);
        session.attach(&link).expect("the receiver attaches");
        let count = read(session, &link).len();
        session.detach(&link);
        count
    })
}

#[test]
fn each_event_hub_takes_its_own_turns() {
    let hubs = hubs("Standard");
    for name in ["telemetry", "telemetry-b"] {
        event_hub(&hubs, name, 2);
    }
    let mut session = session(&hubs, "");
    let links = [sender(0, "telemetry"), sender(1, "telemetry-b")];
    for link in &links {
        session.attach(link).expect("the sender attaches");
    }
    for _ in 0..4 {
        for link in &links {
            assert_eq!(refusal(session.transfer(link, event("one"))), None);
        }
    }
    assert_eq!(counts(&mut session, "telemetry"), [2, 2]);
    assert_eq!(counts(&mut session, "telemetry-b"), [2, 2]);
}

#[test]
fn an_event_hub_that_is_created_again_takes_turns_from_its_first_partition() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 2);
    let mut session = session(&hubs, "telemetry");
    for _ in 0..2 {
        let link = sender(0, "telemetry");
        session.attach(&link).expect("the sender attaches");
        assert_eq!(refusal(session.transfer(&link, event("one"))), None);
        assert_eq!(counts(&mut session, "telemetry"), [1, 0]);
        session.detach(&link);
        assert!(hubs.delete_event_hub("orders", "telemetry"));
        event_hub(&hubs, "telemetry", 2);
    }
}

#[test]
fn partition_keys_reach_more_than_one_partition() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 4);
    let mut session = session(&hubs, "telemetry");
    let link = sender(0, "telemetry");
    session.attach(&link).expect("the sender attaches");
    for key in ["device-0", "device-1", "device-2", "device-3", "device-4"] {
        let mut keyed = keyed(key);
        keyed.extend(data(key.as_bytes()));
        assert_eq!(refusal(session.transfer(&link, message(0, &keyed))), None);
    }
    // The FNV-1a hashes of the keys are 2, 1, 0, 3 and 2 modulo 4.
    assert_eq!(counts(&mut session, "telemetry"), [1, 1, 2, 1]);
}

#[test]
fn a_batch_whose_event_has_another_partition_key_is_refused_without_a_partition() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let (picked, named) = (sender(0, "telemetry"), sender(1, "telemetry/Partitions/0"));
    session.attach(&picked).expect("the sender attaches");
    session
        .attach(&named)
        .expect("the partition sender attaches");
    let mut inner = keyed("device-1");
    inner.extend(data(b"one"));
    let without = data(&inner);
    let mut other = keyed("device-2");
    other.extend(data(&inner));
    for batch in [&without, &other] {
        let refused = refusal(session.transfer(&picked, message(BATCH_FORMAT, batch)));
        assert!(is(&refused.expect("a refusal"), AmqpError::NotImplemented));
        assert_eq!(
            refusal(session.transfer(&named, message(BATCH_FORMAT, batch))),
            None
        );
    }
    let mut same = keyed("device-1");
    same.extend(data(&inner));
    assert_eq!(
        refusal(session.transfer(&picked, message(BATCH_FORMAT, &same))),
        None
    );
    assert_eq!(counts(&mut session, "telemetry"), [3]);
}

/// The refusal of `payload` as one event, as an event of a batch, and as a batch around an event.
fn refusals(session: &mut Session, link: &Link, before: &[u8], after: &[u8]) -> [Option<Error>; 3] {
    let around = |body: &[u8]| [before, body, after].concat();
    let one = around(&data(b"one"));
    [
        message(0, &one),
        message(BATCH_FORMAT, &data(&one)),
        message(BATCH_FORMAT, &around(&data(&data(b"one")))),
    ]
    .map(|sent| refusal(session.transfer(link, sent)))
}

#[test]
fn an_event_with_a_part_that_a_receiver_would_not_get_is_refused() {
    let hubs = hubs("Standard");
    let hub = event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let link = sender(0, "telemetry/Partitions/0");
    session.attach(&link).expect("the sender attaches");
    let text = [0xa1, 1, b'a'];
    let header = |list: &[u8]| [&[0x00, 0x53, 0x70, 0xc0], list].concat();
    for (before, after, named) in [
        (annotated("x-tenant", &text), &[][..], "x-tenant"),
        // A partition key that is a small int, not a string.
        (annotated(PARTITION_KEY, &[0x54, 1]), &[], PARTITION_KEY),
        // A header that is durable, one with the priority 5, and one with a time to live of 1 ms.
        (header(&[2, 1, 0x41]), &[], "durable"),
        (header(&[4, 2, 0x42, 0x50, 5]), &[], "priority"),
        (header(&[5, 3, 0x42, 0x40, 0x52, 1]), &[], "time to live"),
        (Vec::new(), &[0x00, 0x53, 0x78, 0xc1, 1, 0], "footer"),
    ] {
        for refused in refusals(&mut session, &link, &before, after) {
            let refused = refused.unwrap_or_else(|| panic!("{named} is accepted"));
            assert!(is(&refused, AmqpError::NotImplemented), "{refused:?}");
            assert!(refused.description.unwrap().contains(named), "{named}");
        }
    }
    assert!(hubs.log(&hub, 0).is_empty());
}

/// An application can send an event that it received, with the header and the annotations that it
/// got.
#[test]
fn a_received_event_is_sent_on_with_new_annotations() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let (sender, receiver) = (sender(0, "telemetry"), receiver(1, FIRST, EARLIEST, None));
    session.attach(&sender).expect("the sender attaches");
    session.attach(&receiver).expect("the receiver attaches");
    let mut keyed = keyed("device-1");
    keyed.extend(data(b"one"));
    assert_eq!(refusal(session.transfer(&sender, message(0, &keyed))), None);
    let delivered = session.fetch(&receiver, 1).remove(0).message;
    let mut relayed = message(0, &delivered.bare);
    relayed.header = Some(delivered.header);
    relayed.annotations = delivered.annotations;
    assert_eq!(refusal(session.transfer(&sender, relayed)), None);
    assert_eq!(read(&mut session, &receiver), [("one".to_owned(), 1)]);
}

#[test]
fn a_batch_without_a_data_section_is_rejected() {
    let hubs = hubs("Standard");
    let hub = event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let link = sender(0, "telemetry");
    session.attach(&link).expect("the sender attaches");
    // An amqp-value section that holds a string, and an amqp-sequence section that holds an empty
    // list.
    for body in [
        &[0x00, 0x53, 0x77, 0xa1, 1, b'a'][..],
        &[0x00, 0x53, 0x76, 0x45],
    ] {
        let refused = refusal(session.transfer(&link, message(BATCH_FORMAT, body)));
        assert!(is(&refused.expect("a refusal"), AmqpError::DecodeError));
        // The same body is an event when the message isn't a batch.
        assert_eq!(refusal(session.transfer(&link, message(0, body))), None);
    }
    assert_eq!(hubs.log(&hub, 0).from(0).count(), 2);
}

#[test]
fn a_sender_that_asks_to_publish_idempotently_is_refused() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let mut link = sender(0, "telemetry/Partitions/0");
    link.desired_capabilities = vec!["com.microsoft:georeplication".to_owned()];
    session.attach(&link).unwrap();
    link.handle = 1;
    link.desired_capabilities.push(IDEMPOTENT.to_owned());
    let refused = session.attach(&link).unwrap_err();
    assert!(is(&refused, AmqpError::NotImplemented), "{refused:?}");
}

#[test]
fn a_higher_owner_level_disconnects_the_other_receivers() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut first = session(&hubs, "telemetry");
    let mut second = session(&hubs, "telemetry");
    let shared = receiver(0, FIRST, EARLIEST, None);
    first.attach(&shared).expect("a shared receiver");
    let low = receiver(0, FIRST, EARLIEST, Some(1));
    second.attach(&low).expect("an owner");
    let ended = first.check(&shared).unwrap_err();
    assert!(is(&ended, LinkError::Stolen), "{ended:?}");
    first.detach(&shared);

    for level in [None, Some(0)] {
        let refused = first
            .attach(&receiver(1, FIRST, EARLIEST, level))
            .unwrap_err();
        assert!(is(&refused, LinkError::Stolen), "{refused:?}");
    }
    second.check(&low).unwrap();
    let high = receiver(2, FIRST, EARLIEST, Some(2));
    first.attach(&high).expect("a higher owner");
    let ended = second.check(&low).unwrap_err();
    assert!(is(&ended, LinkError::Stolen), "{ended:?}");
    second.detach(&low);
    first.check(&high).unwrap();

    // A connection that ends without a detach frees its receivers' places.
    drop(first);
    second.attach(&shared).unwrap();
}

#[test]
fn an_owner_level_covers_one_partition_in_one_consumer_group() {
    let hubs = hubs("Standard");
    let hub = event_hub(&hubs, "telemetry", 2);
    let group = Group {
        id: "consumergroups/audit".to_owned(),
        name: "audit".to_owned(),
        created: UNIX_EPOCH,
        updated: UNIX_EPOCH,
    };
    let stored = hubs
        .groups
        .put(&group_key(&hub, "audit"), group, Precondition::Absent);
    stored.unwrap();
    let mut session = session(&hubs, "telemetry");
    let owner = receiver(0, FIRST, EARLIEST, Some(1));
    session.attach(&owner).expect("an owner");
    for (handle, address) in [
        (1, "telemetry/ConsumerGroups/$Default/Partitions/1"),
        (2, "telemetry/ConsumerGroups/audit/Partitions/0"),
    ] {
        let shared = receiver(handle, address, EARLIEST, None);
        assert!(session.attach(&shared).is_ok(), "{address}");
    }
    session.check(&owner).unwrap();
    let mut odd = receiver(3, FIRST, EARLIEST, Some(2));
    odd.properties[0].1 = Value::String("2".to_owned());
    let refused = session.attach(&odd).unwrap_err();
    assert!(is(&refused, AmqpError::InvalidField), "{refused:?}");
}

#[test]
fn a_partition_takes_five_receivers_without_an_owner_level() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let link = |handle| receiver(handle, FIRST, EARLIEST, None);
    for handle in 0..5 {
        session.attach(&link(handle)).expect("a receiver");
    }
    let refused = session.attach(&link(5)).unwrap_err();
    assert!(
        is(&refused, AmqpError::ResourceLimitExceeded),
        "{refused:?}"
    );
    session.detach(&link(0));
    session.attach(&link(5)).unwrap();
}

#[test]
fn links_end_with_their_event_hub_and_miss_nothing_of_the_next_one() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let (old_sender, old_receiver) = (sender(0, "telemetry"), receiver(1, FIRST, EARLIEST, None));
    session.attach(&old_sender).expect("the sender attaches");
    session
        .attach(&old_receiver)
        .expect("the receiver attaches");
    assert_eq!(refusal(session.transfer(&old_sender, event("old"))), None);
    assert_eq!(bodies(&mut session, &old_receiver), ["old"]);

    assert!(hubs.delete_event_hub("orders", "telemetry"));
    event_hub(&hubs, "telemetry", 1);
    let refused = refusal(session.transfer(&old_sender, event("late"))).expect("a refusal");
    assert!(is(&refused, AmqpError::NotFound));
    for link in [&old_sender, &old_receiver] {
        let ended = session.check(link).unwrap_err();
        assert!(is(&ended, AmqpError::NotFound), "{ended:?}");
        session.detach(link);
    }

    let (sender, receiver) = (sender(2, "telemetry"), receiver(3, FIRST, EARLIEST, None));
    session.attach(&sender).expect("the sender attaches");
    session.attach(&receiver).expect("the receiver attaches");
    assert_eq!(refusal(session.transfer(&sender, event("new"))), None);
    assert_eq!(read(&mut session, &receiver), [("new".to_owned(), 0)]);
}

#[test]
fn a_signature_covers_only_its_own_resource() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 2);
    event_hub(&hubs, "telemetry2", 1);
    let refused = |session: &mut Session, link: &Link| {
        let refused = session.attach(link).unwrap_err();
        assert!(is(&refused, AmqpError::UnauthorizedAccess), "{refused:?}");
    };
    let mut narrow = session(&hubs, "Telemetry/Partitions/1");
    narrow.attach(&sender(0, "telemetry/Partitions/1")).unwrap();
    refused(&mut narrow, &sender(1, "telemetry"));
    refused(&mut narrow, &sender(1, "telemetry/Partitions/0"));
    refused(&mut narrow, &receiver(1, FIRST, EARLIEST, None));
    let mut hub = session(&hubs, "telemetry");
    hub.attach(&sender(0, "telemetry/Partitions/0")).unwrap();
    hub.attach(&receiver(1, FIRST, EARLIEST, None)).unwrap();
    refused(&mut hub, &sender(2, "telemetry2"));
}

/// Azure, measured, gave a receiver of a consumer group that doesn't exist the partition's events,
/// and didn't create the group.
#[test]
fn a_receiver_of_a_missing_consumer_group_reads_without_creating_it() {
    let hubs = hubs("Standard");
    let hub = event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let sender = sender(0, "telemetry/Partitions/0");
    session.attach(&sender).expect("the sender attaches");
    assert_eq!(refusal(session.transfer(&sender, event("earlier"))), None);

    let missing = receiver(
        1,
        "telemetry/ConsumerGroups/missing/Partitions/0",
        EARLIEST,
        None,
    );
    session.attach(&missing).expect("the receiver attaches");
    assert_eq!(refusal(session.transfer(&sender, event("later"))), None);
    assert_eq!(bodies(&mut session, &missing), ["earlier", "later"]);
    session.check(&missing).unwrap();
    assert!(hubs.groups.get(&group_key(&hub, "missing")).is_none());
}

#[test]
fn a_signature_for_a_missing_event_hub_is_not_found() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    for path in ["missing", "missing/Partitions/0"] {
        let answer = session
            .tokens
            .put(TOKEN_TYPES[0], &token(&hubs, path, 3600));
        let description = "The messaging entity 'orders/missing' could not be found.";
        assert_eq!(answer, Status::new(404, description), "{path}");
    }
    // The connection keeps what its earlier signature covers.
    session.attach(&sender(0, "telemetry")).unwrap();
}

#[test]
fn a_link_ends_when_its_signature_expires() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let (sender, receiver) = (sender(0, "telemetry"), receiver(1, FIRST, EARLIEST, None));
    session.attach(&sender).expect("the sender attaches");
    session.attach(&receiver).expect("the receiver attaches");
    let later = |hubs: &Hubs, seconds| {
        let now = hubs.clock.now();
        hubs.clock
            .set(now + Duration::from_secs(seconds), None)
            .unwrap();
    };
    // A new signature for the same resource replaces the old one, and the links stay.
    later(&hubs, 3000);
    put(&mut session, &token(&hubs, "telemetry", 3600));
    later(&hubs, 3000);
    session.check(&sender).unwrap();
    session.check(&receiver).unwrap();
    assert_eq!(refusal(session.transfer(&sender, event("in time"))), None);

    later(&hubs, 1000);
    let refused = refusal(session.transfer(&sender, event("late"))).expect("a refusal");
    assert!(is(&refused, AmqpError::UnauthorizedAccess));
    for link in [&sender, &receiver] {
        let ended = session.check(link).unwrap_err();
        assert!(is(&ended, AmqpError::UnauthorizedAccess), "{ended:?}");
    }
}

#[test]
fn a_sender_in_a_basic_namespace_has_a_smaller_max_message_size() {
    for (sku, size) in [("Basic", Some(MAX_BASIC_MESSAGE_SIZE)), ("Standard", None)] {
        let hubs = hubs(sku);
        event_hub(&hubs, "telemetry", 1);
        let mut session = session(&hubs, "telemetry");
        let link = sender(0, "telemetry");
        session.attach(&link).expect("the sender attaches");
        assert_eq!(session.max_message_size(&link), size, "{sku}");
    }
}

#[test]
fn a_receiver_at_a_later_position_gets_only_the_events_from_there() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let sender = sender(0, "telemetry");
    session.attach(&sender).expect("the sender attaches");
    assert_eq!(refusal(session.transfer(&sender, event("before"))), None);
    let largest = format!("amqp.annotation.x-opt-sequence-number > {}", i64::MAX);
    let (latest, past) = (
        receiver(1, FIRST, LATEST, None),
        receiver(2, FIRST, &largest, None),
    );
    session.attach(&latest).expect("the receiver attaches");
    session.attach(&past).expect("the receiver attaches");
    assert_eq!(refusal(session.transfer(&sender, event("after"))), None);
    assert_eq!(read(&mut session, &latest), [("after".to_owned(), 1)]);
    assert_eq!(read(&mut session, &past), []);
}

/// A READ request for the event hub.
fn request(token: &str) -> Message {
    let mut application = OrderedMap::new();
    for (name, value) in [
        ("operation", "READ"),
        ("type", "com.microsoft:eventhub"),
        ("name", "telemetry"),
        ("security_token", token),
    ] {
        application.insert(name.to_owned(), SimpleValue::String(value.to_owned()));
    }
    let bare = Outgoing::bare(
        &Properties::default(),
        &ApplicationProperties(application),
        &Value::Null,
    );
    message(0, &bare.expect("the request encodes"))
}

#[test]
fn a_management_request_needs_a_signature_that_covers_the_event_hub() {
    let hubs = hubs("Standard");
    event_hub(&hubs, "telemetry", 1);
    let mut session = session(&hubs, "telemetry");
    let requests = sender(0, MANAGEMENT);
    session
        .attach(&requests)
        .expect("the request link attaches");
    for (path, expected) in [
        ("", 200),
        ("telemetry", 200),
        ("telemetry/Partitions/0", 401),
    ] {
        let token = token(&hubs, path, 60);
        let response = session.request(&requests, &request(&token)).unwrap();
        assert_eq!(response.code, expected, "{path}");
    }
}

#[test]
fn partitions_are_named_by_their_number() {
    assert_eq!(partition_of("0", 4), Some(0));
    assert_eq!(partition_of("3", 4), Some(3));
    for missing in ["4", "-1", "01", "a", ""] {
        assert_eq!(partition_of(missing, 4), None, "{missing}");
    }
}
