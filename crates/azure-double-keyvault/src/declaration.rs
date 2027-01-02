//! How the Key Vault secrets provider registers itself: it reads the tenant store and the service
//! clock, registers its vaults with the instance's resource index, and needs Resource Manager's
//! checks for its vault routes.

use azure_double_directory::DIRECTORY;
use azure_double_provider::registry::{
    Built, CLOCK, Category, Declaration, Manifest, ManifestType, SPACE,
};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{ADMISSION, Host};

use crate::KeyVault;

/// What Key Vault's routes can't say about its Resource Manager types.
///
/// The locations and capabilities of `vaults` are those in a
/// [recorded Providers - Get answer](https://github.com/Azure/azure-cli/blob/7da635db87c573ba5628dd9451af9bda10b1bee2/src/azure-cli/azure/cli/command_modules/storage/tests/latest/recordings/test_customer_managed_key.yaml#L512-L530)
/// for `Microsoft.KeyVault` (27 October 2026, api-version 2024-11-01), without the capabilities
/// `CrossResourceGroupResourceMove` and `CrossSubscriptionResourceMove`, because no route moves a
/// vault. The vault routes also accept a location that the list doesn't hold.
const MANIFEST: Manifest = Manifest {
    namespace: "Microsoft.KeyVault",
    resource_types: &[ManifestType {
        name: "vaults",
        locations: &[
            "North Central US",
            "East US",
            "North Europe",
            "West Europe",
            "East Asia",
            "Southeast Asia",
            "East US 2",
            "Central US",
            "South Central US",
            "West US",
            "Japan East",
            "Japan West",
            "Australia East",
            "Australia Southeast",
            "Brazil South",
            "Central India",
            "South India",
            "West India",
            "Canada Central",
            "Canada East",
            "UK South",
            "UK West",
            "West Central US",
            "West US 2",
            "East US 2 EUAP",
            "Central US EUAP",
            "Korea Central",
            "Korea South",
            "France Central",
            "France South",
            "Australia Central",
            "Australia Central 2",
            "UAE Central",
            "UAE North",
            "South Africa North",
            "South Africa West",
            "Switzerland North",
            "Switzerland West",
            "Germany North",
            "Germany West Central",
            "Norway East",
            "Norway West",
            "Brazil Southeast",
            "West US 3",
            "Jio India Central",
            "Jio India West",
            "Sweden Central",
            "Qatar Central",
            "Poland Central",
            "Malaysia South",
            "Taiwan North",
            "Italy North",
            "Israel Central",
            "Mexico Central",
            "Spain Central",
            "New Zealand North",
            "Malaysia West",
            "Indonesia Central",
            "Chile Central",
            "Israel Northwest",
            "Austria East",
            "Belgium Central",
            "Denmark East",
            "India South Central",
        ],
        capabilities: "SupportsTags, SupportsLocation",
    }],
    default_resource: None,
};

/// Key Vault's declaration: the service `key-vault`, which serves the Key Vault listener and the
/// `/key-vault` management operations.
///
/// It needs the tenant store, the service clock, and the environment's `Space`, whose network
/// address its answers report.
///
/// It also serves the vault operations on the Resource Manager listener, whose type its manifest
/// lists, so `resource list` of vaults names the option that starts Key Vault when it isn't
/// running, and registers its vaults with the platform's [`RESOURCES`] index, so the Resource
/// Manager sees a vault in a group. The vault operations declare access, so the server
/// runs Resource Manager's checks before their handlers: Key Vault needs [`ADMISSION`], and
/// selecting Key Vault starts the `arm` service that offers it.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new("key-vault", "Azure Key Vault secrets.", |handles| {
        let directory = handles.require(&DIRECTORY)?;
        let clock = handles.require(&CLOCK)?;
        let resources = handles.require(&RESOURCES)?;
        let space = handles.require(&SPACE)?;
        let vault = KeyVault::with_clock(directory, clock)
            .with_resources(resources)
            .with_space(space);
        Ok(Built::new().provider(Box::new(vault)))
    })
    .listed("Azure Key Vault", Category::Security)
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .needs(&RESOURCES)
    .needs(&SPACE)
    .needs(&ADMISSION)
    .hosts(&[Host::KeyVault, Host::ResourceManager])
    .management(&["key-vault"])
    .manifest(MANIFEST)
}
