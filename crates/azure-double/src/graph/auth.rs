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
    if !delegated && claims["roles"].as_array().is_none_or(Vec::is_empty) {
        return None;
    }
    Some(Identity {
        tenant,
        oid,
        delegated,
    })
}

pub(super) fn unauthorized(call: &Call<'_>) -> super::Failure {
    super::error(
        call,
        http::StatusCode::UNAUTHORIZED,
        "InvalidAuthenticationToken",
        "The bearer token is missing or invalid. Supply a valid token from the configured local authority.",
    )
}
