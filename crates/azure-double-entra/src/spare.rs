//! A signing key generated ahead of the tenant that needs it.
//!
//! Generating a 2,048-bit RSA key takes tens of milliseconds. A tenant's first request that
//! signs or publishes a key would wait that long, so the authority keeps one key generated on a
//! background thread and gives it to the next tenant that needs one. The key is still the
//! tenant's own: no two tenants get the same key.
//!
//! One store entry holds the whole state, so each change is one write. No entry means no key
//! waits and no thread generates one. A fill writes [`Slot::Generating`] only when no entry
//! exists, and its thread replaces that entry with the key in one write. A take removes the key's
//! entry, so the next fill can start as soon as a tenant has the key.
//!
//! The spare owns its fill thread and waits for it when dropped, so no thread generates a key
//! after the authority that started it is gone. A thread still generating when the process exits
//! can make aws-lc abort the process: aws-lc frees its global entropy state at exit, and a
//! thread that asks for its first random bytes after that aborts.

use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use azure_double_state::{Precondition, Store, Versioned};

use crate::signing::SigningKey;

/// The slot's one key name.
const SLOT: &str = "spare";

/// The key name of the latest fill's thread.
const FILL: &str = "fill";

/// What the slot's entry holds.
#[derive(Debug)]
enum Slot {
    /// A background thread is generating the key.
    Generating,
    /// A key that no tenant uses yet.
    Ready(Arc<SigningKey>),
}

/// At most one signing key that no tenant uses yet.
#[derive(Debug, Default)]
pub(crate) struct Spare {
    slot: Arc<Store<Slot>>,
    /// The latest fill's thread. The next fill replaces it and waits for it, and dropping the
    /// spare waits for it.
    fill: Store<JoinHandle<()>>,
}

impl Spare {
    /// Removes the spare key and returns it, if one is ready. Never waits for a key that a
    /// thread is still generating.
    pub(crate) fn take(&self) -> Option<Arc<SigningKey>> {
        loop {
            let entry = self.slot.get(SLOT)?;
            let Slot::Ready(key) = &*entry.value else {
                return None;
            };
            // The version check makes the removal fail when another take removed this key first.
            if self
                .slot
                .delete(SLOT, Precondition::Matches(entry.version))
                .is_ok_and(|removed| removed)
            {
                return Some(Arc::clone(key));
            }
        }
    }

    /// Starts generating a spare key on a background thread, unless one waits or another thread
    /// is generating one, and returns whether it started.
    pub(crate) fn fill(&self) -> bool {
        self.fill_with(SigningKey::generate)
    }

    /// Starts a background thread that makes the spare key with `generate`, as [`Self::fill`]
    /// does.
    fn fill_with<E>(
        &self,
        generate: impl FnOnce() -> Result<SigningKey, E> + Send + 'static,
    ) -> bool {
        // Only an empty slot accepts the entry, so at most one thread generates a key.
        if self
            .slot
            .put(SLOT, Slot::Generating, Precondition::Absent)
            .is_err()
        {
            return false;
        }
        let slot = Arc::clone(&self.slot);
        // The thread settles only after its handle is stored, and the next fill starts only after
        // it settles, so one fill at a time stores its handle, in the order the fills start.
        let (stored, go) = mpsc::channel();
        let started = thread::Builder::new()
            .name("signing-key".to_owned())
            .spawn(move || {
                let key = go.recv().ok().and_then(|()| generate().ok());
                settle(&slot, key);
            });
        let Ok(started) = started else {
            settle(&self.slot, None);
            return false;
        };
        let previous = self.fill.get(FILL);
        let precondition = previous.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        // No other fill stores a handle now, so the write finds the entry it read.
        let _ = self.fill.put(FILL, started, precondition);
        let _ = stored.send(());
        // The empty slot means the previous fill has settled, so its thread is returning.
        join(previous);
        true
    }

    /// Waits for the latest fill's thread to finish.
    fn finish(&self) {
        let latest = self.fill.get(FILL);
        if let Some(entry) = &latest {
            let _ = self.fill.delete(FILL, Precondition::Matches(entry.version));
        }
        join(latest);
    }

    /// Whether no key waits and no thread generates one.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.slot.get(SLOT).is_none()
    }

    /// The waiting key's ID, if a key waits.
    #[cfg(test)]
    pub(crate) fn kid(&self) -> Option<serde_json::Value> {
        match &*self.slot.get(SLOT)?.value {
            Slot::Ready(key) => Some(key.jwk()["kid"].clone()),
            Slot::Generating => None,
        }
    }
}

/// Waits for a fill's thread whose handle the store no longer holds.
fn join(fill: Option<Versioned<JoinHandle<()>>>) {
    // Only the fill or drop that replaced or removed the entry holds the handle by then.
    if let Some(Ok(fill)) = fill.map(|entry| Arc::try_unwrap(entry.value)) {
        // A thread that panicked has nothing more to clean up.
        let _ = fill.join();
    }
}

