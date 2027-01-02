//! The `virtual-network` provider for Azure Double.
//!
//! It serves virtual networks and their subnets of the `Microsoft.Network` resource provider on
//! the Resource Manager listener, at api-version 2026-05-01, as
//! `specification/network/resource-manager/Microsoft.Network/Network/stable/2026-05-01/virtualNetwork.json`
//! in Azure/azure-rest-api-specs defines them. Every route declares [`Access`], so Resource
//! Manager checks the caller's token, the subscription and the resource group before the provider
//! answers. The networks live in memory, created with the instance and gone when it stops. No
//! traffic flows through them.

mod input;
mod networks;
mod prefixes;

use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{Built, Declaration};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{ADMISSION, Access, Call, Host, Provider, Response, Route, response};

use networks::Operation;

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = "virtual-network";

/// The service's one-line summary.
const SUMMARY: &str = "Azure Virtual Network: virtual networks and subnets on Resource Manager.";

/// The service `virtual-network`, which serves its routes on the Resource Manager listener.
///
/// It registers its networks with the platform's resource index, so Resource Manager sees a network
/// in a resource group.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, SUMMARY, |handles| {
        let resources = handles.require(&RESOURCES)?;
        Ok(Built::new().provider(Box::new(VirtualNetwork {
            networks: networks::Networks::new(resources),
        })))
    })
    .hosts(&[Host::ResourceManager])
    .needs(&RESOURCES)
    .needs(&ADMISSION)
}

/// The provider: the virtual networks, with their subnets, and the operations that created them.
struct VirtualNetwork {
    networks: networks::Networks,
}

impl Provider for VirtualNetwork {
    fn routes(&self) -> Vec<Route> {
        Operation::routes()
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        Some(Access {
            action: Operation::of(call)?.action(),
            api_versions: &[networks::API_VERSION],
            unsupported_version: |_| {
                response::error(
                    StatusCode::BAD_REQUEST,
                    "UnsupportedApiVersion",
                    &format!(
                        "Azure Double requires api-version={} exactly once for Microsoft.Network virtual networks.",
                        networks::API_VERSION
                    ),
                )
            },
        })
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        self.networks.handle(call)
    }
}
