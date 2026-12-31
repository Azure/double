//! A test provider that declares `Microsoft.Support`.

use azure_double_provider::registry::{Built, Declaration};

/// The declaration of the service `support`.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new("support", "Support tickets, for tests.", |_| {
        Ok(Built::new())
    })
}
