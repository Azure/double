//! One AMQP 1.0 connection to the Service Bus listener. The client puts a shared access signature
//! on the `$cbs` node, signed with a key of its namespace's `RootManageSharedAccessKey` rule, and
//! then attaches links to queues of that namespace: a sender link to send messages, and a receiver
//! link that receives them in peek-lock mode and completes them.
//!
//! Microsoft documents the token in [Service Bus access control with Shared Access
//! Signatures](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-sas), and
//! the frames in [AMQP 1.0 in Azure Service Bus and Event Hubs protocol
//! guide](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use azure_double_amqp::serde_amqp::Value;
use azure_double_amqp::types::definitions::{AmqpError, Error, ErrorCondition};
use azure_double_amqp::types::messaging::annotations::OwnedKey;
use azure_double_amqp::types::messaging::{
    Accepted, Header, MessageAnnotations, Outcome, Rejected,
};
use azure_double_amqp::types::primitives::{OrderedMap, Symbol, Timestamp};
use azure_double_amqp::{Delivery, Direction, Handler, Link, Message, Outgoing, PutToken, Status};
use azure_double_state::Precondition;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::percent_decode_str;
use ring::hmac;

use crate::bus::{Bus, Lock, Queue, ROOT_RULE, Stored, message_key, messages_key, queue_key};

/// The token types a client puts on the `$cbs` node with a shared access signature.
const TOKEN_TYPES: [&str; 2] = ["servicebus.windows.net:sastoken", "jwt"];
const LOCK_LOST: &str = "com.microsoft:message-lock-lost";

/// Why a link ends, and why a frame that arrives before its detach is refused.
const QUEUE_GONE: &str = "The queue that the link was attached to no longer exists.";

/// What one connection knows: the namespace it opened, the namespace its client put a valid token
/// for and the paths in it that its tokens cover, the queue of each link, and the message behind each
/// delivery tag it handed out.
pub(crate) struct Session {
    bus: Arc<Bus>,
    namespace: Option<String>,
    authorized: Option<String>,
    scopes: BTreeSet<String>,
    links: HashMap<(u16, u32), Attached>,
    deliveries: HashMap<Vec<u8>, String>,
}

/// The queue that a link was attached to: its [`queue_key`], and its [`messages_key`], which no
/// other queue has. A later queue of the same name is another queue, so the link doesn't serve it.
#[derive(Clone)]
struct Attached {
    queue: String,
    messages: String,
}

impl Session {
    pub(crate) fn new(bus: Arc<Bus>) -> Self {
        Self {
            bus,
            namespace: None,
            authorized: None,
            scopes: BTreeSet::new(),
            links: HashMap::new(),
            deliveries: HashMap::new(),
        }
    }

