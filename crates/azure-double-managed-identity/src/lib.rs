//! Managed identities for Azure resources: user-assigned identities in Resource Manager, and the
//! token endpoints that code running in Azure calls to get a token for its identity.
//!
//! Resource Manager creates, reads, updates, lists and deletes
//! `Microsoft.ManagedIdentity/userAssignedIdentities`, and the federated identity credentials of
//! each identity.
//!
//! Released clients reach the Azure Instance Metadata Service token endpoint at
//! `http://169.254.169.254/metadata/identity/oauth2/token`, and the App Service token endpoint at
//! the URL in `IDENTITY_ENDPOINT`. The platform's managed identity listener serves both paths. This
//! crate serves no token route, so the listener returns `501` for token requests that pass its
//! header checks.
//!
//! [Run the managed identity listener](https://github.com/Azure/double/blob/main/docs/start-azure-double.md#run-the-managed-identity-listener)
//! describes the listener.

use azure_double_provider::registry::{Built, Declaration, Manifest, ManifestType};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{ADMISSION, Access, Call, Host, Provider, Response, Route};

mod identities;

use identities::credentials::{self, CredentialRoute};
use identities::{Identities, IdentityRoute};

/// The public regions, by display name, where an identity can be created, as `Providers - List`
/// returned them for `userAssignedIdentities`. The source is
/// [PSRule for Azure's recording of that answer](https://github.com/Azure/PSRule.Rules.Azure/blob/3a32b8c3ed39aa631d35211dd0943d899e5f14a5/data/providers/microsoft.managedidentity/types.json#L188-L263),
/// which leaves out stage and `MSFT` regions.
const LOCATIONS: &[&str] = &[
    "Australia Central",
    "Australia East",
    "Australia Southeast",
    "Austria East",
    "Belgium Central",
    "Brazil South",
    "Canada Central",
    "Canada East",
    "Central India",
    "Central US",
    "Chile Central",
    "Denmark East",
    "East Asia",
    "East US",
    "East US 2",
    "France Central",
    "Germany West Central",
    "Indonesia Central",
    "Israel Central",
    "Italy North",
    "Japan East",
    "Japan West",
    "Korea Central",
    "Korea South",
    "Malaysia West",
    "Mexico Central",
    "New Zealand North",
    "North Central US",
    "North Europe",
    "Norway East",
    "Poland Central",
    "Qatar Central",
    "South Africa North",
    "South Africa West",
    "South Central US",
    "Southeast Asia",
    "South India",
    "Spain Central",
    "Sweden Central",
    "Switzerland North",
    "Switzerland West",
    "UAE North",
    "UK South",
    "UK West",
    "West Central US",
    "West Europe",
    "West India",
    "West US",
    "West US 2",
    "West US 3",
];

const MANIFEST: Manifest = Manifest {
    namespace: "Microsoft.ManagedIdentity",
    resource_types: &[ManifestType {
        name: "userAssignedIdentities",
        locations: LOCATIONS,
        capabilities: "SupportsTags, SupportsLocation",
    }],
    default_resource: None,
};

/// The service `managed-identity`, with user-assigned identities on the Resource Manager listener.
///
/// It registers them with the [`RESOURCES`] index, so Resource Manager sees an identity in its
/// group, and declares access, so Resource Manager's checks run before each handler.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "managed-identity",
        "Managed identities for Azure resources.",
        |handles| {
            let identities = Identities::new(handles.require(&RESOURCES)?);
            Ok(Built::new().provider(Box::new(ManagedIdentity { identities })))
        },
    )
    .hosts(&[Host::ResourceManager])
    .needs(&RESOURCES)
    .needs(&ADMISSION)
    .manifest(MANIFEST)
}

struct ManagedIdentity {
    identities: Identities,
}

impl Provider for ManagedIdentity {
    fn routes(&self) -> Vec<Route> {
        let mut routes = IdentityRoute::routes();
        routes.extend(CredentialRoute::routes());
        routes
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        IdentityRoute::of(call)
            .map(identities::access)
            .or_else(|| CredentialRoute::of(call).map(credentials::access))
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if let Some(route) = IdentityRoute::of(call) {
            return self.identities.handle(call, route);
        }
        match CredentialRoute::of(call) {
            Some(route) => self.identities.handle_credential(call, route),
            None => azure_double_provider::namespaces::not_implemented(
                "Unknown Managed identities route.",
            ),
        }
    }
}
