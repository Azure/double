//! A capture the tests fill directly, the way the server's request recorder fills the real one.
//!
//! [`Watched`] is a [`Monitor`] over a capture that holds every request it is told about. Its
//! sequences count from 1 in the order the requests are told, as the recorder numbers them.

use std::ops::Deref;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use arc_swap::ArcSwap;
use azure_double_monitor::{Capture, Entry, Monitor, Outcome};
use azure_double_provider::Host;
use azure_double_provider::http::Method;

/// A request that ended, as the server's recorder reports it.
#[derive(Debug, Clone, Copy)]
pub struct Exchange<'a> {
    pub host: Host,
    pub method: &'a Method,
    pub path: &'a str,
    pub outcome: Outcome,
    pub at: SystemTime,
    /// A GUID such as `9b2d6c52-0000-4000-8000-000000000042`.
    pub correlation_id: Option<&'a str>,
}

#[derive(Debug, Default)]
struct Kept {
    entries: ArcSwap<Vec<Entry>>,
}

impl Capture for Kept {
    fn capacity(&self) -> std::num::NonZeroUsize {
        std::num::NonZeroUsize::new(1000).expect("nonzero test capacity")
    }

    fn entries(&self) -> Vec<Entry> {
        Vec::clone(&self.entries.load())
    }
}

/// A monitor and the capture it reads.
#[derive(Debug)]
pub struct Watched {
    kept: Arc<Kept>,
    monitor: Monitor,
}

impl Watched {
    /// A monitor whose capture holds no request.
    pub fn new() -> Self {
        let kept = Arc::new(Kept::default());
        let capture: Arc<dyn Capture> = Arc::clone(&kept) as Arc<dyn Capture>;
        Self {
            kept,
            monitor: Monitor::new(capture),
        }
    }

    /// Adds `exchange` to the capture as the next request, answered by `by` in `took`.
    pub fn observe_answered(&self, exchange: &Exchange<'_>, by: &str, took: Duration) {
        self.add(exchange, Some((by, took)));
    }

    /// Adds `exchange` to the capture as the next request.
    pub fn observe(&self, exchange: &Exchange<'_>) {
        self.add(exchange, None);
    }

    /// Drops every request numbered below `sequence`, as the recorder drops its oldest.
    pub fn forget_before(&self, sequence: u64) {
        self.kept.entries.rcu(|current| {
            let mut next = Vec::clone(current);
            next.retain(|entry| entry.sequence() >= sequence);
            next
        });
    }

    fn add(&self, exchange: &Exchange<'_>, answer: Option<(&str, Duration)>) {
        let correlation = exchange.correlation_id.map(guid);
        self.kept.entries.rcu(|current| {
            // The recorder numbers from 1 and never reuses a number, even after dropping one.
            let sequence = current.last().map_or(1, |entry| entry.sequence() + 1);
            let mut entry = Entry::new(
                sequence,
                exchange.at,
                exchange.host,
                exchange.method.as_str(),
                exchange.path,
                exchange.outcome,
            );
            if let Some(id) = correlation {
                entry = entry.correlated(id);
            }
            if let Some((by, took)) = answer {
                entry = entry.answered(by, took);
            }
            let mut next = Vec::clone(current);
            next.push(entry);
            next
        });
    }
}

impl Deref for Watched {
    type Target = Monitor;

    fn deref(&self) -> &Monitor {
        &self.monitor
    }
}

/// `text`, which is 32 hexadecimal digits in groups of 8, 4, 4, 4, and 12, as a number.
fn guid(text: &str) -> u128 {
    let digits: String = text.chars().filter(|c| *c != '-').collect();
    u128::from_str_radix(&digits, 16).expect("a GUID in hexadecimal digits")
}