    /// The name of the namespace a valid shared access signature `token` is for, and the path in
    /// that namespace it covers, which is empty when it covers the whole namespace.
    fn verify(&self, token: &str) -> Result<(String, String), &'static str> {
        let body = token
            .strip_prefix("SharedAccessSignature ")
            .ok_or("The token isn't a shared access signature.")?;
        let field = |name: &str| {
            body.split('&')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        };
        let (Some(resource), Some(signature), Some(expiry), Some(rule)) =
            (field("sr"), field("sig"), field("se"), field("skn"))
        else {
            return Err("The shared access signature needs sr, sig, se and skn.");
        };
        let (namespace, path) = scope_of(&percent_decode_str(resource).decode_utf8_lossy())
            .ok_or("The shared access signature's sr names no namespace.")?;
        if let Some(opened) = &self.namespace
            && !opened.eq_ignore_ascii_case(&namespace)
        {
            return Err("The shared access signature is for another namespace.");
        }
        let entry = self
            .bus
            .namespace(&namespace)
            .ok_or("The namespace doesn't exist.")?;
        if !rule.eq_ignore_ascii_case(ROOT_RULE) {
            return Err("The namespace has no authorization rule of that name.");
        }
        let expiry: u64 = expiry.parse().map_err(|_number| "The se isn't a number.")?;
        let now = self
            .bus
            .clock
            .now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        if expiry <= now {
            return Err("The shared access signature expired.");
        }
        let signature = STANDARD
            .decode(percent_decode_str(signature).decode_utf8_lossy().as_bytes())
            .map_err(|_base64| "The sig isn't base64.")?;
        let signed = format!("{resource}\n{expiry}");
        let valid = entry.keys.iter().any(|key| {
            let key = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
            hmac::verify(&key, signed.as_bytes(), &signature).is_ok()
        });
        if valid {
            Ok((entry.name.to_ascii_lowercase(), path))
        } else {
            Err("The shared access signature's sig doesn't match a key of the rule.")
        }
    }

    /// Adds what a valid `token` covers to what the connection can open. A token for another
    /// namespace replaces the earlier ones.
    fn authorize(&mut self, token_type: &str, token: &str) -> Status {
        if !TOKEN_TYPES.contains(&token_type) {
            return Status::new(400, format!("The token type '{token_type}' isn't served."));
        }
        match self.verify(token) {
            Ok((namespace, path)) => {
                if self.authorized.as_ref() != Some(&namespace) {
                    self.scopes.clear();
                }
                self.authorized = Some(namespace);
                self.scopes.insert(path);
                Status::new(202, "Accepted")
            }
            Err(reason) => Status::new(401, reason),
        }
    }

    /// The queue `link` addresses, or the error that refuses the link.
    fn queue_of(&self, link: &Link) -> Result<Attached, Error> {
        let Some(namespace) = self.authorized.as_deref() else {
            return Err(error(
                AmqpError::UnauthorizedAccess,
                "Put a valid shared access signature on $cbs before attaching a link.",
            ));
        };
        let address = link.address.as_deref().unwrap_or_default();
        let path = address.split_once("://").map_or(address, |(_, rest)| {
            rest.split_once('/').map_or("", |(_, path)| path)
        });
        let queue = path.trim_matches('/');
        if queue.is_empty() || queue.contains('/') || queue.starts_with('$') {
            return Err(error(
                AmqpError::NotImplemented,
                &format!("Azure Double serves links to queues only, not to '{address}'."),
            ));
        }
        if link.direction == Direction::ToClient && link.settled_on_send {
            return Err(error(
                AmqpError::NotImplemented,
                "Azure Double serves receivers in peek-lock mode only.",
            ));
        }
        if !link.filters.is_empty() {
            return Err(error(
                AmqpError::NotImplemented,
                &format!(
                    "Azure Double serves receivers without filters only, not with {}.",
                    link.filters.join(", ")
                ),
            ));
        }
        let name = queue.to_ascii_lowercase();
        if !self.scopes.contains("") && !self.scopes.contains(&name) {
            return Err(error(
                AmqpError::UnauthorizedAccess,
                &format!("No shared access signature on $cbs covers '{namespace}/{queue}'."),
            ));
        }
        let Some(entry) = self.bus.queue(namespace, queue) else {
            return Err(error(
                AmqpError::NotFound,
                &format!("The messaging entity '{namespace}/{queue}' could not be found."),
            ));
        };
        let queue = queue_key(namespace, queue);
        let messages = messages_key(&queue, &entry);
        Ok(Attached { queue, messages })
    }

    /// The queue of a link as it is now, or `None` once it was deleted, also when a queue of the
    /// same name exists again.
    fn queue(&self, attached: &Attached) -> Option<Arc<Queue>> {
        let (namespace, name) = attached.queue.split_once('/')?;
        self.bus
            .queue(namespace, name)
            .filter(|queue| messages_key(&attached.queue, queue) == attached.messages)
    }

    /// The queue that `link` was attached to and its settings as they are now, or the error that
    /// ends the link.
    fn attached(&self, link: &Link) -> Result<(&Attached, Arc<Queue>), Error> {
        self.links
            .get(&(link.channel, link.handle))
            .and_then(|attached| Some((attached, self.queue(attached)?)))
            .ok_or_else(|| error(AmqpError::NotFound, QUEUE_GONE))
    }

    /// Stores the message `bare` in a link's queue. Returns `false`, and stores nothing, when that
    /// queue was deleted.
    fn store(&self, attached: &Attached, bare: Vec<u8>) -> bool {
        let sequence = self.bus.next_sequence();
        let stored = Stored {
            sequence,
            bare,
            enqueued: self.bus.clock.now(),
            deliveries: 0,
            lock: None,
        };
        let key = message_key(&attached.messages, sequence);
        let _ = self.bus.messages.put(&key, stored, Precondition::Absent);
        // The delete of the queue may have missed this message, which would then stay in the store.
        let kept = self.queue(attached).is_some();
        if !kept {
            let _ = self.bus.messages.delete(&key, Precondition::None);
        }
        kept
    }
}

