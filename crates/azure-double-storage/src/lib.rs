//! The Azure Storage provider for Azure Double.
//!
//! The crate declares the `storage` service on [`Host::Blob`], [`Host::Queue`] and
//! [`Host::ResourceManager`]. Resource Manager creates storage accounts and lists their keys, and
//! the Blob Storage and Queue Storage listeners serve path-style requests with Shared Key
//! authentication for those accounts.

use azure_double_provider::Access;
use azure_double_provider::registry::{Built, CLOCK, Declaration, Endpoint};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{Call, Host, Provider, Response, Route};

use std::sync::atomic::{AtomicU64, Ordering};

use azure_double_ambient::Randomness;
use azure_double_provider::http::HeaderValue;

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
                request_seed: Randomness::new().seed(),
                requests: AtomicU64::new(0),
            })))
        },
    )
    .hosts(&[Host::ResourceManager])
    .endpoints(&[
        Endpoint {
            host: Host::Blob,
            label: "Azure Blob Storage",
            listener: "Blob Storage",
            port_option: "--blob-port",
            origin_option: "--blob-origin",
        },
        Endpoint {
            host: Host::Queue,
            label: "Azure Queue Storage",
            listener: "Queue Storage",
            port_option: "--queue-port",
            origin_option: "--queue-origin",
        },
    ])
    .needs(&CLOCK)
    .needs(&RESOURCES)
}

struct Storage {
    accounts: accounts::Accounts,
    blobs: blob::Blobs,
    queues: queue::Queues,
    request_seed: u64,
    requests: AtomicU64,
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
            return self.accounts.handle(call);
        }
        let (mut response, versions): (_, &[&str]) =
            if call.route.starts_with("blob") || call.route.starts_with("container") {
                (self.blobs.handle(call), &[blob::API_VERSION])
            } else {
                (self.queues.handle(call), &queue::API_VERSIONS)
            };
        self.identify(call, versions, &mut response);
        response
    }
}

impl Storage {
    /// Gives a data plane response its own `x-ms-request-id`, and returns the caller's
    /// `x-ms-client-request-id` if it has at most 1,024 visible ASCII characters, as
    /// [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#response)
    /// documents. It also returns an accepted `x-ms-version`, the version that the response
    /// headers of [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#response)
    /// and [Put Message](https://learn.microsoft.com/en-us/rest/api/storageservices/put-message#response)
    /// give as the one that ran the request.
    fn identify(&self, call: &Call<'_>, versions: &[&str], response: &mut Response) {
        let position = self.requests.fetch_add(1, Ordering::Relaxed);
        let id = Randomness::guid_at(self.request_seed, position).to_string();
        wire::set_header(response, "x-ms-request-id", &id);
        let version = wire::header(call.request.headers(), "x-ms-version");
        if versions.contains(&version) {
            wire::set_header(response, "x-ms-version", version);
        }
        if let Some(value) = call.request.headers().get("x-ms-client-request-id") {
            let bytes = value.as_bytes();
            if bytes.len() <= 1024 && bytes.iter().all(u8::is_ascii_graphic) {
                response
                    .headers_mut()
                    .insert("x-ms-client-request-id", HeaderValue::clone(value));
            }
        }
    }
}
