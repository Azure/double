//! How the Key Vault secrets provider registers itself: it reads the tenant store and the service
//! clock.

use azure_double_directory::DIRECTORY;
use azure_double_provider::Host;
use azure_double_provider::registry::{Built, CLOCK, Declaration};

use crate::KeyVault;

/// Key Vault's declaration: the service `key-vault`, which needs the tenant store and the service
/// clock, serves the Key Vault listener, and serves the `/key-vault` management operations.
///
/// It also serves the vault operations on the Resource Manager listener.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new("key-vault", "Azure Key Vault secrets.", |handles| {
        let directory = handles.require(&DIRECTORY)?;
        let clock = handles.require(&CLOCK)?;
        Ok(Built::new().provider(Box::new(KeyVault::with_clock(directory, clock))))
    })
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .hosts(&[Host::KeyVault, Host::ResourceManager])
    .management(&["key-vault"])
}
