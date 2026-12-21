//! App-only access tokens that other providers obtain from the authority.
//!
//! Managed identity endpoints (the Azure Instance Metadata Service and the App Service identity
//! endpoint) hand out access tokens that Microsoft Entra ID issues to the identity's service
//! principal. Microsoft documents no public API between those endpoints and Entra ID, so this
//! module is the contract between providers: a provider asks the authority for an app-only token
//! through [`AppTokenIssuer`], which the authority offers to other providers as
//! [`crate::APP_TOKEN_ISSUER`], and resource providers validate it against the authority's
//! published signing keys like any other Entra ID token.
//!
//! Clients treat access tokens as opaque. Only resource providers read these claims.

use std::collections::BTreeSet;
use std::fmt;

use azure_double_provider::cloud::CloudProfile;
use serde_json::{Map, Value};

/// Identifies the managed identity, the tenant and the resource for one app-only token.
#[derive(Debug, Clone, Copy)]
pub struct AppTokenRequest<'a> {
    /// The authority origin the caller reaches, ending with `/`. Token issuers derive from it.
    pub authority: &'a str,
    /// The cloud whose identities the instance serves, which names a v1.0 token's issuer.
    pub cloud: &'a CloudProfile,
    /// The tenant ID: the tenant document's `organization.id`.
    pub tenant_id: &'a str,
    /// The object ID of the identity's service principal.
    pub service_principal_id: &'a str,
    /// The resource exactly as the client sent it. A trailing `/.default` is accepted.
    pub resource: &'a str,
    /// The caller's clock in Unix seconds.
    pub now: u64,
}

/// The token and the timing fields that the managed identity response formats draw from.
///
/// Each wire format chooses its documented subset and representation. For example, the Instance
/// Metadata Service renders the numeric fields as strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenResponse {
    /// The signed access token.
    pub access_token: String,
    /// The token type, `Bearer`.
    pub token_type: &'static str,
    /// Seconds from issuance until the token expires.
    pub expires_in: u64,
    /// Seconds from issuance until the extended expiry; equal to `expires_in`.
    pub ext_expires_in: u64,
    /// The `exp` claim in Unix seconds.
    pub expires_on: u64,
    /// The `nbf` claim in Unix seconds.
    pub not_before: u64,
    /// The resource exactly as the client sent it.
    pub resource: String,
    /// The application ID of the identity's service principal.
    pub client_id: String,
}

/// Why the authority declined to issue an app-only token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IssueError {
    /// No tenant has the requested ID.
    UnknownTenant,
    /// The tenant has no usable service principal with the requested object ID.
    UnknownIdentity,
    /// The service principal's `servicePrincipalType` is not `ManagedIdentity`.
    NotManagedIdentity,
    /// No service principal in the tenant is named by the requested resource.
    UnknownResource,
    /// The authority could not create or use the tenant's signing key.
    Signing,
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownTenant => "the tenant does not exist",
            Self::UnknownIdentity => "the identity's service principal does not exist",
            Self::NotManagedIdentity => "the service principal is not a managed identity",
            Self::UnknownResource => "no service principal is named by the resource",
            Self::Signing => "the authority could not sign the token",
        })
    }
}

impl std::error::Error for IssueError {}

/// Issues app-only access tokens signed with the authority's active signing key.
pub trait AppTokenIssuer: Send + Sync {
    /// Issues an access token for the identity in `request` to call `request.resource`.
    ///
    /// # Errors
    ///
    /// Returns [`IssueError`] when the tenant, identity or resource cannot be resolved, when the
    /// identity is not a managed identity, or when the token cannot be signed.
    fn issue_app_token(&self, request: &AppTokenRequest<'_>) -> Result<TokenResponse, IssueError>;
}

/// The access token format a resource accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenVersion {
    /// Version 1.0 tokens: `aud` is the requested resource and `appid` names the client.
    V1,
    /// Version 2.0 tokens: `aud` is the resource's application ID and `azp` names the client.
    V2,
}

