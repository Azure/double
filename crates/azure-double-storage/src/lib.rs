//! The Azure Storage provider for Azure Double.
//!
//! The crate declares the `storage` service on [`Host::Blob`] and [`Host::Queue`] and implements
//! no storage operations. The service serves no routes, so the Blob Storage listener, which
//! `azure-double start` runs with `--blob-port` or `--blob-origin`, and the Queue Storage listener,
//! which it runs with `--queue-port` or `--queue-origin`, answer `501` to every request.

use azure_double_provider::Host;
use azure_double_provider::registry::{Built, Declaration};

/// Declares the Storage service on the Blob Storage and Queue Storage listeners, with no routes.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "storage",
        "Declares the opt-in Blob Storage and Queue Storage listeners and implements no storage operations.",
        |_| Ok(Built::new()),
    )
    .hosts(&[Host::Blob, Host::Queue])
}
