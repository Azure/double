//! The state that the Resource Manager routes and the AMQP connections share: the namespaces,
//! their queues with the messages in them, and their topics with their subscriptions, rules and
//! messages. Compare-and-swap writes each entry, so no request holds a lock. A topic and all its
//! subscriptions are one entry, so a message reaches every subscription or none, and deleting the
//! topic deletes its subscriptions.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::namespaces::{self, Namespaces};
pub(crate) use azure_double_provider::namespaces::{Namespace, ROOT_RULE};
use azure_double_provider::resources::Resources;
use azure_double_state::{Precondition, Store, Versioned};

use crate::rules::Rule;

pub(crate) struct Bus {
    pub(crate) namespaces: Arc<Namespaces>,
    /// Each queue and each topic with everything in it, by [`entity_key`]. One store holds both
    /// kinds, so a name has one entry, and of two requests that create a queue and a topic of one
    /// name, the first gets the name.
    pub(crate) entities: Store<Entity>,
    /// The subscription, in lowercase, of each operation that deleted a namespace, by the
    /// operation's ID.
    pub(crate) deletions: Store<String>,
    /// The seed of the namespace operation IDs and the lock tokens, which
    /// [`Randomness::guid_at`] generates.
    seed: u64,
    /// The position of the next generated identifier in the seed's sequence.
    identifiers: AtomicU64,
    pub(crate) clock: ServiceClock,
    pub(crate) resources: Resources,
}

/// What a name in a namespace names.
#[derive(Clone)]
pub(crate) enum Entity {
    Queue(Contents),
    Topic(TopicContents),
}

/// One queue, or one subscription of a topic, and the settings its deliveries follow: how long a
/// receiver's lock lasts, how many times a message is delivered, whether an expired message moves
/// to the dead-letter queue, and whether and for how long the queue drops a message whose ID it has
/// seen. A subscription also has a default time to live, and dead-letters a message whose filter
/// fails when it says so.
#[derive(Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one of Azure's settings"
)]
pub(crate) struct Queue {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) lock_duration: Duration,
    pub(crate) max_delivery_count: u32,
    pub(crate) dead_letter_on_expiry: bool,
    pub(crate) requires_duplicate_detection: bool,
    pub(crate) duplicate_window: Duration,
    /// The longest a message lives in the subscription, when it is shorter than no limit.
    pub(crate) default_ttl: Option<Duration>,
    pub(crate) dead_letter_on_filter_exceptions: bool,
    pub(crate) enable_batched_operations: bool,
    pub(crate) created: SystemTime,
    pub(crate) updated: SystemTime,
}

/// A topic and the settings it gives the messages it takes.
#[derive(Clone)]
pub(crate) struct Topic {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) default_ttl: Option<Duration>,
    pub(crate) max_size_megabytes: u64,
    pub(crate) requires_duplicate_detection: bool,
    pub(crate) duplicate_window: Duration,
    pub(crate) enable_batched_operations: bool,
    pub(crate) support_ordering: bool,
    pub(crate) created: SystemTime,
    pub(crate) updated: SystemTime,
}

/// A topic, the scheduled messages it holds until they are due, and its subscriptions with
/// everything in them, in one store entry.
#[derive(Clone)]
pub(crate) struct TopicContents {
    pub(crate) topic: Arc<Topic>,
    /// What tells this topic from another one that was created with its name.
    pub(crate) identity: Arc<()>,
    /// The last sequence number the topic gave a message, which a subscription's copy has as its
    /// enqueued sequence number.
    pub(crate) last: i64,
    /// The scheduled messages that wait for their time, by the sequence number the topic gave them.
    pub(crate) pending: Arc<BTreeMap<i64, Arc<Stored>>>,
    /// The numbers that a cancel named when it found no message for one of them. Azure refuses
    /// every later cancel that names one of these.
    pub(crate) refused: Arc<BTreeSet<i64>>,
    /// The time the topic first accepted each message ID, in lowercase, when it detects duplicates.
    pub(crate) seen: Arc<BTreeMap<Arc<str>, SystemTime>>,
    pub(crate) pruned: i64,
    /// The subscriptions, by their names in lowercase.
    pub(crate) subscriptions: Arc<BTreeMap<String, Contents>>,
}

