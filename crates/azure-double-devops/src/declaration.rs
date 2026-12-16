use azure_double_ambient::Randomness;
use azure_double_provider::Host;
use azure_double_provider::registry::{Built, CLOCK, Declaration};

use crate::DevOps;

/// Declares the DevOps listener, portal context route, and management operations.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new("devops", "The Azure DevOps emulator.", |handles| {
        let clock = handles.require(&CLOCK)?;
        Ok(Built::new().provider(Box::new(DevOps::with_clock(Randomness::new(), clock))))
    })
    .needs(&CLOCK)
    .hosts(&[Host::DevOps, Host::Portal])
    .management(&["devops"])
}
