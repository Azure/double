//! The `common` and `organizations` aliases: sign-in for users of any organization.
//!
//! The multitenant guide (<https://learn.microsoft.com/entra/identity-platform/howto-convert-app-to-be-multi-tenant>)
//! says `/common` "isn't a tenant and isn't an issuer itself"; the platform signs the user in,
//! discovers which tenant the user is from, and issues tokens whose issuer is that tenant's.
//! `/organizations` is the same for work and school accounts only. Home realm discovery
//! (<https://learn.microsoft.com/entra/identity/enterprise-apps/home-realm-discovery-policy>) finds
//! that tenant from the domain of the sign-in name. The directory holds only organizations, so
//! `consumers`, the personal-account alias, signs nobody in.
//!
//! The application object, with its credentials and redirect URIs, stays in the tenant that
//! registered it, so the client authenticates against that tenant. Error AADSTS50194 in the error
//! code reference (<https://learn.microsoft.com/entra/identity-platform/reference-error-codes>)
//! refuses an application that isn't multitenant.

use azure_double_provider::{Call, Host, Response, http::Method, http::StatusCode};
use serde_json::json;

use super::{
    DirectoryRead, Entra, TenantRead, assertions, authenticate, error, form, form_body,
    issuance::v2_issuer,
    json_response, metadata,
    redemption::claims_refused,
    refused_request,
    respond::{coded_error, unknown_client},
    routes::SignIn,
    tenancy, text, value,
};

impl<D: DirectoryRead> Entra<D> {
    /// Serves a request at an alias: the tenant-independent v2.0 metadata, and the v2.0
    /// authorization, token and sign-out endpoints. v1.0 requests under an alias, and every
    /// `consumers` request, answer `unsupported_operation`.
    ///
    /// Each tenant signs with its own key, so each key's `issuer` is that tenant's exact issuer,
    /// which the access token page says a validator matches exactly.
    pub(super) fn alias(
        &self,
        call: &Call<'_>,
        route: SignIn<'_>,
        alias: &str,
    ) -> Result<Response, String> {
        let now = self.now();
        if !metadata::covers_directory(alias) {
            return Ok(error(
                "unsupported_operation",
                "The consumers alias admits personal accounts, and the directory holds only organizations.",
                now,
            ));
        }
        let origin = call
            .origins
            .get(Host::Authority)
            .ok_or("The authority origin is unavailable.")?;
        match route {
            SignIn::Discovery { .. } => Ok(json_response(
                StatusCode::OK,
                &metadata::v2(origin, alias, &v2_issuer(origin, metadata::TENANT_TEMPLATE)),
            )),
            SignIn::Keys { .. } => {
                let mut keys = Vec::new();
                for tenant in self.directory.tenants() {
                    let id = text(tenant.graph(), "id");
                    let mut key = self.key(id)?.jwk().clone();
                    if let Some(fields) = key.as_object_mut() {
                        fields.insert("issuer".to_owned(), json!(v2_issuer(origin, id)));
                    }
                    keys.push(key);
                }
                Ok(json_response(StatusCode::OK, &json!({"keys":keys})))
            }
            SignIn::Authorize { .. } => self.alias_authorize(call, now),
            SignIn::Token { .. } => self.alias_token(call, now),
            SignIn::Logout { .. } => self.alias_logout(call, now),
            SignIn::DiscoveryV1 { .. }
            | SignIn::KeysV1 { .. }
            | SignIn::AuthorizeV1 { .. }
            | SignIn::TokenV1 { .. }
            | SignIn::Instance => Ok(error(
                "unsupported_operation",
                "Only the v2.0 endpoints of common and organizations are supported.",
                now,
            )),
        }
    }

