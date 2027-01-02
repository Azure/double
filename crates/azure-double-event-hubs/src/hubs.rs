//! The state that the Resource Manager routes and the AMQP connections share: the namespaces, their
//! event hubs and consumer groups, the events in each partition, and the receivers open on each
//! partition. Each lives in a store of its own, written with compare-and-swap, so no request holds a
//! lock.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use azure_double_ambient::ServiceClock;
use azure_double_provider::namespaces::{self, Namespace, Namespaces};
use azure_double_provider::resources::Resources;
use azure_double_state::{Precondition, Store};

use crate::log::{Event, Log};
use crate::readers::Readers;

/// The consumer group that every event hub has from its creation, as
/// [Event Hubs features](https://learn.microsoft.com/azure/event-hubs/event-hubs-features#consumer-groups)
/// describes it.
pub(crate) const DEFAULT_GROUP: &str = "$Default";

pub(crate) struct Hubs {
    pub(crate) namespaces: Arc<Namespaces>,
    pub(crate) entities: Store<EventHub>,
    pub(crate) groups: Store<Group>,
    logs: Store<Log>,
    pub(crate) readers: Store<Readers>,
    /// The number of the latest deletion of each consumer group, by its store key.
    group_deletions: Store<u64>,
    /// The count of creations and deletions, which numbers them.
    incarnations: AtomicU64,
    pub(crate) clock: ServiceClock,
    pub(crate) resources: Resources,
}

/// One event hub, its partition count, and how long it keeps events. Its partitions are named `0` up to the count.
#[derive(Clone)]
pub(crate) struct EventHub {
    pub(crate) id: String,
    /// The name of the event hub's namespace.
    pub(crate) namespace: String,
    /// The [`Namespace::operation`] of the namespace that holds the event hub.
    pub(crate) namespace_creation: String,
    pub(crate) name: String,
    /// Which creation of an event hub this is. An event hub that is deleted and created again under
    /// the same name has another number, so nothing of the old one reaches the new one.
    pub(crate) incarnation: u64,
    pub(crate) partitions: u32,
    /// The hours that Resource Manager returns as its retention.
    pub(crate) retention: u64,
    /// The count of messages sent to it without a partition or a partition key, which picks the
    /// next partition in turn. A write that updates the event hub keeps the count, and an event hub
    /// that is created again starts at 0.
    pub(crate) turns: Arc<AtomicU64>,
    pub(crate) created: SystemTime,
    pub(crate) updated: SystemTime,
}

/// One consumer group that a request created.
#[derive(Clone)]
pub(crate) struct Group {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) created: SystemTime,
    pub(crate) updated: SystemTime,
}

impl EventHub {
    /// The start of the store key of everything that belongs to this incarnation of the event hub.
    fn key(&self) -> String {
        format!(
            "{}/{}",
            creation_key(&self.namespace, &self.namespace_creation, &self.name),
            self.incarnation
        )
    }

    /// The partition that receives a message sent to the event hub without a partition: the one its
    /// partition key maps to, or else the next in turn.
    pub(crate) fn route(&self, partition_key: Option<&str>) -> u32 {
        let count = u64::from(self.partitions.max(1));
        let pick = partition_key.map_or_else(
            || self.turns.fetch_add(1, Ordering::Relaxed),
            |key| stable_hash(key.as_bytes()),
        );
        u32::try_from(pick % count).unwrap_or(0)
    }
}

/// An event to store: its partition key and its bare message.
pub(crate) type Sent = (Option<String>, Vec<u8>);

impl Hubs {
    /// No namespaces, registered with the instance's resource index, so Resource Manager sees a
    /// namespace in a resource group it's asked to delete.
    pub(crate) fn new(clock: ServiceClock, resources: Resources) -> Arc<Self> {
        Arc::new(Self {
            namespaces: namespaces::register(crate::NAME, &resources),
            entities: Store::new(),
            groups: Store::new(),
            logs: Store::new(),
            readers: Store::new(),
            group_deletions: Store::new(),
            incarnations: AtomicU64::new(0),
            clock,
            resources,
        })
    }

    /// The namespace `name`, when it exists and its resource group still holds it.
    pub(crate) fn namespace(&self, name: &str) -> Option<Arc<Namespace>> {
        namespaces::find(&self.namespaces, &self.resources, name)
    }

