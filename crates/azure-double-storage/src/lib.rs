//! The Azure Storage provider for Azure Double.
//!
//! The crate declares the `storage` service on [`Host::Blob`], the first Azure Storage service it
//! covers. The service serves no routes, so the Blob Storage listener, which `azure-double start`
//! runs with `--blob-port` or `--blob-origin`, answers `501` to every request.

use azure_double_provider::Host;
use azure_double_provider::registry::{Built, Declaration};

/// Declares the Storage service on the Blob Storage listener, with no routes.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "storage",
        "The Azure Storage emulator, starting with Blob Storage.",
        |_| Ok(Built::new()),
    )
    .hosts(&[Host::Blob])
}
