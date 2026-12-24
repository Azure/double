//! The Azure Storage provider for Azure Double.
//!
//! The crate declares the `storage` service on [`Host::Blob`] and [`Host::Queue`] and implements
//! no storage operations. The service serves no routes, so the Blob Storage listener, which
//! `azure-double start` runs with `--blob-port` or `--blob-origin`, and the Queue Storage listener,
//! which it runs with `--queue-port` or `--queue-origin`, answer `501` to every request.
//! The `azure-storage` command group runs the official Azurite emulator separately.

use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{Built, Declaration};
use azure_double_provider::{Bytes, Call, CommandGroup, Host, Provider, Response, Route};

mod azurite;

/// Declares the Storage listeners and the command group for the official emulator.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "storage",
        "Declares the opt-in Blob Storage and Queue Storage listeners, implements no storage operations, and runs the official Azurite emulator.",
        |_| Ok(Built::new().provider(Box::new(Storage))),
    )
    .hosts(&[Host::Blob, Host::Queue])
}

struct Storage;

impl Provider for Storage {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn command_group(&self) -> Option<CommandGroup> {
        Some(azurite::GROUP)
    }
}
