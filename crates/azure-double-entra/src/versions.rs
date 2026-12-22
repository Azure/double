//! Version 1.0 metadata and the access token format each resource accepts.
//!
//! Microsoft Entra ID publishes a v1.0 sign-in metadata document beside the v2.0 one.
//! Resource libraries that validate v1.0 access tokens read its issuer, and both documents point
//! at the same signing keys. Which format an access token takes depends on the resource, not on
//! the endpoint the client called: the resource application's
//! `api.requestedAccessTokenVersion` selects it.

use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::http::Method;
use serde_json::{Value, json};

use super::{TenantRead, issuance::TokenVersion};

/// Routes that exist only in the v1.0 endpoint family.
///
/// The v1.0 authorize and token endpoints appear in the metadata so that libraries reading it
/// find every required field, but they answer `unsupported_operation`: clients in scope use the
/// v2.0 endpoints.
pub(super) fn routes() -> [(Method, &'static str, &'static str); 5] {
    [
        (
            Method::GET,
            "discovery-v1",
            "/{tenant}/.well-known/openid-configuration",
        ),
        (Method::GET, "keys", "/{tenant}/discovery/keys"),
        (Method::GET, "authorize-v1", "/{tenant}/oauth2/authorize"),
        (Method::POST, "authorize-v1", "/{tenant}/oauth2/authorize"),
        (Method::POST, "token-v1", "/{tenant}/oauth2/token"),
    ]
}

/// The tenant's v1.0 sign-in metadata document, served at `openid-configuration`.
///
/// `origin` is the authority origin, ending with `/`. The issuer names `cloud`'s security token
/// service, not the authority host, as the global service's v1.0 metadata does.
pub(super) fn discovery(cloud: &CloudProfile, origin: &str, tenant_id: &str) -> Value {
    json!({
        "issuer": cloud.v1_issuer(tenant_id),
        "authorization_endpoint": format!("{origin}{tenant_id}/oauth2/authorize"),
        "token_endpoint": format!("{origin}{tenant_id}/oauth2/token"),
        "jwks_uri": format!("{origin}{tenant_id}/discovery/keys"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["pairwise"],
        "id_token_signing_alg_values_supported": ["RS256"]
    })
}

/// The access token format the resource with this application ID accepts.
///
/// A resource whose application object is not in the tenant, such as a first-party API,
/// receives version 1.0 tokens.
pub(super) fn requested(tenant: &impl TenantRead, app_id: &str) -> TokenVersion {
    let application = tenant
        .application_by_app_id(app_id)
        .map(|application| Value::Object(application.graph().clone()));
    TokenVersion::of(application.as_ref())
}
