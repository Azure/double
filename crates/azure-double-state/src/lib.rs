//! Versioned shared state for one Azure Double environment.
//!
//! A [`Store`] maps keys to versioned values. Every write carries a [`Precondition`] on the
//! entry's current [`Version`], the way an HTTP request carries `If-Match` or `If-None-Match`
//! with an `ETag`. A write whose precondition fails returns [`PreconditionFailed`] and changes
//! nothing.
//!
//! The store never takes a lock. The current state is a persistent map behind an atomic
//! pointer: the next map shares every node a write doesn't change. A write reads the current
//! state, builds the next state, and publishes it with one compare-and-swap. A write that loses
//! the race to another write retries against the newer state, so a paused or crashed caller never
//! blocks another caller. [`Store::put_checked`] also runs a check on every entry the write
//! replaces, so a write can depend on other keys without a lock.
//!
//! A [`Snapshot`] shares the map it captures, so taking one copies no entries. Restoring a
//! snapshot brings back its entries with the versions they had, so a version saved in the
//! snapshot matches again after the restore. Restoring or resetting replaces the map in one step
//! and keeps the version counter, so a later write never reissues a version that an earlier write
//! in the same store used. A store restores only its own snapshots, because another store's
//! versions come from another counter.
//!
//! The [state engine](https://github.com/Azure/double/blob/main/docs/architecture.md#state-engine) section of the architecture page
//! describes it.

use std::convert::Infallible;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

use arc_swap::ArcSwap;
use immutable_chunkmap::map::Map;

/// Identifies one write of one entry in one store.
///
/// Each successful [`Store::put`] increments the store's version by exactly one, across all
/// keys, and the first gets version 1. A put whose precondition fails, a delete, a restore, and
/// a reset leave the version unchanged.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
    /// Creates a version from its number, such as a number parsed from an `ETag`.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Returns the version's number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// The condition a write requires of the entry it changes.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precondition {
    /// The write applies in any state, like a request without a condition header.
    None,
    /// The entry must be absent, like `If-None-Match: *`.
    Absent,
    /// The entry must exist, like `If-Match: *`.
    Exists,
    /// The entry must exist at this version, like `If-Match` with an `ETag`.
    Matches(Version),
}

impl Precondition {
    #[cfg_attr(feature = "verus", vstd::prelude::verus_spec(result =>
        ensures
            (result == Ok(())) <==> (self == Self::None || match current {
                None => self == Self::Absent,
                Some(v) => self == Self::Exists || self == Self::Matches(v),
            }),
            result is Err ==> result == Err(PreconditionFailed { current }),
    ))]
    fn check(self, current: Option<Version>) -> Result<(), PreconditionFailed> {
        let holds = match self {
            Self::None => true,
            Self::Absent => current.is_none(),
            Self::Exists => current.is_some(),
            Self::Matches(version) => matches!(current, Some(found) if found.0 == version.0),
        };
        if holds {
            Ok(())
        } else {
            Err(PreconditionFailed { current })
        }
    }
}

/// A write's precondition did not hold, and the store is unchanged.
#[cfg_attr(feature = "verus", vstd::prelude::verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreconditionFailed {
    /// The entry's version when the write checked it, or `None` if the entry was absent.
    pub current: Option<Version>,
}

impl fmt::Display for PreconditionFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.current {
            Some(version) => write!(f, "precondition failed: the entry is at version {version}"),
            None => f.write_str("precondition failed: the entry is absent"),
        }
    }
}

impl Error for PreconditionFailed {}

/// Why [`Store::put_checked`] stored nothing. The store is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutRefused<E> {
    /// The entry didn't satisfy the write's precondition.
    Precondition(PreconditionFailed),
    /// The check refused the entries the write would have replaced, for this reason.
    Check(E),
}

impl<E: fmt::Display> fmt::Display for PutRefused<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Precondition(failed) => fmt::Display::fmt(failed, f),
            Self::Check(reason) => write!(f, "the check refused the write: {reason}"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> Error for PutRefused<E> {}

/// A store was asked to restore a snapshot of another store, and the store is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForeignSnapshot;

impl fmt::Display for ForeignSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the snapshot belongs to another store")
    }
}

impl Error for ForeignSnapshot {}

/// A stored value and the version of the write that stored it.
#[derive(Debug)]
pub struct Versioned<V> {
    /// The stored value.
    pub value: Arc<V>,
    /// The version of the write that stored the value.
    pub version: Version,
}

impl<V> Clone for Versioned<V> {
    fn clone(&self) -> Self {
        Self {
            value: Arc::clone(&self.value),
            version: self.version,
        }
    }
}

