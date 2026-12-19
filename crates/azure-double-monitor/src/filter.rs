//! Which entries to list, and how many at a time.

use std::time::SystemTime;

use azure_double_provider::Host;
use azure_double_provider::http::Method;

use crate::entry::{Entry, Outcome};

/// The kind of ending a request had: the class of the status Azure Double produced, or that the
/// client left before there was one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusClass {
    /// A `1xx` status.
    Informational,
    /// A `2xx` status.
    Success,
    /// A `3xx` status.
    Redirection,
    /// A `4xx` status.
    ClientError,
    /// A `5xx` status.
    ServerError,
    /// The client left before Azure Double produced a status.
    Aborted,
}

impl StatusClass {
    /// Every class, in order.
    pub const ALL: [Self; 6] = [
        Self::Informational,
        Self::Success,
        Self::Redirection,
        Self::ClientError,
        Self::ServerError,
        Self::Aborted,
    ];

    /// The class's name: `1xx`, `2xx`, `3xx`, `4xx`, `5xx`, or `aborted`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Informational => "1xx",
            Self::Success => "2xx",
            Self::Redirection => "3xx",
            Self::ClientError => "4xx",
            Self::ServerError => "5xx",
            Self::Aborted => "aborted",
        }
    }

    /// The class that [`StatusClass::name`] names `name`, ignoring ASCII letter case, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|class| class.name().eq_ignore_ascii_case(name))
    }

    /// Whether `outcome` is in this class. A status outside 100 to 599 is in no class.
    #[must_use]
    pub fn contains(self, outcome: Outcome) -> bool {
        match outcome {
            Outcome::Aborted => self == Self::Aborted,
            Outcome::Status(status) => {
                let class = match status.as_u16() {
                    100..=199 => Self::Informational,
                    200..=299 => Self::Success,
                    300..=399 => Self::Redirection,
                    400..=499 => Self::ClientError,
                    500..=599 => Self::ServerError,
                    _ => return false,
                };
                self == class
            }
        }
    }
}

/// Which entries to keep. Each field that is set narrows the list; an entry must match every one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Only requests a listener accepted.
    pub listener: Option<Host>,
    /// Only requests that ended in this class.
    pub status_class: Option<StatusClass>,
    /// Only requests with this method.
    pub method: Option<Method>,
    /// Only requests whose path starts with this text, ignoring ASCII letter case, as Resource
    /// Manager compares the names in a path.
    pub path_prefix: Option<String>,
    /// Only requests that ended at or after this service time.
    pub since: Option<SystemTime>,
    /// Only requests that ended at or before this service time.
    pub until: Option<SystemTime>,
}

impl Filter {
    /// Whether `entry` matches every field that is set.
    #[must_use]
    pub fn matches(&self, entry: &Entry) -> bool {
        self.listener.is_none_or(|host| entry.host() == host)
            && self
                .status_class
                .is_none_or(|class| class.contains(entry.outcome()))
            && self
                .method
                .as_ref()
                .is_none_or(|method| entry.method() == method.as_str())
            && self.path_prefix.as_deref().is_none_or(|prefix| {
                entry
                    .path()
                    .as_bytes()
                    .get(..prefix.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
            })
            && self.since.is_none_or(|since| entry.at() >= since)
            && self.until.is_none_or(|until| entry.at() <= until)
    }
}

/// How many entries a page holds when a caller doesn't say.
pub const DEFAULT_PAGE_SIZE: usize = 1000;

/// One page of a listing: the entries after a cursor.
///
/// A page lists the oldest entries first. To read the next page, pass the previous
/// [`Listing::next`] as `after`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    /// List only entries with a sequence greater than this. Start with `0`.
    pub after: u64,
    /// The most entries to list. `0` is treated as `1`.
    pub limit: usize,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            after: 0,
            limit: DEFAULT_PAGE_SIZE,
        }
    }
}

/// One page of matching entries.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    /// The entries on this page, oldest first.
    pub entries: Vec<Entry>,
    /// The cursor for the next page, or `None` when no matching entry follows this page.
    pub next: Option<u64>,
}
