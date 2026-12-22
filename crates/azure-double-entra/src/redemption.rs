//! The token endpoint at a tenant: client authentication, and the delegated grants it redeems.

use std::collections::HashMap;

use azure_double_provider::{Call, Host, Response, http::StatusCode, secret::opaque};
use azure_double_state::Precondition;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::digest;
use serde_json::json;

use super::{
    DirectoryRead, Entra, Grant, TenantRead, assertions, form_body,
    issuance::{TokenVersion, v2_issuer},
    requests_client_info,
    respond::{error, json_response, unknown_client},
    scopes::{consented, delegated},
    tenancy, text, unsupported_claims, value, versions,
};

/// The refusal of a request whose `claims` parameter asks for more than client capabilities,
/// which the authority doesn't evaluate.
pub(super) fn claims_refused(fields: &HashMap<String, String>, now: u64) -> Option<Response> {
    unsupported_claims(value(fields, "claims")).then(|| {
        error(
            "unsupported_operation",
            "The claims parameter may only declare client capabilities.",
            now,
        )
    })
}

impl<D: DirectoryRead> Entra<D> {
    pub(super) fn token(
        &self,
        call: &Call<'_>,
        tenant: &D::Tenant,
        now: u64,
    ) -> Result<Response, String> {
        let fields = match form_body(call, now) {
            Ok(fields) => fields,
            Err(refused) => return Ok(refused),
        };
        let client = value(&fields, "client_id");
        let Some(registration) = tenancy::registration(&*self.directory, tenant, client) else {
            return Ok(unknown_client(client, now));
        };
        let authentication =
            assertions::authenticate(registration.holder(tenant), &fields, call, now)?;
        if let Some(refused) = authentication.refusal(now) {
            return Ok(refused);
        }
        if let Some(refused) = claims_refused(&fields, now) {
            return Ok(refused);
        }
        if value(&fields, "grant_type") == "client_credentials" {
            return self.application_token(call, tenant, &fields, now);
        }
        self.redeem(call, Some(tenant), &fields, now)
    }

    /// Redeems an authorization code or refresh token for an authenticated client.
    ///
    /// `requested` is the tenant the request names, which must be the grant's. At an alias it is
    /// `None`, and the grant's tenant, the signed-in user's home, redeems it.
    pub(super) fn redeem(
        &self,
        call: &Call<'_>,
        requested: Option<&D::Tenant>,
        fields: &HashMap<String, String>,
        now: u64,
    ) -> Result<Response, String> {
        let code = value(fields, "grant_type") == "authorization_code";
        let (store, token) = match value(fields, "grant_type") {
            "authorization_code" => (&self.codes, value(fields, "code")),
            "refresh_token" => (&self.refresh, value(fields, "refresh_token")),
            _ => {
                return Ok(error(
                    "unsupported_operation",
                    "This grant is unsupported. Use authorization_code or refresh_token.",
                    now,
                ));
            }
        };
        let Some(entry) = store.get(token) else {
            return Ok(error(
                "invalid_grant",
                "The grant is unknown or already redeemed.",
                now,
            ));
        };
        let grant = &entry.value;
        let resolved;
        let tenant = if let Some(tenant) = requested {
            tenant
        } else {
            resolved = self.directory.tenant(&grant.tenant);
            match resolved.as_deref() {
                Some(tenant) => tenant,
                None => {
                    return Ok(error(
                        "invalid_grant",
                        "The grant's tenant is no longer imported.",
                        now,
                    ));
                }
            }
        };
        if !grant.matches(tenant, fields, now) {
            return Ok(error(
                "invalid_grant",
                "The grant binding or lifetime is invalid.",
                now,
            ));
        }
        if !value(fields, "scope").is_empty()
            && value(fields, "scope").split_whitespace().any(|scope| {
                !grant
                    .scopes
                    .split_whitespace()
                    .any(|allowed| scope == allowed)
            })
        {
            return Ok(error(
                "invalid_scope",
                "The requested scope exceeds the grant.",
                now,
            ));
        }
        if !consented(
            tenant,
            value(fields, "client_id"),
            &grant.user,
            &grant.scopes,
            call.origins.cloud(),
        ) {
            return Ok(error(
                "invalid_grant",
                "The delegated consent is no longer available.",
                now,
            ));
        }
        if code
            && store
                .delete(token, Precondition::Matches(entry.version))
                .is_err()
        {
            return Ok(error(
                "invalid_grant",
                "The grant was already redeemed.",
                now,
            ));
        }
        self.tokens(call, tenant, grant, now, fields)
    }