impl Handler for Session {
    fn open(&mut self, hostname: Option<&str>) -> Result<(), Error> {
        self.namespace = hostname
            .and_then(|host| host.split('.').next())
            .filter(|label| !label.is_empty())
            .map(str::to_ascii_lowercase);
        Ok(())
    }

    fn put_token(&mut self, token: PutToken) -> Status {
        self.authorize(&token.token_type, &token.token)
    }

    fn attach(&mut self, link: &Link) -> Result<(), Error> {
        let queue = self.queue_of(link)?;
        self.links.insert((link.channel, link.handle), queue);
        Ok(())
    }

    fn check(&mut self, link: &Link) -> Result<(), Error> {
        self.attached(link).map(|_| ())
    }

    fn transfer(&mut self, link: &Link, message: Message) -> Outcome {
        if let Some(feature) = unserved(&message) {
            return rejected(error(
                AmqpError::NotImplemented,
                &format!("Azure Double doesn't serve {feature}."),
            ));
        }
        match self.attached(link) {
            Ok((attached, _)) if self.store(attached, message.bare().to_vec()) => {
                Outcome::Accepted(Accepted {})
            }
            Ok(_) => rejected(error(AmqpError::NotFound, QUEUE_GONE)),
            Err(gone) => rejected(gone),
        }
    }

    fn fetch(&mut self, link: &Link, credit: u32) -> Vec<Delivery> {
        let Ok((attached, settings)) = self.attached(link) else {
            return Vec::new();
        };
        let now = self.bus.clock.now();
        let prefix = format!("{}/", attached.messages);
        let mut waiting: Vec<_> = self
            .bus
            .messages
            .snapshot()
            .iter()
            .filter(|(key, entry)| {
                key.starts_with(&prefix)
                    && entry.value.deliveries < settings.max_delivery_count
                    && entry
                        .value
                        .lock
                        .as_ref()
                        .is_none_or(|lock| lock.until <= now)
            })
            .map(|(key, entry)| (key.to_owned(), entry.clone()))
            .collect();
        waiting.sort_by(|left, right| left.0.cmp(&right.0));
        let mut deliveries = Vec::new();
        for (key, entry) in waiting {
            if deliveries.len() >= usize::try_from(credit).unwrap_or(usize::MAX) {
                break;
            }
            let token = self.bus.next_lock_token();
            let until = now + settings.lock_duration;
            let mut locked = Stored::clone(&entry.value);
            locked.lock = Some(Lock { token, until });
            locked.deliveries = entry.value.deliveries.saturating_add(1);
            if self
                .bus
                .messages
                .put(&key, locked, Precondition::Matches(entry.version))
                .is_err()
            {
                continue;
            }
            let header = Header {
                delivery_count: entry.value.deliveries,
                ..Header::default()
            };
            let mut annotations = OrderedMap::new();
            annotations.insert(
                OwnedKey::Symbol(Symbol::from("x-opt-sequence-number")),
                Value::Long(entry.value.sequence),
            );
            annotations.insert(
                OwnedKey::Symbol(Symbol::from("x-opt-enqueued-time")),
                Value::Timestamp(timestamp(entry.value.enqueued)),
            );
            annotations.insert(
                OwnedKey::Symbol(Symbol::from("x-opt-locked-until")),
                Value::Timestamp(timestamp(until)),
            );
            let message = Outgoing::new(header, entry.value.bare.clone())
                .with_annotations(MessageAnnotations(annotations));
            self.deliveries.insert(token.to_vec(), key);
            deliveries.push(Delivery::new(token.to_vec(), message));
        }
        deliveries
    }

