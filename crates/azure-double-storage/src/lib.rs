//! The Azure Storage provider for Azure Double.
//!
//! The crate declares the `storage` service on [`Host::Blob`], [`Host::Queue`] and
//! [`Host::ResourceManager`]. Resource Manager creates storage accounts and lists their keys, and
//! the Queue Storage listener serves path-style requests with Shared Key authentication for those
//! accounts. The Blob Storage listener serves no routes, so it answers `501` to every request.

use azure_double_provider::Access;
use azure_double_provider::registry::{Built, CLOCK, Declaration};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{Call, Host, Provider, Response, Route};

mod accounts;
mod queue;
mod wire;

/// Declares the Storage listeners and the storage account operations on Resource Manager.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "storage",
        "Serves Queue Storage for storage accounts created through Resource Manager and declares the opt-in Blob Storage listener with no operations.",
        |handles| {
            let clock = handles
                .get(&CLOCK)
                .ok_or("Queue Storage needs the service clock.")?;
            let accounts = accounts::Accounts::new(handles.require(&RESOURCES)?);
            Ok(Built::new().provider(Box::new(Storage {
                queues: queue::Queues::new(clock, accounts.clone()),
                accounts,
            })))
        },
    )
    .hosts(&[Host::Blob, Host::Queue, Host::ResourceManager])
    .needs(&CLOCK)
    .needs(&RESOURCES)
}

struct Storage {
    accounts: accounts::Accounts,
    queues: queue::Queues,
}

impl Provider for Storage {
    fn routes(&self) -> Vec<Route> {
        let mut routes = queue::routes();
        routes.extend(accounts::routes());
        routes
    }

    fn access(&self, route: &str) -> Option<Access> {
        accounts::access(route)
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if accounts::access(call.route).is_some() {
            self.accounts.handle(call)
        } else {
            self.queues.handle(call)
        }
    }
}
