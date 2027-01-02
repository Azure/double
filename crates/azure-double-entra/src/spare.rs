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
//! Dropping the spare waits until the latest fill's thread has drawn its first random bytes, and
//! not for its key, which can take seconds on a busy machine. The thread is then left to finish
//! on its own, or to end with the process. No request waits for a thread.
//!
//! # Why a thread may outlive the spare, and the process's exit handlers
//!
//! At exit, aws-lc runs two destructors (`crypto/fipsmodule/rand`):
//!
//! - `tree_jitter_free_global_drbg` frees the global seed DRBG. A thread that draws its *first*
//!   random bytes after that finds no DRBG while it sets up its own, and aborts the process.
//!   This is why drop waits for the first draw.
//! - `rand_thread_local_state_clear_all` write-locks every thread's DRBG state and never
//!   releases it, so a thread that draws again after that blocks, and ends when the process
//!   exits.
//!
//! A thread that has drawn once owns both of its DRBGs, which neither destructor frees. It
//! reaches the global DRBG again only after its own seed DRBG has served 2^20 reseeds
//! (`TREE_JITTER_THREAD_DRBG_MAX_GENERATE`), or if the machine is forked or resumed from a
//! snapshot under it. One key generation reseeds at most once for each time it draws, which is
//! thousands of times, not a million. Every fill draws before it does anything else, and the
//! next fill starts only after this one publishes, so only the latest can be yet to draw.

use std::sync::{Arc, mpsc};
use std::thread;

use azure_double_state::{Precondition, Store};

use crate::signing::SigningKey;