impl TopicContents {
    pub(crate) fn new(topic: Topic) -> Self {
        Self {
            topic: Arc::new(topic),
            identity: Arc::new(()),
            last: 0,
            pending: Arc::default(),
            refused: Arc::default(),
            seen: Arc::default(),
            pruned: 0,
            subscriptions: Arc::default(),
        }
    }

    fn is_unchanged(&self, other: &Self) -> bool {
        self.last == other.last
            && Arc::ptr_eq(&self.topic, &other.topic)
            && Arc::ptr_eq(&self.pending, &other.pending)
            && Arc::ptr_eq(&self.refused, &other.refused)
            && Arc::ptr_eq(&self.seen, &other.seen)
            && Arc::ptr_eq(&self.subscriptions, &other.subscriptions)
    }
}

/// A queue and everything in it, in one store entry. One compare-and-swap writes the entry, so a
/// request changes every message it names or none, no other request sees part of a change, and
/// deleting the queue leaves nothing for a later queue of its name.
#[derive(Clone)]
pub(crate) struct Contents {
    /// The settings of the queue or subscription. An update that changes one replaces the
    /// allocation, which ends the links that receive from it.
    pub(crate) queue: Arc<Queue>,
    /// What tells this queue or subscription from another one that was created with its name.
    pub(crate) identity: Arc<()>,
    /// The last sequence number the queue gave a message. Azure numbers the messages of each queue
    /// from 1.
    pub(crate) last: i64,
    /// The messages of the queue and its dead-letter queue, by sequence number.
    pub(crate) messages: Arc<BTreeMap<i64, Arc<Stored>>>,
    /// The scheduled time of each scheduled message that a client canceled, by its sequence number,
    /// until a cancel after that time.
    pub(crate) canceled: Arc<BTreeMap<i64, SystemTime>>,
    /// The numbers that a cancel named when it found no message for one of them, as in
    /// [`TopicContents::refused`].
    pub(crate) refused: Arc<BTreeSet<i64>>,
    /// The time the queue first accepted each message ID, in lowercase, when it detects
    /// duplicates. The service page describes how Azure compares them.
    pub(crate) seen: Arc<BTreeMap<Arc<str>, SystemTime>>,
    /// The sequence number at which the queue last removed the IDs it no longer needs from `seen`.
    pub(crate) pruned: i64,
    /// The rules of a subscription, in the order they were added. A queue has none.
    pub(crate) rules: Arc<Vec<Rule>>,
    /// The open links that receive from a subscription. A queue counts none.
    pub(crate) receivers: Arc<Receivers>,
    /// Replaced when a link starts to receive from a subscription, so that the attach writes the
    /// store entry, and an update that found no receiver before it runs again.
    pub(crate) attached: Arc<()>,
}

/// Counts the open links that receive from a subscription. Each link holds a clone of the
/// token until it closes. The clones of [`Contents`] share one `Receivers`, so they don't count.
#[derive(Default)]
pub(crate) struct Receivers(Arc<()>);

impl Receivers {
    /// The token that a link holds while it's open.
    pub(crate) fn token(&self) -> Arc<()> {
        Arc::clone(&self.0)
    }

    fn any(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }
}

impl Contents {
    /// An empty queue with the settings `queue`.
    pub(crate) fn new(queue: Queue) -> Self {
        Self {
            queue: Arc::new(queue),
            identity: Arc::new(()),
            last: 0,
            messages: Arc::default(),
            canceled: Arc::default(),
            refused: Arc::default(),
            seen: Arc::default(),
            pruned: 0,
            rules: Arc::default(),
            receivers: Arc::default(),
            attached: Arc::default(),
        }
    }

    /// Whether a link receives from the subscription, or a client holds a lock on one of its
    /// messages.
    pub(crate) fn is_in_use(&self) -> bool {
        self.receivers.any() || self.messages.values().any(|message| message.lock.is_some())
    }

