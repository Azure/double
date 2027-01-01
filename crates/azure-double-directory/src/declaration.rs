//! How the directory registers itself: it builds the one tenant store of an instance, serves the
//! tenant management operations over it, and offers the store to every service that reads it.

use std::sync::Arc;

use azure_double_provider::registry::{Built, CLOCK, Declaration, Handle, RANDOMNESS};

use crate::{Directory, Management};

/// The instance's one tenant store. The sign-in authority, Microsoft Graph, and Key Vault read
/// it, so they all see the same tenants.
pub const DIRECTORY: Handle<Arc<Directory>> = Handle::new("directory.store");

/// The directory's declaration: the service `directory`, which offers [`DIRECTORY`] and serves the
/// tenant management operations under `/tenants`.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "directory",
        "The tenant store, and the tenant management operations.",
        |handles| {
            let randomness = handles.require(&RANDOMNESS)?.stream("directory");
            let directory = Arc::new(Directory::new().with_randomness(&randomness));
            let clock = handles.require(&CLOCK)?;
            Ok(Built::new()
                .provider(Box::new(Management::with_clock(
                    Arc::clone(&directory),
                    clock,
                )))
                .offer(&DIRECTORY, directory))
        },
    )
    .needs(&CLOCK)
    .needs(&RANDOMNESS)
    .offers(&DIRECTORY)
    .management(&["tenants"])
}
