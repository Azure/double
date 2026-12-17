//! Bearer validation using the authority's published v2 discovery document and keys.

use std::collections::BTreeSet;

use azure_double_directory::Collection;
use azure_double_provider::{Call, Host, Response, http::StatusCode};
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
    let resource = vault.audience(call);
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

pub(crate) fn authorize(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    now: i64,
) -> Result<(), Response> {
    let principal = validate(vault, call, configuration, now)
        .ok_or_else(|| challenge(vault, call, configuration))?;
    let permission = match call.route {
        "set-secret" | "update-secret" => "set",
        "get-secret" | "get-secret-version" | "get-deleted" => "get",
        "list-secrets" | "list-secret-versions" | "list-deleted" => "list",
        "delete-secret" => "delete",
        "recover-secret" => "recover",
        "purge-secret" => "purge",
        "backup-secret" => "backup",
        "restore-secret" => "restore",
        _ => return Err(challenge(vault, call, configuration)),
    };
    let allowed = configuration["grants"].as_object().is_some_and(|grants| {
        principal.iter().any(|id| {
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
        Ok(())
    } else {
        Err(vault.response(
            StatusCode::FORBIDDEN,
            &json!({"error":{"code":"Forbidden","message":"The caller lacks the operation permission."}}),
        ))
    }
}

fn validate(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    now: i64,
) -> Option<BTreeSet<String>> {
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
    let audience = vault.audience(call);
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
    // A vault the operator configured names its authority; a vault created through the Resource
    // Manager trusts the sign-in authority Azure Double runs.
    let fetch = |url: &str| {
        if configuration["authority"].is_string() {
            authority::fetch(
                &vault.authority_cache,
                url,
                configuration["authorityCertificate"].as_str(),
                now,
            )
        } else {
            authority::fetch_own(&vault.authority_cache, call.origins, url, now)
        }
    };
    let metadata = fetch(&format!(
        "{}/{tenant_id}/v2.0/.well-known/openid-configuration",
        origin.trim_end_matches('/')
    ))
    .ok()?;
    let issuer = match claims["ver"].as_str()? {
        "2.0" => metadata["issuer"].as_str()?.to_owned(),
        "1.0" => format!("https://sts.windows.net/{tenant_id}/"),
        _ => return None,
    };
    if claims["iss"] != issuer {
        return None;
    }
    let keys = fetch(metadata["jwks_uri"].as_str()?).ok()?;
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
    Some(principals)
}
