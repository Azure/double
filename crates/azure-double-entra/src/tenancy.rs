//! The tenant whose application object registers the client a request names, and the home account
//! a signed-in user belongs to.
//!
//! The multitenant guide (<https://learn.microsoft.com/entra/identity-platform/howto-convert-app-to-be-multi-tenant>)
//! says the application object, with its credentials and redirect URIs, stays in the tenant that
//! registered it, and that consent in another tenant creates a service principal there. The Graph
//! application resource's `signInAudience` names the accounts the application admits:
//! `AzureADMyOrg`, the default, admits only its own tenant's.

use std::sync::Arc;

use super::{DirectoryRead, TenantRead, URL_SAFE_NO_PAD, json, text};
use base64::Engine as _;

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

/// The home account identifiers MSAL.NET reads from a `client_info` value: base64url JSON whose
/// `uid` is the account's object ID in its home tenant and whose `utid` is that tenant's ID
/// (`ClientInfo.cs` and `AccountId.cs` in MSAL.NET). Microsoft.Identity.Web reads the value from
/// the authorization response to build the account it redeems the code for.
pub(super) fn client_info((object, home): &(String, String)) -> String {
    URL_SAFE_NO_PAD.encode(json!({"uid":object,"utid":home}).to_string())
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
    registering(directory, client)
        .filter(|holder| {
            holder
                .application_by_app_id(client)
                .is_some_and(|app| multitenant(app.graph()))
        })
        .map(Registration::Elsewhere)
}

/// The one tenant whose application object registers `client`, or `None` when no tenant or more
/// than one does. A request at `common` or `organizations` names no tenant, so the client's own
/// registration is the only one that can authenticate it.
pub(super) fn registering<D: DirectoryRead>(directory: &D, client: &str) -> Option<Arc<D::Tenant>> {
    let mut holders = directory
        .tenants()
        .into_iter()
        .filter(|candidate| candidate.application_by_app_id(client).is_some());
    let holder = holders.next()?;
    holders.next().is_none().then_some(holder)
}

/// Whether an application object's `signInAudience` admits accounts from other organizations.
pub(super) fn multitenant(app: &serde_json::Map<String, serde_json::Value>) -> bool {
    MULTITENANT.contains(&text(app, "signInAudience"))
}
