//! Microsoft Graph's token rules over the shared bearer check: the Graph audiences, the
//! authority override, and the delegated-user or application-role caller.

use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_directory::{Directory, Tenant};
use azure_double_provider::{Call, Host, http};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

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

/// The `tid` claim of the request's bearer token, read without checking the token. It is a hint
/// that can select only a tenant an operator already imported. A request without a readable
/// bearer token has none.
pub(super) fn unverified_tenant(call: &Call<'_>) -> Option<String> {
    let authorization = call
        .request
        .headers()
        .get(http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let (scheme, token) = authorization.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return None;
    }
    let payload = token.split('.').nth(1)?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    claims["tid"].as_str().map(str::to_owned)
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

#[cfg(test)]
mod tests {
    use azure_double_provider::{Call, Gate, Origins};
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    /// The unverified tenant of a request that sends `authorization`, or sends none.
    fn tenant_of(authorization: Option<&str>) -> Option<String> {
        let mut request = azure_double_provider::http::Request::builder().uri("/v1.0/users");
        if let Some(value) = authorization {
            request = request.header("authorization", value);
        }
        let request = request.body(Vec::new().into()).expect("a valid request");
        let origins = Origins::new(Vec::new());
        let gate = Gate::standard();
        super::unverified_tenant(&Call::new("users", &[], &request, &origins, &gate))
    }

    /// The hint reads the claim and checks nothing, because it only chooses among the tenants an
    /// operator imported: whether the token is any good is for the checks that follow to say.
    #[test]
    fn the_unverified_tenant_is_the_tid_claim_of_a_bearer_token_whatever_its_signature() {
        let claims = |json: &str| format!("e30.{}.not-a-signature", URL_SAFE_NO_PAD.encode(json));
        let named = claims(r#"{"tid":"96105bea-7666-4165-8e4e-220407addb9b"}"#);

        for scheme in ["Bearer", "bearer", "BEARER"] {
            assert_eq!(
                tenant_of(Some(&format!("{scheme} {named}"))).as_deref(),
                Some("96105bea-7666-4165-8e4e-220407addb9b")
            );
        }
        for unreadable in [
            None,
            Some("Basic e30.e30.x".to_owned()),
            Some("Bearer".to_owned()),
            Some("Bearer one-part".to_owned()),
            Some("Bearer e30.!!!.x".to_owned()),
            Some(format!("Bearer {}", claims("{}"))),
            Some(format!("Bearer {}", claims(r#"{"tid":7}"#))),
        ] {
            assert_eq!(tenant_of(unreadable.as_deref()), None, "{unreadable:?}");
        }
    }
}