    /// The event hub `event_hub` of the namespace `namespace`, when both exist.
    pub(crate) fn event_hub(&self, namespace: &str, event_hub: &str) -> Option<Arc<EventHub>> {
        let namespace = self.namespace(namespace)?;
        self.entities
            .get(&hub_key(&namespace, event_hub))
            .map(|entry| entry.value)
    }

    /// The number of a new creation or deletion.
    pub(crate) fn next_incarnation(&self) -> u64 {
        self.incarnations.fetch_add(1, Ordering::Relaxed)
    }

    /// Whether `event_hub` still exists: neither it nor its namespace was deleted since it was read.
    pub(crate) fn exists(&self, event_hub: &EventHub) -> bool {
        self.event_hub(&event_hub.namespace, &event_hub.name)
            .is_some_and(|current| current.incarnation == event_hub.incarnation)
    }

    /// Removes the event hub, its consumer groups, its events, and its receivers. Returns whether it
    /// existed.
    pub(crate) fn delete_event_hub(&self, namespace: &str, event_hub: &str) -> bool {
        self.namespace(namespace)
            .is_some_and(|namespace| self.remove_event_hub(&hub_key(&namespace, event_hub)))
    }

    /// [`Hubs::delete_event_hub`] by store key, which works after the namespace is removed.
    fn remove_event_hub(&self, key: &str) -> bool {
        loop {
            let Some(current) = self.entities.get(key) else {
                return false;
            };
            if self
                .entities
                .delete(key, Precondition::Matches(current.version))
                .is_ok()
            {
                let prefix = format!("{}/", current.value.key());
                clear(&self.groups, &prefix);
                clear(&self.logs, &prefix);
                clear(&self.readers, &prefix);
                clear(&self.group_deletions, &prefix);
                return true;
            }
        }
    }

    /// Removes the namespace and its event hubs. Returns whether this call removed it.
    pub(crate) fn delete_namespace(&self, namespace: &Namespace) -> bool {
        let removed = self.remove_namespace(namespace);
        if removed {
            self.remove_event_hubs(namespace);
        }
        removed
    }

    /// Removes the namespace, but not yet its event hubs. Returns whether this call removed it.
    pub(crate) fn remove_namespace(&self, namespace: &Namespace) -> bool {
        let key = namespace.name.to_ascii_lowercase();
        loop {
            let Some(current) = self
                .namespaces
                .get(&key)
                .filter(|current| current.value.operation == namespace.operation)
            else {
                return false;
            };
            if self
                .namespaces
                .delete(&key, Precondition::Matches(current.version))
                .is_ok()
            {
                return true;
            }
        }
    }

    /// Removes the event hubs of a namespace that [`Hubs::remove_namespace`] removed.
    pub(crate) fn remove_event_hubs(&self, namespace: &Namespace) {
        let prefix = hub_key(namespace, "");
        for (key, _) in self.entities.snapshot().iter() {
            if key.starts_with(&prefix) {
                self.remove_event_hub(key);
            }
        }
    }

    /// Removes a consumer group that a request created, and its receivers. Returns whether it
    /// existed.
    pub(crate) fn delete_group(&self, event_hub: &EventHub, group: &str) -> bool {
        let key = group_key(event_hub, group);
        if self.groups.delete(&key, Precondition::None) != Ok(true) {
            return false;
        }
        // The deletion is recorded before the receivers go, so a receiver that lost its place
        // sees why.
        let _ = self
            .group_deletions
            .put(&key, self.next_incarnation(), Precondition::None);
        clear(&self.readers, &format!("{key}/"));
        true
    }

    /// The number of the latest deletion of a consumer group, if it was ever deleted.
    pub(crate) fn group_deletion(&self, event_hub: &EventHub, group: &str) -> Option<u64> {
        self.group_deletions
            .get(&group_key(event_hub, group))
            .map(|entry| *entry.value)
    }

    /// The events of a partition of the event hub, oldest first.
    pub(crate) fn log(&self, event_hub: &EventHub, partition: u32) -> Arc<Log> {
        self.logs
            .get(&log_key(event_hub, partition))
            .map_or_else(|| Arc::new(Log::default()), |entry| entry.value)
    }

