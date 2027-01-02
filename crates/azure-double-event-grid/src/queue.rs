//! The queue of one event subscription: the events that wait for a receiver, and their locks.
//!
//! [Delivery and retry](https://learn.microsoft.com/azure/event-grid/namespace-delivery-retry) says
//! that Event Grid checks an event's time to live and delivery count at its next delivery attempt,
//! so a receive drops what is spent. Deadlines are on the service clock, which a test can move.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, SystemTime};

use azure_double_ambient::Progress;
use azure_double_provider::secret;
use azure_double_provider::serde_json::Value;
use azure_double_state::{Precondition, Store};

use crate::accepted::sequence;

/// A time on the service clock, and the clock's version when the wait for it began.
#[derive(Clone, Copy, Debug)]
struct Deadline {
    at: SystemTime,
    since: u64,
}

impl Deadline {
    fn after(wait: Duration, now: &Progress) -> Self {
        Self {
            at: now.now() + wait,
            since: now.version(),
        }
    }

    fn reached(self, now: &Progress) -> bool {
        now.reached(self.at, self.since)
    }
}

/// Who may receive an event.
#[derive(Clone, Debug)]
enum State {
    /// The next receiver.
    Available,
    /// Nobody until the deadline, unless the holder of the token settles the event.
    Locked { token: String, until: Deadline },
    /// Nobody until the deadline.
    Delayed { until: Deadline },
}

#[derive(Clone, Debug)]
struct Held {
    event: Arc<Value>,
    deliveries: u64,
    expires: Deadline,
    state: State,
}

/// An event that a receiver holds the lock of.
#[derive(Debug)]
pub(crate) struct Delivered {
    pub(crate) event: Arc<Value>,
    pub(crate) token: String,
    pub(crate) deliveries: u64,
}

/// What a receiver does with an event it holds the lock of.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Settle {
    /// Removes the event, because the receiver handled it or never will.
    Remove,
    /// Lets the event be received again after a delay.
    Release(Duration),
}

/// The events of one subscription, in the order the topic accepted them.
#[derive(Debug, Default)]
pub(crate) struct Queue {
    events: Store<Held>,
    next: AtomicU64,
}

impl Queue {
    /// Adds `event`, which a receive drops once `lifetime` has passed.
    pub(crate) fn add(&self, event: Arc<Value>, lifetime: Duration, now: &Progress) {
        let held = Held {
            event,
            deliveries: 0,
            expires: Deadline::after(lifetime, now),
            state: State::Available,
        };
        let _ = self
            .events
            .put(&sequence(&self.next), held, Precondition::None);
    }

    /// Locks up to `count` available events for `lock`, and drops the available events that
    /// expired or were delivered `most` times.
    pub(crate) fn receive(
        &self,
        count: usize,
        lock: Duration,
        most: u64,
        now: &Progress,
    ) -> Result<Vec<Delivered>, String> {
        let secret = secret::opaque()?;
        let mut delivered = Vec::new();
        for (key, entry) in self.events.snapshot().iter() {
            if delivered.len() == count {
                break;
            }
            let held = &*entry.value;
            let available = match &held.state {
                State::Available => true,
                State::Locked { until, .. } | State::Delayed { until } => until.reached(now),
            };
            if !available {
                continue;
            }
            let unchanged = Precondition::Matches(entry.version);
            if held.deliveries >= most || held.expires.reached(now) {
                let _ = self.events.delete(key, unchanged);
                continue;
            }
            let token = format!("{key}-{secret}");
            let locked = Held {
                deliveries: held.deliveries + 1,
                state: State::Locked {
                    token: token.clone(),
                    until: Deadline::after(lock, now),
                },
                ..held.clone()
            };
            let deliveries = locked.deliveries;
            // Another receiver that changed the entry first has the event.
            if self.events.put(key, locked, unchanged).is_ok() {
                delivered.push(Delivered {
                    event: Arc::clone(&held.event),
                    token,
                    deliveries,
                });
            }
        }
        Ok(delivered)
    }

    /// Settles the event of each token that holds a lock, and returns the tokens that did and the
    /// tokens that didn't.
    pub(crate) fn settle<'t>(
        &self,
        tokens: &[&'t str],
        settle: Settle,
        now: &Progress,
    ) -> (Vec<&'t str>, Vec<&'t str>) {
        let mut seen = HashSet::new();
        tokens
            .iter()
            .filter(|token| seen.insert(**token))
            .partition(|token| self.settle_one(token, settle, now))
    }

