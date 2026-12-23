//! How the Key Vault secrets provider registers itself: it reads the tenant store and the service
//! clock, and registers its vaults with the instance's resource index.

use azure_double_directory::DIRECTORY;
use azure_double_provider::Host;
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration};
use azure_double_provider::resources::RESOURCES;

use crate::KeyVault;

/// Key Vault's declaration: the service `key-vault`, which needs the tenant store and the service
/// clock, serves the Key Vault listener, and serves the `/key-vault` management operations.
///
/// It also serves the vault operations on the Resource Manager listener, lists their type,
/// `Microsoft.KeyVault/vaults`, so `resource list` of vaults names the option that starts Key Vault
/// when it isn't running, and registers its vaults with the platform's [`RESOURCES`] index, so the
/// Resource Manager sees a vault in a group.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new("key-vault", "Azure Key Vault secrets.", |handles| {
        let directory = handles.require(&DIRECTORY)?;
        let clock = handles.require(&CLOCK)?;
        let resources = handles.require(&RESOURCES)?;
        let vault = KeyVault::with_clock(directory, clock).with_resources(resources);
        Ok(Built::new().provider(Box::new(vault)))
    })
    .listed("Azure Key Vault", Category::Security)
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .needs(&RESOURCES)
    .hosts(&[Host::KeyVault, Host::ResourceManager])
    .management(&["key-vault"])
    .resource_types(&[crate::vaults::TYPE])
}
