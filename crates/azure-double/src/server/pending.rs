//! Holds a request's place in the request log until the server has a status for it.
//!
//! The server records a request when it has a status. A request whose future ends before that,
//! because the client closed its connection or a provider panicked, never reaches that record.
//! [`Pending`] lives as long as the request's future does and records the request as aborted when
//! the future drops with the request still unrecorded.

use std::sync::Arc;

use azure_double_provider::Host;
use hyper::Request;

use super::respond::Served;
use crate::requests::Arrival;

/// A request the server has seen and not yet recorded. Dropping it records the request as
/// aborted, unless [`Pending::finish`] took the request first, so a request is recorded once.
///
/// The drop does no more than [`Served::record_aborted`] does: it reads the service clock and
/// swaps one entry into a ring in memory. It takes no lock, writes no file, and calls nothing a
/// person provided, so dropping a request's future never delays or changes a response.
pub(super) struct Pending {
    served: Arc<Served>,
    arrival: Option<Arrival>,
}

impl Pending {
    /// Starts holding a place for `request`, which arrived on the listener for `host`.
    pub(super) fn begin<B>(served: &Arc<Served>, host: Host, request: &Request<B>) -> Self {
        Self {
            served: Arc::clone(served),
            arrival: Some(served.arrival(host, request)),
        }
    }

    /// Takes the request's arrival so the caller can record it, which leaves nothing for the drop
    /// to record. A second call returns `None`.
    pub(super) fn finish(&mut self) -> Option<Arrival> {
        self.arrival.take()
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(arrival) = self.arrival.take() {
            self.served.record_aborted(arrival);
        }
    }
}
