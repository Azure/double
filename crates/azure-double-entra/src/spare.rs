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
        #[cfg(test)]
        tests::joining();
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
    use std::cell::RefCell;
    use std::sync::mpsc::{Receiver, Sender};
    use std::time::Duration;

    use super::*;

    /// How long a test waits for the next event before it fails. Only a broken spare makes a test
    /// wait this long, and the order of events never depends on it.
    const HANG: Duration = Duration::from_secs(30);

    /// What a test observes, in the order it happens.
    #[derive(Debug, PartialEq, Eq)]
    enum Event {
        /// The named fill thread published its key and is exiting.
        Exiting(&'static str),
        /// The named fill thread finished its last exit work.
        Exited(&'static str),
        /// A request took the key and started the next fill.
        Refilled,
        /// The spare's cleanup is about to join a fill thread.
        Joining,
        /// Dropping the spare returned.
        Dropped,
    }

    /// Exit work for a fill thread. It reports [`Event::Exiting`], waits for its release if it has
    /// one, and reports [`Event::Exited`] as the thread's last act.
    struct Exit {
        name: &'static str,
        events: Sender<Event>,
        release: Option<Receiver<()>>,
    }

    impl Drop for Exit {
        fn drop(&mut self) {
            let _ = self.events.send(Event::Exiting(self.name));
            if let Some(release) = &self.release {
                let _ = release.recv();
            }
            let _ = self.events.send(Event::Exited(self.name));
        }
    }

    thread_local! {
        /// Where cleanup on this thread reports [`Event::Joining`], if a test listens.
        static JOINING: RefCell<Option<Sender<Event>>> = const { RefCell::new(None) };
    }

    /// Reports that cleanup on this thread is about to join a fill thread.
    pub(super) fn joining() {
        JOINING.with(|joining| {
            if let Some(events) = &*joining.borrow() {
                let _ = events.send(Event::Joining);
            }
        });
    }

    thread_local! {
        /// A fill thread's exit work. It runs when the thread destroys its thread-locals, which
        /// is after the thread publishes its key and before a join of the thread returns.
        static EXIT: RefCell<Option<Exit>> = const { RefCell::new(None) };
    }

    /// Starts a fill whose thread runs `exit` as it exits.
    fn fill_then(spare: &Spare, exit: Exit) -> bool {
        spare.fill_with(move || {
            EXIT.with(|work| *work.borrow_mut() = Some(exit));
            SigningKey::generate()
        })
    }

    /// Does what a tenant's first request does to the spare: takes the key and starts the next
    /// fill, whose thread is named `next`. Returns whether it got a key and started the fill.
    fn request(spare: &Spare, events: &Sender<Event>, next: &'static str) -> (bool, bool) {
        let took = spare.take().is_some();
        let exit = Exit {
            name: next,
            events: events.clone(),
            release: None,
        };
        let refilled = fill_then(spare, exit);
        let _ = events.send(Event::Refilled);
        (took, refilled)
    }

    /// Starts a fill whose thread, after it publishes its key, stays alive until `release` sends.
    /// Returns once the key is published.
    fn publish_and_hold(
        spare: &Spare,
        events: &Sender<Event>,
        observed: &Receiver<Event>,
    ) -> Sender<()> {
        let (release, released) = mpsc::channel();
        let exit = Exit {
            name: "first",
            events: events.clone(),
            release: Some(released),
        };
        assert!(fill_then(spare, exit), "an empty spare starts a fill");
        assert_eq!(observed.recv_timeout(HANG), Ok(Event::Exiting("first")));
        assert!(spare.kid().is_some(), "the first thread published its key");
        release
    }

    /// Runs a request on its own thread while the first fill thread is held, and returns what the
    /// request reported and what it did. The first thread is released early only when the request
    /// doesn't report, so a request that waits for it fails the test instead of hanging it.
    fn request_while_held(
        spare: &Spare,
        events: &Sender<Event>,
        observed: &Receiver<Event>,
        release: &Sender<()>,
    ) -> (Result<Event, mpsc::RecvTimeoutError>, (bool, bool)) {
        thread::scope(|scope| {
            let request = scope.spawn(|| request(spare, events, "second"));
            let reported = observed.recv_timeout(HANG);
            if reported != Ok(Event::Refilled) {
                let _ = release.send(());
            }
            let done = request.join().expect("the request finishes");
            (reported, done)
        })
    }

    #[test]
    fn a_request_refills_while_the_thread_that_published_the_key_is_still_exiting() {
        let spare = Spare::default();
        let (events, observed) = mpsc::channel();
        let release = publish_and_hold(&spare, &events, &observed);

        let (reported, done) = request_while_held(&spare, &events, &observed, &release);

        assert_eq!(
            reported,
            Ok(Event::Refilled),
            "the request waited for the first fill thread to exit"
        );
        assert_eq!(done, (true, true), "the request took the key and refilled");
        release
            .send(())
            .expect("the first thread waits for the release");
        assert_eq!(observed.recv_timeout(HANG), Ok(Event::Exited("first")));
    }

    #[test]
    fn dropping_the_spare_returns_only_after_its_fill_threads_exit() {
        let spare = Spare::default();
        let (events, observed) = mpsc::channel();
        let release = publish_and_hold(&spare, &events, &observed);
        let (reported, done) = request_while_held(&spare, &events, &observed, &release);
        assert_eq!(
            reported,
            Ok(Event::Refilled),
            "the request waited for the first fill thread to exit"
        );
        assert_eq!(done, (true, true), "the request took the key and refilled");
        // Another request finds the next key still on the way. It gets no key, starts no fill,
        // and keeps nothing that dropping the spare waits for.
        assert!(spare.take().is_none());
        assert!(!spare.fill());

        // The drop reports when it is about to join, the first thread is released only after
        // that, and each step reports on one channel, so the channel holds the order in which
        // they happened. A drop that joins nothing never reports, and fails the test.
        let dropper = thread::spawn({
            let events = events.clone();
            move || {
                JOINING.with(|joining| *joining.borrow_mut() = Some(events.clone()));
                drop(spare);
                let _ = events.send(Event::Dropped);
            }
        });
        assert_eq!(
            observed.recv_timeout(HANG),
            Ok(Event::Joining),
            "dropping the spare joined no fill thread"
        );
        assert_eq!(
            observed.try_recv(),
            Err(mpsc::TryRecvError::Empty),
            "dropping the spare returned while a fill thread was held"
        );
        release
            .send(())
            .expect("the first thread waits for the release");
        let order: Vec<_> = (0..4).map(|_| observed.recv_timeout(HANG)).collect();

        assert_eq!(
            order,
            [
                Ok(Event::Exited("first")),
                Ok(Event::Exiting("second")),
                Ok(Event::Exited("second")),
                Ok(Event::Dropped),
            ],
            "dropping the spare returned before its fill threads exited"
        );
        dropper.join().expect("dropping the spare finishes");
    }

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