    /// Adds `events` to the end of a partition of the event hub, in order, and returns the sequence
    /// number of the last one, or `None` when the event hub was deleted, which stores nothing.
    pub(crate) fn append(
        &self,
        event_hub: &EventHub,
        partition: u32,
        events: Vec<Sent>,
    ) -> Option<i64> {
        let key = log_key(event_hub, partition);
        let last = self.push(&key, events);
        // A delete removes the event hub before its events, so events added after that removal are
        // still there now, and no receiver can reach them.
        if !self.exists(event_hub) {
            let _ = self.logs.delete(&key, Precondition::None);
            return None;
        }
        Some(last)
    }

    /// Adds `events` to the end of the log with the store key `key`.
    fn push(&self, key: &str, events: Vec<Sent>) -> i64 {
        let sent: Vec<_> = events
            .into_iter()
            .map(|(partition_key, bare)| (partition_key, Arc::<[u8]>::from(bare)))
            .collect();
        loop {
            let current = self.logs.get(key);
            // Read after the log, so these events aren't enqueued before the ones it holds.
            let now = self.clock.now();
            let mut next = current
                .as_ref()
                .map_or_else(Log::default, |entry| Log::clone(&entry.value));
            for (partition_key, bare) in &sent {
                let (sequence, offset) = next.last().map_or((0, 0), |last| {
                    (
                        last.sequence + 1,
                        last.offset + i64::try_from(last.bare.len()).unwrap_or(i64::MAX),
                    )
                });
                next.push(Arc::new(Event {
                    sequence,
                    offset,
                    enqueued: now,
                    partition_key: partition_key.clone(),
                    bare: Arc::clone(bare),
                }));
            }
            let last = next.last().map_or(-1, |event| event.sequence);
            let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
                Precondition::Matches(entry.version)
            });
            if self.logs.put(key, next, precondition).is_ok() {
                return last;
            }
        }
    }
}

/// The 64-bit FNV-1a hash of `bytes`, which is the same in every run.
fn stable_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The store key of an event hub. It names the creation of the namespace, so a namespace that is
/// created again never sees or loses the event hubs of the one before it. Azure compares namespace
/// and event hub names without regard to case.
pub(crate) fn hub_key(namespace: &Namespace, event_hub: &str) -> String {
    creation_key(&namespace.name, &namespace.operation, event_hub)
}

fn creation_key(namespace: &str, creation: &str, event_hub: &str) -> String {
    format!("{namespace}/{creation}/{event_hub}").to_ascii_lowercase()
}

/// The store key of a consumer group.
pub(crate) fn group_key(event_hub: &EventHub, group: &str) -> String {
    format!("{}/groups/{}", event_hub.key(), group.to_ascii_lowercase())
}

/// The store key of the receivers open on a partition through a consumer group.
pub(crate) fn readers_key(event_hub: &EventHub, group: &str, partition: u32) -> String {
    format!("{}/partitions/{partition}", group_key(event_hub, group))
}

/// The store key of a partition's events.
fn log_key(event_hub: &EventHub, partition: u32) -> String {
    format!("{}/partitions/{partition}", event_hub.key())
}

/// Removes each entry of `store` whose key starts with `prefix`.
fn clear<V>(store: &Store<V>, prefix: &str) {
    for (key, _) in store.snapshot().iter() {
        if key.starts_with(prefix) {
            let _ = store.delete(key, Precondition::None);
        }
    }
}

/// State for the tests of this crate, made without Resource Manager.
#[cfg(test)]
pub(crate) mod fixture {
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;
    use std::time::UNIX_EPOCH;

    use azure_double_ambient::ServiceClock;
    use azure_double_provider::namespaces::Namespace;
    use azure_double_provider::resources::{Admission, Resources};
    use azure_double_state::Precondition;
    use serde_json::Value;

    use super::{EventHub, Hubs, hub_key};

    /// The first key of each namespace that [`hubs`] makes.
    pub(crate) const KEY: &str = "synthetic-key";

    /// The namespace `orders` with the SKU `sku` and no event hubs.
    pub(crate) fn hubs(sku: &str) -> Arc<Hubs> {
        let hubs = Hubs::new(ServiceClock::new(), Resources::default());
        let namespace = Namespace {
            id: "/subscriptions/s/resourceGroups/g/providers/Microsoft.EventHub/namespaces/orders"
                .to_owned(),
            name: "orders".to_owned(),
            location: "westus".to_owned(),
            sku: sku.to_owned(),
            tags: Value::Null,
            keys: [KEY.to_owned(), "synthetic-second-key".to_owned()],
            created: UNIX_EPOCH,
            updated: UNIX_EPOCH,
            admission: Admission {
                confirmed: true,
                ..Admission::default()
            },
            operation: String::new(),
        };
        hubs.namespaces
            .put("orders", namespace, Precondition::Absent)
            .unwrap();
        hubs
    }

