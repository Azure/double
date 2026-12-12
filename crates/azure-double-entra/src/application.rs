//! Resource selection and application permissions for client credentials.

use super::{
    Call, DirectoryRead, Entra, HashMap, Host, Response, StatusCode, TenantRead, Value, error,
    form, json, json_response, text, value,
};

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
        let mut claims = json!({
            "iss":format!("{origin}{tenant_id}/v2.0"),"aud":text(resource.graph(),"appId"),
            "iat":now,"nbf":now,"exp":now+3600,"tid":tenant_id,"oid":principal.id(),
            "sub":principal.id(),"azp":client,"ver":"2.0"
        });
        if !roles.is_empty() {
            claims["roles"] = json!(roles);
        }
        let application = tenant.application_by_app_id(text(resource.graph(), "appId"));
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
