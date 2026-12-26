//! The state that the Resource Manager routes and the AMQP connections share: the namespaces, their
//! queues, and the messages in each queue. Each lives in a store of its own, written with
//! compare-and-swap, so no request holds a lock.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::resources::{self, Admission, Holdings, Resources};
use azure_double_state::{Precondition, Store};
use serde_json::Value;

/// The one authorization rule each namespace has, which Azure creates with every namespace.
pub(crate) const ROOT_RULE: &str = "RootManageSharedAccessKey";

pub(crate) struct Bus {
    pub(crate) namespaces: Arc<Store<Namespace>>,
    pub(crate) queues: Store<Queue>,
    pub(crate) messages: Store<Stored>,
    sequence: AtomicU64,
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

/// One queue and the settings its deliveries follow: how long a receiver's lock lasts, and how
/// many times a message is delivered. Its `incarnation` separates its messages from those of an
/// earlier queue of the same name.
#[derive(Clone)]
pub(crate) struct Queue {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) lock_duration: Duration,
    pub(crate) max_delivery_count: u32,
    pub(crate) incarnation: u64,
}

/// A message in a queue: the bare message its sender sent, and how often a receiver got it.
#[derive(Clone)]
pub(crate) struct Stored {
    pub(crate) sequence: i64,
    pub(crate) bare: Vec<u8>,
    pub(crate) enqueued: SystemTime,
    pub(crate) deliveries: u32,
    pub(crate) lock: Option<Lock>,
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
            messages: Store::new(),
            sequence: AtomicU64::new(0),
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

    /// The incarnation of a new queue, which no other queue of this instance has.
    pub(crate) fn next_incarnation(&self) -> u64 {
        self.next_position()
    }

    /// Stores `queue` under `key`. An update keeps the incarnation of the queue it replaces, and so
    /// its messages.
    pub(crate) fn put_queue(&self, key: &str, queue: &Queue) {
        loop {
            let mut next = queue.clone();
            let precondition = match self.queues.get(key) {
                Some(current) => {
                    next.incarnation = current.value.incarnation;
                    Precondition::Matches(current.version)
                }
                None => Precondition::Absent,
            };
            if self.queues.put(key, next, precondition).is_ok() {
                return;
            }
        }
    }

    /// Removes the queue under `key` and returns it, or `None` when no queue is there. Its messages
    /// stay until [`Self::delete_messages`], and no later queue of that name delivers them.
    pub(crate) fn remove_queue(&self, key: &str) -> Option<Arc<Queue>> {
        loop {
            let current = self.queues.get(key)?;
            let removed = self
                .queues
                .delete(key, Precondition::Matches(current.version));
            if removed.is_ok() {
                return Some(current.value);
            }
        }
    }

    /// Deletes the messages of `queue`, which was under `key`, and of no other queue.
    pub(crate) fn delete_messages(&self, key: &str, queue: &Queue) {
        let prefix = format!("{}/", messages_key(key, queue));
        for (message, _) in self.messages.snapshot().iter() {
            if message.starts_with(&prefix) {
                let _ = self.messages.delete(message, Precondition::None);
            }
        }
    }

    /// The queue `queue` of the namespace `namespace`, when both exist.
    pub(crate) fn queue(&self, namespace: &str, queue: &str) -> Option<Arc<Queue>> {
        self.namespace(namespace)?;
        self.queues
            .get(&queue_key(namespace, queue))
            .map(|entry| entry.value)
    }

    /// The next sequence number, which no message had before.
    pub(crate) fn next_sequence(&self) -> i64 {
        i64::try_from(self.sequence.fetch_add(1, Ordering::Relaxed) + 1).unwrap_or(i64::MAX)
    }
}

/// The store key of a queue. Azure compares namespace and queue names without regard to case.
pub(crate) fn queue_key(namespace: &str, queue: &str) -> String {
    format!("{namespace}/{queue}").to_ascii_lowercase()
}

/// What the store keys of the messages of `queue`, whose own key is `queue_key`, start with. It
/// names the queue's incarnation, so a later queue of the same name has other keys.
pub(crate) fn messages_key(queue_key: &str, queue: &Queue) -> String {
    format!("{queue_key}/{}", queue.incarnation)
}

/// The store key of a message under its queue's [`messages_key`], which sorts the messages of a
/// queue in the order they arrived.
pub(crate) fn message_key(messages_key: &str, sequence: i64) -> String {
    format!("{messages_key}/{sequence:020}")
}
