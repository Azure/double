//! Bearer validation using the authority's published v2 discovery document and keys.

use std::collections::BTreeSet;

use azure_double_directory::Collection;
use azure_double_provider::{
    Call, Host, Principal, Refusal, Response, Stage, Verdict, http::StatusCode,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use serde_json::{Value, json};

use crate::{KeyVault, authority};

/// The Microsoft Entra application id that is an accepted alias for any vault's own audience, the
/// same alias the real service accepts alongside `https://vault.azure.net` for tokens requested
/// through the legacy resource id.
const AUDIENCE_ALIAS: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";

pub(crate) fn challenge(vault: &KeyVault, call: &Call<'_>, configuration: &Value) -> Response {
    let origin = configuration["authority"]
        .as_str()
        .or_else(|| call.origins.get(Host::Authority))
        .unwrap_or("http://localhost/");
    let tenant = configuration["tenant"].as_str().unwrap_or("common");
    let resource = KeyVault::audience(call);
    let mut response = vault.response(
        StatusCode::UNAUTHORIZED,
        &json!({"error":{"code":"Unauthorized","message":"The bearer token was not accepted."}}),
    );
    let challenge = format!(
        "Bearer authorization=\"{}{tenant}\", resource=\"{resource}\", scope=\"{resource}/.default\"",
        origin.trim_end_matches('/').to_owned() + "/"
    );
    response.headers_mut().insert(
        azure_double_provider::http::header::WWW_AUTHENTICATE,
        challenge
            .parse()
            .expect("validated local authority and tenant"),
    );
    response
}

/// Key Vault's own checks of a request: the bearer token first, then the route's permission, then
/// the caller's grants, in the order the vault has always run them.
///
/// It returns the action it judged, which is the permission's name or, for a route no permission
/// covers, the route, and what the checks concluded as a [`Verdict`]. The caller answers as the
/// authorization point decides.
pub(crate) fn judge<'a>(
    vault: &KeyVault,
    call: &Call<'a>,
    configuration: &Value,
    now: i64,
) -> (&'a str, Verdict) {
    let permission = permission_for(call.route);
    let action = permission.unwrap_or(call.route);
    let unauthenticated = || {
        let response = challenge(vault, call, configuration);
        refused(configuration, response, Stage::Authentication)
    };
    let Some(caller) = validate(vault, call, configuration, now) else {
        return (action, unauthenticated());
    };
    let Some(permission) = permission else {
        return (action, unauthenticated());
    };
    let allowed = configuration["grants"].as_object().is_some_and(|grants| {
        caller.principals.iter().any(|id| {
            grants
                .get(id)
                .and_then(Value::as_array)
                .is_some_and(|permissions| {
                    permissions
                        .iter()
                        .any(|value| value.as_str() == Some(permission))
                })
        })
    });
    if allowed {
        let principal = Principal::verified(caller.object_id, Some(caller.tenant_id));
        return (action, Verdict::Accepted(principal));
    }
    let response = vault.response(
        StatusCode::FORBIDDEN,
        &json!({"error":{"code":"Forbidden","message":"The caller lacks the operation permission."}}),
    );
    (
        action,
        refused(configuration, response, Stage::Authorization),
    )
}

/// A refusal that the authorization point may override. The request then runs as the synthetic
/// principal of the vault's tenant.
fn refused(configuration: &Value, response: Response, stage: Stage) -> Verdict {
    Verdict::Refused(Refusal {
        response,
        stage,
        accept_all: Some(Principal::accept_all(
            configuration["tenant"].as_str().map(str::to_owned),
        )),
    })
}

/// The permission that a vault grant names for `route`, or `None` for a route no permission
/// covers.
fn permission_for(route: &str) -> Option<&'static str> {
    Some(match route {
        "set-secret" | "update-secret" => "set",
        "get-secret" | "get-secret-version" | "get-deleted" => "get",
        "list-secrets" | "list-secret-versions" | "list-deleted" => "list",
        "delete-secret" => "delete",
        "recover-secret" => "recover",
        "purge-secret" => "purge",
        "backup-secret" => "backup",
        "restore-secret" => "restore",
        _ => return None,
    })
}