    /// Whether `self` is a clone of `other` that nothing changed since. A change to a shared map
    /// moves it to a new allocation.
    fn is_unchanged(&self, other: &Self) -> bool {
        self.last == other.last
            && Arc::ptr_eq(&self.queue, &other.queue)
            && Arc::ptr_eq(&self.messages, &other.messages)
            && Arc::ptr_eq(&self.canceled, &other.canceled)
            && Arc::ptr_eq(&self.refused, &other.refused)
            && Arc::ptr_eq(&self.seen, &other.seen)
            && Arc::ptr_eq(&self.rules, &other.rules)
            && Arc::ptr_eq(&self.attached, &other.attached)
    }

    /// The number of active messages, of messages in the dead-letter queue, and of scheduled
    /// messages.
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        let messages = self.messages.values();
        let (mut active, mut dead, mut scheduled) = (0, 0, 0);
        for message in messages {
            if message.dead {
                dead += 1;
            } else if message.pending {
                scheduled += 1;
            } else {
                active += 1;
            }
        }
        (active, dead, scheduled)
    }
}

/// The state of a message, which a client reads from its `x-opt-message-state` annotation, as
/// `ServiceBusMessageState` numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Active = 0,
    Deferred = 1,
    Scheduled = 2,
}

/// A message in a queue or its dead-letter queue: the bare message, how many deliveries of it
/// ended without a settlement, and when it becomes receivable and expires.
#[derive(Clone)]
pub(crate) struct Stored {
    pub(crate) sequence: i64,
    /// The sequence number of the message in its topic, for a copy in a subscription.
    pub(crate) topic_sequence: Option<i64>,
    pub(crate) bare: Arc<[u8]>,
    pub(crate) enqueued: SystemTime,
    /// The deliveries that ended with an abandon, a deferral, or a lock that expired, which the
    /// header of the next delivery carries as its `delivery-count`.
    pub(crate) deliveries: u32,
    pub(crate) lock: Option<Lock>,
    pub(crate) state: State,
    /// Whether the message is in the queue's dead-letter queue.
    pub(crate) dead: bool,
    /// The scheduled enqueue time the sender asked for, before which no receiver gets it.
    pub(crate) scheduled: Option<SystemTime>,
    /// Whether the message waits for its scheduled enqueue time.
    pub(crate) pending: bool,
    /// The sequence number the message had while it waited for its scheduled enqueue time, which
    /// a client that scheduled it cancels it by.
    pub(crate) was: Option<i64>,
    /// How long the message lives after it's enqueued.
    pub(crate) life: Option<Duration>,
    /// When the message expires, from its enqueued time and its time to live.
    pub(crate) expires: Option<SystemTime>,
    /// The `durable`, `priority` and `ttl` fields of the header that the sender gave the message.
    pub(crate) durable: bool,
    pub(crate) priority: u8,
    pub(crate) ttl: Option<u32>,
}

/// The lock a peek-lock receiver holds on a message until `until`.
#[derive(Clone)]
pub(crate) struct Lock {
    pub(crate) token: [u8; 16],
    pub(crate) until: SystemTime,
}

impl Bus {
    /// No namespaces, registered with the instance's resource index, so Resource Manager sees a
    /// namespace in a resource group it's asked to delete.
    pub(crate) fn new(clock: ServiceClock, resources: Resources) -> Arc<Self> {
        let namespaces = namespaces::register(
            "service-bus",
            crate::namespaces::SERVICE.provider,
            &resources,
        );
        Arc::new(Self {
            namespaces,
            entities: Store::new(),
            deletions: Store::new(),
            seed: Randomness::new().seed(),
            identifiers: AtomicU64::new(0),
            clock,
            resources,
        })
    }

    /// The ID of the next namespace operation: a GUID that no other operation of this instance
    /// has.
    pub(crate) fn next_operation(&self) -> String {
        Randomness::guid_at(self.seed, self.next_position()).to_string()
    }

