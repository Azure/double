//! The Azure Storage provider for Azure Double.
//!
//! The crate declares the `storage` service on [`Host::Blob`], [`Host::Queue`] and
//! [`Host::ResourceManager`]. Resource Manager creates, reads, updates and deletes accounts and
//! lists their keys. The Blob, Queue and Table Storage listeners serve path-style requests with
//! Shared Key authentication for those accounts.

use azure_double_provider::Access;
use azure_double_provider::portal_extension::{File, Page, PortalExtension};
use azure_double_provider::registry::{
    Built, CLOCK, Declaration, Endpoint, Protocol, SHOW_SECRETS,
};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{
    Call, Host, Manage, ManagementError, Operation, Provider, Reply, Response, Route,
};

use std::sync::atomic::{AtomicU64, Ordering};

use azure_double_ambient::Randomness;
use azure_double_provider::http::HeaderValue;

use accounts::AccountRoute;
use blob::BlobRoute;
use queue::QueueRoute;
use table::TableRoute;

mod accounts;
mod blob;
mod queue;
mod sas;
mod table;
mod wire;

/// Declares the Storage listeners and the storage account operations on Resource Manager.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "storage",
        "Serves Blob, Queue and Table Storage for storage accounts created through Resource Manager.",
        |handles| {
            let clock = handles
                .get(&CLOCK)
                .ok_or("Azure Storage needs the service clock.")?;
            let accounts = accounts::Accounts::new(
                handles.require(&RESOURCES)?,
                handles.require(&SHOW_SECRETS)?,
            );
            Ok(Built::new().provider(Box::new(Storage {
                blobs: blob::Blobs::new(clock.clone(), accounts.clone()),
                queues: queue::Queues::new(clock.clone(), accounts.clone()),
                tables: table::TableService::new(clock, accounts.clone()),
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
            protocol: Protocol::Http,
            port_option: "--blob-port",
            origin_option: "--blob-origin",
        },
        Endpoint {
            host: Host::Queue,
            label: "Azure Queue Storage",
            listener: "Queue Storage",
            protocol: Protocol::Http,
            port_option: "--queue-port",
            origin_option: "--queue-origin",
        },
        Endpoint {
            host: table::HOST,
            label: "Azure Table Storage",
            listener: "Table Storage",
            protocol: Protocol::Http,
            port_option: "--table-port",
            origin_option: "--table-origin",
        },
    ])
    .needs(&CLOCK)
    .needs(&RESOURCES)
    .needs(&SHOW_SECRETS)
    .management(&["storage"])
}

struct Storage {
    accounts: accounts::Accounts,
    blobs: blob::Blobs,
    queues: queue::Queues,
    tables: table::TableService,
    request_seed: u64,
    requests: AtomicU64,
}

impl Provider for Storage {
    fn portal(&self) -> Option<(&'static str, PortalExtension)> {
        const FILES: &[File] = &[
            File::new(
                "accounts.js",
                include_bytes!("../../../portal/extensions/modules/storage/accounts.js"),
            ),
            File::new(
                "accounts.css",
                include_bytes!("../../../portal/extensions/modules/storage/accounts.css"),
            ),
            File::new(
                "detail.css",
                include_bytes!("../../../portal/extensions/modules/storage/detail.css"),
            ),
        ];
        Some((
            "storage",
            PortalExtension {
                title: "Storage",
                summary: "Local storage resources.",
                resource_views: &[],
                header: None,
                pages: &[Page {
                    id: "accounts",
                    title: "Storage accounts",
                    summary: "Filter local accounts by tag and select accounts to manage together.",
                    module: "accounts.js",
                }],
                search: &[],
                files: FILES,
            },
        ))
    }

    fn management(&self) -> Vec<Operation> {
        let mut operations = accounts::management();
        operations.extend(blob::manage::operations());
        operations.extend(queue::manage::operations());
        operations.extend(table::manage::operations());
        operations
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[
            blob::manage::CREATE,
            blob::manage::UPLOAD,
            queue::manage::CREATE,
            table::manage::CREATE,
            table::manage::INSERT,
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if blob::manage::handles(call.operation) {
            return self.blobs.manage(call);
        }
        if queue::manage::handles(call.operation) {
            return self.queues.manage(call);
        }
        if table::manage::handles(call.operation) {
            return self.tables.manage(call);
        }
        self.accounts.manage(call)
    }

    fn routes(&self) -> Vec<Route> {
        [
            QueueRoute::routes(),
            BlobRoute::routes(),
            TableRoute::routes(),
            AccountRoute::routes(),
        ]
        .concat()
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        AccountRoute::of(call).map(accounts::access)
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if let Some(route) = AccountRoute::of(call) {
            return self.accounts.handle(call, route);
        }
        let blob = BlobRoute::of(call);
        let (mut response, versions): (_, &[&str]) = if let Some(route) = blob {
            (self.blobs.handle(call, route), &[blob::API_VERSION])
        } else if let Some(route) = QueueRoute::of(call) {
            (self.queues.handle(call, route), &queue::API_VERSIONS)
        } else if let Some(route) = TableRoute::of(call) {
            (self.tables.handle(call, route), &[table::API_VERSION])
        } else {
            return wire::not_modeled("Storage", call.request);
        };
        self.identify(call, versions, &mut response);
        if blob.is_some() {
            self.blobs.finish(call, &mut response);
        } else if QueueRoute::of(call).is_some() {
            self.queues.finish(call, &mut response);
        }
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

#[cfg(test)]
mod tests {
    use azure_double_ambient::ServiceClock;
    use azure_double_provider::http::{Request, StatusCode};
    use azure_double_provider::resources::Resources;
    use azure_double_provider::{Bytes, Gate, Origins};

    use super::*;

    #[test]
    fn a_call_to_an_undeclared_route_is_not_emulated() {
        let clock = ServiceClock::new();
        let accounts = accounts::Accounts::new(Resources::default(), false);
        let storage = Storage {
            blobs: blob::Blobs::new(clock.clone(), accounts.clone()),
            queues: queue::Queues::new(clock.clone(), accounts.clone()),
            tables: table::TableService::new(clock, accounts.clone()),
            accounts,
            request_seed: 0,
            requests: AtomicU64::new(0),
        };
        let request = Request::builder()
            .uri("/undeclared")
            .body(Bytes::new())
            .expect("a request");
        let (origins, gate) = (Origins::default(), Gate::standard());
        let call = Call::new("undeclared", &[], &request, &origins, &gate);

        assert!(storage.access(&call).is_none());
        let response = storage.handle(&call);

        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
        let body = String::from_utf8_lossy(response.body());
        assert!(
            body.contains("the Storage request GET /undeclared."),
            "{body}"
        );
    }
}