/// The most entries one node of the map holds. A write copies one node at each level it changes,
/// so a larger node makes writes slower, and a smaller one makes iteration and drop slower.
const NODE_ENTRIES: usize = 64;

type Entries<V> = Map<Arc<str>, Versioned<V>, NODE_ENTRIES>;

/// The identity of one store. Each store allocates its own, and its snapshots share it.
#[derive(Debug)]
struct Origin;

#[derive(Debug)]
struct State<V> {
    entries: Arc<Entries<V>>,
    next_version: u64,
}

/// A store's entries at one instant.
///
/// Later writes to the store leave the snapshot unchanged.
#[derive(Debug)]
pub struct Snapshot<V> {
    entries: Arc<Entries<V>>,
    origin: Arc<Origin>,
}

impl<V> Clone for Snapshot<V> {
    fn clone(&self) -> Self {
        Self {
            entries: Arc::clone(&self.entries),
            origin: Arc::clone(&self.origin),
        }
    }
}

impl<V> Snapshot<V> {
    /// Returns the entry stored under `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Versioned<V>> {
        self.entries.get(key)
    }

    /// Iterates over the entries in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Versioned<V>)> {
        self.entries.into_iter().map(|(key, entry)| (&**key, entry))
    }

    /// Returns the number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the snapshot holds no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.len() == 0
    }
}

/// The versioned entries of one environment.
///
/// # Examples
///
/// Create a store, write an entry that must not exist yet, then update it only at the version the
/// first write returned. A second update at that old version fails and changes nothing.
///
/// ```
/// use azure_double_state::{Precondition, Store};
///
/// let store = Store::new();
/// let created = store.put("greeting", "hello", Precondition::Absent)?;
/// let updated = store.put("greeting", "hi", Precondition::Matches(created))?;
///
/// let entry = store.get("greeting").expect("the entry exists");
/// assert_eq!(*entry.value, "hi");
/// assert_eq!(entry.version, updated);
///
/// let stale = store.put("greeting", "hey", Precondition::Matches(created));
/// assert_eq!(stale.unwrap_err().current, Some(updated));
/// # Ok::<(), azure_double_state::PreconditionFailed>(())
/// ```
#[derive(Debug)]
pub struct Store<V> {
    state: ArcSwap<State<V>>,
    origin: Arc<Origin>,
    yield_point: fn(),
}