    /// The lock token of the next delivery: the 16 bytes of a GUID that no other operation ID or
    /// lock token of this instance has.
    pub(crate) fn next_lock_token(&self) -> [u8; 16] {
        Randomness::guid_at(self.seed, self.next_position())
            .as_u128()
            .to_be_bytes()
    }

    /// The position of the next generated identifier, which no earlier identifier had.
    fn next_position(&self) -> u64 {
        self.identifiers.fetch_add(1, Ordering::Relaxed)
    }

    /// The namespace `name`, when it exists and its resource group still holds it.
    pub(crate) fn namespace(&self, name: &str) -> Option<Arc<Namespace>> {
        namespaces::find(&self.namespaces, &self.resources, name)
    }

    /// The queue `queue` of `namespace`, when both exist.
    pub(crate) fn queue(&self, namespace: &Namespace, queue: &str) -> Option<Arc<Queue>> {
        match &*self.entity(&entity_key(namespace, queue))?.value {
            Entity::Queue(contents) => Some(Arc::clone(&contents.queue)),
            Entity::Topic(_) => None,
        }
    }

    /// The topic `topic` of `namespace`, when both exist.
    pub(crate) fn topic(&self, namespace: &Namespace, topic: &str) -> Option<Arc<Topic>> {
        self.topic_contents(&entity_key(namespace, topic))
            .map(|contents| contents.topic)
    }

    /// The topic with the store key `key` and everything in it, when the topic and its namespace
    /// exist.
    pub(crate) fn topic_contents(&self, key: &str) -> Option<TopicContents> {
        match &*self.entity(key)?.value {
            Entity::Topic(contents) => Some(contents.clone()),
            Entity::Queue(_) => None,
        }
    }

    /// The settings of the subscription `subscription` of the topic `topic`, when it exists.
    pub(crate) fn subscription(
        &self,
        namespace: &Namespace,
        topic: &str,
        subscription: &str,
    ) -> Option<Arc<Queue>> {
        let contents = self.topic_contents(&entity_key(namespace, topic))?;
        let found = contents
            .subscriptions
            .get(&subscription.to_ascii_lowercase())?;
        Some(Arc::clone(&found.queue))
    }

    /// Whether the namespace named `namespace` has a queue or a topic named `name`.
    pub(crate) fn has_entity(&self, namespace: &str, name: &str) -> bool {
        self.namespace(namespace)
            .is_some_and(|namespace| self.entity(&entity_key(&namespace, name)).is_some())
    }

    /// The queue or topic with the store key `key`, when it exists and so does the namespace it
    /// was created in. A later namespace of the same name has other keys.
    pub(crate) fn entity(&self, key: &str) -> Option<Versioned<Entity>> {
        if !self.has_namespace_of(key) {
            return None;
        }
        self.entities.get(key)
    }

    /// Whether the namespace that the entity key `key` was made for still exists.
    fn has_namespace_of(&self, key: &str) -> bool {
        let mut parts = key.splitn(3, '/');
        let (Some(name), Some(instance)) = (parts.next(), parts.next()) else {
            return false;
        };
        self.namespace(name)
            .is_some_and(|namespace| namespace.operation.eq_ignore_ascii_case(instance))
    }

    /// Whether the namespace that the entity `key` was just written to still exists. When it was
    /// deleted, the delete may have looked for entities before the write, so this removes the
    /// entity too. While the namespace exists this removes nothing, as another request may have
    /// deleted the entity and created it again since the write.
    pub(crate) fn keeps(&self, key: &str) -> bool {
        let kept = self.has_namespace_of(key);
        if !kept {
            let _ = self.entities.delete(key, Precondition::None);
        }
        kept
    }

    /// Deletes the entity `key` when it exists and `expected` accepts it, and returns whether it
    /// did.
    pub(crate) fn delete(&self, key: &str, expected: impl Fn(&Entity) -> bool) -> bool {
        while let Some(entry) = self.entity(key).filter(|entry| expected(&entry.value)) {
            let condition = Precondition::Matches(entry.version);
            if self.entities.delete(key, condition).is_ok() {
                return true;
            }
        }
        false
    }