    /// Signs a user in at their home tenant, found from the domain of the sign-in name, or reuses
    /// the local session of any tenant.
    fn alias_authorize(&self, call: &Call<'_>, now: u64) -> Result<Response, String> {
        let query = form(call.request.uri().query().unwrap_or_default());
        let client = value(&query, "client_id");
        let Some(registering) = tenancy::registering(&*self.directory, client) else {
            return Ok(error(
                "invalid_request",
                "The application is not registered.",
                now,
            ));
        };
        let app = registering
            .application_by_app_id(client)
            .expect("the registering tenant holds the application");
        if !tenancy::multitenant(app.graph()) {
            return Ok(single_tenant(client, now));
        }
        if let Some(refused) = refused_request(call, registering.graph(), app.graph(), &query, now)
        {
            return Ok(refused);
        }
        let (home, user, account) = if call.request.method() == Method::POST {
            let fields = match form_body(call, now) {
                Ok(fields) => fields,
                Err(refused) => return Ok(refused),
            };
            let signed_in = value(&fields, "username")
                .rsplit_once('@')
                .and_then(|(_, domain)| self.directory.tenant_by_domain(domain))
                .and_then(|home| authenticate(&*home, &fields).map(|user| (home, user)));
            let Some((home, user)) = signed_in else {
                return Ok(error(
                    "access_denied",
                    "The member account or password is invalid.",
                    now,
                ));
            };
            let account = (user.clone(), text(home.graph(), "id").to_owned());
            (home, user, account)
        } else {
            let resumed = self.cookie_session(call, now).and_then(|session| {
                self.directory
                    .tenant(&session.tenant)
                    .map(|home| (home, session.user.clone(), session.account.clone()))
            });
            let Some(resumed) = resumed else {
                let tenants = self.directory.tenants();
                return Ok(super::pages::picker(
                    call,
                    app.graph(),
                    tenants.iter().map(AsRef::as_ref),
                    |_| false,
                ));
            };
            resumed
        };
        self.issue_code(call, &query, &*home, user, account, now)
    }

    /// Redeems a code or refresh token issued at the signed-in user's home tenant, after the client
    /// authenticates against the tenant that registers it.
    fn alias_token(&self, call: &Call<'_>, now: u64) -> Result<Response, String> {
        let fields = match form_body(call, now) {
            Ok(fields) => fields,
            Err(refused) => return Ok(refused),
        };
        let client = value(&fields, "client_id");
        let Some(registering) = tenancy::registering(&*self.directory, client) else {
            return Ok(unknown_client(client, now));
        };
        if !registering
            .application_by_app_id(client)
            .is_some_and(|app| tenancy::multitenant(app.graph()))
        {
            return Ok(single_tenant(client, now));
        }
        if let Some(refused) =
            assertions::authenticate(&*registering, &fields, call, now)?.refusal(now)
        {
            return Ok(refused);
        }
        if let Some(refused) = claims_refused(&fields, now) {
            return Ok(refused);
        }
        if value(&fields, "grant_type") == "client_credentials" {
            // An application token carries no user to discover a tenant from.
            return Ok(coded_error(
                "invalid_request",
                "Tenant-identifying information wasn't found in either the request or implied by any provided credentials. Name the tenant in the token endpoint.",
                &[50_059],
                now,
            ));
        }
        self.redeem(call, None, &fields, now)
    }

    /// Signs out of the local session, whichever tenant it signed in at.
    fn alias_logout(&self, call: &Call<'_>, now: u64) -> Result<Response, String> {
        let home = self
            .cookie_session(call, now)
            .and_then(|session| self.directory.tenant(&session.tenant));
        let Some(home) = home else {
            return Ok(error(
                "unsupported_operation",
                "Sign-out requires a local test session.",
                now,
            ));
        };
        self.logout(call, &*home, now)
    }
}

/// AADSTS50194, which refuses an alias request for an application that admits only its own
/// tenant's accounts.
fn single_tenant(client: &str, now: u64) -> Response {
    coded_error(
        "invalid_request",
        &format!(
            "Application '{client}' isn't configured as a multitenant application. Usage of the /common endpoint isn't supported for such applications. Use a tenant-specific endpoint or configure the application to be multitenant."
        ),
        &[50_194],
        now,
    )
}
