//! Resource selection and application permissions for client credentials.

use super::{
    AppTokenIssuer, AppTokenRequest, Call, DirectoryRead, Entra, HashMap, Host, IssueError,
    Response, StatusCode, TenantRead, TokenResponse, Value, error, form,
    issuance::{AppTokenSubject, TokenVersion, app_token_claims, resource_identifier},
    json, json_response, text, value, versions,
};

/// Seconds an app-only token from [`AppTokenIssuer`] lives.
const APP_TOKEN_LIFETIME: u64 = 3600;

impl<D: DirectoryRead> Entra<D> {
    pub(super) fn application_token(
        &self,
        call: &Call<'_>,
        tenant: &D::Tenant,
        fields: &HashMap<String, String>,
        now: u64,
    ) -> Result<Response, String> {
        let scope = value(fields, "scope");
        let Some(name) = scope
            .strip_suffix("/.default")
            .filter(|name| !name.is_empty() && !scope.chars().any(char::is_whitespace))
        else {
            return Ok(error(
                "invalid_scope",
                "Use one resource's /.default scope.",
                now,
            ));
        };
        let Some(resource) = tenant.service_principal_by_name(name) else {
            return Ok(error("invalid_scope", "The resource is not imported.", now));
        };
        let client = value(fields, "client_id");
        let Some(principal) = tenant.service_principal_by_app_id(client) else {
            return Ok(error(
                "invalid_client",
                "The client service principal is not imported.",
                now,
            ));
        };
        let assignments = tenant.app_role_assignments_for(principal.id(), resource.id());
        if assignments.is_empty()
            && resource.graph().get("appRoleAssignmentRequired") == Some(&Value::Bool(true))
        {
            return Ok(error(
                "access_denied",
                "The resource requires an application assignment.",
                now,
            ));
        }
        let roles: std::collections::BTreeSet<&str> = resource
            .graph()
            .get("appRoles")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|role| role.get("isEnabled") != Some(&Value::Bool(false)))
            .filter(|role| {
                assignments.iter().any(|assignment| {
                    role.get("id").and_then(Value::as_str)
                        == assignment.graph().get("appRoleId").and_then(Value::as_str)
                })
            })
            .filter_map(|role| role.get("value").and_then(Value::as_str))
            .collect();
        let tenant_id = text(tenant.graph(), "id");
        let origin = call
            .origins
            .get(Host::Authority)
            .ok_or("The authority origin is unavailable.")?;
        let app_id = text(resource.graph(), "appId");
        let version = versions::requested(tenant, app_id);
        let mut claims = json!({
            "iss":version.issuer(origin,tenant_id),
            "iat":now,"nbf":now,"exp":now+3600,"tid":tenant_id,"oid":principal.id(),
            "sub":principal.id(),"ver":version.claim()
        });
        match version {
            // Version 1.0 tokens name the resource as requested, and the client in `appid`.
            TokenVersion::V1 => {
                claims["aud"] = json!(name);
                claims["appid"] = json!(client);
            }
            TokenVersion::V2 => {
                claims["aud"] = json!(app_id);
                claims["azp"] = json!(client);
            }
        }
        if !roles.is_empty() {
            claims["roles"] = json!(roles);
        }
        let application = tenant.application_by_app_id(app_id);
        if application.is_some_and(|app| {
            app.graph()
                .get("optionalClaims")
                .and_then(|optional| optional.get("accessToken"))
                .and_then(Value::as_array)
                .is_some_and(|claims| {
                    claims
                        .iter()
                        .any(|claim| claim.get("name").and_then(Value::as_str) == Some("idtyp"))
                })
        }) {
            claims["idtyp"] = json!("app");
        }
        Ok(json_response(
            StatusCode::OK,
            &json!({
                "token_type":"Bearer","expires_in":3600,
                "access_token":self.key(tenant_id)?.sign(&claims)?
            }),
        ))
    }
}

impl<D: DirectoryRead> AppTokenIssuer for Entra<D> {
    fn issue_app_token(&self, request: &AppTokenRequest<'_>) -> Result<TokenResponse, IssueError> {
        let tenant = self
            .directory
            .tenant(request.tenant_id)
            .ok_or(IssueError::UnknownTenant)?;
        let tenant_id = text(tenant.graph(), "id");
        let identity = tenant
            .service_principal(request.service_principal_id)
            .ok_or(IssueError::UnknownIdentity)?;
        let resource = tenant
            .service_principal_by_name(resource_identifier(request.resource))
            .ok_or(IssueError::UnknownResource)?;
        let application = tenant
            .application_by_app_id(text(resource.graph(), "appId"))
            .map(|application| Value::Object(application.graph().clone()));
        let assignments: Vec<Value> = tenant
            .app_role_assignments_for(identity.id(), resource.id())
            .into_iter()
            .map(|assignment| Value::Object(assignment.graph().clone()))
            .collect();
        let identity = Value::Object(identity.graph().clone());
        let resource = Value::Object(resource.graph().clone());
        let subject = AppTokenSubject {
            identity: &identity,
            resource: &resource,
            resource_application: application.as_ref(),
            assignments: &assignments,
        };
        let token_issuer =
            TokenVersion::of(application.as_ref()).issuer(request.authority, tenant_id);
        let issued = app_token_claims(
            &token_issuer,
            tenant_id,
            request.resource,
            &subject,
            request.now,
            APP_TOKEN_LIFETIME,
        )?;
        #[expect(
            clippy::map_err_ignore,
            reason = "IssueError is a copyable contract type; key generation and signing faults are internal to the authority"
        )]
        let token = self
            .key(tenant_id)
            .and_then(|key| key.sign(&Value::Object(issued.claims.clone())))
            .map_err(|_| IssueError::Signing)?;
        Ok(issued.response(token, request.resource))
    }
}

