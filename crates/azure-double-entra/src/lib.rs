//! Microsoft Entra ID authority endpoints for local authentication tests.

use std::{collections::HashMap, sync::Arc, time::UNIX_EPOCH};

use azure_double_ambient::{Clock, SystemClock};
use azure_double_directory::Directory;
use azure_double_provider::{
    Bytes, Call, Host, Provider, Response, Route,
    http::{
        Method, StatusCode,
        header::{CONTENT_TYPE, LOCATION, SET_COOKIE},
    },
};
use azure_double_state::{Precondition, Store};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest,
    rand::{SecureRandom as _, SystemRandom},
};
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

mod application;
mod assertions;
mod directory;
pub mod issuance;
mod metadata;
mod protocol;
mod scopes;
mod signing;
mod tenancy;
mod versions;
pub use directory::{DirectoryRead, KeyCredential, TenantRead};
pub use issuance::{AppTokenIssuer, AppTokenRequest, IssueError, TokenResponse};
use issuance::{TokenVersion, v2_issuer};
use protocol::{encode, form, html};
use scopes::{consented, delegated};
use signing::SigningKey;

#[derive(Clone, Debug)]
struct Grant {
    tenant: String,
    client: String,
    redirect: String,
    user: String,
    /// The user's home account: its object ID and tenant ID there.
    account: (String, String),
    scopes: String,
    challenge: String,
    nonce: Option<String>,
    expires: u64,
}

impl Grant {
    fn matches(
        &self,
        tenant: &impl TenantRead,
        fields: &HashMap<String, String>,
        now: u64,
    ) -> bool {
        self.tenant == text(tenant.graph(), "id")
            && self.client.eq_ignore_ascii_case(value(fields, "client_id"))
            && self.expires > now
            && tenant.user(&self.user).is_some_and(|user| {
                user.graph().get("accountEnabled") == Some(&Value::Bool(true))
                    && matches!(text(user.graph(), "userType"), "Member" | "Guest")
            })
            && (value(fields, "grant_type") != "authorization_code"
                || (value(fields, "redirect_uri") == self.redirect
                    && URL_SAFE_NO_PAD.encode(digest::digest(
                        &digest::SHA256,
                        value(fields, "code_verifier").as_bytes(),
                    )) == self.challenge))
    }
}

/// A local authority reading the host's shared directory.
#[derive(Debug)]
pub struct Entra<D: DirectoryRead = Directory> {
    directory: Arc<D>,
    keys: Store<Arc<SigningKey>>,
    codes: Store<Grant>,
    refresh: Store<Grant>,
    sessions: Store<Grant>,
    clock: Clock,
    host: SystemClock,
}

impl<D: DirectoryRead> Entra<D> {
    /// Creates an authority with isolated signing keys and protocol state.
    #[must_use]
    pub fn new(directory: Arc<D>) -> Self {
        Self::with_clock(directory, Clock::default())
    }

    /// Creates an authority using an explicitly controlled service clock.
    #[must_use]
    pub fn with_clock(directory: Arc<D>, clock: Clock) -> Self {
        Self {
            directory,
            keys: Store::new(),
            codes: Store::new(),
            refresh: Store::new(),
            sessions: Store::new(),
            clock,
            host: SystemClock::new(),
        }
    }

    fn now(&self) -> u64 {
        self.clock
            .read(self.host.now())
            .instant
            .duration_since(UNIX_EPOCH)
            .expect("the service clock is after the epoch")
            .as_secs()
    }

    fn key(&self, tenant: &str) -> Result<Arc<SigningKey>, String> {
        if let Some(key) = self.keys.get(tenant) {
            return Ok(Arc::clone(&key.value));
        }
        let key = Arc::new(SigningKey::generate()?);
        match self
            .keys
            .put(tenant, Arc::clone(&key), Precondition::Absent)
        {
            Ok(_) => Ok(key),
            Err(_) => Ok(Arc::clone(
                &self
                    .keys
                    .get(tenant)
                    .expect("a concurrent request published the key")
                    .value,
            )),
        }
    }