/// The slot's one key name, and the latest fill's.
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
    /// A rendezvous channel to the latest fill's thread. The thread drops the receiver, without
    /// receiving, once it has drawn its first random bytes, so a send returns only then.
    latest: Store<mpsc::SyncSender<()>>,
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
        self.fill_after(draw_randomness, generate)
    }

    /// Starts a background thread that calls `draw` and then, if it drew, `generate`.
    fn fill_after<E>(
        &self,
        draw: impl FnOnce() -> bool + Send + 'static,
        generate: impl FnOnce() -> Result<SigningKey, E> + Send + 'static,
    ) -> bool {
        // Only an empty slot accepts the entry, so at most one fill passes until its thread
        // settles.
        if self
            .slot
            .put(SLOT, Slot::Generating, Precondition::Absent)
            .is_err()
        {
            return false;
        }
        let slot = Arc::clone(&self.slot);
        let (latest, drawn) = mpsc::sync_channel(0);
        // Kept before the thread can publish, so no later fill can run ahead of this write.
        self.latest
            .put(SLOT, latest, Precondition::None)
            .expect("an unconditional write succeeds");
        let started = thread::Builder::new()
            .name("signing-key".to_owned())
            .spawn(move || {
                let ready = draw();
                drop(drawn);
                let key = if ready { generate().ok() } else { None };
                settle(&slot, key);
            });
        // A thread that didn't start dropped its receiver with its closure.
        if started.is_err() {
            settle(&self.slot, None);
        }
        started.is_ok()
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

impl Drop for Spare {
    /// Waits until no fill thread has its first random bytes still to draw, as the module
    /// documentation explains.
    fn drop(&mut self) {
        if let Some(latest) = self.latest.get(SLOT) {
            #[cfg(test)]
            tests::waiting();
            // The send fails, which is expected, once the thread drops its receiver.
            let _ = latest.value.send(());
        }
    }
}

/// Makes aws-lc set up the calling thread's random generator, and returns whether it did.
fn draw_randomness() -> bool {
    aws_lc_rs::rand::fill(&mut [0]).is_ok()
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
    use std::cell::RefCell;
    use std::sync::mpsc::Sender;
    use std::time::Duration;

    use super::*;

    /// How long a test waits for the next event before it fails. Only a broken spare makes a test
    /// wait this long, and the order of events never depends on it.
    const HANG: Duration = Duration::from_secs(30);

    /// What a test observes, in the order it happens.
    #[derive(Debug, PartialEq, Eq)]
    enum Event {
        /// The fill thread drew its first random bytes.
        Drew,
        /// The spare's cleanup is about to wait for a fill thread.
        Waiting,
        /// Dropping the spare returned.
        Dropped,
    }

    thread_local! {
        /// Where cleanup on this thread reports [`Event::Waiting`], if a test listens.
        static WAITING: RefCell<Option<Sender<Event>>> = const { RefCell::new(None) };
    }

    /// Reports that cleanup on this thread is about to wait for a fill thread.
    pub(super) fn waiting() {
        WAITING.with(|waiting| {
            if let Some(events) = &*waiting.borrow() {
                let _ = events.send(Event::Waiting);
            }
        });
    }

    /// Drops `spare` on a thread of its own, which reports on `events`.
    fn drop_on_thread(spare: Spare, events: &Sender<Event>) -> thread::JoinHandle<()> {
        let events = events.clone();
        thread::spawn(move || {
            WAITING.with(|waiting| *waiting.borrow_mut() = Some(events.clone()));
            drop(spare);
            let _ = events.send(Event::Dropped);
        })
    }

    #[test]
    fn dropping_the_spare_does_not_wait_for_a_key_that_is_still_being_generated() {
        let spare = Spare::default();
        let release = held(&spare);
        let (events, observed) = mpsc::channel();

        let dropper = drop_on_thread(spare, &events);
        let reported: Vec<_> = (0..2).map(|_| observed.recv_timeout(HANG)).collect();
        // Released before the check, so a drop that waits for the key fails instead of hanging.
        let _ = release.send(());

        assert_eq!(reported, [Ok(Event::Waiting), Ok(Event::Dropped)]);
        dropper.join().expect("dropping the spare finishes");
    }

    #[test]
    fn dropping_the_spare_returns_only_after_its_fill_thread_drew_randomness() {
        let spare = Spare::default();
        let (events, observed) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let drew = events.clone();
        let started = spare.fill_after(
            move || {
                let _ = released.recv();
                let ready = draw_randomness();
                let _ = drew.send(Event::Drew);
                ready
            },
            || Err("no key"),
        );
        assert!(started, "an empty spare starts a fill");

        let dropper = drop_on_thread(spare, &events);
        assert_eq!(observed.recv_timeout(HANG), Ok(Event::Waiting));
        assert_eq!(
            observed.recv_timeout(Duration::from_millis(200)),
            Err(mpsc::RecvTimeoutError::Timeout),
            "dropping the spare returned before the fill thread drew"
        );
        release.send(()).expect("the fill waits for the release");

        assert_eq!(observed.recv_timeout(HANG), Ok(Event::Drew));
        assert_eq!(observed.recv_timeout(HANG), Ok(Event::Dropped));
        dropper.join().expect("dropping the spare finishes");
    }

    fn filled() -> Spare {
        let mut spare = Spare::default();
        fill(&mut spare);
        spare
    }

    /// Fills an empty spare and waits for the fill to finish.
    pub(crate) fn fill(spare: &mut Spare) {
        assert!(spare.fill(), "an empty spare starts a fill");
        finish(spare);
    }

    /// Waits until no thread generates a key.
    pub(crate) fn finish(spare: &mut Spare) {
        let pause = Duration::from_millis(10);
        for _ in 0..HANG.as_millis() / pause.as_millis() {
            if spare
                .slot
                .get(SLOT)
                .is_none_or(|entry| !matches!(*entry.value, Slot::Generating))
            {
                return;
            }
            thread::sleep(pause);
        }
        panic!("the fill did not finish within {HANG:?}");
    }

    /// Starts a fill that generates its key only after the returned sender sends.
    pub(crate) fn held(spare: &Spare) -> Sender<()> {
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
        let mut spare = Spare::default();
        let release = held(&spare);

        assert!(spare.take().is_none());
        assert!(!spare.fill());

        release.send(()).expect("the fill waits for the release");
        finish(&mut spare);
        assert!(spare.take().is_some());
    }

    #[test]
    fn publishing_the_key_leaves_nothing_that_stops_the_next_fill() {
        let mut spare = Spare::default();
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

        finish(&mut spare);
        let second = spare.take().expect("a new spare key");
        assert_ne!(first.jwk()["kid"], second.jwk()["kid"]);
    }

    #[test]
    fn a_fill_that_generates_no_key_leaves_the_slot_empty() {
        let mut spare = Spare::default();

        assert!(
            spare.fill_with(|| Err("no key")),
            "an empty spare starts a fill"
        );
        finish(&mut spare);

        assert!(spare.is_empty());
        assert!(spare.take().is_none());
        assert!(spare.fill());
    }
}
