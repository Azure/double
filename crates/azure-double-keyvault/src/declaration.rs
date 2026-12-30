//! How the Key Vault secrets provider registers itself: it reads the tenant store and the service
//! clock, registers its vaults with the instance's resource index, and needs Resource Manager's
//! checks for its vault routes.

use azure_double_directory::DIRECTORY;
use azure_double_provider::registry::{Built, CLOCK, Declaration, Manifest, ManifestType, SPACE};
use azure_double_provider::resources::RESOURCES;
use azure_double_provider::{ADMISSION, Host};

use crate::KeyVault;

/// What Key Vault's routes can't say about its Resource Manager types. The routes accept a vault
/// in any location; the manifest lists East US.
const MANIFEST: Manifest = Manifest {
    namespace: "Microsoft.KeyVault",
    resource_types: &[ManifestType {
        name: "vaults",
        locations: &["East US"],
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
/// It also serves the vault operations on the Resource Manager listener, and registers its vaults
/// with the platform's [`RESOURCES`] index, so the Resource Manager sees a vault in a group. The
/// vault operations declare access, so the server runs Resource Manager's checks before their
/// handlers: Key Vault needs [`ADMISSION`], and selecting Key Vault starts the `arm` service that
/// offers it.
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
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .needs(&RESOURCES)
    .needs(&SPACE)
    .needs(&ADMISSION)
    .hosts(&[Host::KeyVault, Host::ResourceManager])
    .management(&["key-vault"])
    .manifest(MANIFEST)
}