    fn settle(&mut self, link: &Link, tag: &[u8], outcome: Outcome) -> Outcome {
        if let Err(gone) = self.attached(link) {
            return rejected(gone);
        }
        let Some(key) = self.deliveries.remove(tag) else {
            return lock_lost();
        };
        let now = self.bus.clock.now();
        let Some(entry) = self.bus.messages.get(&key).filter(|entry| {
            entry
                .value
                .lock
                .as_ref()
                .is_some_and(|lock| lock.token == tag && lock.until > now)
        }) else {
            return lock_lost();
        };
        if !outcome.is_accepted() {
            self.deliveries.insert(tag.to_vec(), key);
            return rejected(error(
                AmqpError::NotImplemented,
                "Azure Double settles a received message only by completing it.",
            ));
        }
        match self
            .bus
            .messages
            .delete(&key, Precondition::Matches(entry.version))
        {
            Ok(true) => Outcome::Accepted(Accepted {}),
            _ => lock_lost(),
        }
    }

    fn detach(&mut self, link: &Link) {
        self.links.remove(&(link.channel, link.handle));
    }
}

/// The namespace and the path an `sr` names, in lowercase: the first label of its host and what
/// follows the host, as in `amqps://<namespace>.servicebus.windows.net/<queue>`. The path is empty
/// when the `sr` names the whole namespace.
fn scope_of(resource: &str) -> Option<(String, String)> {
    let rest = resource
        .split_once("://")
        .map_or(resource, |(_, rest)| rest);
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.split(':').next()?;
    let label = host.split('.').next()?;
    (!label.is_empty() && host.contains('.')).then(|| {
        (
            label.to_ascii_lowercase(),
            path.trim_matches('/').to_ascii_lowercase(),
        )
    })
}

/// What `message` asks for that a queue here doesn't do, when it asks for something: several
/// messages in one transfer, an expiry, or a message annotation, which is how a client schedules
/// a message or names its partition.
fn unserved(message: &Message) -> Option<String> {
    if message.format != 0 {
        return Some(format!(
            "messages in the format {:#x}, such as a batch",
            message.format
        ));
    }
    let expires = message
        .header
        .as_ref()
        .is_some_and(|header| header.ttl.is_some())
        || message
            .properties
            .as_ref()
            .is_some_and(|properties| properties.absolute_expiry_time.is_some());
    if expires {
        return Some("a time to live on a message".to_owned());
    }
    let (name, _) = message.annotations.as_ref()?.0.iter().next()?;
    Some(match name {
        OwnedKey::Symbol(name) => format!("the message annotation {}", name.as_str()),
        OwnedKey::Ulong(number) => format!("the message annotation {number}"),
    })
}

fn timestamp(time: SystemTime) -> Timestamp {
    let millis = time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    });
    Timestamp::from_milliseconds(millis)
}

fn error(condition: impl Into<ErrorCondition>, description: &str) -> Error {
    Error::new(condition, Some(description.to_owned()), None)
}

fn rejected(error: Error) -> Outcome {
    Outcome::Rejected(Rejected { error: Some(error) })
}

