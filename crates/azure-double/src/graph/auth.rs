//! Microsoft Graph's token rules over the shared bearer check: the Graph audiences, the
//! authority override, and the delegated-user or application-role caller.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_directory::{Directory, Tenant};
use azure_double_provider::{Call, Host, http};

use crate::bearer;

pub(super) struct Identity {
    pub tenant: Arc<Tenant>,
    pub oid: String,
    pub delegated: bool,
    /// An app-only caller without application roles. Microsoft Graph lets such a service
    /// principal read only its own details
    /// (<https://learn.microsoft.com/en-us/graph/api/serviceprincipal-list?view=graph-rest-1.0#permissions-for-specific-scenarios>),
    /// so it reads only its own service principal, and every other request is denied (see
    /// [`forbidden`]).
    pub self_only: bool,
}

pub(super) fn authenticate(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
) -> Result<Identity, super::Failure> {
    validate(call, directory, clock).ok_or_else(|| unauthorized(call))
}

fn validate(call: &Call<'_>, directory: &Directory, clock: &ServiceClock) -> Option<Identity> {
    let bearer::Verified { tenant, claims } = bearer::verify(
        call,
        directory,
        clock,
        || {
            std::env::var("AZURE_DOUBLE_GRAPH_AUTHORITY")
                .ok()
                .or_else(|| call.origins.get(Host::Authority).map(str::to_owned))
        },
        &[
            "https://graph.microsoft.com",
            "https://graph.microsoft.com/",
            "00000003-0000-0000-c000-000000000000",
        ],
        "Graph",
    )?;
    let delegated = claims["scp"]
        .as_str()
        .is_some_and(|scope| !scope.is_empty());
    let oid = claims["oid"].as_str()?.to_owned();
    if delegated && tenant.user(&oid).is_none() {
        return None;
    }
    let self_only = !delegated && claims["roles"].as_array().is_none_or(Vec::is_empty);
    Some(Identity {
        tenant,
        oid,
        delegated,
        self_only,
    })
}

/// Lets a caller limited to itself read only its own service principal: a single read of it, or a
/// collection page that holds it and nothing else.
pub(super) fn allow(
    call: &Call<'_>,
    identity: &Identity,
    own: Option<&[&str]>,
) -> Result<(), super::Failure> {
    let allowed = match own {
        _ if !identity.self_only => true,
        Some(ids) => !ids.is_empty() && ids.iter().all(|id| id.eq_ignore_ascii_case(&identity.oid)),
        None => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(forbidden(call))
    }
}

/// Graph's answer to a valid token without the permission a request needs. Learn's error
/// reference gives 403 Forbidden for a caller without enough permission
/// (<https://learn.microsoft.com/en-us/graph/errors#http-status-codes>), and its JSON batching
/// example shows the code and message of that 403
/// (<https://learn.microsoft.com/en-us/graph/json-batching#example-json-batch-response>).
fn forbidden(call: &Call<'_>) -> super::Failure {
    super::error(
        call,
        http::StatusCode::FORBIDDEN,
        "Authorization_RequestDenied",
        "Insufficient privileges to complete the operation.",
    )
}

pub(super) fn unauthorized(call: &Call<'_>) -> super::Failure {
    super::error(
        call,
        http::StatusCode::UNAUTHORIZED,
        "InvalidAuthenticationToken",
        "The bearer token is missing or invalid. Supply a valid token from the configured local authority.",
    )
}