impl TokenVersion {
    /// Reads the resource application's `api.requestedAccessTokenVersion`.
    ///
    /// The value 2 selects version 2.0. The values 1 and null, an absent value, and a resource
    /// with no application object in the tenant select version 1.0.
    #[must_use]
    pub fn of(resource_application: Option<&Value>) -> Self {
        let requested = resource_application
            .and_then(|application| application.pointer("/api/requestedAccessTokenVersion"))
            .and_then(Value::as_u64);
        if requested == Some(2) {
            Self::V2
        } else {
            Self::V1
        }
    }

    /// The `ver` claim value.
    #[must_use]
    pub const fn claim(self) -> &'static str {
        match self {
            Self::V1 => "1.0",
            Self::V2 => "2.0",
        }
    }

    /// The `iss` claim of a token in this format: the issuer of the matching metadata document,
    /// which for version 1.0 is the security token service of `cloud`.
    #[must_use]
    pub fn issuer(self, cloud: &CloudProfile, authority: &str, tenant_id: &str) -> String {
        match self {
            Self::V1 => cloud.v1_issuer(tenant_id),
            Self::V2 => v2_issuer(authority, tenant_id),
        }
    }
}

/// The issuer that the authority's v2.0 metadata document publishes for a tenant.
#[must_use]
pub fn v2_issuer(authority: &str, tenant_id: &str) -> String {
    format!("{authority}{tenant_id}/v2.0")
}

/// The resource identifier named by a `resource` value or a `/.default` scope.
#[must_use]
pub fn resource_identifier(resource: &str) -> &str {
    resource.strip_suffix("/.default").unwrap_or(resource)
}

/// The directory objects that determine an app-only token's claims, in Graph v1.0 JSON form.
#[derive(Debug, Clone, Copy)]
pub struct AppTokenSubject<'a> {
    /// The identity's service principal.
    pub identity: &'a Value,
    /// The resource's service principal.
    pub resource: &'a Value,
    /// The resource's application object, when the tenant holds one.
    pub resource_application: Option<&'a Value>,
    /// App role assignments granted to the identity, directly or through groups.
    pub assignments: &'a [Value],
}

/// The claims of one app-only access token and the timing fields derived from them.
#[derive(Debug, Clone, PartialEq)]
pub struct AppTokenClaims {
    /// The token format the resource accepts.
    pub version: TokenVersion,
    /// The JWT claims set.
    pub claims: Map<String, Value>,
    /// The application ID of the identity's service principal.
    pub client_id: String,
    /// Seconds from issuance until expiry.
    pub lifetime: u64,
    /// The `nbf` claim.
    pub not_before: u64,
    /// The `exp` claim.
    pub expires_on: u64,
}

impl AppTokenClaims {
    /// Pairs a signed token with the response fields for the resource the client sent.
    #[must_use]
    pub fn response(&self, access_token: String, resource: &str) -> TokenResponse {
        TokenResponse {
            access_token,
            token_type: "Bearer",
            expires_in: self.lifetime,
            ext_expires_in: self.lifetime,
            expires_on: self.expires_on,
            not_before: self.not_before,
            resource: resource.to_owned(),
            client_id: self.client_id.clone(),
        }
    }
}

/// Seconds that `nbf` precedes issuance, matching the documented token response sample.
pub const NOT_BEFORE_SKEW: u64 = 300;

