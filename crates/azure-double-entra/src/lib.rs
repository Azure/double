//! Microsoft Entra ID authority endpoints for local authentication tests.
//!
//! The [authority provider](https://github.com/Azure/double/blob/main/docs/services/entra/README.md) has an account picker that reads
//! immutable snapshots through `DirectoryRead` and `TenantRead` from the same directory as the
//! management provider. Its own versioned stores retain per-tenant signing keys, codes, refresh
//! grants, and browser sessions. It selects application permissions from resource-specific
//! assignments and checks registered client credentials on each confidential grant. The
//! `aws-lc-rs` dependency generates RSA key material. `ring` signs RS256 tokens, verifies PS256
//! client assertions, and computes S256 challenges and certificate thumbprints.

use std::{collections::HashMap, sync::Arc, time::UNIX_EPOCH};

use azure_double_ambient::{Randomness, Sequence, ServiceClock};
use azure_double_directory::Directory;
use azure_double_provider::{
    Call, Host, Provider, Response, Route,
    http::{Method, StatusCode, header::SET_COOKIE},
};
use azure_double_state::{Precondition, Store};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::digest;
use serde_json::{Value, json};

mod alias;
mod application;
mod assertions;
mod declaration;
mod directory;
mod guests;
mod instance;
pub mod issuance;
mod metadata;
mod pages;
mod protocol;
mod redemption;
mod respond;
mod routes;
mod scopes;
mod signing;
mod spare;
mod tenancy;
#[cfg(test)]
mod tests;
mod versions;
use azure_double_provider::secret::opaque;
pub use declaration::{APP_TOKEN_ISSUER, SERVICE, declaration};
pub use directory::{DirectoryRead, KeyCredential, TenantRead};
use issuance::v2_issuer;
pub use issuance::{AppTokenIssuer, AppTokenRequest, IssueError, TokenResponse};
use protocol::form;
use respond::{append, code_response, error, error_response, json_response, redirect, timestamp};
use routes::SignIn;
use scopes::consented;
use signing::SigningKey;
use spare::Spare;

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
    spare: Spare,
    codes: Store<Grant>,
    refresh: Store<Grant>,
    sessions: Store<Grant>,
    clock: ServiceClock,
    /// The `trace_id` and `correlation_id` values of protocol errors.
    diagnostic_ids: Sequence,
}

impl<D: DirectoryRead> Entra<D> {
    /// Creates an authority with isolated signing keys and protocol state, on its own service
    /// clock that follows the host.
    #[must_use]
    pub fn new(directory: Arc<D>) -> Self {
        Self::with_clock(directory, ServiceClock::new())
    }

    /// Creates an authority that reads clock, the service clock the instance's other providers
    /// share, so a test that sets the service time moves credential dates, grant expiry, token
    /// times and error timestamps with it.
    #[must_use]
    pub fn with_clock(directory: Arc<D>, clock: ServiceClock) -> Self {
        Self {
            directory,
            keys: Store::new(),
            spare: Spare::default(),
            codes: Store::new(),
            refresh: Store::new(),
            sessions: Store::new(),
            clock,
            diagnostic_ids: Sequence::default(),
        }
    }

    /// This authority drawing the identifiers of its protocol errors from `randomness`. Without
    /// this, it draws its own seed.
    #[must_use]
    pub fn with_randomness(self, randomness: &Randomness) -> Self {
        Self {
            diagnostic_ids: Sequence::new(randomness.seed()),
            ..self
        }
    }

    /// Starts generating a signing key on a background thread for the next tenant that needs
    /// one, so that tenant's first token or key request doesn't wait for RSA key generation.
    ///
    /// The server calls this through [`Provider::serving`] when it serves the authority, so a
    /// command that serves nothing starts no thread. A host that calls [`Provider::handle`]
    /// itself calls this once. The authority generates the next key the same way after each
    /// tenant takes one.
    pub fn prepare_signing_key(&self) {
        self.spare.fill();
    }

    fn now(&self) -> u64 {
        self.clock
            .now()
            .duration_since(UNIX_EPOCH)
            .expect("the service clock is after the epoch")
            .as_secs()
    }

