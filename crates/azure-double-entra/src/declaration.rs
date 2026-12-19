//! How the sign-in authority registers itself: it reads the tenant store and the service clock.

use azure_double_directory::DIRECTORY;
use azure_double_provider::Host;
use azure_double_provider::registry::{Built, CLOCK, Declaration};

use crate::Entra;

/// The name of the sign-in authority's service, the word a person gives `--service`.
pub const SERVICE: &str = "authority";

/// The authority's declaration: the service [`SERVICE`], which needs the tenant store and the
/// service clock and serves the sign-in authority listener.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        SERVICE,
        "The Microsoft Entra sign-in authority.",
        |handles| {
            let directory = handles.require(&DIRECTORY)?;
            let clock = handles.require(&CLOCK)?;
            Ok(Built::new().provider(Box::new(Entra::with_clock(directory, clock))))
        },
    )
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .hosts(&[Host::Authority])
}
