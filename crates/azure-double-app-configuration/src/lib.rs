//! The Azure App Configuration provider for Azure Double.
//!
//! The crate declares the `app-configuration` service on [`Host::AppConfiguration`]. A store
//! exists only after the management operation `app-configuration store create` creates it, which
//! generates the store's read-write access key from the operating system's random source and
//! returns its connection string. Nothing configures a store or a key at startup, and no key is
//! built in.
//!
//! The listener serves each store path-style, at `<listener origin><store>`, the way the Storage
//! listeners serve accounts, because App Configuration's request paths name no store. A request
//! authenticates with the store's access key (HMAC-SHA256) or with a Microsoft Entra access token
//! that the instance's authority signed for the store's tenant, whose caller holds a data role that
//! the store grants. It reads and changes the store's key-values, locks, and revisions, which the
//! provider keeps in memory.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_directory::{DIRECTORY, Directory};
use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{Built, CLOCK, Declaration, Endpoint, Protocol, RANDOMNESS};
use azure_double_provider::{
    Call, Host, Manage, ManagementError, Operation, Provider, Reply, Response, Route,
};

mod auth;
mod filter;
mod roles;
mod routes;
mod settings;
mod stores;
mod wire;

/// Declares the App Configuration service on its listener.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "app-configuration",
        "The Azure App Configuration emulator.",
        |handles| {
            let clock = handles
                .get(&CLOCK)
                .ok_or("Azure App Configuration needs the service clock.")?;
            let directory = handles.require(&DIRECTORY)?;
            let randomness = handles.require(&RANDOMNESS)?.stream("app-configuration");
            Ok(Built::new().provider(Box::new(AppConfiguration {
                stores: stores::Stores::new(),
                settings: settings::Settings::new(clock.clone(), randomness.seed()),
                directory,
                clock,
            })))
        },
    )
    .endpoints(&[Endpoint {
        host: Host::AppConfiguration,
        label: "Azure App Configuration",
        listener: "App Configuration",
        protocol: Protocol::Http,
        port_option: "--app-configuration-port",
        origin_option: "--app-configuration-origin",
    }])
    .needs(&CLOCK)
    .needs(&DIRECTORY)
    .needs(&RANDOMNESS)
}

struct AppConfiguration {
    stores: stores::Stores,
    settings: settings::Settings,
    directory: Arc<Directory>,
    clock: ServiceClock,
}

impl Provider for AppConfiguration {
    fn routes(&self) -> Vec<Route> {
        routes::SettingsRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(route) = routes::SettingsRoute::of(call) else {
            return wire::empty(StatusCode::NOT_FOUND);
        };
        let store = wire::decode(route.store());
        let checks = auth::Checks {
            stores: &self.stores,
            directory: &self.directory,
            clock: &self.clock,
        };
        if let Some(refused) = checks.authorize(call, route, &store) {
            return refused;
        }
        if !self.stores.exists(&store) {
            return wire::empty(StatusCode::NOT_FOUND);
        }
        self.settings.handle(call, route, &store)
    }

    fn management(&self) -> Vec<Operation> {
        stores::operations()
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[stores::CREATE]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        self.stores.manage(call, &self.directory)
    }
}
