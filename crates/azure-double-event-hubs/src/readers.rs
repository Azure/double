//! The receivers open on one partition through one consumer group, and which of them may stay.
//!
//! A receiver that names an owner level is the partition's only receiver in its consumer group. As
//! [`ReadEventOptions.OwnerLevel`](https://learn.microsoft.com/dotnet/api/azure.messaging.eventhubs.consumer.readeventoptions.ownerlevel)
//! describes, it disconnects the receivers without an owner level and the one with a lower level,
//! and while it's open, a receiver without an owner level or with a lower one can't open. Without
//! an owner level, up to 5 receivers read a partition at once, as
//! [Event Hubs features](https://learn.microsoft.com/azure/event-hubs/event-hubs-features#number-of-partitions)
//! describes.
//!
//! That reference doesn't say which of two receivers with the same owner level stays. Here the new
//! one does, as the service message in the client's [troubleshooting
//! guide](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/eventhub/Azure.Messaging.EventHubs/TROUBLESHOOTING.md#frequent-errors-for-current-receiver--receiver_name--with-epoch-0-is-getting-disconnected)
//! shows.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use azure_double_state::{Precondition, Store};

/// The most receivers without an owner level that a partition has in one consumer group.
const MAX_SHARED: usize = 5;

/// The number that the next receiver gets, so each one has a number of its own.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// The receivers of one partition in one consumer group: the one with an owner level, or the ones
/// without.
#[derive(Clone)]
pub(crate) enum Readers {
    Exclusive { reader: u64, level: i64 },
    Shared(BTreeSet<u64>),
}

/// Why a receiver can't open.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// A receiver with this owner level has the partition.
    Owned(i64),
    /// The partition has as many receivers without an owner level as it can.
    Full,
}

impl Readers {
    /// The receivers after `reader` opens with the owner level `level`, or without one.
    fn admit(current: Option<&Self>, reader: u64, level: Option<i64>) -> Result<Self, Refused> {
        match (current, level) {
            (Some(Self::Exclusive { level: held, .. }), wanted)
                if wanted.is_none_or(|wanted| wanted < *held) =>
            {
                Err(Refused::Owned(*held))
            }
            (_, Some(level)) => Ok(Self::Exclusive { reader, level }),
            (Some(Self::Shared(readers)), None) if readers.len() >= MAX_SHARED => {
                Err(Refused::Full)
            }
            (current, None) => {
                let mut readers = match current {
                    Some(Self::Shared(readers)) => readers.clone(),
                    _ => BTreeSet::new(),
                };
                readers.insert(reader);
                Ok(Self::Shared(readers))
            }
        }
    }

    /// Whether `reader` is one of the receivers.
    fn has(&self, reader: u64) -> bool {
        match self {
            Self::Exclusive { reader: owner, .. } => *owner == reader,
            Self::Shared(readers) => readers.contains(&reader),
        }
    }
}

/// Opens a receiver on the partition with the store key `key`, and returns its number.
pub(crate) fn open(store: &Store<Readers>, key: &str, level: Option<i64>) -> Result<u64, Refused> {
    let reader = NEXT.fetch_add(1, Ordering::Relaxed);
    loop {
        let current = store.get(key);
        let next = Readers::admit(current.as_ref().map(|entry| &*entry.value), reader, level)?;
        let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        if store.put(key, next, precondition).is_ok() {
            return Ok(reader);
        }
    }
}

/// Whether the receiver `reader` still has its place on the partition with the store key `key`.
pub(crate) fn holds(store: &Store<Readers>, key: &str, reader: u64) -> bool {
    store.get(key).is_some_and(|entry| entry.value.has(reader))
}

/// Closes the receiver `reader`, which frees its place for another. Does nothing when another
/// receiver already took it.
pub(crate) fn close(store: &Store<Readers>, key: &str, reader: u64) {
    while let Some(current) = store.get(key) {
        if !current.value.has(reader) {
            return;
        }
        let precondition = Precondition::Matches(current.version);
        let done = match &*current.value {
            Readers::Shared(readers) if readers.len() > 1 => {
                let mut readers = readers.clone();
                readers.remove(&reader);
                store
                    .put(key, Readers::Shared(readers), precondition)
                    .is_ok()
            }
            _ => store.delete(key, precondition).is_ok(),
        };
        if done {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use azure_double_state::Store;

    use super::{MAX_SHARED, Refused, close, holds, open};

    #[test]
    fn the_same_or_a_higher_owner_level_takes_the_partition() {
        let store = Store::new();
        let shared = open(&store, "p", None).expect("a shared receiver");
        let first = open(&store, "p", Some(3)).expect("the first owner");
        assert!(!holds(&store, "p", shared) && holds(&store, "p", first));
        assert_eq!(open(&store, "p", Some(2)), Err(Refused::Owned(3)));
        assert_eq!(open(&store, "p", None), Err(Refused::Owned(3)));
        assert!(holds(&store, "p", first));
        let same = open(&store, "p", Some(3)).expect("the same level");
        assert!(!holds(&store, "p", first) && holds(&store, "p", same));
        let higher = open(&store, "p", Some(4)).expect("a higher level");
        assert!(!holds(&store, "p", same) && holds(&store, "p", higher));
        // A receiver that lost its place doesn't free the place of the one that took it.
        close(&store, "p", same);
        assert!(holds(&store, "p", higher));
        close(&store, "p", higher);
        open(&store, "p", None).unwrap();
    }

    #[test]
    fn a_partition_has_five_receivers_without_an_owner_level() {
        let store = Store::new();
        let open_shared = || open(&store, "p", None);
        let readers: Vec<_> = (0..MAX_SHARED).map(|_| open_shared().unwrap()).collect();
        assert_eq!(open_shared(), Err(Refused::Full));
        open(&store, "q", None).unwrap();
        close(&store, "p", readers[0]);
        open_shared().unwrap();
        assert!(
            readers[1..]
                .iter()
                .all(|reader| holds(&store, "p", *reader))
        );
    }
}
