//! The Azure Storage provider for Azure Double.
//!
//! The crate declares the `storage` service on [`Host::Blob`], [`Host::Queue`] and
//! [`Host::ResourceManager`]. Resource Manager creates storage accounts and lists their keys, and
//! the Blob Storage and Queue Storage listeners serve path-style requests with Shared Key
//! authentication for those accounts.

use azure_double_provider::Access;
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{Call, Host, Provider, Response, Route};

mod accounts;
mod blob;
mod queue;
mod wire;

/// Declares the Storage listeners and the storage account operations on Resource Manager.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "storage",
        "Serves Blob Storage and Queue Storage for storage accounts created through Resource Manager.",
        |handles| {
            let clock = handles
                .get(&CLOCK)
                .ok_or("Azure Storage needs the service clock.")?;
            let accounts = accounts::Accounts::new(handles.require(&RESOURCES)?);
            Ok(Built::new().provider(Box::new(Storage {
                blobs: blob::Blobs::new(clock.clone(), accounts.clone()),
                queues: queue::Queues::new(clock, accounts.clone()),
                accounts,
            })))
        },
    )
    .listed("Azure Storage", Category::Storage)
    .hosts(&[Host::Blob, Host::Queue, Host::ResourceManager])
    .needs(&CLOCK)
    .needs(&RESOURCES)
}

struct Storage {
    accounts: accounts::Accounts,
    blobs: blob::Blobs,
    queues: queue::Queues,
}

impl Provider for Storage {
    fn routes(&self) -> Vec<Route> {
        let mut routes = queue::routes();
        routes.extend(blob::routes());
        routes.extend(accounts::routes());
        routes
    }

    fn access(&self, route: &str) -> Option<Access> {
        accounts::access(route)
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if accounts::access(call.route).is_some() {
            self.accounts.handle(call)
        } else if call.route.starts_with("blob") || call.route.starts_with("container") {
            self.blobs.handle(call)
        } else {
            self.queues.handle(call)
        }
    }
}
