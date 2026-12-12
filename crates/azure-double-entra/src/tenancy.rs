//! The tenant whose application object registers the client a request names.
//!
//! The multitenant guide (<https://learn.microsoft.com/entra/identity-platform/howto-convert-app-to-be-multi-tenant>)
//! says the application object, with its credentials and redirect URIs, stays in the tenant that
//! registered it, and that consent in another tenant creates a service principal there. The Graph
//! application resource's `signInAudience` names the accounts the application admits:
//! `AzureADMyOrg`, the default, admits only its own tenant's.

use std::sync::Arc;

use super::{DirectoryRead, TenantRead, text};

/// The `signInAudience` values that admit work and school accounts from any organization.
const MULTITENANT: [&str; 2] = ["AzureADMultipleOrgs", "AzureADandPersonalMicrosoftAccount"];

/// Where the application object of a request's client lives.
pub(super) enum Registration<T> {
    /// The requesting tenant registers it.
    Here,
    /// Another tenant registers it as multitenant, and the requesting tenant holds its service
    /// principal.
    Elsewhere(Arc<T>),
}

impl<T> Registration<T> {
    /// The registering tenant, given the requesting one.
    pub(super) fn holder<'a>(&'a self, requested: &'a T) -> &'a T {
        match self {
            Self::Here => requested,
            Self::Elsewhere(tenant) => tenant,
        }
    }
}

/// Finds the registration of `client` for a request at `tenant`, or `None` when that tenant
/// neither registers the client nor holds the service principal of exactly one multitenant
/// registration of it.
pub(super) fn registration<D: DirectoryRead>(
    directory: &D,
    tenant: &D::Tenant,
    client: &str,
) -> Option<Registration<D::Tenant>> {
    if tenant.application_by_app_id(client).is_some() {
        return Some(Registration::Here);
    }
    tenant.service_principal_by_app_id(client)?;
    let mut holders = directory.tenants().into_iter().filter(|candidate| {
        candidate
            .application_by_app_id(client)
            .is_some_and(|app| MULTITENANT.contains(&text(app.graph(), "signInAudience")))
    });
    let holder = holders.next()?;
    holders
        .next()
        .is_none()
        .then_some(Registration::Elsewhere(holder))
}
