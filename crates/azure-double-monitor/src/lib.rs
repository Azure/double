//! A mock Azure Monitor that shows every request that enters Azure Double.
//!
//! [`Monitor`] is a [`Provider`] that serves no routes and keeps no requests of its own. It reads
//! the requests that a [`Capture`] holds, which is the server's request recorder, and shows them
//! as a request view and as an Activity Log. A person reads them to review the side effects of a
//! test that can't be hermetic: which requests arrived, on which listener, and how each ended.
//!
//! The monitor shows no header, no credential, no query string, and no body, because an
//! [`Entry`] has no place for any of them.

use std::fmt;
use std::sync::Arc;

use azure_double_provider::http::StatusCode;
use azure_double_provider::{
    Bytes, Call, Manage, ManagementError, Operation, Provider, Reply, Response, Route,
};

mod activity_log;
mod declaration;
mod entry;
mod filter;
mod instant;
mod manage;

pub use activity_log::{ActivityFilter, ActivityListing};
pub use declaration::{CAPTURE, declaration};
pub use entry::{ANSWERED_BY_LIMIT, Entry, METHOD_LIMIT, Outcome, PATH_LIMIT};
pub use filter::{DEFAULT_PAGE_SIZE, Filter, Listing, Page, StatusClass};

/// The requests the server's recorder still holds.
///
/// The monitor reads a capture and never writes to one, so the recorder is the only place a
/// request is kept.
pub trait Capture: Send + Sync + fmt::Debug {
    /// The requests the recorder holds, oldest first, with the sequences it numbered them with,
    /// which start at 1 and never repeat. The recorder drops older requests to keep its size, so
    /// the sequences it returns can skip numbers.
    fn entries(&self) -> Vec<Entry>;
}

/// The mock Azure Monitor: the request view and the Activity Log over a [`Capture`].
#[derive(Debug)]
pub struct Monitor {
    capture: Arc<dyn Capture>,
}

impl Monitor {
    /// A monitor that shows the requests `capture` holds.
    #[must_use]
    pub fn new(capture: Arc<dyn Capture>) -> Self {
        Self { capture }
    }

    /// The captured requests, oldest first.
    fn entries(&self) -> Vec<Entry> {
        let mut entries = self.capture.entries();
        entries.sort_by_key(Entry::sequence);
        entries
    }

    /// One page of the captured requests that match `filter`, oldest first.
    #[must_use]
    pub fn list(&self, filter: &Filter, page: Page) -> Listing {
        let limit = page.limit.max(1);
        let mut entries: Vec<Entry> = self
            .entries()
            .into_iter()
            .filter(|entry| entry.sequence() > page.after && filter.matches(entry))
            .take(limit.saturating_add(1))
            .collect();
        let more = entries.len() > limit;
        entries.truncate(limit);
        let next = more.then(|| entries.last().map(Entry::sequence)).flatten();
        Listing { entries, next }
    }

    /// The captured request with this sequence, or `None` when no request has had it yet or the
    /// recorder has dropped it.
    #[must_use]
    pub fn get(&self, sequence: u64) -> Option<Entry> {
        self.entries()
            .into_iter()
            .find(|entry| entry.sequence() == sequence)
    }

    /// One page of the Activity Log: an event for each Resource Manager write that ended in a
    /// status, oldest first.
    #[must_use]
    pub fn activity_log(&self, filter: &ActivityFilter, page: Page) -> ActivityListing {
        activity_log::list(self.entries(), filter, page)
    }
}

impl Provider for Monitor {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// The monitor declares no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        manage::operations()
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        self.run(call)
    }
}