fn lock_lost() -> Outcome {
    rejected(error(
        ErrorCondition::Custom(Symbol::from(LOCK_LOST)),
        "The lock on the message expired or was lost, so another receiver can receive it.",
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use azure_double_ambient::ServiceClock;
    use azure_double_amqp::serde_amqp::{Value, to_vec};
    use azure_double_amqp::types::definitions::{AmqpError, ErrorCondition};
    use azure_double_amqp::types::messaging::annotations::OwnedKey;
    use azure_double_amqp::types::messaging::{
        Accepted, Data, Header, MessageAnnotations, Outcome, Released,
    };
    use azure_double_amqp::types::primitives::{Binary, OrderedMap, Symbol, Timestamp};
    use azure_double_amqp::{Direction, Handler as _, Link, Message};
    use azure_double_provider::http::StatusCode;
    use azure_double_provider::resources::{Admission, Resources};
    use azure_double_state::Precondition;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    use ring::hmac;

    use super::{LOCK_LOST, Session, TOKEN_TYPES, scope_of};
    use crate::bus::{Bus, Namespace, Queue, queue_key};
    use crate::namespaces::{delete_queue, put_queue};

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
        let bus = Bus::new(clock, Resources::default());
        for name in ["orders", "billing"] {
            let namespace = Namespace {
                id: format!("/namespaces/{name}"),
                name: name.to_owned(),
                location: "westus".to_owned(),
                sku: "Standard".to_owned(),
                tags: serde_json::Value::Null,
                keys: [format!("{name}-primary"), format!("{name}-secondary")],
                operation: String::new(),
                created: START,
                updated: START,
                admission: Admission::default(),
            };
            bus.namespaces
                .put(name, namespace, Precondition::Absent)
                .unwrap();
            for queue in ["new", "old"] {
                add_queue(&bus, name, queue);
            }
        }
        bus
    }

    fn add_queue(bus: &Bus, namespace: &str, name: &str) {
        let queue = Queue {
            id: format!("/namespaces/{namespace}/queues/{name}"),
            name: name.to_owned(),
            lock_duration: seconds(30),
            max_delivery_count: 2,
            incarnation: bus.next_incarnation(),
        };
        bus.put_queue(&queue_key(namespace, name), &queue);
    }

    /// The status of putting a signature over `resource`, made with `key`, that expires `expiry`
    /// seconds after [`START`].
    fn put(session: &mut Session, resource: &str, key: &str, expiry: u64) -> i32 {
        let encode = |text: &str| utf8_percent_encode(text, NON_ALPHANUMERIC).to_string();
        let resource = encode(resource);
        let key = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
        let signature = hmac::sign(&key, format!("{resource}\n{expiry}").as_bytes());
        let signature = encode(&STANDARD.encode(signature));
        let token = format!(
            "SharedAccessSignature sr={resource}&sig={signature}&se={expiry}&skn=RootManageSharedAccessKey"
        );
        session.authorize(TOKEN_TYPES[0], &token).code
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

    fn on_channel(channel: u16, mut link: Link) -> Link {
        link.channel = channel;
        link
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
            AmqpError::NotImplemented.into()
        );
        assert_eq!(
            session.attach(&receiver("/missing")).unwrap_err().condition,
            AmqpError::NotFound.into()
        );
        session.attach(&receiver("/new")).unwrap();
    }

    #[test]
    fn a_resource_names_the_first_label_of_its_host_and_a_path() {
        let scope = |namespace: &str, path: &str| Some((namespace.to_owned(), path.to_owned()));
        assert_eq!(
            scope_of("amqps://Orders.service-bus.azure-double.localhost/Queue/"),
            scope("orders", "queue")
        );
        assert_eq!(
            scope_of("sb://orders.servicebus.windows.net:5671"),
            scope("orders", "")
        );
        assert_eq!(scope_of("amqps://localhost/queue"), None);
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

    #[test]
    fn a_message_that_asks_for_an_unserved_feature_is_refused_by_name_and_not_stored() {
        let bus = bus();
        let mut session = session(&bus);
        let link = sender("/new");
        session.attach(&link).unwrap();
        let mut batch = message();
        batch.format = 0x8001_3700;
        let mut expiring = message();
        expiring.header = Some(Header {
            ttl: Some(1000),
            ..Header::default()
        });
        let mut annotations = OrderedMap::new();
        annotations.insert(
            OwnedKey::Symbol(Symbol::from("x-opt-scheduled-enqueue-time")),
            Value::Timestamp(Timestamp::from_milliseconds(1000)),
        );
        let mut scheduled = message();
        scheduled.annotations = Some(MessageAnnotations(annotations));
        for (message, feature) in [
            (batch, "0x80013700"),
            (expiring, "time to live"),
            (scheduled, "x-opt-scheduled-enqueue-time"),
        ] {
            let (condition, description) = refusal(session.transfer(&link, message));
            assert_eq!(condition, AmqpError::NotImplemented.into());
            assert!(description.contains(feature), "{description}");
        }
        assert_eq!(bus.messages.snapshot().iter().count(), 0);
        assert!(session.transfer(&link, message()).is_accepted());
        assert_eq!(bus.messages.snapshot().iter().count(), 1);
    }

    #[test]
    fn a_message_isnt_stored_in_a_deleted_queue() {
        let bus = bus();
        let mut session = session(&bus);
        let link = sender("/new");
        session.attach(&link).unwrap();
        bus.queues.delete("orders/new", Precondition::None).unwrap();
        let (condition, _) = refusal(session.transfer(&link, message()));
        assert_eq!(condition, AmqpError::NotFound.into());
        assert_eq!(bus.messages.snapshot().iter().count(), 0);
        let ended = session.check(&link).unwrap_err();
        assert_eq!(ended.condition, AmqpError::NotFound.into());
    }

    #[test]
    fn a_message_isnt_stored_in_a_queue_deleted_during_the_send() {
        let bus = bus();
        let session = session(&bus);
        let attached = session.queue_of(&sender("/new")).unwrap();
        let key = queue_key("orders", "new");
        let deleted = bus.remove_queue(&key).unwrap();
        bus.delete_messages(&key, &deleted);
        assert!(!session.store(&attached, Vec::new()));
        assert_eq!(bus.messages.snapshot().iter().count(), 0);

        let recreated = Queue {
            incarnation: bus.next_incarnation(),
            ..Queue::clone(&deleted)
        };
        bus.put_queue(&key, &recreated);
        assert!(!session.store(&attached, Vec::new()));
        assert_eq!(bus.messages.snapshot().iter().count(), 0);
    }

    #[test]
    fn resource_manager_updates_keep_a_queues_messages_and_its_delete_removes_them() {
        let bus = bus();
        let mut session = session(&bus);
        let link = sender("/new");
        session.attach(&link).unwrap();
        assert!(session.transfer(&link, message()).is_accepted());
        let namespace = bus.namespace("orders").unwrap();
        let updated = put_queue(
            &bus,
            &namespace,
            "new",
            br#"{"properties": {"maxDeliveryCount": 5}}"#,
        );
        assert_eq!(updated.status(), StatusCode::OK);
        assert_eq!(bus.queue("orders", "new").unwrap().max_delivery_count, 5);
        assert_eq!(bus.messages.snapshot().iter().count(), 1);
        let deleted = delete_queue(&bus, &namespace, "new");
        assert_eq!(deleted.status(), StatusCode::OK);
        assert_eq!(bus.messages.snapshot().iter().count(), 0);
    }

    #[test]
    fn a_delete_leaves_the_messages_of_a_new_queue_of_the_same_name() {
        let bus = bus();
        let mut session = session(&bus);
        let (from, to) = (sender("/new"), receiver("/new"));
        session.attach(&from).unwrap();
        session.attach(&to).unwrap();
        assert!(session.transfer(&from, message()).is_accepted());

        let key = queue_key("orders", "new");
        let deleted = bus.remove_queue(&key).unwrap();
        let recreated = Queue {
            incarnation: bus.next_incarnation(),
            ..Queue::clone(&deleted)
        };
        bus.put_queue(&key, &recreated);
        let (from, to) = (
            on_channel(1, sender("/new")),
            on_channel(1, receiver("/new")),
        );
        session.attach(&from).unwrap();
        session.attach(&to).unwrap();
        // The new queue has none of the old messages.
        assert_eq!(session.fetch(&to, 10), []);
        assert!(session.transfer(&from, message()).is_accepted());
        bus.delete_messages(&key, &deleted);
        assert_eq!(bus.messages.snapshot().iter().count(), 1);
        assert_eq!(session.fetch(&to, 10).len(), 1);
    }

    #[test]
    fn links_to_a_deleted_queue_dont_serve_a_new_queue_of_the_same_name() {
        let bus = bus();
        let mut session = session(&bus);
        let (from, to) = (sender("/new"), receiver("/new"));
        session.attach(&from).unwrap();
        session.attach(&to).unwrap();
        assert!(session.transfer(&from, message()).is_accepted());
        let held = session.fetch(&to, 1).remove(0).tag;
        for link in [&from, &to] {
            session.check(link).unwrap();
        }

        // The messages of the deleted queue are still there, as they are while a delete runs.
        let key = queue_key("orders", "new");
        let deleted = bus.remove_queue(&key).unwrap();
        let recreated = Queue {
            incarnation: bus.next_incarnation(),
            ..Queue::clone(&deleted)
        };
        bus.put_queue(&key, &recreated);
        for link in [&from, &to] {
            let ended = session.check(link).unwrap_err();
            assert_eq!(ended.condition, AmqpError::NotFound.into());
        }
        let (condition, _) = refusal(session.transfer(&from, message()));
        assert_eq!(condition, AmqpError::NotFound.into());
        let (condition, _) = refusal(session.settle(&to, &held, Outcome::Accepted(Accepted {})));
        assert_eq!(condition, AmqpError::NotFound.into());
        assert_eq!(bus.messages.snapshot().iter().count(), 1);

        // Another client's message to the new queue doesn't reach the old receiver either.
        let mut other = self::session(&bus);
        other.attach(&from).unwrap();
        assert!(other.transfer(&from, message()).is_accepted());
        assert_eq!(session.fetch(&to, 10), []);
    }

    #[test]
    fn an_updated_queue_keeps_its_messages_and_links() {
        let bus = bus();
        let mut session = session(&bus);
        let (from, to) = (sender("/new"), receiver("/new"));
        session.attach(&from).unwrap();
        session.attach(&to).unwrap();
        assert!(session.transfer(&from, message()).is_accepted());
        let updated = Queue {
            max_delivery_count: 5,
            incarnation: bus.next_incarnation(),
            ..Queue::clone(&bus.queue("orders", "new").unwrap())
        };
        bus.put_queue(&queue_key("orders", "new"), &updated);
        assert_eq!(bus.queue("orders", "new").unwrap().max_delivery_count, 5);
        for link in [&from, &to] {
            session.check(link).unwrap();
        }
        assert!(session.transfer(&from, message()).is_accepted());
        assert_eq!(session.fetch(&to, 10).len(), 2);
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
        let held = session.fetch(&to, 1).remove(0).tag;
        bus.clock.set(START + seconds(59), None).unwrap();
        let (condition, _) = refusal(session.settle(&to, &held, Outcome::Released(Released {})));
        assert_eq!(condition, AmqpError::NotImplemented.into());
        let completed = session.settle(&to, &held, Outcome::Accepted(Accepted {}));
        assert!(completed.is_accepted());
        assert_eq!(bus.messages.snapshot().iter().count(), 0);
    }
}