    /// Issues the tokens for a redeemed authorization code or refresh token. Only the code's
    /// redemption issues an ID token, and only a request carrying `client_info=1` receives the
    /// home account identifiers MSAL.NET caches the account under.
    fn tokens(
        &self,
        call: &Call<'_>,
        tenant: &D::Tenant,
        grant: &Grant,
        now: u64,
        fields: &HashMap<String, String>,
    ) -> Result<Response, String> {
        let initial = value(fields, "grant_type") == "authorization_code";
        let origin = call
            .origins
            .get(Host::Authority)
            .ok_or("The authority origin is unavailable.")?;
        let key = self.key(&grant.tenant)?;
        let (name, requested) =
            delegated(&grant.scopes, call.origins.cloud().default_scope_resource())
                .ok_or("The grant's resource is unavailable.")?;
        let resource = tenant
            .service_principal_by_name(name)
            .ok_or("The grant's resource is unavailable.")?;
        let subject = URL_SAFE_NO_PAD.encode(digest::digest(
            &digest::SHA256,
            format!("{}:{}:{}", grant.tenant, grant.client, grant.user).as_bytes(),
        ));
        let app_id = text(resource.graph(), "appId");
        let version = versions::requested(tenant, app_id);
        let mut claims = json!({
            "iss":version.issuer(call.origins.cloud(),origin,&grant.tenant),
            "iat":now,"nbf":now,"exp":now+3600,"tid":grant.tenant,
            "oid":grant.user,"sub":subject,
            "scp":requested.join(" "),
            "ver":version.claim()
        });
        match version {
            // Version 1.0 tokens name the resource as requested, and the client in `appid`.
            TokenVersion::V1 => {
                claims["aud"] = json!(name);
                claims["appid"] = json!(grant.client);
            }
            TokenVersion::V2 => claims["aud"] = json!(app_id),
        }
        let mut body = json!({"token_type":"Bearer","access_token":key.sign(&claims)?,
                             "expires_in":3600,"scope":grant.scopes});
        if requests_client_info(fields) {
            body["client_info"] = json!(tenancy::client_info(&grant.account));
        }
        if initial
            && grant
                .scopes
                .split_whitespace()
                .any(|scope| scope == "openid")
        {
            // The v2.0 endpoint issues v2.0 ID tokens whatever the access token's format.
            let mut identity = json!({
                "iss":v2_issuer(origin,&grant.tenant),"aud":grant.client,
                "iat":now,"nbf":now,"exp":now+3600,"tid":grant.tenant,
                "oid":grant.user,"sub":subject,"ver":"2.0"
            });
            if let Some(nonce) = &grant.nonce {
                identity["nonce"] = json!(nonce);
            }
            if grant
                .scopes
                .split_whitespace()
                .any(|scope| scope == "profile")
            {
                profile(&mut identity, tenant, &grant.user);
            }
            if let Some(home) = tenant.home_tenant(&grant.user) {
                identity["idp"] = json!(format!("{origin}{home}/v2.0"));
            }
            body["id_token"] = json!(key.sign(&identity)?);
        }
        if grant
            .scopes
            .split_whitespace()
            .any(|scope| scope == "offline_access")
        {
            let refresh = opaque()?;
            self.refresh
                .put(
                    &refresh,
                    Grant {
                        expires: now + 86400,
                        ..grant.clone()
                    },
                    Precondition::Absent,
                )
                .map_err(|error| error.to_string())?;
            body["refresh_token"] = json!(refresh);
        }
        Ok(json_response(StatusCode::OK, &body))
    }
}

/// Adds the claims the `profile` scope grants to a v2.0 ID token.
///
/// The ID token claims reference requires `profile` for `name` and `preferred_username`.
/// `preferred_username` is the name the user signs in with; here that is the imported
/// `userPrincipalName`, for guests too, because a guest signs in with its resource-tenant name.
/// `name` is the user's `displayName`, omitted when none is imported.
fn profile(identity: &mut serde_json::Value, tenant: &impl TenantRead, user: &str) {
    let Some(user) = tenant.user(user) else {
        return;
    };
    for (claim, property) in [
        ("name", "displayName"),
        ("preferred_username", "userPrincipalName"),
    ] {
        if let Some(value) = user
            .graph()
            .get(property)
            .and_then(serde_json::Value::as_str)
        {
            identity[claim] = json!(value);
        }
    }
}
