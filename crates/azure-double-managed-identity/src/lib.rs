//! Managed identities for Azure resources: the token endpoints that code running in Azure calls to
//! get a token for its identity.
//!
//! Released clients reach the Azure Instance Metadata Service token endpoint at
//! `http://169.254.169.254/metadata/identity/oauth2/token`, and the App Service token endpoint at
//! the URL in `IDENTITY_ENDPOINT`. The platform's managed identity listener serves both paths. This
//! crate registers the service and serves no route, so the listener returns `501` for token
//! requests that pass its header checks.
//!
//! [Run the managed identity listener](https://github.com/Azure/double/blob/main/docs/start-azure-double.md#run-the-managed-identity-listener)
//! describes the listener.

use azure_double_provider::registry::{Built, Category, Declaration};

/// The service `managed-identity`. It serves no route.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "managed-identity",
        "Managed identities for Azure resources.",
        |_| Ok(Built::new()),
    )
    .listed("Managed Identities", Category::Identity)
}
