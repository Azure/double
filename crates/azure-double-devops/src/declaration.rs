use azure_double_ambient::Randomness;
use azure_double_directory::DIRECTORY;
use azure_double_entra::APP_TOKEN_ISSUER;
use azure_double_provider::Host;
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration, Endpoint, Protocol};

use crate::DevOps;

/// Declares the DevOps listener, portal context route, and management operations.
///
/// When the authority runs, the REST routes also accept a Microsoft Entra access token for Azure
/// DevOps from one of its tenants. The tenant store alone runs for other services too, so the
/// handle the authority offers is what says it can issue one.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new("devops", "The Azure DevOps emulator.", |handles| {
        let clock = handles.require(&CLOCK)?;
        let mut devops = DevOps::with_clock(Randomness::new(), clock);
        if let (Some(directory), Some(_)) =
            (handles.get(&DIRECTORY), handles.get(&APP_TOKEN_ISSUER))
        {
            devops = devops.with_directory(directory);
        }
        Ok(Built::new().provider(Box::new(devops)))
    })
    .listed("Azure DevOps", Category::DevOps)
    .needs(&CLOCK)
    .integrates(&DIRECTORY)
    .integrates(&APP_TOKEN_ISSUER)
    .hosts(&[Host::Portal])
    .endpoints(&[Endpoint {
        host: Host::DevOps,
        label: "Azure DevOps",
        listener: "Azure DevOps",
        protocol: Protocol::Http,
        port_option: "--devops-port",
        origin_option: "--devops-origin",
    }])
    .management(&["devops"])
}
