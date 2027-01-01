//! The contract between a [`Store`](crate::Store) and the backend that keeps its entries.
//!
//! A backend holds one current [`Revision`]: the entries and the sequence of one instant. A
//! revision never changes. A [`Store`](crate::Store) reads the current revision, decides what to
//! change, and commits a [`Change`] on the condition that the revision is still current. The
//! preconditions, the caller's check and the retries stay in the store, so every backend gets
//! them from the same code. [`Memory`] is the only backend.

use std::sync::Arc;

use arc_swap::ArcSwap;
use immutable_chunkmap::map::Map;

use crate::Versioned;

#[cfg(test)]
mod tests;

/// The most entries one node of the map holds. A write copies one node at each level it changes,
/// so a larger node makes writes slower, and a smaller one makes iteration and drop slower.
const NODE_ENTRIES: usize = 64;

/// Entries in key order, in a persistent map: a change makes new entries that share every node
/// it doesn't touch, and leaves these unchanged. Values are shared, never copied.
#[derive(Debug)]
pub struct Entries<V>(Map<Arc<str>, Versioned<V>, NODE_ENTRIES>);

impl<V> Clone for Entries<V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<V> Default for Entries<V> {
    fn default() -> Self {
        Self(Map::new())
    }
}

impl<V> Entries<V> {
    /// Returns the entry stored under `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Versioned<V>> {
        self.0.get(key)
    }

    /// Iterates over the entries in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Versioned<V>)> {
        self.0.into_iter().map(|(key, entry)| (&**key, entry))
    }

    /// Returns the number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if there are no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.len() == 0
    }
}

/// A backend's entries and sequence at one instant.
#[derive(Debug)]
pub struct Revision<V> {
    entries: Arc<Entries<V>>,
    sequence: u64,
}

impl<V> Default for Revision<V> {
    /// The revision of a backend that nothing was committed to: no entries, at sequence 0.
    fn default() -> Self {
        Self {
            entries: Arc::default(),
            sequence: 0,
        }
    }
}

impl<V> Revision<V> {
    /// Returns the revision's entries.
    #[must_use]
    pub fn entries(&self) -> &Arc<Entries<V>> {
        &self.entries
    }

    /// Returns the number of the newest version committed so far, or 0 before the first put. A
    /// delete or a replacement keeps it, so no version is issued twice.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// Returns the revision that `change` makes of this one.
    #[must_use]
    pub fn apply(&self, change: Change<V>) -> Self {
        match change {
            Change::Put { key, entry } => {
                let sequence = entry.version.get();
                let (map, _) = self.entries.0.insert(key, entry);
                Self {
                    entries: Arc::new(Entries(map)),
                    sequence,
                }
            }
            Change::Delete { key } => {
                let (map, _) = self.entries.0.remove(&*key);
                Self {
                    entries: Arc::new(Entries(map)),
                    sequence: self.sequence,
                }
            }
            Change::Replace { entries } => Self {
                entries,
                sequence: self.sequence,
            },
        }
    }
}

/// One change to a backend's entries.
#[derive(Debug)]
pub enum Change<V> {
    /// Stores `entry` under `key`. The entry's version is one more than the sequence of the
    /// revision it changes.
    Put {
        /// The entry's key.
        key: Arc<str>,
        /// The value and its version.
        entry: Versioned<V>,
    },
    /// Removes the entry under `key`.
    Delete {
        /// The entry's key.
        key: Arc<str>,
    },
    /// Replaces every entry, as a restore or a reset does.
    Replace {
        /// The entries that replace the current ones.
        entries: Arc<Entries<V>>,
    },
}

/// Keeps a store's current revision.
///
/// No method waits for another caller, so a paused or crashed caller never blocks another one.
/// [`get`](Self::get) and [`snapshot`](Self::snapshot) return the same shared value that was
/// committed, never a copy of it.
pub trait Backend<V> {
    /// Returns the entry stored under `key` in the current revision.
    fn get(&self, key: &str) -> Option<Versioned<V>>;

    /// Returns the current revision, whose entries and sequence belong to the same instant.
    /// Later commits leave it unchanged.
    fn snapshot(&self) -> Arc<Revision<V>>;

    /// Makes [`base.apply(change)`](Revision::apply) current if `base`, a revision that this
    /// backend's [`snapshot`](Self::snapshot) returned, is still current, and returns whether it
    /// did. Otherwise the backend is unchanged.
    fn commit(&self, base: &Arc<Revision<V>>, change: Change<V>) -> bool;
}

/// Keeps the current revision in process memory, behind an atomic pointer.
#[derive(Debug)]
pub struct Memory<V> {
    revision: ArcSwap<Revision<V>>,
}

impl<V> Default for Memory<V> {
    fn default() -> Self {
        Self {
            revision: ArcSwap::default(),
        }
    }
}

impl<V> Backend<V> for Memory<V> {
    fn get(&self, key: &str) -> Option<Versioned<V>> {
        self.revision.load().entries.get(key).cloned()
    }

    fn snapshot(&self) -> Arc<Revision<V>> {
        self.revision.load_full()
    }

    fn commit(&self, base: &Arc<Revision<V>>, change: Change<V>) -> bool {
        let next = Arc::new(base.apply(change));
        let previous = self.revision.compare_and_swap(base, next);
        Arc::ptr_eq(&previous, base)
    }
}