impl<V> Default for Store<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> Store<V> {
    /// Creates an empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::with_yield_point(|| {})
    }

    /// Creates an empty store that calls `yield_point` wherever two writes can interleave.
    ///
    /// This constructor is a scheduling hook for concurrency tests. Production code uses
    /// [`Store::new`], which passes a function that does nothing.
    ///
    /// Every change to the store calls `yield_point` before it reads the current state and again
    /// before it publishes the next state. A concurrency test passes its scheduler's yield
    /// function, so the scheduler can run another thread at each of those points.
    #[must_use]
    pub fn with_yield_point(yield_point: fn()) -> Self {
        let state = State {
            entries: Arc::new(Entries::new()),
            next_version: 1,
        };
        Self {
            state: ArcSwap::from_pointee(state),
            origin: Arc::new(Origin),
            yield_point,
        }
    }

    /// Returns the entry stored under `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Versioned<V>> {
        self.state.load().entries.get(key).cloned()
    }

    /// Stores `value` under `key` if `precondition` holds, and returns the write's version.
    ///
    /// # Errors
    ///
    /// Returns [`PreconditionFailed`] if the entry doesn't satisfy `precondition`. The store is
    /// then unchanged.
    pub fn put(
        &self,
        key: &str,
        value: V,
        precondition: Precondition,
    ) -> Result<Version, PreconditionFailed> {
        self.put_checked(key, value, precondition, |_| Ok::<(), Infallible>(()))
            .map_err(|refused| match refused {
                PutRefused::Precondition(failed) => failed,
                PutRefused::Check(never) => match never {},
            })
    }

    /// Stores `value` under `key` if `precondition` holds and `check` accepts the entries the
    /// write would replace, and returns the write's version.
    ///
    /// `check` sees every entry, so a write can depend on other keys without a lock: when another
    /// write publishes first, the write checks the precondition and runs `check` again on the
    /// newer entries before it retries. The store publishes the value only over the very entries
    /// that `check` accepted.
    ///
    /// # Errors
    ///
    /// Returns [`PutRefused::Precondition`] if the entry doesn't satisfy `precondition`, and
    /// [`PutRefused::Check`] with the reason `check` gives if it refuses. The store is then
    /// unchanged.
    pub fn put_checked<E>(
        &self,
        key: &str,
        value: V,
        precondition: Precondition,
        check: impl Fn(&Snapshot<V>) -> Result<(), E>,
    ) -> Result<Version, PutRefused<E>> {
        let key: Arc<str> = Arc::from(key);
        let value = Arc::new(value);
        self.update(|state| {
            precondition
                .check(state.entries.get(&*key).map(|entry| entry.version))
                .map_err(PutRefused::Precondition)?;
            let current = Snapshot {
                entries: Arc::clone(&state.entries),
                origin: Arc::clone(&self.origin),
            };
            check(&current).map_err(PutRefused::Check)?;
            let version = Version(state.next_version);
            let (entries, _) = state.entries.insert(
                Arc::clone(&key),
                Versioned {
                    value: Arc::clone(&value),
                    version,
                },
            );
            let next = State {
                entries: Arc::new(entries),
                next_version: state.next_version + 1,
            };
            Ok((Some(next), version))
        })
    }

    /// Removes the entry under `key` if `precondition` holds, and returns whether an entry was
    /// removed.
    ///
    /// # Errors
    ///
    /// Returns [`PreconditionFailed`] if the entry doesn't satisfy `precondition`. The store is
    /// then unchanged.
    pub fn delete(
        &self,
        key: &str,
        precondition: Precondition,
    ) -> Result<bool, PreconditionFailed> {
        self.update(|state| {
            let current = state.entries.get(key).map(|entry| entry.version);
            precondition.check(current)?;
            if current.is_none() {
                return Ok((None, false));
            }
            let (entries, _) = state.entries.remove(key);
            let next = State {
                entries: Arc::new(entries),
                next_version: state.next_version,
            };
            Ok((Some(next), true))
        })
    }

    /// Returns the current entries as one snapshot.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot<V> {
        Snapshot {
            entries: Arc::clone(&self.state.load().entries),
            origin: Arc::clone(&self.origin),
        }
    }

    /// Replaces every entry with the entries of `snapshot`, each at the version it had when the
    /// snapshot was taken.
    ///
    /// A version saved in the snapshot matches its entry again. The next write gets a version
    /// that no earlier write to this store has used.
    ///
    /// # Errors
    ///
    /// Returns [`ForeignSnapshot`] if another store took `snapshot`. The store is then unchanged.
    pub fn restore(&self, snapshot: &Snapshot<V>) -> Result<(), ForeignSnapshot> {
        if !Arc::ptr_eq(&snapshot.origin, &self.origin) {
            return Err(ForeignSnapshot);
        }
        self.replace(&snapshot.entries);
        Ok(())
    }

    /// Removes every entry.
    ///
    /// The next write gets a version that no earlier write has used.
    pub fn reset(&self) {
        self.replace(&Arc::new(Entries::new()));
    }

    fn replace(&self, entries: &Arc<Entries<V>>) {
        let Ok(()) = self.update::<(), Infallible>(|state| {
            let entries = Arc::clone(entries);
            Ok((
                Some(State {
                    entries,
                    next_version: state.next_version,
                }),
                (),
            ))
        });
    }

    /// Applies `change` to the current state and publishes the result with a compare-and-swap,
    /// retrying when another write publishes first. `change` returns `None` to publish nothing.
    fn update<T, E>(
        &self,
        change: impl Fn(&State<V>) -> Result<(Option<State<V>>, T), E>,
    ) -> Result<T, E> {
        loop {
            (self.yield_point)();
            let current = self.state.load_full();
            let (next, output) = change(&current)?;
            let Some(next) = next else {
                return Ok(output);
            };
            (self.yield_point)();
            let previous = self.state.compare_and_swap(&current, Arc::new(next));
            if Arc::ptr_eq(&previous, &current) {
                return Ok(output);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Precondition, PreconditionFailed, Version};

    #[test]
    fn matches_distinguishes_missing_entries_and_full_width_versions() {
        for (expected, observed) in [(0, 1 << 63), (u64::MAX, u64::MAX - 1)] {
            let version = Version::new(expected);
            let condition = Precondition::Matches(version);
            assert_eq!(condition.check(Some(version)), Ok(()));
            assert_eq!(
                condition.check(None),
                Err(PreconditionFailed { current: None })
            );

            let current = Some(Version::new(observed));
            assert_eq!(
                condition.check(current),
                Err(PreconditionFailed { current })
            );
        }
    }
}
