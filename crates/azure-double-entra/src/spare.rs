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

use std::sync::Arc;
use std::thread::{self, JoinHandle};

use azure_double_state::{Precondition, Store};

use crate::signing::SigningKey;

/// The slot's one key name.
const SLOT: &str = "spare";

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
    /// is generating one, and returns the thread.
    pub(crate) fn fill(&self) -> Option<JoinHandle<()>> {
        self.fill_with(SigningKey::generate)
    }

    /// Starts a background thread that makes the spare key with `generate`, as [`Self::fill`]
    /// does.
    fn fill_with<E>(
        &self,
        generate: impl FnOnce() -> Result<SigningKey, E> + Send + 'static,
    ) -> Option<JoinHandle<()>> {
        // Only an empty slot accepts the entry, so at most one thread generates a key.
        self.slot
            .put(SLOT, Slot::Generating, Precondition::Absent)
            .ok()?;
        let slot = Arc::clone(&self.slot);
        let started = thread::Builder::new()
            .name("signing-key".to_owned())
            .spawn(move || settle(&slot, generate().ok()));
        if started.is_err() {
            settle(&self.slot, None);
        }
        started.ok()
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
    use std::sync::mpsc;

    use super::*;

    fn filled() -> Spare {
        let spare = Spare::default();
        spare
            .fill()
            .expect("an empty spare starts a fill")
            .join()
            .expect("the fill finishes");
        spare
    }

    /// Starts a fill that generates its key only after the returned sender sends.
    pub(crate) fn held(spare: &Spare) -> (mpsc::Sender<()>, JoinHandle<()>) {
        let (release, released) = mpsc::channel();
        let fill = spare
            .fill_with(move || {
                released.recv().map_err(|error| error.to_string())?;
                SigningKey::generate()
            })
            .expect("an empty spare starts a fill");
        (release, fill)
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

        assert!(spare.fill().is_none());
    }

    #[test]
    fn a_fill_that_is_generating_gives_no_key_and_starts_no_second_fill() {
        let spare = Spare::default();
        let (release, first) = held(&spare);

        assert!(spare.take().is_none());
        assert!(spare.fill().is_none());

        release.send(()).expect("the fill waits for the release");
        first.join().expect("the fill finishes");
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
        let refill = spare.fill().expect("a taken key lets the next fill start");

        refill.join().expect("the fill finishes");
        let second = spare.take().expect("a new spare key");
        assert_ne!(first.jwk()["kid"], second.jwk()["kid"]);
    }

    #[test]
    fn a_key_taken_while_its_fill_thread_still_runs_starts_the_next_fill() {
        let spare = Spare::default();
        let first = spare.fill().expect("an empty spare starts a fill");

        // Take the key as soon as the thread publishes it, without waiting for the thread.
        let key = loop {
            if let Some(key) = spare.take() {
                break Some(key);
            }
            if first.is_finished() {
                break spare.take();
            }
            thread::yield_now();
        };
        let refill = spare.fill();

        assert!(key.is_some(), "the fill published no key");
        assert!(refill.is_some(), "the taken key started no fill");
        first.join().expect("the fill finishes");
        refill
            .expect("the next fill")
            .join()
            .expect("the fill finishes");
    }

    #[test]
    fn a_fill_that_generates_no_key_leaves_the_slot_empty() {
        let spare = Spare::default();

        spare
            .fill_with(|| Err("no key"))
            .expect("an empty spare starts a fill")
            .join()
            .expect("the fill finishes");

        assert!(spare.is_empty());
        assert!(spare.take().is_none());
        assert!(spare.fill().is_some());
    }
}
