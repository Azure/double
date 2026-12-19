//! One request, as the monitor shows it.

use std::time::{Duration, SystemTime};

use azure_double_provider::Host;
use azure_double_provider::http::StatusCode;

use crate::instant::floor_to_tick;

/// The longest path an entry keeps, in bytes. A longer path is cut at a character boundary.
pub const PATH_LIMIT: usize = 2048;

/// The longest method an entry keeps, in bytes. HTTP lets a client invent a method, so a longer
/// one is kept as `OTHER`.
pub const METHOD_LIMIT: usize = 32;

/// The longest answerer an entry keeps, in bytes. A longer one is cut at a character boundary.
pub const ANSWERED_BY_LIMIT: usize = 128;

/// How a request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Azure Double produced this status. The client may not have received it.
    Status(StatusCode),
    /// The connection ended before Azure Double produced a status.
    Aborted,
}

impl Outcome {
    /// The status Azure Double produced, or `None` for [`Outcome::Aborted`].
    #[must_use]
    pub fn status(self) -> Option<StatusCode> {
        match self {
            Self::Status(status) => Some(status),
            Self::Aborted => None,
        }
    }
}

/// One request: when it ended, where it arrived, what it asked for, and how it ended.
///
/// An entry holds nothing else. It never holds a header, a credential, a query string, or a body,
/// and its correlation ID is a 128-bit number, so no other text from a request or a response
/// reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    sequence: u64,
    at: SystemTime,
    host: Host,
    method: String,
    path: String,
    outcome: Outcome,
    correlation_id: Option<u128>,
    answered_by: Option<String>,
    took: Option<Duration>,
}

impl Entry {
    /// Entry number `sequence`: a request that arrived on `host` and ended at the service time
    /// `at` as `outcome` says, within the entry's size limits.
    #[must_use]
    pub fn new(
        sequence: u64,
        at: SystemTime,
        host: Host,
        method: &str,
        path: &str,
        outcome: Outcome,
    ) -> Self {
        Self {
            sequence,
            at: floor_to_tick(at),
            host,
            method: if method.len() > METHOD_LIMIT {
                "OTHER".to_owned()
            } else {
                method.to_owned()
            },
            path: bounded(without_query(path), PATH_LIMIT).to_owned(),
            outcome,
            correlation_id: None,
            answered_by: None,
            took: None,
        }
    }

    /// This entry, with what answered the request and how long the answer took.
    #[must_use]
    pub fn answered(mut self, by: &str, took: Duration) -> Self {
        self.answered_by = Some(bounded(by, ANSWERED_BY_LIMIT).to_owned());
        self.took = Some(took);
        self
    }

    /// This entry, with the correlation ID its response carried.
    #[must_use]
    pub fn correlated(mut self, id: u128) -> Self {
        self.correlation_id = Some(id);
        self
    }

    /// The entry's place in the order requests ended, from 1. It never repeats during a run, so it
    /// names the request even after the recorder drops older entries.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The service time when the request ended, to a tick of 100 nanoseconds.
    #[must_use]
    pub fn at(&self) -> SystemTime {
        self.at
    }

    /// The listener that accepted the request.
    #[must_use]
    pub fn host(&self) -> Host {
        self.host
    }

    /// The request's method.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// The request's path, without a query string.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// How the request ended.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        self.outcome
    }

    /// The status Azure Double produced, or `None` when the connection ended before there was one.
    #[must_use]
    pub fn status(&self) -> Option<StatusCode> {
        self.outcome.status()
    }

    /// The correlation ID the response carried, as a lowercase GUID, when it carried one.
    #[must_use]
    pub fn correlation_id(&self) -> Option<String> {
        self.correlation_id.map(guid)
    }

    /// What answered the request, such as `route:graph-users` or `unrouted`. `None` for an aborted
    /// request, which nothing answered.
    #[must_use]
    pub fn answered_by(&self) -> Option<&str> {
        self.answered_by.as_deref()
    }

    /// How long the answer took, on the host's monotonic clock. `None` for an aborted request.
    #[must_use]
    pub fn took(&self) -> Option<Duration> {
        self.took
    }
}

/// `id` as a lowercase GUID: 8, 4, 4, 4, and 12 hexadecimal digits.
fn guid(id: u128) -> String {
    let hex = format!("{id:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// `path` up to its first `?` or `#`. The server passes a path with no query, so this only keeps
/// a mistake in the caller from putting a query's values, which can hold credentials, in the log.
fn without_query(path: &str) -> &str {
    path.find(['?', '#']).map_or(path, |end| &path[..end])
}

/// The longest prefix of `text` that is at most `limit` bytes and ends on a character boundary.
fn bounded(text: &str, limit: usize) -> &str {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