    fn settle_one(&self, token: &str, settle: Settle, now: &Progress) -> bool {
        let key = token.split_once('-').map_or(token, |(key, _)| key);
        let Some(entry) = self.events.get(key) else {
            return false;
        };
        match &entry.value.state {
            State::Locked { token: held, until } if held == token && !until.reached(now) => {}
            _ => return false,
        }
        let unchanged = Precondition::Matches(entry.version);
        // A change since the read means that another request settled the event under this lock.
        match settle {
            Settle::Remove => self.events.delete(key, unchanged).is_ok(),
            Settle::Release(delay) => {
                let state = if delay.is_zero() {
                    State::Available
                } else {
                    State::Delayed {
                        until: Deadline::after(delay, now),
                    }
                };
                let released = Held {
                    state,
                    ..Held::clone(&entry.value)
                };
                self.events.put(key, released, unchanged).is_ok()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use azure_double_ambient::ServiceClock;
    use azure_double_provider::serde_json::json;

    use super::{Queue, Settle};

    const LOCK: Duration = Duration::from_mins(1);
    const DAY: Duration = Duration::from_hours(24);

    fn queue(clock: &ServiceClock) -> Queue {
        let queue = Queue::default();
        queue.add(Arc::new(json!({"id": "1"})), DAY, &clock.progress());
        queue
    }

    fn advance(clock: &ServiceClock, by: Duration) {
        clock.set(clock.now() + by, None).expect("the clock moves");
    }

    /// The deliveries and tokens that one receive gives.
    fn receive(queue: &Queue, clock: &ServiceClock, most: u64) -> Vec<(u64, String)> {
        queue
            .receive(10, LOCK, most, &clock.progress())
            .expect("a random secret")
            .into_iter()
            .map(|event| (event.deliveries, event.token))
            .collect()
    }

    fn settles(queue: &Queue, clock: &ServiceClock, token: &str, settle: Settle) -> bool {
        let (done, failed) = queue.settle(&[token, token], settle, &clock.progress());
        assert_eq!(done.len() + failed.len(), 1, "one answer for each token");
        done == [token]
    }

    #[test]
    fn a_lock_that_ends_gives_the_event_to_the_next_receiver() {
        let clock = ServiceClock::new();
        let queue = queue(&clock);
        let first = receive(&queue, &clock, 10);
        assert_eq!(first[0].0, 1);
        assert_eq!(receive(&queue, &clock, 10), []);
        advance(&clock, LOCK);
        assert!(!settles(&queue, &clock, &first[0].1, Settle::Remove));
        let second = receive(&queue, &clock, 10);
        assert_eq!(second[0].0, 2);
        assert!(!settles(&queue, &clock, &first[0].1, Settle::Remove));
        assert!(settles(&queue, &clock, &second[0].1, Settle::Remove));
        assert!(!settles(&queue, &clock, &second[0].1, Settle::Remove));
        advance(&clock, LOCK);
        assert_eq!(receive(&queue, &clock, 10), []);
    }

    #[test]
    fn a_release_gives_the_event_back_after_its_delay() {
        let clock = ServiceClock::new();
        let queue = queue(&clock);
        let first = receive(&queue, &clock, 10);
        let now = Settle::Release(Duration::ZERO);
        assert!(settles(&queue, &clock, &first[0].1, now));
        let second = receive(&queue, &clock, 10);
        assert_eq!(second[0].0, 2);
        let later = Settle::Release(Duration::from_secs(10));
        assert!(settles(&queue, &clock, &second[0].1, later));
        assert_eq!(receive(&queue, &clock, 10), []);
        advance(&clock, Duration::from_secs(10));
        assert_eq!(receive(&queue, &clock, 10)[0].0, 3);
    }

    #[test]
    fn an_event_is_dropped_after_its_last_delivery() {
        let clock = ServiceClock::new();
        let queue = queue(&clock);
        for delivery in 1..=2 {
            assert_eq!(receive(&queue, &clock, 2)[0].0, delivery);
            advance(&clock, LOCK);
        }
        assert_eq!(receive(&queue, &clock, 2), []);
        assert_eq!(queue.events.snapshot().len(), 0);
    }

    #[test]
    fn an_event_is_dropped_after_its_lifetime() {
        let clock = ServiceClock::new();
        let queue = queue(&clock);
        advance(&clock, DAY);
        assert_eq!(receive(&queue, &clock, 10), []);
        assert_eq!(queue.events.snapshot().len(), 0);
    }

    #[test]
    fn a_receive_takes_the_oldest_events_up_to_its_count() {
        let clock = ServiceClock::new();
        let queue = queue(&clock);
        queue.add(Arc::new(json!({"id": "2"})), DAY, &clock.progress());
        for id in ["1", "2"] {
            let taken = queue
                .receive(1, LOCK, 10, &clock.progress())
                .expect("a random secret");
            assert_eq!(taken.len(), 1);
            assert_eq!(taken[0].event["id"], id);
        }
    }
}