    /// Creates the event hub `name` with `partitions` partitions in the namespace `orders`.
    pub(crate) fn event_hub(hubs: &Hubs, name: &str, partitions: u32) -> Arc<EventHub> {
        let namespace = hubs.namespace("orders").expect("the namespace");
        let event_hub = EventHub {
            id: format!("eventhubs/{name}"),
            namespace: "orders".to_owned(),
            namespace_creation: namespace.operation.clone(),
            name: name.to_owned(),
            incarnation: hubs.next_incarnation(),
            partitions,
            retention: 24,
            turns: Arc::new(AtomicU64::new(0)),
            created: UNIX_EPOCH,
            updated: UNIX_EPOCH,
        };
        hubs.entities
            .put(&hub_key(&namespace, name), event_hub, Precondition::Absent)
            .unwrap();
        hubs.event_hub("orders", name).expect("the event hub")
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::{event_hub, hubs};
    use super::{log_key, stable_hash};

    #[test]
    fn appended_events_get_ascending_sequence_numbers_and_offsets() {
        let hubs = hubs("Standard");
        let hub = event_hub(&hubs, "telemetry", 2);
        let first = hubs.append(&hub, 0, vec![(None, vec![1, 2]), (None, vec![3])]);
        let second = hubs.append(&hub, 0, vec![(Some("k".to_owned()), vec![4])]);
        assert_eq!((first, second), (Some(1), Some(2)));
        let log = hubs.log(&hub, 0);
        let positions: Vec<_> = log.from(0).map(|e| (e.sequence, e.offset)).collect();
        assert_eq!(positions, [(0, 0), (1, 2), (2, 3)]);
        assert_eq!(log.last().unwrap().partition_key.as_deref(), Some("k"));
        assert!(hubs.log(&hub, 1).is_empty());
    }

    #[test]
    fn events_from_senders_at_once_have_ascending_enqueued_times() {
        let hubs = hubs("Standard");
        let hub = event_hub(&hubs, "telemetry", 1);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..500 {
                        hubs.append(&hub, 0, vec![(None, vec![1])]);
                    }
                });
            }
        });
        let log = hubs.log(&hub, 0);
        let times: Vec<_> = log.from(0).map(|event| event.enqueued).collect();
        assert_eq!(times.len(), 2000);
        assert!(times.is_sorted());
    }

    #[test]
    fn a_send_that_a_delete_overtakes_stores_nothing() {
        let hubs = hubs("Standard");
        let deleted = event_hub(&hubs, "telemetry", 1);
        assert_eq!(hubs.append(&deleted, 0, vec![(None, vec![1])]), Some(0));
        assert!(hubs.delete_event_hub("orders", "telemetry"));
        assert!(!hubs.delete_event_hub("orders", "telemetry"));
        assert_eq!(hubs.append(&deleted, 0, vec![(None, vec![2])]), None);
        assert!(hubs.logs.get(&log_key(&deleted, 0)).is_none());
        let created = event_hub(&hubs, "telemetry", 1);
        assert_eq!(hubs.append(&deleted, 0, vec![(None, vec![3])]), None);
        assert!(hubs.log(&created, 0).is_empty());
        assert!(hubs.exists(&created) && !hubs.exists(&deleted));
    }

    #[test]
    fn a_partition_key_always_maps_to_one_partition_and_others_take_turns() {
        let hubs = hubs("Standard");
        let hub = event_hub(&hubs, "telemetry", 4);
        let route = |key| [hub.route(Some(key)), hub.route(Some(key))];
        assert_eq!(route("device-0"), [2, 2]);
        assert_eq!(route("device-1"), [1, 1]);
        assert_eq!(route("device-2"), [0, 0]);
        assert_eq!(route("device-3"), [3, 3]);
        let turns: Vec<_> = (0..8).map(|_| hub.route(None)).collect();
        assert_eq!(turns, [0, 1, 2, 3, 0, 1, 2, 3]);
    }

    /// The values are the test vectors of the FNV authors for the 64-bit FNV-1a hash.
    #[test]
    fn the_hash_of_a_partition_key_is_fnv_1a() {
        assert_eq!(stable_hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(stable_hash(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