impl Drop for Spare {
    /// Waits for a fill that is still generating, so its thread doesn't outlive the spare.
    fn drop(&mut self) {
        self.finish();
    }
}

/// Ends a fill in one write: replaces [`Slot::Generating`] with the key, or removes it when no
/// key was generated. A key that fails to generate leaves the slot empty, so the next tenant
/// generates its own key, reports the failure, and starts the next fill.
fn settle(slot: &Store<Slot>, key: Option<SigningKey>) {
    // Only the fill that wrote the entry replaces it, so the write finds it there.
    match key {
        Some(key) => {
            let _ = slot.put(SLOT, Slot::Ready(Arc::new(key)), Precondition::Exists);
        }
        None => {
            let _ = slot.delete(SLOT, Precondition::Exists);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn filled() -> Spare {
        let spare = Spare::default();
        fill(&spare);
        spare
    }

    /// Fills an empty spare and waits for the fill to finish.
    pub(crate) fn fill(spare: &Spare) {
        assert!(spare.fill(), "an empty spare starts a fill");
        spare.finish();
    }

    /// Waits for the latest fill's thread to finish.
    pub(crate) fn finish(spare: &Spare) {
        spare.finish();
    }

    /// Starts a fill that generates its key only after the returned sender sends.
    pub(crate) fn held(spare: &Spare) -> mpsc::Sender<()> {
        let (release, released) = mpsc::channel();
        let started = spare.fill_with(move || {
            released.recv().map_err(|error| error.to_string())?;
            SigningKey::generate()
        });
        assert!(started, "an empty spare starts a fill");
        release
    }

    #[test]
    fn a_fill_leaves_one_key_that_only_one_take_gets() {
        let spare = filled();

        assert!(spare.take().is_some());
        assert!(spare.take().is_none());
    }

    #[test]
    fn a_fill_starts_nothing_while_a_key_waits() {
        let spare = filled();

        assert!(!spare.fill());
    }

    #[test]
    fn a_fill_that_is_generating_gives_no_key_and_starts_no_second_fill() {
        let spare = Spare::default();
        let release = held(&spare);

        assert!(spare.take().is_none());
        assert!(!spare.fill());

        release.send(()).expect("the fill waits for the release");
        spare.finish();
        assert!(spare.take().is_some());
    }

    #[test]
    fn publishing_the_key_leaves_nothing_that_stops_the_next_fill() {
        let spare = Spare::default();
        spare
            .slot
            .put(SLOT, Slot::Generating, Precondition::Absent)
            .expect("an empty slot takes the entry");

        // The one write a fill's thread makes when its key is generated.
        settle(
            &spare.slot,
            Some(SigningKey::generate().expect("a signing key")),
        );
        let first = spare.take().expect("the published key");
        assert!(spare.fill(), "a taken key lets the next fill start");

        spare.finish();
        let second = spare.take().expect("a new spare key");
        assert_ne!(first.jwk()["kid"], second.jwk()["kid"]);
    }

    #[test]
    fn a_key_taken_while_its_fill_thread_still_runs_starts_the_next_fill() {
        let spare = Spare::default();
        assert!(spare.fill(), "an empty spare starts a fill");

        // Take the key as soon as the thread publishes it, without waiting for the thread.
        let key = loop {
            if let Some(key) = spare.take() {
                break Some(key);
            }
            let first_finished = spare
                .fill
                .get(FILL)
                .is_none_or(|entry| entry.value.is_finished());
            if first_finished {
                break spare.take();
            }
            thread::yield_now();
        };
        let refill = spare.fill();

        assert!(key.is_some(), "the fill published no key");
        assert!(refill, "the taken key started no fill");
        spare.finish();
    }

    /// A fill thread that outlives its spare can still be generating when the process exits,
    /// and aws-lc aborts a thread whose first random bytes come after its exit cleanup ran.
    #[test]
    fn dropping_the_spare_waits_for_its_fill_thread() {
        let spare = Spare::default();
        let (release, released) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let started = spare.fill_with(move || {
            released.recv().map_err(|error| error.to_string())?;
            let key = SigningKey::generate();
            done.send(()).map_err(|error| error.to_string())?;
            key
        });
        assert!(started, "an empty spare starts a fill");
        let later = thread::spawn(move || {
            thread::sleep(std::time::Duration::from_millis(100));
            release.send(())
        });

        drop(spare);

        assert!(
            finished.try_recv().is_ok(),
            "the fill thread outlived its spare"
        );
        later
            .join()
            .expect("the release thread finishes")
            .expect("the fill waits for the release");
    }

    #[test]
    fn a_fill_that_generates_no_key_leaves_the_slot_empty() {
        let spare = Spare::default();

        assert!(
            spare.fill_with(|| Err("no key")),
            "an empty spare starts a fill"
        );
        spare.finish();

        assert!(spare.is_empty());
        assert!(spare.take().is_none());
        assert!(spare.fill());
    }
}