/// Builds the claims of an app-only access token for a managed identity.
///
/// `issuer` is the issuer of the authority's metadata document for the token's version.
///
/// # Errors
///
/// Returns [`IssueError::UnknownIdentity`] when the identity lacks `id` or `appId`,
/// [`IssueError::NotManagedIdentity`] when its `servicePrincipalType` is not
/// `ManagedIdentity`, and [`IssueError::UnknownResource`] when a version 2.0 resource lacks
/// `appId`.
pub fn app_token_claims(
    issuer: &str,
    tenant_id: &str,
    resource: &str,
    subject: &AppTokenSubject<'_>,
    now: u64,
    lifetime: u64,
) -> Result<AppTokenClaims, IssueError> {
    let identity = subject.identity;
    let object_id = text(identity, "id").ok_or(IssueError::UnknownIdentity)?;
    let client_id = text(identity, "appId").ok_or(IssueError::UnknownIdentity)?;
    if text(identity, "servicePrincipalType") != Some("ManagedIdentity") {
        return Err(IssueError::NotManagedIdentity);
    }
    let version = TokenVersion::of(subject.resource_application);
    let audience = match version {
        TokenVersion::V1 => resource_identifier(resource),
        TokenVersion::V2 => text(subject.resource, "appId").ok_or(IssueError::UnknownResource)?,
    };
    // Released SDKs check a token's expiry against their own wall clock, not the service clock.
    // `expires_in` is a duration from issuance: moving the service clock does not change the
    // duration in `expires_in`. `nbf`, `exp`, and the response's `not_before` and `expires_on`
    // are timestamps on the service clock: while the service clock is away from the host's, a
    // client that compares them with its own clock sees the token start or expire early or late.
    let not_before = now.saturating_sub(NOT_BEFORE_SKEW);
    let expires_on = now.saturating_add(lifetime);
    let mut claims = Map::new();
    claims.insert("aud".to_owned(), Value::from(audience));
    claims.insert("iss".to_owned(), Value::from(issuer));
    claims.insert("iat".to_owned(), Value::from(now));
    claims.insert("nbf".to_owned(), Value::from(not_before));
    claims.insert("exp".to_owned(), Value::from(expires_on));
    let client_claim = match version {
        TokenVersion::V1 => "appid",
        TokenVersion::V2 => "azp",
    };
    claims.insert(client_claim.to_owned(), Value::from(client_id));
    if requests_identity_type(subject.resource_application) {
        claims.insert("idtyp".to_owned(), Value::from("app"));
    }
    claims.insert("oid".to_owned(), Value::from(object_id));
    let roles = role_values(subject);
    if !roles.is_empty() {
        claims.insert("roles".to_owned(), Value::Array(roles));
    }
    claims.insert("sub".to_owned(), Value::from(object_id));
    claims.insert("tid".to_owned(), Value::from(tenant_id));
    claims.insert("ver".to_owned(), Value::from(version.claim()));
    Ok(AppTokenClaims {
        version,
        claims,
        client_id: client_id.to_owned(),
        lifetime,
        not_before,
        expires_on,
    })
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

fn requests_identity_type(resource_application: Option<&Value>) -> bool {
    resource_application
        .and_then(|application| application.pointer("/optionalClaims/accessToken"))
        .and_then(Value::as_array)
        .is_some_and(|claims| {
            claims
                .iter()
                .any(|claim| text(claim, "name") == Some("idtyp"))
        })
}

/// The `value` of each app role assigned on the resource, in the resource's declared order.
///
/// The default-access role (the all-zero ID) declares no value, so it adds nothing.
fn role_values(subject: &AppTokenSubject<'_>) -> Vec<Value> {
    let Some(resource_id) = text(subject.resource, "id") else {
        return Vec::new();
    };
    let assigned: BTreeSet<&str> = subject
        .assignments
        .iter()
        .filter(|assignment| text(assignment, "resourceId") == Some(resource_id))
        .filter_map(|assignment| text(assignment, "appRoleId"))
        .collect();
    let declared = subject
        .resource
        .get("appRoles")
        .and_then(Value::as_array)
        .filter(|roles| !roles.is_empty())
        .or_else(|| {
            subject
                .resource_application
                .and_then(|application| application.get("appRoles"))
                .and_then(Value::as_array)
        });
    let mut seen = BTreeSet::new();
    declared
        .into_iter()
        .flatten()
        .filter(|role| text(role, "id").is_some_and(|id| assigned.contains(id)))
        .filter_map(|role| text(role, "value"))
        .filter(|value| !value.is_empty() && seen.insert(*value))
        .map(Value::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use azure_double_provider::cloud::CloudProfile;
    use serde_json::{Value, json};

    use super::{
        AppTokenSubject, IssueError, NOT_BEFORE_SKEW, TokenVersion, app_token_claims,
        resource_identifier, v2_issuer,
    };

    const TENANT: &str = "8b0d3f1e-2c4a-4e6b-9d7f-1a3c5e7b9d0f";
    const ISSUER: &str = "https://login.local/8b0d3f1e-2c4a-4e6b-9d7f-1a3c5e7b9d0f/";
    const NOW: u64 = 1_800_000_000;
    const LIFETIME: u64 = 3_599;

    fn identity() -> Value {
        json!({
            "id": "4f2c6a8e-1b3d-4c5e-8f7a-9b0c1d2e3f40",
            "appId": "6a8c0e2f-4b6d-4f8a-9c1e-3d5f7a9b1c2e",
            "servicePrincipalType": "ManagedIdentity",
            "displayName": "synthetic-identity"
        })
    }

    fn vault() -> Value {
        json!({
            "id": "1c3e5a7b-9d0f-4b2c-8e4a-6f8b0d2c4e6a",
            "appId": "2d4f6b8a-0c1e-4d3f-9a5b-7c9e1f3a5b7d",
            "servicePrincipalNames": ["https://vault.local"],
            "appRoles": [
                {"id": "7e9a1c3b-5d6f-4a8b-9c0d-2e4f6a8b0c1d", "value": "Secrets.Read", "allowedMemberTypes": ["Application"]},
                {"id": "3b5d7f9a-1c2e-4f4a-8b6c-0d2e4f6a8c0e", "value": "Keys.Read", "allowedMemberTypes": ["Application"]}
            ]
        })
    }

    fn assignment(role: &str, resource: &str) -> Value {
        json!({
            "id": "q-synthetic",
            "principalId": "4f2c6a8e-1b3d-4c5e-8f7a-9b0c1d2e3f40",
            "resourceId": resource,
            "appRoleId": role
        })
    }

    fn claims_for(
        resource_sp: &Value,
        application: Option<&Value>,
        assignments: &[Value],
        resource: &str,
    ) -> Result<super::AppTokenClaims, IssueError> {
        let identity = identity();
        let subject = AppTokenSubject {
            identity: &identity,
            resource: resource_sp,
            resource_application: application,
            assignments,
        };
        app_token_claims(ISSUER, TENANT, resource, &subject, NOW, LIFETIME)
    }

    #[test]
    fn version_follows_the_resource_application() {
        assert_eq!(TokenVersion::of(None), TokenVersion::V1);
        assert_eq!(
            TokenVersion::of(Some(&json!({"api": {"requestedAccessTokenVersion": null}}))),
            TokenVersion::V1
        );
        assert_eq!(
            TokenVersion::of(Some(&json!({"api": {"requestedAccessTokenVersion": 1}}))),
            TokenVersion::V1
        );
        assert_eq!(
            TokenVersion::of(Some(&json!({"api": {"requestedAccessTokenVersion": 2}}))),
            TokenVersion::V2
        );
    }

    #[test]
    fn default_scope_names_the_resource() {
        assert_eq!(
            resource_identifier("https://vault.local/.default"),
            "https://vault.local"
        );
        assert_eq!(
            resource_identifier("https://management.local//.default"),
            "https://management.local/"
        );
        assert_eq!(
            resource_identifier("https://management.local/"),
            "https://management.local/"
        );
    }

    #[test]
    fn version_one_tokens_name_the_requested_resource_and_the_identity() {
        let vault = vault();
        let issued = claims_for(&vault, None, &[], "https://vault.local/.default").expect("claims");
        let claims = &issued.claims;
        assert_eq!(issued.version, TokenVersion::V1);
        assert_eq!(claims["ver"], "1.0");
        assert_eq!(claims["aud"], "https://vault.local");
        assert_eq!(claims["iss"], ISSUER);
        assert_eq!(claims["tid"], TENANT);
        assert_eq!(claims["oid"], "4f2c6a8e-1b3d-4c5e-8f7a-9b0c1d2e3f40");
        assert_eq!(claims["sub"], "4f2c6a8e-1b3d-4c5e-8f7a-9b0c1d2e3f40");
        assert_eq!(claims["appid"], "6a8c0e2f-4b6d-4f8a-9c1e-3d5f7a9b1c2e");
        assert!(claims.get("azp").is_none());
        assert!(claims.get("roles").is_none());
        assert!(claims.get("idtyp").is_none());
        assert!(claims.get("xms_mirid").is_none());
    }

    #[test]
    fn version_two_tokens_use_the_resource_application_id() {
        let vault = vault();
        let application = json!({"appId": "2d4f6b8a-0c1e-4d3f-9a5b-7c9e1f3a5b7d", "api": {"requestedAccessTokenVersion": 2}});
        let issued =
            claims_for(&vault, Some(&application), &[], "https://vault.local").expect("claims");
        assert_eq!(issued.claims["ver"], "2.0");
        assert_eq!(issued.claims["aud"], "2d4f6b8a-0c1e-4d3f-9a5b-7c9e1f3a5b7d");
        assert_eq!(issued.claims["azp"], "6a8c0e2f-4b6d-4f8a-9c1e-3d5f7a9b1c2e");
        assert!(issued.claims.get("appid").is_none());
    }

    #[test]
    fn lifetime_claims_and_response_agree() {
        let vault = vault();
        let issued = claims_for(&vault, None, &[], "https://vault.local").expect("claims");
        assert_eq!(issued.claims["iat"], NOW);
        assert_eq!(issued.claims["nbf"], NOW - NOT_BEFORE_SKEW);
        assert_eq!(issued.claims["exp"], NOW + LIFETIME);
        let response =
            issued.response("header.payload.signature".to_owned(), "https://vault.local");
        assert_eq!(response.token_type, "Bearer");
        assert_eq!(response.expires_in, LIFETIME);
        assert_eq!(response.ext_expires_in, LIFETIME);
        assert_eq!(response.expires_on, NOW + LIFETIME);
        assert_eq!(response.not_before, NOW - NOT_BEFORE_SKEW);
        assert_eq!(response.resource, "https://vault.local");
        assert_eq!(response.client_id, "6a8c0e2f-4b6d-4f8a-9c1e-3d5f7a9b1c2e");
    }

    #[test]
    fn roles_carry_assigned_values_on_the_resource_only() {
        let vault = vault();
        let resource_id = "1c3e5a7b-9d0f-4b2c-8e4a-6f8b0d2c4e6a";
        let assignments = [
            assignment("3b5d7f9a-1c2e-4f4a-8b6c-0d2e4f6a8c0e", resource_id),
            assignment("7e9a1c3b-5d6f-4a8b-9c0d-2e4f6a8b0c1d", resource_id),
            assignment("7e9a1c3b-5d6f-4a8b-9c0d-2e4f6a8b0c1d", resource_id),
            assignment("00000000-0000-0000-0000-000000000000", resource_id),
            assignment("7e9a1c3b-5d6f-4a8b-9c0d-2e4f6a8b0c1d", "another-resource"),
        ];
        let issued = claims_for(&vault, None, &assignments, "https://vault.local").expect("claims");
        assert_eq!(issued.claims["roles"], json!(["Secrets.Read", "Keys.Read"]));
    }

    #[test]
    fn roles_fall_back_to_the_resource_application() {
        let mut vault = vault();
        let roles = vault["appRoles"].take();
        let application = json!({"appRoles": roles});
        let assignments = [assignment(
            "3b5d7f9a-1c2e-4f4a-8b6c-0d2e4f6a8c0e",
            "1c3e5a7b-9d0f-4b2c-8e4a-6f8b0d2c4e6a",
        )];
        let issued = claims_for(
            &vault,
            Some(&application),
            &assignments,
            "https://vault.local",
        )
        .expect("claims");
        assert_eq!(issued.claims["roles"], json!(["Keys.Read"]));
    }

    #[test]
    fn identity_type_appears_only_when_the_resource_requests_it() {
        let vault = vault();
        let application = json!({"optionalClaims": {"accessToken": [{"name": "idtyp"}]}});
        let issued =
            claims_for(&vault, Some(&application), &[], "https://vault.local").expect("claims");
        assert_eq!(issued.claims["idtyp"], "app");
    }

    #[test]
    fn only_managed_identities_receive_tokens() {
        let vault = vault();
        let mut identity = identity();
        identity["servicePrincipalType"] = json!("Application");
        let subject = AppTokenSubject {
            identity: &identity,
            resource: &vault,
            resource_application: None,
            assignments: &[],
        };
        assert_eq!(
            app_token_claims(
                ISSUER,
                TENANT,
                "https://vault.local",
                &subject,
                NOW,
                LIFETIME
            ),
            Err(IssueError::NotManagedIdentity)
        );
        let incomplete = json!({"id": "4f2c6a8e-1b3d-4c5e-8f7a-9b0c1d2e3f40", "servicePrincipalType": "ManagedIdentity"});
        let subject = AppTokenSubject {
            identity: &incomplete,
            ..subject
        };
        assert_eq!(
            app_token_claims(
                ISSUER,
                TENANT,
                "https://vault.local",
                &subject,
                NOW,
                LIFETIME
            ),
            Err(IssueError::UnknownIdentity)
        );
    }

    #[test]
    fn version_two_resources_need_an_application_id() {
        let mut vault = vault();
        vault.as_object_mut().expect("object").remove("appId");
        let application = json!({"api": {"requestedAccessTokenVersion": 2}});
        assert_eq!(
            claims_for(&vault, Some(&application), &[], "https://vault.local"),
            Err(IssueError::UnknownResource)
        );
    }

    fn metadata_issuer(route: &'static str, path: &str) -> Value {
        let directory = std::sync::Arc::new(azure_double_directory::Directory::new());
        let document = json!({"organization": {"id": TENANT}});
        directory
            .import(document.as_object().expect("object"), None)
            .expect("tenant imports");
        let provider = crate::Entra::new(directory);
        let request: azure_double_provider::Request =
            azure_double_provider::http::Request::builder()
                .uri(path)
                .body(azure_double_provider::Bytes::new())
                .expect("request builds");
        let origins = azure_double_provider::Origins::new(vec![(
            azure_double_provider::Host::Authority,
            "https://login.local/".to_owned(),
        )]);
        let response = azure_double_provider::Provider::handle(
            &provider,
            &azure_double_provider::Call::new(
                route,
                &[("tenant", TENANT.to_owned())],
                &request,
                &origins,
                &azure_double_provider::Gate::standard(),
            ),
        );
        let document: Value = serde_json::from_slice(response.body()).expect("JSON");
        document["issuer"].clone()
    }

    #[test]
    fn version_two_issuer_matches_the_published_metadata() {
        assert_eq!(
            metadata_issuer(
                "discovery",
                &format!("/{TENANT}/v2.0/.well-known/openid-configuration")
            ),
            v2_issuer("https://login.local/", TENANT)
        );
    }

    #[test]
    fn version_one_issuer_matches_the_published_metadata() {
        assert_eq!(
            metadata_issuer(
                "discovery-v1",
                &format!("/{TENANT}/.well-known/openid-configuration")
            ),
            CloudProfile::public().v1_issuer(TENANT)
        );
        assert_eq!(
            TokenVersion::V1.issuer(&CloudProfile::public(), "https://login.local/", TENANT),
            format!("https://sts.windows.net/{TENANT}/")
        );
        assert_eq!(
            TokenVersion::V2.issuer(&CloudProfile::public(), "https://login.local/", TENANT),
            v2_issuer("https://login.local/", TENANT)
        );
    }
}
