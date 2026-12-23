//! How the directory registers itself: it builds the one tenant store of an instance, serves the
//! tenant management operations over it, and offers the store to every service that reads it.

use std::sync::Arc;

use azure_double_provider::registry::{Built, Category, Declaration, Handle};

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
        |_| {
            let directory = Arc::new(Directory::new());
            Ok(Built::new()
                .provider(Box::new(Management::new(Arc::clone(&directory))))
                .offer(&DIRECTORY, directory))
        },
    )
    .listed("Tenants", Category::Identity)
    .offers(&DIRECTORY)
    .management(&["tenants"])
}