    fn key(&self, tenant: &str) -> Result<Arc<SigningKey>, String> {
        if let Some(key) = self.keys.get(tenant) {
            return Ok(Arc::clone(&key.value));
        }
        let key = match self.spare.take() {
            Some(key) => key,
            None => Arc::new(SigningKey::generate()?),
        };
        self.spare.fill();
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

    fn dispatch(
        &self,
        call: &Call<'_>,
        route: SignIn<'_>,
        tenant: &D::Tenant,
    ) -> Result<Response, String> {
        let tenant_id = text(tenant.graph(), "id");
        let now = self.now();
        match route {
            SignIn::Discovery { .. } => {
                let origin = call
                    .origins
                    .get(Host::Authority)
                    .ok_or("The authority origin is unavailable.")?;
                Ok(json_response(
                    StatusCode::OK,
                    &metadata::v2(origin, tenant_id, &v2_issuer(origin, tenant_id)),
                ))
            }
            SignIn::DiscoveryV1 { .. } => {
                let origin = call
                    .origins
                    .get(Host::Authority)
                    .ok_or("The authority origin is unavailable.")?;
                Ok(json_response(
                    StatusCode::OK,
                    &versions::discovery(call.origins.cloud(), origin, tenant_id),
                ))
            }
            SignIn::Keys { .. } | SignIn::KeysV1 { .. } => Ok(json_response(
                StatusCode::OK,
                &json!({"keys":[self.key(tenant_id)?.jwk()]}),
            )),
            SignIn::Authorize { .. } => self.authorize(call, tenant, now),
            SignIn::Token { .. } => self.token(call, tenant, now),
            SignIn::Logout { .. } => self.logout(call, tenant, now),
            // The instance route's path has no tenant, so `handle` answers it.
            SignIn::AuthorizeV1 { .. } | SignIn::TokenV1 { .. } | SignIn::Instance => Ok(error(
                "unsupported_operation",
                "The operation is unsupported.",
                now,
            )),
        }
    }

    fn authorize(&self, call: &Call<'_>, tenant: &D::Tenant, now: u64) -> Result<Response, String> {
        let query = form(call.request.uri().query().unwrap_or_default());
        let client = value(&query, "client_id");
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
        if let Some(refused) = refused_request(call, tenant.graph(), app.graph(), &query, now) {
            return refused;
        }
        let tenant_id = text(tenant.graph(), "id");
        let (user, account) = if call.request.method() == Method::POST {
            let fields = match form_body(call, now) {
                Ok(fields) => fields,
                Err(refused) => return Ok(refused),
            };
            let signed_in = match authenticate(tenant, &fields) {
                Some(user) => Ok((user.clone(), (user, tenant_id.to_owned()))),
                None => guests::sign_in(&*self.directory, tenant, call, &fields, client, now),
            };
            match signed_in {
                Ok(signed_in) => signed_in,
                Err(refused) => return Ok(refused),
            }
        } else if let Some(session) = self.session(call, tenant_id, now) {
            (session.user.clone(), session.account.clone())
        } else {
            return Ok(pages::picker(call, app.graph(), [tenant], |guest| {
                guests::picker_home(&*self.directory, tenant, guest).is_some()
            }));
        };
        self.issue_code(call, &query, tenant, user, account, now)
    }

    /// Issues an authorization code for `user`, signed in at `tenant`, and starts a local session
    /// there.
    fn issue_code(
        &self,
        call: &Call<'_>,
        query: &HashMap<String, String>,
        tenant: &D::Tenant,
        user: String,
        account: (String, String),
        now: u64,
    ) -> Result<Response, String> {
        let client = value(query, "client_id");
        let callback = value(query, "redirect_uri");
        if !consented(
            tenant,
            client,
            &user,
            value(query, "scope"),
            call.origins.cloud(),
        ) {
            return error_response(
                query,
                "unsupported_operation",
                "The delegated grant is not imported. Import consent for this resource.",
            );
        }
        let grant = Grant {
            tenant: text(tenant.graph(), "id").to_owned(),
            client: client.to_owned(),
            redirect: callback.to_owned(),
            user,
            account,
            scopes: value(query, "scope").to_owned(),
            challenge: value(query, "code_challenge").to_owned(),
            nonce: query.get("nonce").cloned(),
            expires: now + 60,
        };
        let info = requests_client_info(query).then(|| tenancy::client_info(&grant.account));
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
        let mut response = code_response(query, callback, &code, info.as_deref())?;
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

    /// The live session the request's cookie names, in whichever tenant it signed in.
    fn cookie_session(&self, call: &Call<'_>, now: u64) -> Option<Arc<Grant>> {
        let session = self.sessions.get(session_cookie(call)?)?.value;
        (session.expires > now).then_some(session)
    }

    fn session(&self, call: &Call<'_>, tenant: &str, now: u64) -> Option<Arc<Grant>> {
        self.cookie_session(call, now)
            .filter(|session| session.tenant == tenant)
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
            let message = if safe_target(callback) {
                "The sign-out callback is not registered."
            } else {
                UNSAFE_SIGN_OUT
            };
            return Ok(error("invalid_request", message, now));
        }
        let location = fields.get("state").map_or_else(
            || callback.to_owned(),
            |state| append(callback, "state", state),
        );
        let id = session_cookie(call).expect("the session was found by its cookie");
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
    fn serving(&self, hosts: &[Host]) {
        if hosts.contains(&Host::Authority) {
            self.prepare_signing_key();
        }
    }

    fn routes(&self) -> Vec<Route> {
        SignIn::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let mut response = self.answer(call);
        respond::diagnose(&mut response, &self.diagnostic_ids);
        response
    }
}

impl<D: DirectoryRead> Entra<D> {
    /// The response to `call`, whose protocol error, if it is one, has no diagnostic IDs yet.
    fn answer(&self, call: &Call<'_>) -> Response {
        let Some(route) = SignIn::of(call) else {
            return error(
                "unsupported_operation",
                "The operation is unsupported.",
                self.now(),
            );
        };
        let id = match route {
            SignIn::Instance => return instance::discovery(call, self.now()),
            SignIn::Discovery { tenant }
            | SignIn::Keys { tenant }
            | SignIn::Authorize { tenant }
            | SignIn::Token { tenant }
            | SignIn::Logout { tenant }
            | SignIn::DiscoveryV1 { tenant }
            | SignIn::KeysV1 { tenant }
            | SignIn::AuthorizeV1 { tenant }
            | SignIn::TokenV1 { tenant } => tenant,
        };
        let answered = if let Some(alias) = metadata::alias(id) {
            self.alias(call, route, alias)
        } else if let Some(tenant) = self
            .directory
            .tenant(id)
            .or_else(|| self.directory.tenant_by_domain(id))
        {
            self.dispatch(call, route, &tenant)
        } else {
            return error("invalid_request", "The tenant is not imported.", self.now());
        };
        answered.unwrap_or_else(|message| {
            let mut response = error("server_error", &message, self.now());
            *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
            response
        })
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

/// The fields of a request's form body, or the error that refuses a body that isn't UTF-8.
fn form_body(call: &Call<'_>, now: u64) -> Result<HashMap<String, String>, Response> {
    let Ok(body) = std::str::from_utf8(call.request.body()) else {
        return Err(error("invalid_request", "The form must be UTF-8.", now));
    };
    Ok(form(body))
}

/// The value of the local session cookie the request carries.
fn session_cookie<'a>(call: &'a Call<'_>) -> Option<&'a str> {
    call.request
        .headers()
        .get("cookie")?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|part| part.trim().strip_prefix("azure-double-session="))
}

/// Whether `uri` is one of `app`'s redirect URIs and a safe target for a redirect or a form post.
fn registered(app: &serde_json::Map<String, Value>, uri: &str) -> bool {
    safe_target(uri)
        && ["web", "spa", "publicClient"].iter().any(|kind| {
            app.get(*kind)
                .and_then(|kind| kind.get("redirectUris"))
                .and_then(Value::as_array)
                .is_some_and(|uris| {
                    uris.iter()
                        .any(|registered| registered.as_str() == Some(uri))
                })
        })
}

/// Schemes a browser runs or reads from the local machine instead of sending a request.
const UNSAFE_SCHEMES: [&str; 4] = ["javascript", "data", "vbscript", "file"];

/// The refusal for a redirect URI that [`safe_target`] rejects, registered or not.
const UNSAFE_REDIRECT: &str = "The redirect URI has a fragment or a javascript, data, vbscript, or \
    file scheme, so it can't be a redirect target.";

/// The refusal for a sign-out callback that [`safe_target`] rejects, registered or not.
const UNSAFE_SIGN_OUT: &str = "The sign-out callback has a fragment or a javascript, data, \
    vbscript, or file scheme, so it can't be a redirect target.";

/// Whether the authority may send a browser to `uri`.
///
/// RFC 6749 section 3.1.2 says the redirection endpoint URI MUST NOT include a fragment component.
/// Refusing the schemes in [`UNSAFE_SCHEMES`] is Azure Double's own guard. The URL Standard's
/// basic URL parser removes leading C0 controls and spaces and every tab and newline before it
/// reads the scheme, so the check ignores control characters and spaces too.
fn safe_target(uri: &str) -> bool {
    let scheme: String = uri
        .chars()
        .take_while(|&c| c != ':')
        .filter(|&c| !c.is_ascii_control() && c != ' ')
        .collect();
    !uri.contains('#')
        && !UNSAFE_SCHEMES
            .iter()
            .any(|unsafe_scheme| scheme.eq_ignore_ascii_case(unsafe_scheme))
}

/// The sentence that ends the refusal of a `claims` parameter: the forms the authority accepts.
macro_rules! claims_accepted {
    () => {
        "The claims parameter may only declare client capabilities and request ID token claims as null, {} or {\"essential\":false}."
    };
}
const CLAIMS_ACCEPTED: &str = claims_accepted!();

/// The refusal for an authorization request the authority's code flow doesn't implement.
const UNSUPPORTED_FLOW: &str = concat!(
    "Use the code flow with S256 and query or form_post. ",
    claims_accepted!()
);

/// Refuses an authorization request whose redirect URI `app` doesn't register, or whose response
/// mode the authority doesn't implement, on the authority's own origin, and one whose flow the
/// authority doesn't otherwise implement through the registered redirect URI.
///
/// OIDC Core 1.0 section 3.1.2.6 answers an unsupported response mode with HTTP 400 and no error
/// response parameters, since the response mode decides how to return them, so the response mode
/// is checked before every refusal that redirects. OAuth 2.0 Multiple Response Types sections 2.1,
/// 3 and 5 make the fragment the default response mode, for errors too, of a response type that
/// holds `token` or `id_token`, and section 7 never encodes those responses in the query. The
/// authority doesn't implement the fragment, so such a request without `form_post` gets the same
/// HTTP 400.
fn refused_request(
    call: &Call<'_>,
    tenant: &serde_json::Map<String, Value>,
    app: &serde_json::Map<String, Value>,
    query: &HashMap<String, String>,
    now: u64,
) -> Option<Result<Response, String>> {
    let redirect_uri = value(query, "redirect_uri");
    if !registered(app, redirect_uri) {
        let message = if safe_target(redirect_uri) {
            "The redirect URI is not registered."
        } else {
            UNSAFE_REDIRECT
        };
        if call.request.method() == Method::GET
            && call
                .request
                .headers()
                .get("sec-fetch-dest")
                .is_some_and(|v| v == "document")
        {
            return Some(Ok(pages::redirect_error(app, tenant, message)));
        }
        return Some(Ok(error("invalid_request", message, now)));
    }
    let mode = value(query, "response_mode");
    let fragment = value(query, "response_type")
        .split(' ')
        .any(|kind| matches!(kind, "token" | "id_token"));
    if !matches!(mode, "" | "query" | "form_post") || (fragment && mode != "form_post") {
        return Some(Ok(error("unsupported_operation", UNSUPPORTED_FLOW, now)));
    }
    (value(query, "response_type") != "code"
        || value(query, "code_challenge_method") != "S256"
        || value(query, "code_challenge").is_empty()
        || unsupported_claims(value(query, "claims")))
    .then(|| error_response(query, "unsupported_operation", UNSUPPORTED_FLOW))
}

/// Whether a `claims` parameter asks for something the authority doesn't evaluate.
///
/// The claims challenge guide says a client declares its capabilities as
/// `{"access_token":{"xms_cc":{"values":[...]}}}` on authorize and token requests, and MSAL sends
/// that object when an application sets client capabilities. MSAL for Node.js adds an `id_token`
/// member that requests claims with `{"essential":false}`. [OpenID Connect Core section
/// 5.5.1][voluntary] calls a claim requested as `null`, `{}`, or `{"essential":false}` voluntary,
/// with no value constraint: the authority may leave it out of the token. The authority accepts
/// those two members. A claims challenge, such as `acrs`, joins the `access_token` member, and is
/// unsupported, as is an ID token claim that is essential or asks for a `value` or `values`.
///
/// [voluntary]: https://openid.net/specs/openid-connect-core-1_0.html#IndividualClaimsRequests
fn unsupported_claims(claims: &str) -> bool {
    if claims.is_empty() {
        return false;
    }
    let request = serde_json::from_str::<Value>(claims).unwrap_or_default();
    !request
        .as_object()
        .filter(|members| !members.is_empty())
        .is_some_and(|members| {
            members.iter().all(|(name, member)| match name.as_str() {
                "access_token" => declares_capabilities(member),
                "id_token" => requests_voluntary_claims(member),
                _ => false,
            })
        })
}

/// Whether an `access_token` member is exactly `{"xms_cc":{"values":[...]}}` with string values.
fn declares_capabilities(member: &Value) -> bool {
    sole(member, "xms_cc")
        .and_then(|capabilities| sole(capabilities, "values"))
        .and_then(Value::as_array)
        .is_some_and(|values| values.iter().all(Value::is_string))
}

/// Whether each claim an `id_token` member requests is `null`, `{}`, or `{"essential":false}`.
fn requests_voluntary_claims(member: &Value) -> bool {
    member.as_object().is_some_and(|claims| {
        claims.values().all(|claim| match claim {
            Value::Null => true,
            Value::Object(request) => request
                .iter()
                .all(|(key, value)| key == "essential" && value.as_bool() == Some(false)),
            _ => false,
        })
    })
}

/// The value of `key` when it is an object's only member.
fn sole<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .as_object()
        .filter(|object| object.len() == 1)?
        .get(key)
}

/// The principal names that sign in to `tenant` as its own users, sorted ignoring case.
///
/// They are each enabled member, which the account picker signs in, and each enabled guest with a
/// test password, which the password form signs in. A guest without one signs in with its home
/// account instead, which its home tenant lists.
#[must_use]
pub fn sign_in_names<T: TenantRead>(tenant: &T) -> Vec<&str> {
    let mut names: Vec<&str> = tenant
        .users()
        .into_iter()
        .filter(|user| {
            pages::enabled(user.graph())
                && (text(user.graph(), "userType") == "Member"
                    || tenant.password(user.id()).is_some())
        })
        .map(|user| text(user.graph(), "userPrincipalName"))
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names
}

fn authenticate(tenant: &impl TenantRead, fields: &HashMap<String, String>) -> Option<String> {
    let user = tenant.user_by_principal_name(value(fields, "username"))?;
    let checked = match value(fields, "path") {
        "pick" => !fields.contains_key("password") && text(user.graph(), "userType") == "Member",
        "" | "password" => tenant
            .password(user.id())
            .is_some_and(|p| Some(p) == fields.get("password").map(String::as_str)),
        _ => false,
    };
    (checked && pages::enabled(user.graph())).then(|| user.id().to_owned())
}

/// Whether a request asks for `client_info`, as MSAL.NET's authorization and token requests do
/// with `client_info=1`.
fn requests_client_info(fields: &HashMap<String, String>) -> bool {
    value(fields, "client_info") == "1"
}