pub(super) fn instance(call: &Call<'_>, now: u64) -> Response {
    let fields = form(call.request.uri().query().unwrap_or_default());
    let Some(origin) = call.origins.get(Host::Authority) else {
        return error("server_error", "The authority origin is unavailable.", now);
    };
    let endpoint = value(&fields, "authorization_endpoint");
    // Restrict discovery to this configured authority, never a request-supplied cloud origin.
    let Some(path) = endpoint.strip_prefix(&origin.to_string()) else {
        return error(
            "invalid_request",
            "The authorization endpoint must use the configured authority.",
            now,
        );
    };
    let Some(tenant) = path
        .strip_suffix("/oauth2/v2.0/authorize")
        .filter(|tenant| !tenant.is_empty() && !tenant.contains('/'))
    else {
        return error(
            "invalid_request",
            "The authorization endpoint is invalid.",
            now,
        );
    };
    if value(&fields, "api-version") != "1.1" {
        return error(
            "invalid_request",
            "Use instance discovery api-version 1.1.",
            now,
        );
    }
    let host = origin.to_string();
    let host = host
        .trim_end_matches('/')
        .split("://")
        .nth(1)
        .unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default();
    json_response(
        StatusCode::OK,
        &json!({
            "tenant_discovery_endpoint":format!("{origin}{tenant}/v2.0/.well-known/openid-configuration"),
            "metadata":[{"preferred_network":host,"preferred_cache":host,"aliases":[host]}]
        }),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use azure_double_directory::Directory;
    use azure_double_provider::{Bytes, Call, Host, Origins, Provider as _, Request, http};
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use ring::signature;
    use serde_json::{Value, json};

    use crate::{AppTokenIssuer as _, AppTokenRequest, Entra, IssueError};

    const AUTHORITY: &str = "https://login.local/";
    const TENANT: &str = "8b0d3f1e-2c4a-4e6b-9d7f-1a3c5e7b9d0f";
    const IDENTITY: &str = "a1a1a1a1-a1a1-4a1a-8a1a-a1a1a1a1a1a1";
    const IDENTITY_APP: &str = "b2b2b2b2-b2b2-4b2b-8b2b-b2b2b2b2b2b2";
    const WORKLOAD: &str = "c3c3c3c3-c3c3-4c3c-8c3c-c3c3c3c3c3c3";
    const VAULT: &str = "d4d4d4d4-d4d4-4d4d-8d4d-d4d4d4d4d4d4";
    const ROLE: &str = "e5e5e5e5-e5e5-4e5e-8e5e-e5e5e5e5e5e5";
    const API: &str = "f6f6f6f6-f6f6-4f6f-8f6f-f6f6f6f6f6f6";
    const NOW: u64 = 1_800_000_000;

    fn authority() -> Entra {
        let directory = Arc::new(Directory::new());
        let document = json!({
            "organization": {"id": TENANT},
            "applications": [{"id": "0a0a0a0a-0a0a-40a0-80a0-0a0a0a0a0a0a", "appId": API,
                "api": {"requestedAccessTokenVersion": 2}}],
            "servicePrincipals": [
                {"id": IDENTITY, "appId": IDENTITY_APP, "servicePrincipalType": "ManagedIdentity"},
                {"id": WORKLOAD, "appId": WORKLOAD, "servicePrincipalType": "Application"},
                {"id": VAULT, "appId": VAULT, "servicePrincipalNames": ["https://vault.local"],
                    "appRoles": [{"id": ROLE, "value": "Secrets.Read",
                        "allowedMemberTypes": ["Application"], "isEnabled": true}]},
                {"id": API, "appId": API, "servicePrincipalNames": ["api://synthetic"]}
            ],
            "appRoleAssignments": [{"id": "vault-reader", "principalId": IDENTITY,
                "resourceId": VAULT, "appRoleId": ROLE}]
        });
        directory
            .import(document.as_object().expect("object"), None)
            .expect("tenant imports");
        Entra::new(directory)
    }

    fn request<'a>(identity: &'a str, resource: &'a str) -> AppTokenRequest<'a> {
        AppTokenRequest {
            authority: AUTHORITY,
            tenant_id: TENANT,
            service_principal_id: identity,
            resource,
            now: NOW,
        }
    }

    /// Verifies the token with the key the authority publishes and returns its claims.
    fn verified(entra: &Entra, token: &str) -> Value {
        let request: Request = http::Request::builder()
            .uri(format!("/{TENANT}/discovery/v2.0/keys"))
            .body(Bytes::new())
            .expect("request builds");
        let origins = Origins::new(vec![(Host::Authority, AUTHORITY.to_owned())]);
        let response = entra.handle(&Call {
            route: "keys",
            params: &[("tenant", TENANT.to_owned())],
            request: &request,
            origins: &origins,
        });
        let keys: Value = serde_json::from_slice(response.body()).expect("JWKS");
        let parts: Vec<_> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).expect("base64url");
        let header: Value = serde_json::from_slice(&decode(parts[0])).expect("header");
        assert_eq!(header["alg"], "RS256");
        let key = keys["keys"]
            .as_array()
            .expect("keys")
            .iter()
            .find(|key| key["kid"] == header["kid"])
            .expect("published key");
        signature::RsaPublicKeyComponents {
            n: decode(key["n"].as_str().expect("modulus")),
            e: decode(key["e"].as_str().expect("exponent")),
        }
        .verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            format!("{}.{}", parts[0], parts[1]).as_bytes(),
            &decode(parts[2]),
        )
        .expect("signature verifies with the published key");
        serde_json::from_slice(&decode(parts[1])).expect("claims")
    }

    #[test]
    fn issues_a_version_one_token_for_a_resource_without_a_requested_version() {
        let entra = authority();
        let response = entra
            .issue_app_token(&request(IDENTITY, "https://vault.local/.default"))
            .expect("token issues");
        assert_eq!(response.token_type, "Bearer");
        assert_eq!(response.expires_in, 3600);
        assert_eq!(response.ext_expires_in, 3600);
        assert_eq!(response.expires_on, NOW + 3600);
        assert_eq!(response.not_before, NOW - 300);
        assert_eq!(response.resource, "https://vault.local/.default");
        assert_eq!(response.client_id, IDENTITY_APP);
        let claims = verified(&entra, &response.access_token);
        assert_eq!(claims["iss"], format!("https://sts.windows.net/{TENANT}/"));
        assert_eq!(claims["aud"], "https://vault.local");
        assert_eq!(claims["appid"], IDENTITY_APP);
        assert_eq!(claims.get("azp"), None);
        assert_eq!(claims["oid"], IDENTITY);
        assert_eq!(claims["sub"], IDENTITY);
        assert_eq!(claims["tid"], TENANT);
        assert_eq!(claims["roles"], json!(["Secrets.Read"]));
        assert_eq!(claims["ver"], "1.0");
        assert_eq!(claims["iat"], NOW);
        assert_eq!(claims["nbf"], NOW - 300);
        assert_eq!(claims["exp"], NOW + 3600);
    }

    #[test]
    fn issues_a_version_two_token_when_the_resource_requests_it() {
        let entra = authority();
        let response = entra
            .issue_app_token(&request(IDENTITY, "api://synthetic"))
            .expect("token issues");
        let claims = verified(&entra, &response.access_token);
        assert_eq!(claims["iss"], format!("{AUTHORITY}{TENANT}/v2.0"));
        assert_eq!(claims["aud"], API);
        assert_eq!(claims["azp"], IDENTITY_APP);
        assert_eq!(claims.get("appid"), None);
        assert_eq!(claims.get("roles"), None);
        assert_eq!(claims["ver"], "2.0");
        assert_eq!(response.resource, "api://synthetic");
    }

    #[test]
    fn declines_requests_the_tenant_cannot_resolve() {
        let entra = authority();
        let other = AppTokenRequest {
            tenant_id: "00000000-0000-4000-8000-000000000001",
            ..request(IDENTITY, "https://vault.local")
        };
        assert_eq!(
            entra.issue_app_token(&other),
            Err(IssueError::UnknownTenant)
        );
        assert_eq!(
            entra.issue_app_token(&request(
                "00000000-0000-4000-8000-000000000002",
                "https://vault.local"
            )),
            Err(IssueError::UnknownIdentity)
        );
        assert_eq!(
            entra.issue_app_token(&request(WORKLOAD, "https://vault.local")),
            Err(IssueError::NotManagedIdentity)
        );
        assert_eq!(
            entra.issue_app_token(&request(IDENTITY, "https://unknown.example")),
            Err(IssueError::UnknownResource)
        );
        let issued = entra
            .issue_app_token(&request(IDENTITY, "https://vault.local"))
            .expect("a managed identity with an assignment receives a token");
        assert_eq!(issued.resource, "https://vault.local");
    }
}
