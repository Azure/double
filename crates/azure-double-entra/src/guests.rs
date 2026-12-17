//! Sign-in of guest users with the account their home tenant holds.
//!
//! Microsoft Entra External ID's user properties page says a B2B collaboration user signs in with
//! credentials its home organization manages, and that the guest object in the inviting tenant
//! holds none. A sign-in name the requested tenant doesn't hold is therefore checked at the tenant
//! that verifies its domain, then matched to a guest object in the requested tenant whose `mail` is
//! that name and whose home tenant is that one.

use std::collections::HashMap;

use azure_double_directory::Resource;
use azure_double_provider::{Call, Host, Response};
use serde_json::Value;

use super::{
    DirectoryRead, TenantRead, authenticate,
    issuance::v2_issuer,
    pages,
    respond::{coded_error, error},
    text, value,
};

/// A local picker selects the inviting tenant's guest directly, so resolve its home
/// account from the same domain, mail and tenant link used for password sign-in.
pub(super) fn picker_home<D: DirectoryRead>(
    directory: &D,
    tenant: &D::Tenant,
    guest: &Resource,
) -> Option<(String, String)> {
    if text(guest.graph(), "userType") != "Guest" || !pages::enabled(guest.graph()) {
        return None;
    }
    let name = text(guest.graph(), "mail");
    let (_, domain) = name.rsplit_once('@')?;
    let home = directory.tenant_by_domain(domain)?;
    let id = text(home.graph(), "id");
    if id.eq_ignore_ascii_case(text(tenant.graph(), "id"))
        || !id.eq_ignore_ascii_case(tenant.home_tenant(guest.id())?)
    {
        return None;
    }
    let member = home.user_by_principal_name(name)?;
    (text(member.graph(), "userType") == "Member" && pages::enabled(member.graph()))
        .then(|| (member.id().to_owned(), id.to_owned()))
}

/// The guest object `fields` signs in as at `tenant`, and the home account behind it: its object ID
/// and tenant ID there. A refusal is the response to send instead.
pub(super) fn sign_in<D: DirectoryRead>(
    directory: &D,
    tenant: &D::Tenant,
    call: &Call<'_>,
    fields: &HashMap<String, String>,
    client: &str,
    now: u64,
) -> Result<(String, (String, String)), Response> {
    let name = value(fields, "username");
    if value(fields, "path") == "pick" {
        return tenant
            .user_by_principal_name(name)
            .filter(|_| !fields.contains_key("password"))
            .and_then(|guest| {
                picker_home(directory, tenant, guest).map(|home| (guest.id().to_owned(), home))
            })
            .ok_or_else(|| error("access_denied", "The guest account is unavailable.", now));
    }
    let tenant_id = text(tenant.graph(), "id");
    let signed_in = name
        .rsplit_once('@')
        .and_then(|(_, domain)| directory.tenant_by_domain(domain))
        .filter(|home| !text(home.graph(), "id").eq_ignore_ascii_case(tenant_id))
        .and_then(|home| authenticate(&*home, fields).map(|account| (home, account)));
    let Some((home, account)) = signed_in else {
        return Err(error(
            "access_denied",
            "The member account or password is invalid.",
            now,
        ));
    };
    let home_id = text(home.graph(), "id");
    let guest = tenant.users().into_iter().find(|user| {
        let graph = user.graph();
        graph.get("accountEnabled") == Some(&Value::Bool(true))
            && text(graph, "userType") == "Guest"
            && text(graph, "mail").eq_ignore_ascii_case(name)
            && tenant
                .home_tenant(user.id())
                .is_some_and(|id| id.eq_ignore_ascii_case(home_id))
    });
    if let Some(guest) = guest {
        return Ok((guest.id().to_owned(), (account, home_id.to_owned())));
    }
    let provider = call
        .origins
        .get(Host::Authority)
        .map_or_else(|| home_id.to_owned(), |origin| v2_issuer(origin, home_id));
    Err(coded_error(
        "access_denied",
        &format!(
            "User account '{name}' from identity provider '{provider}' does not exist in tenant '{tenant_id}' and cannot access the application '{client}' in that tenant. This account needs to be added as an external user in the tenant first."
        ),
        &[50_020],
        now,
    ))
}
