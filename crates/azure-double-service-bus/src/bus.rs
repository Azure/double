//! The state that the Resource Manager routes and the AMQP connections share: the namespaces, and
//! their queues with the messages in them. Each kind lives in a store of its own, written with
//! compare-and-swap, so no request holds a lock.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::resources::{self, Admission, Holdings, Resources};
use azure_double_state::{Precondition, Store, Versioned};
use serde_json::Value;

/// The one authorization rule each namespace has, which Azure creates with every namespace.
pub(crate) const ROOT_RULE: &str = "RootManageSharedAccessKey";

pub(crate) struct Bus {
    pub(crate) namespaces: Arc<Store<Namespace>>,
    /// Each queue with everything in it, by [`queue_key`].
    pub(crate) queues: Store<Contents>,
    /// The seed of the namespace operation IDs and the lock tokens, which
    /// [`Randomness::guid_at`] generates.
    seed: u64,
    /// The position of the next generated identifier in the seed's sequence.
    identifiers: AtomicU64,
    pub(crate) clock: ServiceClock,
    pub(crate) resources: Resources,
}

/// One namespace: its Resource Manager ID, the keys of its [`ROOT_RULE`], the ID of the operation
/// that created it, the service times at which it was created and last written, and the
/// incarnation of the resource group that admitted it.
#[derive(Clone)]
pub(crate) struct Namespace {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) location: String,
    pub(crate) sku: String,
    /// The tags of the latest write, or null when it had none.
    pub(crate) tags: Value,
    pub(crate) keys: [String; 2],
    pub(crate) operation: String,
    pub(crate) created: SystemTime,
    pub(crate) updated: SystemTime,
    pub(crate) admission: Admission,
}

/// One queue and the settings its deliveries follow: how long a receiver's lock lasts, how many
/// times a message is delivered, whether an expired message moves to the dead-letter queue, and
/// whether and for how long the queue drops a message whose ID it has seen.
#[derive(Clone)]
pub(crate) struct Queue {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) lock_duration: Duration,
    pub(crate) max_delivery_count: u32,
    pub(crate) dead_letter_on_expiry: bool,
    pub(crate) requires_duplicate_detection: bool,
    pub(crate) duplicate_window: Duration,
}

/// A queue and everything in it, in one store entry. One compare-and-swap writes the entry, so a
/// request changes every message it names or none, no other request sees part of a change, and
/// deleting the queue leaves nothing for a later queue of its name.
#[derive(Clone)]
pub(crate) struct Contents {
    /// The settings of the queue. An update that changes one replaces the allocation, which ends the
    /// links that receive from the queue.
    pub(crate) queue: Arc<Queue>,
    /// What tells this queue from another one that was created with its name.
    pub(crate) identity: Arc<()>,
    /// The last sequence number the queue gave a message. Azure numbers the messages of each queue
    /// from 1.
    pub(crate) last: i64,
    /// The messages of the queue and its dead-letter queue, by sequence number.
    pub(crate) messages: Arc<BTreeMap<i64, Arc<Stored>>>,
    /// The time the queue first accepted each message ID, in lowercase, when it detects
    /// duplicates. The service page describes how Azure compares them.
    pub(crate) seen: Arc<BTreeMap<Arc<str>, SystemTime>>,
    /// The sequence number at which the queue last removed the IDs it no longer needs from `seen`.
    pub(crate) pruned: i64,
}

impl Contents {
    /// An empty queue with the settings `queue`.
    pub(crate) fn new(queue: Queue) -> Self {
        Self {
            queue: Arc::new(queue),
            identity: Arc::new(()),
            last: 0,
            messages: Arc::default(),
            seen: Arc::default(),
            pruned: 0,
        }
    }

    /// Whether `self` is a clone of `other` that nothing changed since. A change to a shared map
    /// moves it to a new allocation.
    fn is_unchanged(&self, other: &Self) -> bool {
        self.last == other.last
            && Arc::ptr_eq(&self.messages, &other.messages)
            && Arc::ptr_eq(&self.seen, &other.seen)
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

struct Held(Weak<Store<Namespace>>);

impl Holdings for Held {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0.upgrade().map_or_else(Vec::new, |store| {
            store
                .snapshot()
                .iter()
                .filter(|(_, entry)| resources::is_under(&entry.value.id, scope))
                .map(|(_, entry)| entry.value.admission)
                .collect()
        })
    }
}

impl Bus {
    /// No namespaces, registered with the instance's resource index, so Resource Manager sees a
    /// namespace in a resource group it's asked to delete.
    pub(crate) fn new(clock: ServiceClock, resources: Resources) -> Arc<Self> {
        let namespaces = Arc::new(Store::new());
        resources.register("service-bus", Arc::new(Held(Arc::downgrade(&namespaces))));
        Arc::new(Self {
            namespaces,
            queues: Store::new(),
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
        let entry = self.namespaces.get(&name.to_ascii_lowercase())?;
        self.resources
            .reachable(&entry.value.id, &entry.value.admission)
            .then_some(entry.value)
    }

    /// The queue `queue` of the namespace `namespace`, when both exist.
    pub(crate) fn queue(&self, namespace: &str, queue: &str) -> Option<Arc<Queue>> {
        self.contents(&queue_key(namespace, queue))
            .map(|entry| Arc::clone(&entry.value.queue))
    }

    /// The queue with the store key `key` and everything in it, when the queue and its namespace
    /// exist.
    pub(crate) fn contents(&self, key: &str) -> Option<Versioned<Contents>> {
        let (namespace, _) = key.split_once('/')?;
        self.namespace(namespace)?;
        self.queues.get(key)
    }

    /// Applies `change` to the queue `key` at the service time and returns its result, or `None`
    /// when the queue doesn't exist. When another write to the queue comes first, `change` runs
    /// again on what that write left.
    pub(crate) fn change<T>(
        &self,
        key: &str,
        mut change: impl FnMut(&mut Contents, SystemTime) -> T,
    ) -> Option<T> {
        loop {
            let entry = self.contents(key)?;
            let mut next = Contents::clone(&entry.value);
            let result = change(&mut next, self.clock.now());
            if next.is_unchanged(&entry.value) {
                return Some(result);
            }
            let condition = Precondition::Matches(entry.version);
            if self.queues.put(key, next, condition).is_ok() {
                return Some(result);
            }
        }
    }
}

/// The store key of a queue. Azure compares namespace and queue names without regard to case.
pub(crate) fn queue_key(namespace: &str, queue: &str) -> String {
    format!("{namespace}/{queue}").to_ascii_lowercase()
}