    /// Deletes `namespace` and every queue and topic in it. A namespace created with its name
    /// since is another one, which keeps its queues and topics.
    pub(crate) fn delete_namespace(&self, namespace: &Namespace) {
        let name = namespace.name.to_ascii_lowercase();
        while let Some(entry) = self.namespaces.get(&name) {
            if entry.value.operation != namespace.operation
                || self
                    .namespaces
                    .delete(&name, Precondition::Matches(entry.version))
                    .is_ok()
            {
                break;
            }
        }
        let prefix = entity_key(namespace, "");
        for (key, _) in self.entities.snapshot().iter() {
            if key.starts_with(&prefix) {
                let _ = self.entities.delete(key, Precondition::None);
            }
        }
    }

    /// Applies `change` to the topic `key`, after the scheduled messages that are due reach its
    /// subscriptions, at the service time, and returns its result, or `None` when the topic doesn't
    /// exist. `change` gets a source of new GUIDs, for the SQL function `newid()`.
    pub(crate) fn change_topic<T>(
        &self,
        key: &str,
        mut change: impl FnMut(&mut TopicContents, SystemTime, &mut dyn FnMut() -> [u8; 16]) -> T,
    ) -> Option<T> {
        loop {
            let entry = self.entity(key)?;
            let Entity::Topic(current) = &*entry.value else {
                return None;
            };
            let mut next = current.clone();
            let mut newid = || self.next_lock_token();
            let now = self.clock.now();
            next.activate(now, &mut newid);
            let result = change(&mut next, now, &mut newid);
            if next.is_unchanged(current) {
                return Some(result);
            }
            let condition = Precondition::Matches(entry.version);
            if self
                .entities
                .put(key, Entity::Topic(next), condition)
                .is_ok()
            {
                return Some(result);
            }
        }
    }

    /// Applies `change` to the queue or subscription `key` at the service time and returns its
    /// result, or `None` when it doesn't exist. When another write to it comes first, `change` runs
    /// again on what that write left.
    pub(crate) fn change<T>(
        &self,
        key: &str,
        mut change: impl FnMut(&mut Contents, SystemTime) -> T,
    ) -> Option<T> {
        if let Some((topic, subscription)) = subscription_of(key) {
            let changed = self.change_topic(topic, |contents, now, _| {
                let current = contents.subscriptions.get(subscription)?;
                let mut next = current.clone();
                let result = change(&mut next, now);
                if !next.is_unchanged(current) {
                    Arc::make_mut(&mut contents.subscriptions)
                        .insert(subscription.to_owned(), next);
                }
                Some(result)
            });
            return changed.flatten();
        }
        loop {
            let entry = self.entity(key)?;
            let Entity::Queue(current) = &*entry.value else {
                return None;
            };
            let mut next = current.clone();
            let result = change(&mut next, self.clock.now());
            if next.is_unchanged(current) {
                return Some(result);
            }
            let condition = Precondition::Matches(entry.version);
            if self
                .entities
                .put(key, Entity::Queue(next), condition)
                .is_ok()
            {
                return Some(result);
            }
        }
    }
}

/// The store key of the queue or topic `entity` of `namespace`: the namespace's name, the
/// operation that created it, which no other namespace has, and the entity's name. Azure compares
/// names without regard to case.
pub(crate) fn entity_key(namespace: &Namespace, entity: &str) -> String {
    format!("{}/{}/{entity}", namespace.name, namespace.operation).to_ascii_lowercase()
}

/// The key of a subscription's node: its topic's key and its name, in lowercase.
pub(crate) fn subscription_key(namespace: &Namespace, topic: &str, subscription: &str) -> String {
    format!(
        "{}/{}",
        entity_key(namespace, topic),
        subscription.to_ascii_lowercase()
    )
}

/// The key of the topic and the name of the subscription that the node key `key` names, when it
/// names a subscription.
pub(crate) fn subscription_of(key: &str) -> Option<(&str, &str)> {
    let (at, _) = key.match_indices('/').nth(2)?;
    Some((&key[..at], &key[at + 1..]))
}