    fn dispatch(&self, call: &Call<'_>, tenant: &D::Tenant) -> Result<Response, String> {
        let tenant_id = text(tenant.graph(), "id");
        let now = self.now();
        match call.route {
            "discovery" => {
                let origin = call
                    .origins
                    .get(Host::Authority)
                    .ok_or("The authority origin is unavailable.")?;
                Ok(json_response(
                    StatusCode::OK,
                    &metadata::v2(origin, tenant_id, &v2_issuer(origin, tenant_id)),
                ))
            }
            "discovery-v1" => {
                let origin = call
                    .origins
                    .get(Host::Authority)
                    .ok_or("The authority origin is unavailable.")?;
                Ok(json_response(
                    StatusCode::OK,
                    &versions::discovery(origin, tenant_id),
                ))
            }
            "keys" => Ok(json_response(
                StatusCode::OK,
                &json!({"keys":[self.key(tenant_id)?.jwk()]}),
            )),
            "authorize" => self.authorize(call, tenant, now),
            "token" => self.token(call, tenant, now),
            "logout" => self.logout(call, tenant, now),
            _ => Ok(error(
                "unsupported_operation",
                "The operation is unsupported.",
                now,
            )),
        }
    }

    /// Serves the tenant-independent v2.0 metadata of `common` and `organizations`.
    ///
    /// Each tenant signs with its own key, so each key's `issuer` is that tenant's exact issuer,
    /// which the access token page says a validator matches exactly. Sign-in, token and v1.0
    /// requests under an alias, and every `consumers` request, answer `unsupported_operation`.
    fn alias(&self, call: &Call<'_>, alias: &str) -> Result<Response, String> {
        let now = self.now();
        let versioned = call.request.uri().path().contains("/v2.0/");
        let origin = call
            .origins
            .get(Host::Authority)
            .ok_or("The authority origin is unavailable.")?;
        match call.route {
            "discovery" if metadata::covers_directory(alias) => Ok(json_response(
                StatusCode::OK,
                &metadata::v2(origin, alias, &v2_issuer(origin, metadata::TENANT_TEMPLATE)),
            )),
            "keys" if versioned && metadata::covers_directory(alias) => {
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
            _ => Ok(error(
                "unsupported_operation",
                "Only the tenant-independent v2.0 metadata of common and organizations is supported.",
                now,
            )),
        }
    }

    fn authorize(&self, call: &Call<'_>, tenant: &D::Tenant, now: u64) -> Result<Response, String> {
        let query = form(call.request.uri().query().unwrap_or_default());
        let client = value(&query, "client_id");
        let callback = value(&query, "redirect_uri");
        let registration = tenancy::registration(&*self.directory, tenant, client);
        let Some(app) = registration
            .as_ref()
            .and_then(|registration| registration.holder(tenant).application_by_app_id(client))
        else {
            return Ok(error(
                "invalid_request",
                "The application is not registered.",
                now,
            ));
        };
        if !registered(app.graph(), callback) {
            return Ok(error(
                "invalid_request",
                "The redirect URI is not registered.",
                now,
            ));
        }
        if value(&query, "response_type") != "code"
            || !matches!(value(&query, "response_mode"), "" | "query" | "form_post")
            || value(&query, "code_challenge_method") != "S256"
            || value(&query, "code_challenge").is_empty()
            || !value(&query, "claims").is_empty()
        {
            return Ok(error(
                "unsupported_operation",
                "Use the code flow with S256 and query or form_post. The claims parameter is unsupported.",
                now,
            ));
        }
        let tenant_id = text(tenant.graph(), "id");
        let existing = self.session(call, tenant_id, now);
        let (user, account) = if call.request.method() == Method::POST {
            let Ok(body) = std::str::from_utf8(call.request.body()) else {
                return Ok(error("invalid_request", "The form must be UTF-8.", now));
            };
            let fields = form(body);
            let Some(user) = authenticate(tenant, &fields) else {
                return Ok(error(
                    "access_denied",
                    "The member account or password is invalid.",
                    now,
                ));
            };
            (user.clone(), (user, tenant_id.to_owned()))
        } else if let Some(session) = existing {
            (session.user.clone(), session.account.clone())
        } else {
            return Ok(sign_in_form(&call.request.uri().to_string()));
        };
        if !consented(tenant, client, &user, value(&query, "scope")) {
            return Ok(error(
                "unsupported_operation",
                "The delegated grant is not imported. Import consent for this resource.",
                now,
            ));
        }
        let grant = Grant {
            tenant: tenant_id.to_owned(),
            client: client.to_owned(),
            redirect: callback.to_owned(),
            user,
            account,
            scopes: value(&query, "scope").to_owned(),
            challenge: value(&query, "code_challenge").to_owned(),
            nonce: query.get("nonce").cloned(),
            expires: now + 600,
        };
        let info = requests_client_info(&query).then(|| tenancy::client_info(&grant.account));
        let code = opaque()?;
        self.codes
            .put(&code, grant.clone(), Precondition::Absent)
            .map_err(|error| error.to_string())?;
        let session = opaque()?;
        self.sessions
            .put(
                &session,
                Grant {
                    expires: now + 3600,
                    ..grant
                },
                Precondition::Absent,
            )
            .map_err(|error| error.to_string())?;
        let mut response = code_response(&query, callback, &code, info.as_deref())?;
        response.headers_mut().insert(
            SET_COOKIE,
            format!("azure-double-session={session}; Path=/; HttpOnly; SameSite=Lax")
                .parse()
                .map_err(
                    |error: azure_double_provider::http::header::InvalidHeaderValue| {
                        error.to_string()
                    },
                )?,
        );
        Ok(response)
    }

    fn token(&self, call: &Call<'_>, tenant: &D::Tenant, now: u64) -> Result<Response, String> {
        let Ok(body) = std::str::from_utf8(call.request.body()) else {
            return Ok(error("invalid_request", "The form must be UTF-8.", now));
        };
        let fields = form(body);
        let client = value(&fields, "client_id");
        let authenticated = match tenancy::registration(&*self.directory, tenant, client) {
            Some(registration) => {
                assertions::authenticate(registration.holder(tenant), &fields, call, now)?
            }
            None => false,
        };
        if !authenticated {
            return Ok(error(
                "invalid_client",
                "The client credential is invalid.",
                now,
            ));
        }
        if !value(&fields, "claims").is_empty() {
            return Ok(error(
                "unsupported_operation",
                "The claims parameter is unsupported.",
                now,
            ));
        }
        if value(&fields, "grant_type") == "client_credentials" {
            return self.application_token(call, tenant, &fields, now);
        }
        let store = match value(&fields, "grant_type") {
            "authorization_code" => &self.codes,
            "refresh_token" => &self.refresh,
            _ => {
                return Ok(error(
                    "unsupported_operation",
                    "This grant is unsupported. Use authorization_code or refresh_token.",
                    now,
                ));
            }
        };
        let token = if value(&fields, "grant_type") == "authorization_code" {
            value(&fields, "code")
        } else {
            value(&fields, "refresh_token")
        };
        let Some(entry) = store.get(token) else {
            return Ok(error(
                "invalid_grant",
                "The grant is unknown or already redeemed.",
                now,
            ));
        };
        let grant = &entry.value;
        if !grant.matches(tenant, &fields, now) {
            return Ok(error(
                "invalid_grant",
                "The grant binding or lifetime is invalid.",
                now,
            ));
        }
        if !value(&fields, "scope").is_empty()
            && value(&fields, "scope").split_whitespace().any(|scope| {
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
        if !consented(tenant, client, &grant.user, &grant.scopes) {
            return Ok(error(
                "invalid_grant",
                "The delegated consent is no longer available.",
                now,
            ));
        }
        if value(&fields, "grant_type") == "authorization_code"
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
        self.tokens(call, tenant, grant, now, &fields)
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
            delegated(&grant.scopes).ok_or("The grant's resource is unavailable.")?;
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
            "iss":version.issuer(origin,&grant.tenant),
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

    fn session(&self, call: &Call<'_>, tenant: &str, now: u64) -> Option<Arc<Grant>> {
        let cookie = call.request.headers().get("cookie")?.to_str().ok()?;
        let id = cookie
            .split(';')
            .find_map(|part| part.trim().strip_prefix("azure-double-session="))?;
        let session = self.sessions.get(id)?.value;
        (session.tenant == tenant && session.expires > now).then_some(session)
    }

    fn logout(&self, call: &Call<'_>, tenant: &D::Tenant, now: u64) -> Result<Response, String> {
        let fields = form(call.request.uri().query().unwrap_or_default());
        let Some(session) = self.session(call, text(tenant.graph(), "id"), now) else {
            return Ok(error(
                "unsupported_operation",
                "Sign-out requires a local test session.",
                now,
            ));
        };
        let callback = value(&fields, "post_logout_redirect_uri");
        let registration = tenancy::registration(&*self.directory, tenant, &session.client);
        let Some(app) = registration.as_ref().and_then(|registration| {
            registration
                .holder(tenant)
                .application_by_app_id(&session.client)
        }) else {
            return Ok(error(
                "invalid_request",
                "The session's application is unavailable.",
                now,
            ));
        };
        if !registered(app.graph(), callback) {
            return Ok(error(
                "invalid_request",
                "The sign-out callback is not registered.",
                now,
            ));
        }
        let location = fields.get("state").map_or_else(
            || callback.to_owned(),
            |state| append(callback, "state", state),
        );
        let cookie = call.request.headers()["cookie"]
            .to_str()
            .map_err(|error| error.to_string())?;
        let id = cookie
            .split(';')
            .find_map(|part| part.trim().strip_prefix("azure-double-session="))
            .expect("session cookie");
        self.sessions
            .delete(id, Precondition::None)
            .map_err(|error| error.to_string())?;
        let mut response = redirect(&location)?;
        response.headers_mut().insert(
            SET_COOKIE,
            "azure-double-session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"
                .parse()
                .expect("static cookie"),
        );
        Ok(response)
    }
}

impl<D: DirectoryRead> Provider for Entra<D> {
    fn routes(&self) -> Vec<Route> {
        [
            (
                Method::GET,
                "discovery",
                "/{tenant}/v2.0/.well-known/openid-configuration",
            ),
            (Method::GET, "keys", "/{tenant}/discovery/v2.0/keys"),
            (Method::GET, "authorize", "/{tenant}/oauth2/v2.0/authorize"),
            (Method::POST, "authorize", "/{tenant}/oauth2/v2.0/authorize"),
            (Method::POST, "token", "/{tenant}/oauth2/v2.0/token"),
            (Method::GET, "logout", "/{tenant}/oauth2/v2.0/logout"),
            (Method::GET, "instance", "/common/discovery/instance"),
        ]
        .into_iter()
        .chain(versions::routes())
        .map(|(method, id, path)| Route {
            method,
            id,
            path,
            host: Host::Authority,
        })
        .collect()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if call.route == "instance" {
            return application::instance(call, self.now());
        }
        let id = call.param("tenant").expect("tenant route");
        if let Some(alias) = metadata::alias(id) {
            return self.alias(call, alias).unwrap_or_else(|message| {
                let mut response = error("server_error", &message, self.now());
                *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
                response
            });
        }
        let Some(tenant) = self
            .directory
            .tenant(id)
            .or_else(|| self.directory.tenant_by_domain(id))
        else {
            return error("invalid_request", "The tenant is not imported.", self.now());
        };
        match self.dispatch(call, &tenant) {
            Ok(response) => response,
            Err(message) => {
                let mut response = error("server_error", &message, self.now());
                *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
                response
            }
        }
    }
}

fn text<'a>(object: &'a serde_json::Map<String, Value>, property: &str) -> &'a str {
    object
        .get(property)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn value<'a>(fields: &'a HashMap<String, String>, name: &str) -> &'a str {
    fields.get(name).map_or("", String::as_str)
}

/// Adds the claims the `profile` scope grants to a v2.0 ID token.
///
/// The ID token claims reference requires `profile` for `name` and `preferred_username`.
/// `preferred_username` is the name the user signs in with; here that is the imported
/// `userPrincipalName`, for guests too, because a guest signs in with its resource-tenant name.
/// `name` is the user's `displayName`, omitted when none is imported.
fn profile(identity: &mut Value, tenant: &impl TenantRead, user: &str) {
    let Some(user) = tenant.user(user) else {
        return;
    };
    for (claim, property) in [
        ("name", "displayName"),
        ("preferred_username", "userPrincipalName"),
    ] {
        if let Some(value) = user.graph().get(property).and_then(Value::as_str) {
            identity[claim] = json!(value);
        }
    }
}

fn registered(app: &serde_json::Map<String, Value>, uri: &str) -> bool {
    ["web", "spa", "publicClient"].iter().any(|kind| {
        app.get(*kind)
            .and_then(|kind| kind.get("redirectUris"))
            .and_then(Value::as_array)
            .is_some_and(|uris| {
                uris.iter()
                    .any(|registered| registered.as_str() == Some(uri))
            })
    })
}

fn authenticate(tenant: &impl TenantRead, fields: &HashMap<String, String>) -> Option<String> {
    let user = tenant.user_by_principal_name(value(fields, "username"))?;
    (tenant.password(user.id()) == Some(value(fields, "password"))
        && user.graph().get("accountEnabled") == Some(&Value::Bool(true))
        && matches!(text(user.graph(), "userType"), "Member" | "Guest"))
    .then(|| user.id().to_owned())
}

fn opaque() -> Result<String, String> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn timestamp(now: u64) -> Result<String, String> {
    OffsetDateTime::from_unix_timestamp(i64::try_from(now).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?
        .format(&Rfc3339)
        .map_err(|error| error.to_string())
}

fn error(code: &str, message: &str, now: u64) -> Response {
    let status = if code == "invalid_client" {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::BAD_REQUEST
    };
    json_response(
        status,
        &json!({
            "error":code,"error_description":message,
            "error_codes":match code { "invalid_client" => vec![7_000_215], "invalid_scope" => vec![70_011], _ => vec![] },
            "timestamp":timestamp(now).expect("the service clock is representable"),
            "trace_id":diagnostic_id(),"correlation_id":diagnostic_id()
        }),
    )
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = Response::new(Bytes::from(body.to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        "application/json".parse().expect("static type"),
    );
    response.headers_mut().insert(
        "cache-control",
        "no-store".parse().expect("static cache policy"),
    );
    response
}

fn html_response(body: String) -> Response {
    let mut response = Response::new(Bytes::from(body));
    response.headers_mut().insert(
        CONTENT_TYPE,
        "text/html; charset=utf-8".parse().expect("static type"),
    );
    response
}

fn diagnostic_id() -> String {
    let mut random = azure_double_ambient::Randomness::new();
    random.next_guid().to_string()
}

fn sign_in_form(uri: &str) -> Response {
    let action = html(uri);
    html_response(format!(
        "<!doctype html><html lang=\"en\"><title>Local test sign-in</title><form method=\"post\" action=\"{action}\"><label for=\"username\">Test user name</label><input id=\"username\" name=\"username\" autocomplete=\"username\" required><label for=\"password\">Test password</label><input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\" required><button id=\"submit\" type=\"submit\">Sign in</button></form></html>"
    ))
}

fn append(uri: &str, name: &str, value: &str) -> String {
    format!(
        "{uri}{}{name}={}",
        if uri.contains('?') { "&" } else { "?" },
        encode(value)
    )
}

/// Whether a request asks for `client_info`, as MSAL.NET's authorization and token requests do
/// with `client_info=1`.
fn requests_client_info(fields: &HashMap<String, String>) -> bool {
    value(fields, "client_info") == "1"
}

fn code_response(
    query: &HashMap<String, String>,
    callback: &str,
    code: &str,
    client_info: Option<&str>,
) -> Result<Response, String> {
    if value(query, "response_mode") == "form_post" {
        let hidden = |name: &str, value: &str| {
            format!(
                "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
                html(value)
            )
        };
        let mut fields = hidden("code", code);
        if let Some(state) = query.get("state") {
            fields.push_str(&hidden("state", state));
        }
        if let Some(info) = client_info {
            fields.push_str(&hidden("client_info", info));
        }
        Ok(html_response(format!(
            "<!doctype html><html lang=\"en\"><title>Continue sign-in</title><form method=\"post\" action=\"{}\">{fields}<button id=\"continue\" type=\"submit\">Continue</button></form><script>document.forms[0].submit()</script></html>",
            html(callback)
        )))
    } else {
        let mut location = append(callback, "code", code);
        if let Some(state) = query.get("state") {
            location = append(&location, "state", state);
        }
        if let Some(info) = client_info {
            location = append(&location, "client_info", info);
        }
        redirect(&location)
    }
}

fn redirect(location: &str) -> Result<Response, String> {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = StatusCode::FOUND;
    response.headers_mut().insert(
        LOCATION,
        location.parse().map_err(
            |error: azure_double_provider::http::header::InvalidHeaderValue| error.to_string(),
        )?,
    );
    Ok(response)
}