/// The caller that a valid bearer token names.
struct Caller {
    /// The object ID of the user or service principal.
    object_id: String,
    /// The tenant the token was issued for.
    tenant_id: String,
    /// The caller's object ID and the object ID of each group it belongs to, which is what the
    /// vault's grants name.
    principals: BTreeSet<String>,
}

fn validate(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    now: i64,
) -> Option<Caller> {
    let token = call.request.headers().get("authorization")?.to_str().ok()?;
    let (scheme, token) = token.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("Bearer") {
        return None;
    }
    let mut parts = token.split('.');
    let header = parts.next()?;
    let payload = parts.next()?;
    let signature = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
    if parts.next().is_some() {
        return None;
    }
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header).ok()?).ok()?;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    let audience = KeyVault::audience(call);
    if header["alg"] != "RS256"
        || claims["tid"].as_str()? != configuration["tenant"].as_str()?
        || !matches!(claims["aud"].as_str(), Some(aud) if aud == audience || aud == AUDIENCE_ALIAS)
        || claims["exp"].as_i64()? <= now
        || claims["nbf"].as_i64()? > now
    {
        return None;
    }
    let tenant_id = claims["tid"].as_str()?;
    let origin = configuration["authority"]
        .as_str()
        .or_else(|| call.origins.get(Host::Authority))?;
    let metadata = authority::fetch(
        &vault.authority_cache,
        &format!(
            "{}/{tenant_id}/v2.0/.well-known/openid-configuration",
            origin.trim_end_matches('/')
        ),
        configuration["authorityCertificate"].as_str(),
        now,
    )
    .ok()?;
    let issuer = match claims["ver"].as_str()? {
        "2.0" => metadata["issuer"].as_str()?.to_owned(),
        "1.0" => format!("https://sts.windows.net/{tenant_id}/"),
        _ => return None,
    };
    if claims["iss"] != issuer {
        return None;
    }
    let keys = authority::fetch(
        &vault.authority_cache,
        metadata["jwks_uri"].as_str()?,
        configuration["authorityCertificate"].as_str(),
        now,
    )
    .ok()?;
    let key = keys["keys"].as_array()?.iter().find(|key| {
        key["kid"] == header["kid"]
            && key["kty"] == "RSA"
            && key.get("use").is_none_or(|value| value == "sig")
            && key.get("alg").is_none_or(|value| value == "RS256")
    })?;
    let modulus = URL_SAFE_NO_PAD.decode(key["n"].as_str()?).ok()?;
    let exponent = URL_SAFE_NO_PAD.decode(key["e"].as_str()?).ok()?;
    let signed = token.rsplit_once('.')?.0;
    RsaPublicKeyComponents {
        n: &modulus,
        e: &exponent,
    }
    .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &signature)
    .ok()?;
    let tenant = vault.directory.tenant(tenant_id)?;
    let object_id = claims["oid"].as_str()?;
    let principal = if let Some(user) = tenant.user(object_id) {
        user
    } else {
        let app_id = if claims["ver"] == "1.0" {
            claims["appid"].as_str()?
        } else {
            claims["azp"].as_str()?
        };
        let service_principal = tenant.service_principal_by_app_id(app_id)?;
        if !service_principal.id().eq_ignore_ascii_case(object_id) {
            return None;
        }
        service_principal
    };
    let mut principals = BTreeSet::from([principal.id().to_owned()]);
    for group in tenant.resources(Collection::Groups) {
        if tenant
            .members(group.id())
            .iter()
            .any(|member| member == principal.id())
        {
            principals.insert(group.id().to_owned());
        }
    }
    Some(Caller {
        object_id: principal.id().to_owned(),
        tenant_id: tenant_id.to_owned(),
        principals,
    })
}
