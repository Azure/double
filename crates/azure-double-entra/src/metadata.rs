//! Version 2.0 sign-in metadata for a tenant and for the tenant-independent aliases.
//!
//! The [OpenID Connect page](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc#find-your-apps-openid-configuration-document-uri)
//! lists `common`, `organizations` and `consumers` as authority values beside a tenant. The
//! [access token page](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens#validate-the-issuer)
//! describes the tenant-independent document: its issuer is a `{tenantid}` template, and each key
//! at its `jwks_uri` names in `issuer` the tokens it may validate.

use serde_json::{Value, json};

/// The issuer placeholder that a validator replaces with the token's `tid`.
pub(super) const TENANT_TEMPLATE: &str = "{tenantid}";

/// Recognizes a tenant alias in a request path and returns its canonical name.
pub(super) fn alias(segment: &str) -> Option<&'static str> {
    ["common", "organizations", "consumers"]
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(segment))
}

/// Whether the alias covers the shared directory's work or school accounts. `consumers` names
/// personal Microsoft accounts, which the shared directory doesn't hold.
pub(super) fn covers_directory(alias: &str) -> bool {
    alias != "consumers"
}

/// The v2.0 metadata document whose endpoints sit under `path` and whose tokens carry `issuer`.
///
/// `origin` is the authority origin, ending with `/`. A tenant's document uses its ID for both;
/// an alias's document keeps the alias in its endpoints and publishes the issuer template.
pub(super) fn v2(origin: &str, path: &str, issuer: &str) -> Value {
    json!({
        "issuer":issuer,
        "authorization_endpoint":format!("{origin}{path}/oauth2/v2.0/authorize"),
        "token_endpoint":format!("{origin}{path}/oauth2/v2.0/token"),
        "jwks_uri":format!("{origin}{path}/discovery/v2.0/keys"),
        "end_session_endpoint":format!("{origin}{path}/oauth2/v2.0/logout"),
        "response_types_supported":["code"],
        "response_modes_supported":["query","form_post"],
        "code_challenge_methods_supported":["S256"],
        "subject_types_supported":["pairwise"],
        "id_token_signing_alg_values_supported":["RS256"],
        "token_endpoint_auth_methods_supported":["client_secret_post","private_key_jwt"],
        "scopes_supported":["openid","profile","offline_access"]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_match_without_case_and_tenants_do_not_match() {
        assert_eq!(alias("Organizations"), Some("organizations"));
        assert_eq!(alias("COMMON"), Some("common"));
        assert_eq!(alias("consumers"), Some("consumers"));
        assert_eq!(alias("contoso.example"), None);
        assert_eq!(alias("11111111-1111-4111-8111-111111111111"), None);
        assert!(covers_directory("organizations"));
        assert!(!covers_directory("consumers"));
    }
}
