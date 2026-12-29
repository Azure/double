//! The Azure App Configuration provider for Azure Double.
//!
//! The crate declares the `app-configuration` service on [`Host::AppConfiguration`]. The service
//! serves no routes, so the App Configuration listener, which `azure-double start` runs with
//! `--app-configuration-port` or `--app-configuration-origin`, answers `501` to every request.

use azure_double_provider::Host;
use azure_double_provider::registry::{Built, Declaration, Endpoint, Protocol};

/// Declares the App Configuration service on its listener, with no routes.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "app-configuration",
        "The Azure App Configuration emulator.",
        |_| Ok(Built::new()),
    )
    .endpoints(&[Endpoint {
        host: Host::AppConfiguration,
        label: "Azure App Configuration",
        listener: "App Configuration",
        protocol: Protocol::Http,
        port_option: "--app-configuration-port",
        origin_option: "--app-configuration-origin",
    }])
}
