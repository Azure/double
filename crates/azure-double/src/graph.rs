//! Microsoft Graph v1.0 reads over one shared tenant snapshot per request.

use std::ffi::OsString;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use azure_double::LISTENING;
use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_directory::{Collection, DIRECTORY, Directory, Resource, Tenant};
use azure_double_provider::http::StatusCode;
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration};
use azure_double_provider::{
    Ask, Call, Decision, Host, Plane, Principal, Provider, Refusal, Response, Route, Stage, Verdict,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value, json};

mod auth;
mod membership;
mod query;
mod range;
mod routes;

use routes::GraphRoute;

const DEFAULT_PAGE_SIZE: NonZeroUsize = NonZeroUsize::new(100).expect("a positive page size");
const SERVICE_PRINCIPAL_PAGE_LIMIT: NonZeroUsize =
    NonZeroUsize::new(100).expect("a positive page size");
const CUSTOM_SECURITY_ATTRIBUTES: &str = "customSecurityAttributes";

/// The settings a running instance gives Microsoft Graph, as the executable reads them from the
/// process environment when it starts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Settings {
    /// `AZURE_DOUBLE_GRAPH_AUTHORITY`: the origin of the authority whose tokens Graph accepts in
    /// place of the instance's authority listener.
    pub(crate) authority: Option<String>,
    /// `AZURE_DOUBLE_GRAPH_SEED`: the seed of Graph's request identifiers, a whole number from 0
    /// to 18446744073709551615. Without it, Graph draws a seed from the host. Only a `start`
    /// that includes Graph validates it; other invocations ignore the value.
    pub(crate) seed: Option<OsString>,
}

impl Settings {
    /// The seed `AZURE_DOUBLE_GRAPH_SEED` names, or a message that says what's wrong with it.
    fn seed(&self) -> Result<Option<u64>, String> {
        self.seed
            .as_ref()
            .map(|value| {
                value
                    .to_str()
                    .and_then(|text| text.parse().ok())
                    .ok_or_else(|| {
                        format!(
                            "AZURE_DOUBLE_GRAPH_SEED is {}, which isn't a seed. Set it to a whole \
                         number from 0 to {}, or unset it to let Graph draw a seed.",
                            value.to_string_lossy(),
                            u64::MAX
                        )
                    })
            })
            .transpose()
    }
}

/// Microsoft Graph's declaration: the service `graph`, which needs the tenant store and the
/// service clock and serves the Microsoft Graph listener with `settings`. It applies the seed
/// setting only when the command answers requests, which [`LISTENING`] marks.
pub(crate) fn declaration(settings: Settings) -> Declaration {
    Declaration::new("graph", "Microsoft Graph v1.0 reads.", move |handles| {
        let directory = handles.require(&DIRECTORY)?;
        let clock = handles.require(&CLOCK)?;
        let listening = handles.get(&LISTENING).is_some();
        let graph = configured(directory, clock, &settings, listening, || {
            Randomness::new().seed()
        })?;
        Ok(Built::new().provider(Box::new(graph)))
    })
    .listed("Microsoft Graph", Category::Identity)
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .hosts(&[Host::Graph])
}

/// Graph with `settings`. When `listening`, its request identifiers come from the configured
/// seed, and only without one from `host_seed`, which draws a seed from the host. A command that
/// answers no requests reads no seed setting, so a bad value can't stop it.
fn configured(
    directory: Arc<Directory>,
    clock: ServiceClock,
    settings: &Settings,
    listening: bool,
    host_seed: impl FnOnce() -> u64,
) -> Result<Graph, String> {
    let configured = if listening { settings.seed()? } else { None };
    let seed = match configured {
        Some(seed) => seed,
        None => host_seed(),
    };
    Ok(Graph::with_seed(directory, clock, seed).with_authority(settings.authority.clone()))
}

pub struct Graph {
    directory: Arc<Directory>,
    clock: ServiceClock,
    authority: Option<String>,
    /// The seed of the request identifiers, which a test sets to reproduce them.
    seed: u64,
    request_ids: AtomicU64,
}

impl Graph {
    /// Serves the directory on the instance's service clock, which checks token lifetimes and
    /// dates error bodies. Its request identifiers come from `seed`, so a rerun with the same seed
    /// and the same requests sees the same identifiers.
    pub fn with_seed(directory: Arc<Directory>, clock: ServiceClock, seed: u64) -> Self {
        Self {
            directory,
            clock,
            authority: None,
            seed,
            request_ids: AtomicU64::new(0),
        }
    }

    /// Returns the next request identifier: 32 lowercase hexadecimal digits. Each identifier comes
    /// from the seed and the request's own position, so one seed and one request order give the
    /// same identifiers. Setting the GUID version and variant bits drops six bits, so different
    /// seeds can still share an identifier.
    fn request_id(&self) -> String {
        let position = self.request_ids.fetch_add(1, Ordering::Relaxed);
        Randomness::guid_at(self.seed, position)
            .to_string()
            .replace('-', "")
    }

    /// Accepts tokens from the authority at `authority` instead of the instance's authority
    /// listener, when `authority` names one.
    pub fn with_authority(self, authority: Option<String>) -> Self {
        Self { authority, ..self }
    }

    /// The identity a request runs as if the core lets it through against a refusal: the
    /// documented synthetic principal in the tenant that the token's unverified `tid` names, or in
    /// the only imported tenant. With no such tenant there is no one to answer as, so the refusal
    /// stands.
    fn accept_all(&self, call: &Call<'_>) -> Option<Principal> {
        let hint = auth::unverified_tenant(call);
        self.directory
            .tenant_or_only(hint.as_deref())
            .map(|tenant| Principal::accept_all(Some(tenant.id().to_owned())))
    }

    /// Checks the caller, asks the core whether the request goes on, and answers from the
    /// caller's tenant.
    fn serve(&self, call: &Call<'_>) -> Response {
        let Some(route) = GraphRoute::of(call) else {
            return unsupported(call, "This Graph operation is not modeled.")
                .render(self.clock.now(), &self.request_id());
        };
        let found = auth::authenticate(
            call,
            &self.directory,
            &self.clock,
            self.authority.as_deref(),
        );
        let verdict = match &found {
            Ok(identity) => Verdict::Accepted(Principal::verified(
                identity.oid.clone(),
                Some(identity.tenant.id().to_owned()),
            )),
            Err(failure) => Verdict::Refused(Refusal {
                response: failure.render(self.clock.now(), &self.request_id()),
                stage: Stage::Authentication,
                accept_all: self.accept_all(call),
            }),
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "the authorization point receives the ID as the name of the action"
        )]
        let action = route.id().text();
        let decision = call.gate.decide(Ask {
            plane: Plane::Data,
            host: Host::Graph,
            request: call.request,
            action,
            scope: call.request.uri().path(),
            verdict,
        });
        let principal = match decision {
            Decision::Allow { principal, .. } => principal,
            Decision::Deny { response, .. } => return response,
        };
        let identity = match found {
            Ok(identity) => identity,
            // The core let the request through against the refusal, as the principal it was
            // offered. That principal is app-only: it holds no delegated permission.
            Err(failure) => match principal
                .tenant_id
                .as_deref()
                .and_then(|id| self.directory.tenant(id))
            {
                Some(tenant) => auth::Identity {
                    tenant,
                    oid: principal.object_id,
                    delegated: false,
                    // The core chose to let the request through, so the principal isn't
                    // limited to reading itself.
                    self_only: false,
                },
                None => return failure.render(self.clock.now(), &self.request_id()),
            },
        };
        match answer(call, route, &identity) {
            Ok(value) => azure_double_provider::response::json(StatusCode::OK, &value),
            Err(failure) => failure.render(self.clock.now(), &self.request_id()),
        }
    }
}
/// Answers an authenticated call from the caller's tenant.
fn answer(
    call: &Call<'_>,
    route: GraphRoute<'_>,
    identity: &auth::Identity,
) -> Result<Value, Failure> {
    let tenant = &identity.tenant;
    if !routes::checks_caller(route) {
        auth::allow(call, identity, None)?;
    }
    let query = query::Query::parse(call.request, routes::scope(route))
        .map_err(|message| unsupported(call, message))?;
    let decode = |id| query::decode(id).map_err(|message| unsupported(call, message));
    match route {
        GraphRoute::Users => users(call, tenant, &query),
        GraphRoute::Groups => {
            let groups = tenant.resources(Collection::Groups);
            list(call, Collection::Groups, groups, &query)
        }
        GraphRoute::User { id } => {
            let id = decode(id)?;
            let user = tenant
                .user(&id)
                .or_else(|| tenant.user_by_principal_name(&id))
                .ok_or_else(|| not_found(call, &id))?;
            Ok(project(user, Collection::Users, &query))
        }
        GraphRoute::Group { id } => {
            let group = group(call, tenant, &decode(id)?)?;
            Ok(project(group, Collection::Groups, &query))
        }
        GraphRoute::Object { id } => {
            let id = decode(id)?;
            let (resource, kind) = object(tenant, &id).ok_or_else(|| not_found(call, &id))?;
            Ok(project(resource, kind, &query))
        }
        GraphRoute::ServicePrincipals => service_principals(call, identity, &query),
        GraphRoute::ServicePrincipal { id } => {
            let id = decode(id)?;
            refuse_security_attributes(call, &query)?;
            let found = tenant.resource(Collection::ServicePrincipals, &id);
            service_principal(call, identity, found, &id, &query)
        }
        GraphRoute::ServicePrincipalApp { id } => {
            let id = decode(id)?;
            refuse_security_attributes(call, &query)?;
            let app_id = id
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
                .filter(|app_id| !app_id.is_empty())
                .ok_or_else(|| unsupported(call, "Only a quoted appId key is modeled."))?;
            let found = tenant.service_principal_by_app_id(app_id);
            service_principal(call, identity, found, app_id, &query)
        }
        GraphRoute::Me => {
            let user = signed_in(call, identity)?;
            Ok(project(user, Collection::Users, &query))
        }
        GraphRoute::MeMember => {
            membership::direct(call, tenant, signed_in(call, identity)?, &query)
        }
        GraphRoute::MeCheck => membership::check(call, tenant, Some(signed_in(call, identity)?)),
        GraphRoute::MeGet => membership::get(call, tenant, Some(signed_in(call, identity)?)),
        GraphRoute::UserMember { id } => {
            membership::direct(call, tenant, user(call, tenant, &decode(id)?)?, &query)
        }
        GraphRoute::UserTransitive { id } => {
            membership::transitive(call, tenant, user(call, tenant, &decode(id)?)?, &query)
        }
        GraphRoute::GroupMember { id } => {
            membership::direct(call, tenant, group(call, tenant, &decode(id)?)?, &query)
        }
        GraphRoute::GroupTransitive { id } => {
            membership::transitive(call, tenant, group(call, tenant, &decode(id)?)?, &query)
        }
        GraphRoute::UserCheck { id } => membership::check(call, tenant, tenant.user(&decode(id)?)),
        GraphRoute::UserGet { id } => membership::get(call, tenant, tenant.user(&decode(id)?)),
        GraphRoute::GroupCheck { id } => {
            let group = tenant.resource(Collection::Groups, &decode(id)?);
            membership::check(call, tenant, group)
        }
        GraphRoute::GroupGet { id } => {
            let group = tenant.resource(Collection::Groups, &decode(id)?);
            membership::get(call, tenant, group)
        }
        GraphRoute::ObjectCheck { id } => {
            let object = object(tenant, &decode(id)?).map(|(object, _)| object);
            membership::check(call, tenant, object)
        }
        GraphRoute::ObjectGet { id } => {
            let object = object(tenant, &decode(id)?).map(|(object, _)| object);
            membership::get(call, tenant, object)
        }
    }
}

/// Lists the users that match `query`.
fn users(call: &Call<'_>, tenant: &Tenant, query: &query::Query) -> Result<Value, Failure> {
    if query.select.iter().flatten().any(|name| {
        SINGLE_USER_ONLY
            .iter()
            .any(|only| only.eq_ignore_ascii_case(name))
    }) {
        return Err(unsupported(
            call,
            "This property can't be returned within a user collection. Get the user by ID to select it.",
        ));
    }
    let users = tenant.resources(Collection::Users);
    list(call, Collection::Users, users, query)
}

/// Answers with a page of the users or groups in `found` that match `query`.
fn list<'a>(
    call: &Call<'_>,
    kind: Collection,
    found: impl Iterator<Item = &'a Resource>,
    query: &query::Query,
) -> Result<Value, Failure> {
    let values = found
        .filter(|r| query.matches(r.graph()))
        .map(|r| project(r, kind, query))
        .collect();
    collection_page(call, query, values, "directoryObjects")
}

/// Lists the service principals that match `query`. A caller without application
/// permissions sees only its own (see [`auth::allow`]).
fn service_principals(
    call: &Call<'_>,
    identity: &auth::Identity,
    query: &query::Query,
) -> Result<Value, Failure> {
    refuse_security_attributes(call, query)?;
    if query.count
        && !call
            .request
            .headers()
            .get("consistencylevel")
            .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"eventual"))
    {
        return Err(unsupported(
            call,
            "A service principal count requires ConsistencyLevel: eventual.",
        ));
    }
    let found: Vec<&Resource> = identity
        .tenant
        .resources(Collection::ServicePrincipals)
        .filter(|r| query.matches(r.graph()))
        .collect();
    let ids: Vec<&str> = found.iter().map(|r| r.id()).collect();
    auth::allow(call, identity, Some(&ids))?;
    let values = found
        .into_iter()
        .map(|r| project(r, Collection::ServicePrincipals, query))
        .collect();
    let top = query
        .top
        .unwrap_or(DEFAULT_PAGE_SIZE)
        .min(SERVICE_PRINCIPAL_PAGE_LIMIT);
    page_with_size(call, query, values, &service_principal_set(query), top)
}

/// Answers with `found`, the service principal whose object ID or `appId` is `key`. A caller
/// without application permissions reads only its own (see [`auth::allow`]).
fn service_principal(
    call: &Call<'_>,
    identity: &auth::Identity,
    found: Option<&Resource>,
    key: &str,
    query: &query::Query,
) -> Result<Value, Failure> {
    let ids: Vec<&str> = found.iter().map(|r| r.id()).collect();
    auth::allow(call, identity, Some(&ids))?;
    let resource = found.ok_or_else(|| not_found(call, key))?;
    let mut value = project(resource, Collection::ServicePrincipals, query);
    if query.select.is_some()
        && let Some(object) = value.as_object_mut()
    {
        object.insert(
            "@odata.context".into(),
            context(call, &format!("{}/$entity", service_principal_set(query))).into(),
        );
    }
    Ok(value)
}

fn refuse_security_attributes(call: &Call<'_>, query: &query::Query) -> Result<(), Failure> {
    if query
        .select
        .iter()
        .flatten()
        .any(|field| field.eq_ignore_ascii_case(CUSTOM_SECURITY_ATTRIBUTES))
    {
        return Err(unsupported(
            call,
            "The customSecurityAttributes property is not modeled.",
        ));
    }
    Ok(())
}

/// The entity set a service principal read's `@odata.context` names. With `$select`, Graph lists
/// the selected properties in parentheses, as the examples on List servicePrincipals
/// (`$metadata#servicePrincipals(id,displayName)`) and Get servicePrincipal
/// (`$metadata#servicePrincipals(customSecurityAttributes)/$entity`) show.
fn service_principal_set(query: &query::Query) -> String {
    match &query.select {
        Some(fields) => format!("servicePrincipals({})", fields.join(",")),
        None => "servicePrincipals".into(),
    }
}

/// The signed-in user of a `/me` request. Learn's `/me` forms take delegated
/// permissions only, so an app-only token gets Graph's observed `400 BadRequest`
/// (msgraph-sdk-php#1163, msgraph-sdk-dotnet#1681), and a delegated token whose
/// `oid` isn't a tenant user is unauthorized.
fn signed_in<'a>(call: &Call<'_>, identity: &'a auth::Identity) -> Result<&'a Resource, Failure> {
    if !identity.delegated {
        return Err(error(
            call,
            StatusCode::BAD_REQUEST,
            "BadRequest",
            "/me request is only valid with delegated authentication flow.",
        ));
    }
    identity
        .tenant
        .user(&identity.oid)
        .ok_or_else(|| auth::unauthorized(call))
}

fn user<'a>(call: &Call<'_>, tenant: &'a Tenant, id: &str) -> Result<&'a Resource, Failure> {
    tenant.user(id).ok_or_else(|| not_found(call, id))
}

fn group<'a>(call: &Call<'_>, tenant: &'a Tenant, id: &str) -> Result<&'a Resource, Failure> {
    tenant
        .resource(Collection::Groups, id)
        .ok_or_else(|| not_found(call, id))
}

fn object<'a>(tenant: &'a Tenant, id: &str) -> Option<(&'a Resource, Collection)> {
    tenant.user(id).map(|r| (r, Collection::Users)).or_else(|| {
        tenant
            .resource(Collection::Groups, id)
            .map(|r| (r, Collection::Groups))
    })
}

/// The properties that List users, Get user and `/me` return without `$select`:
/// <https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#optional-query-parameters>.
const USER_DEFAULTS: [&str; 11] = [
    "businessPhones",
    "displayName",
    "givenName",
    "id",
    "jobTitle",
    "mail",
    "mobilePhone",
    "officeLocation",
    "preferredLanguage",
    "surname",
    "userPrincipalName",
];

/// The group properties marked "Returned by default" on the group resource page:
/// <https://learn.microsoft.com/en-us/graph/api/resources/group?view=graph-rest-1.0#properties>.
const GROUP_DEFAULTS: [&str; 29] = [
    "classification",
    "createdDateTime",
    "description",
    "displayName",
    "expirationDateTime",
    "groupTypes",
    "id",
    "isAssignableToRole",
    "mail",
    "mailEnabled",
    "mailNickname",
    "membershipRule",
    "membershipRuleProcessingState",
    "onPremisesDomainName",
    "onPremisesLastSyncDateTime",
    "onPremisesNetBiosName",
    "onPremisesProvisioningErrors",
    "onPremisesSamAccountName",
    "onPremisesSecurityIdentifier",
    "onPremisesSyncEnabled",
    "preferredDataLocation",
    "preferredLanguage",
    "proxyAddresses",
    "renewedDateTime",
    "resourceProvisioningOptions",
    "securityEnabled",
    "securityIdentifier",
    "theme",
    "visibility",
];

/// The user properties that List users can't return, which `$select` on `/users` answers with
/// `501 Not Implemented`
/// (<https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#response>).
const SINGLE_USER_ONLY: [&str; 11] = [
    "aboutMe",
    "birthday",
    "hireDate",
    "interests",
    "mySite",
    "pastProjects",
    "preferredName",
    "responsibilities",
    "schools",
    "skills",
    "mailboxSettings",
];

/// Graph's error for a user, group or directory object in the path that doesn't exist. Microsoft
/// Learn shows this code and message for `GET /v1.0/users/{upn}`
/// (<https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/users-groups-entra-apis/microsoft-graph-api-query-can-not-get-business-to-business-user>),
/// and a maintainer reproduced them for a missing user's `memberOf`
/// (<https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435>), with status 404 in
/// <https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/290>. Groups, service principals and
/// other directory objects get the same answer by inference.
fn not_found(call: &Call<'_>, id: &str) -> Failure {
    error(
        call,
        StatusCode::NOT_FOUND,
        "Request_ResourceNotFound",
        &format!(
            "Resource '{id}' does not exist or one of its queried reference-property objects are not present."
        ),
    )
}

/// A resource as a read returns it. The service principal default omits custom security
/// attributes and nulls each certificate's `key` (see [`hide_keys_in`]).
fn project(resource: &Resource, kind: Collection, query: &query::Query) -> Value {
    let mut value = resource.graph().clone();
    if kind == Collection::ServicePrincipals {
        value.remove(CUSTOM_SECURITY_ATTRIBUTES);
    }
    if let Some(fields) = &query.select {
        value.retain(|name, _| fields.contains(name) || name == "id");
    } else if kind == Collection::ServicePrincipals {
        hide_keys_in(&mut value);
    } else {
        let defaults: &[&str] = match kind {
            Collection::Users => &USER_DEFAULTS,
            _ => &GROUP_DEFAULTS,
        };
        value.retain(|name, _| defaults.contains(&name.as_str()));
    }
    value.insert(
        "@odata.type".into(),
        match kind {
            Collection::Users => "#microsoft.graph.user",
            Collection::ServicePrincipals => "#microsoft.graph.servicePrincipal",
            _ => "#microsoft.graph.group",
        }
        .into(),
    );
    Value::Object(value)
}

/// Nulls each certificate's `key` in a read without `$select`. On lists that select
/// `keyCredentials`, the emulator preserves the key as the list operation documents.
/// The `keyCredential` resource contract disagrees; Microsoft Graph's list behavior is unresolved.
fn hide_keys_in(value: &mut Map<String, Value>) {
    if let Some(Value::Array(credentials)) = value.get_mut("keyCredentials") {
        for credential in credentials.iter_mut().filter_map(Value::as_object_mut) {
            credential.insert("key".into(), Value::Null);
        }
    }
}

fn context(call: &Call<'_>, suffix: &str) -> String {
    format!(
        "{}v1.0/$metadata#{suffix}",
        call.origins
            .get(Host::Graph)
            .expect("Graph listener is running")
    )
}

fn collection_page(
    call: &Call<'_>,
    query: &query::Query,
    values: Vec<Value>,
    entity_set: &str,
) -> Result<Value, Failure> {
    page_with_size(
        call,
        query,
        values,
        entity_set,
        query.top.unwrap_or(DEFAULT_PAGE_SIZE),
    )
}

fn page_with_size(
    call: &Call<'_>,
    query: &query::Query,
    values: Vec<Value>,
    entity_set: &str,
    top: NonZeroUsize,
) -> Result<Value, Failure> {
    let count = values.len();
    let Some(page) = range::page(count, query.offset, top) else {
        return Err(unsupported(
            call,
            "The continuation is outside this collection.",
        ));
    };
    let mut body = Map::from_iter([
        ("@odata.context".into(), context(call, entity_set).into()),
        (
            "value".into(),
            Value::Array(
                values
                    .into_iter()
                    .skip(page.start)
                    .take(page.end - page.start)
                    .collect(),
            ),
        ),
    ]);
    if query.count {
        body.insert("@odata.count".into(), count.into());
    }
    if let Some(next) = page.next {
        let cursor = URL_SAFE_NO_PAD.encode(next.to_string());
        let parameters = query.continuation(&cursor);
        body.insert(
            "@odata.nextLink".into(),
            format!(
                "{}{}?{parameters}",
                call.origins
                    .get(Host::Graph)
                    .expect("Graph listener is running")
                    .trim_end_matches('/'),
                call.request.uri().path()
            )
            .into(),
        );
    }
    Ok(Value::Object(body))
}

/// A Graph error answer, dated with the service time when it is sent.
pub(super) struct Failure {
    status: StatusCode,
    code: String,
    message: String,
    client: Option<String>,
}

impl Failure {
    fn render(&self, now: SystemTime, id: &str) -> Response {
        let date = time::OffsetDateTime::from(now)
            .format(&time::format_description::well_known::Rfc3339)
            .expect("UTC time is representable");
        let mut result = azure_double_provider::response::json(
            self.status,
            &json!({"error":{"code":self.code,"message":self.message,
            "innerError":{"request-id":id,"date":date,"client-request-id":self.client}}}),
        );
        result.headers_mut().insert(
            "request-id",
            id.parse().expect("hex request ID is a valid header"),
        );
        result
    }
}

fn error(call: &Call<'_>, status: StatusCode, code: &str, message: &str) -> Failure {
    Failure {
        status,
        code: code.to_owned(),
        message: message.to_owned(),
        client: call
            .request
            .headers()
            .get("client-request-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
    }
}
fn unsupported(call: &Call<'_>, message: &str) -> Failure {
    error(call, StatusCode::NOT_IMPLEMENTED, "NotImplemented", message)
}

impl Provider for Graph {
    fn routes(&self) -> Vec<Route> {
        GraphRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        self.serve(call)
    }
}

#[cfg(test)]
mod tests {
    //! The answers after authentication, read from the offline harness seed.

    use std::sync::Arc;

    use azure_double_ambient::ServiceClock;
    use azure_double_directory::Directory;
    use azure_double_provider::http::{Method, StatusCode};
    use azure_double_provider::{
        Ask, Authorizer, Call, Decision, Gate, Host, Origins, Provider, Reason, Refusal, Request,
        Standard, Verdict,
    };
    use serde_json::{Map, Value};
    use std::time::SystemTime;

    use super::{Graph, GraphRoute, USER_DEFAULTS, answer, auth::Identity};

    const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
    const ALEX: &str = "4d743db0-1f43-4957-a6f2-97959524a0d9";
    const ADMINS: &str = "7c5f1bf7-8021-4327-b7fa-3e9bb7f71241";
    const ABSENT: &str = "0b7d5e4f-3a6e-4c1d-9f2a-6c3b8e1d2f40";

    fn seeded() -> Directory {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../azure-double-directory/tests/seed/contoso.json");
        let text = std::fs::read_to_string(path).expect("the seed is readable");
        let seed: Map<String, Value> = serde_json::from_str(&text).expect("the seed is JSON");
        let directory = Directory::new();
        directory.import(&seed, None).expect("the seed imports");
        directory
    }

    fn identity() -> Identity {
        Identity {
            tenant: seeded().tenant(TENANT).expect("the seed's tenant"),
            oid: ALEX.to_owned(),
            delegated: true,
            self_only: false,
        }
    }

    /// Answers `method path` for route `route`, with `id` captured from the path, for Alex's
    /// delegated token.
    fn call(
        route: &'static str,
        method: Method,
        path: &str,
        id: Option<&str>,
    ) -> (StatusCode, Value) {
        call_as(&identity(), route, method, path, id)
    }

    /// Answers `method path` for route `route` as `identity`.
    fn call_as(
        identity: &Identity,
        route: &'static str,
        method: Method,
        path: &str,
        id: Option<&str>,
    ) -> (StatusCode, Value) {
        let request: Request = azure_double_provider::http::Request::builder()
            .method(method)
            .uri(path)
            .body(if route.ends_with("-check") {
                format!(r#"{{"groupIds":["{ADMINS}"]}}"#).into()
            } else if route.ends_with("-get") {
                r#"{"securityEnabledOnly":false}"#.into()
            } else {
                Vec::new().into()
            })
            .expect("a valid request");
        let params: Vec<(&'static str, String)> =
            id.map(|id| vec![("id", id.to_owned())]).unwrap_or_default();
        let origins = origins();
        let gate = Gate::standard();
        let call = Call::new(route, &params, &request, &origins, &gate);
        let route = GraphRoute::of(&call).expect("one of Graph's routes");
        match answer(&call, route, identity) {
            Ok(value) => (StatusCode::OK, value),
            Err(failure) => {
                let response =
                    failure.render(SystemTime::UNIX_EPOCH, "0123456789abcdef0123456789abcdef");
                (
                    response.status(),
                    serde_json::from_slice(response.body()).expect("a JSON error body"),
                )
            }
        }
    }

    fn keys(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("a JSON object")
            .keys()
            .map(String::as_str)
            .filter(|key| !key.starts_with('@'))
            .collect();
        keys.sort_unstable();
        keys
    }

    fn assert_user_defaults(user: &Value) {
        for key in keys(user) {
            assert!(
                USER_DEFAULTS.contains(&key),
                "{key} is not a default property: {user}"
            );
        }
        assert_eq!(user["id"].as_str().map(str::len), Some(36), "{user}");
    }

    /// The not-found error that Microsoft Learn shows for `GET /v1.0/users/{upn}` on a user that
    /// doesn't exist:
    /// <https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/users-groups-entra-apis/microsoft-graph-api-query-can-not-get-business-to-business-user>.
    fn assert_not_found(status: StatusCode, body: &Value, id: &str) {
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["error"]["code"], "Request_ResourceNotFound", "{body}");
        assert_eq!(
            body["error"]["message"],
            format!(
                "Resource '{id}' does not exist or one of its queried reference-property objects are not present."
            ),
            "{body}"
        );
        assert!(
            body["error"]["innerError"]["request-id"].is_string(),
            "{body}"
        );
    }

    #[test]
    fn a_missing_user_gets_graphs_documented_not_found_error() {
        let (status, body) = call(
            "user",
            Method::GET,
            &format!("/v1.0/users/{ABSENT}"),
            Some(ABSENT),
        );
        assert_not_found(status, &body, ABSENT);
        let upn = "nobody@contoso.example";
        let (status, body) = call(
            "user",
            Method::GET,
            &format!("/v1.0/users/{upn}"),
            Some(upn),
        );
        assert_not_found(status, &body, upn);
    }

    #[test]
    fn a_missing_users_memberof_gets_graphs_documented_not_found_error() {
        let path = format!("/v1.0/users/{ABSENT}/memberOf");
        let (status, body) = call("user-member", Method::GET, &path, Some(ABSENT));
        assert_not_found(status, &body, ABSENT);
    }

    #[test]
    fn users_without_select_return_only_the_default_properties() {
        let (status, list) = call("users", Method::GET, "/v1.0/users", None);
        assert_eq!(status, StatusCode::OK, "{list}");
        let users = list["value"].as_array().expect("a user collection");
        assert_ne!(users.len(), 0);
        users.iter().for_each(assert_user_defaults);
        let (_, user) = call(
            "user",
            Method::GET,
            &format!("/v1.0/users/{ALEX}"),
            Some(ALEX),
        );
        assert_user_defaults(&user);
        assert_eq!(user["userPrincipalName"], "alex.admin@contoso.example");
        let (_, me) = call("me", Method::GET, "/v1.0/me", None);
        assert_user_defaults(&me);
    }

    #[test]
    fn select_still_returns_a_non_default_user_property() {
        let path = format!("/v1.0/users/{ALEX}?$select=id,accountEnabled,userType");
        let (status, user) = call("user", Method::GET, &path, Some(ALEX));
        assert_eq!(status, StatusCode::OK, "{user}");
        assert_eq!(keys(&user), ["accountEnabled", "id", "userType"]);
    }

    #[test]
    fn single_reads_and_membership_actions_reject_unmodeled_query_options() {
        let identity = identity();
        let cases = [
            ("me", Method::GET, "/v1.0/me".to_owned(), None),
            (
                "user",
                Method::GET,
                format!("/v1.0/users/{ALEX}"),
                Some(ALEX),
            ),
            (
                "group",
                Method::GET,
                format!("/v1.0/groups/{ADMINS}"),
                Some(ADMINS),
            ),
            (
                "object",
                Method::GET,
                format!("/v1.0/directoryObjects/{ALEX}"),
                Some(ALEX),
            ),
            (
                "me-get",
                Method::POST,
                "/v1.0/me/getMemberGroups".to_owned(),
                None,
            ),
            (
                "object-check",
                Method::POST,
                format!("/v1.0/directoryObjects/{ALEX}/checkMemberGroups"),
                Some(ALEX),
            ),
        ];
        let collection_options = [
            "%24filter=displayName%20eq%20%27Nobody%27",
            "$top=1",
            "$count=false",
            "$skiptoken=MA",
        ];
        for (route, method, path, id) in cases {
            let select = (method == Method::POST).then_some("$select=id");
            for option in collection_options.into_iter().chain(select) {
                let path = format!("{path}?{option}");
                let (status, body) = call_as(&identity, route, method.clone(), &path, id);
                assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}: {body}");
                assert_eq!(body["error"]["code"], "NotImplemented", "{path}: {body}");
            }
        }
    }

    #[test]
    fn collection_queries_still_filter_project_count_and_page() {
        let options = concat!(
            "$filter=userPrincipalName%20eq%20%27alex.admin%40contoso.example%27",
            "%20or%20userPrincipalName%20eq%20%27nora.nested%40contoso.example%27",
            "&$select=id,userPrincipalName&$top=1&$count=true",
        );
        let path = format!("/v1.0/users?{options}");
        let (status, first) = call("users", Method::GET, &path, None);
        assert_eq!(status, StatusCode::OK, "{first}");
        assert_eq!(first["@odata.count"], 2, "{first}");
        assert_eq!(first["value"].as_array().expect("a user page").len(), 1);
        assert_eq!(keys(&first["value"][0]), ["id", "userPrincipalName"]);
        let next = first["@odata.nextLink"].as_str().expect("a continuation");
        let (status, last) = call("users", Method::GET, next, None);
        assert_eq!(status, StatusCode::OK, "{last}");
        assert_eq!(last["@odata.count"], 2, "{last}");
        assert_eq!(last["value"].as_array().expect("a user page").len(), 1);
        assert_eq!(keys(&last["value"][0]), ["id", "userPrincipalName"]);
        assert!(last.get("@odata.nextLink").is_none(), "{last}");
        let mut names = [
            first["value"][0]["userPrincipalName"]
                .as_str()
                .expect("a principal name on the first page"),
            last["value"][0]["userPrincipalName"]
                .as_str()
                .expect("a principal name on the last page"),
        ];
        names.sort_unstable();
        assert_eq!(
            names,
            ["alex.admin@contoso.example", "nora.nested@contoso.example"]
        );
    }

    /// "Attempting to use `$select` on the `/users` collection to retrieve properties that can't
    /// be returned within a user collection ... returns a `501 Not Implemented` error code."
    /// (List users, Response.)
    #[test]
    fn the_users_list_refuses_single_user_properties_with_501() {
        for property in [
            "aboutMe",
            "birthday",
            "hireDate",
            "interests",
            "mySite",
            "pastProjects",
            "preferredName",
            "responsibilities",
            "schools",
            "skills",
            "mailboxSettings",
        ] {
            let path = format!("/v1.0/users?$select=id,{property}");
            let (status, body) = call("users", Method::GET, &path, None);
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{property}: {body}");
        }
        let path = format!("/v1.0/users/{ALEX}?$select=id,aboutMe");
        let (status, body) = call("user", Method::GET, &path, Some(ALEX));
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    /// No published contract or recorded result shows what Graph returns for a membership action
    /// on an object that doesn't exist, so the emulator reports it as not modeled.
    #[test]
    fn membership_actions_on_a_missing_object_are_not_modeled() {
        for (route, path) in [
            ("user-check", "users/{id}/checkMemberGroups"),
            ("group-check", "groups/{id}/checkMemberGroups"),
            ("object-check", "directoryObjects/{id}/checkMemberGroups"),
            ("user-get", "users/{id}/getMemberGroups"),
            ("group-get", "groups/{id}/getMemberGroups"),
            ("object-get", "directoryObjects/{id}/getMemberGroups"),
        ] {
            let path = format!("/v1.0/{}", path.replace("{id}", ABSENT));
            let (status, body) = call(route, Method::POST, &path, Some(ABSENT));
            assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{route}: {body}");
            assert_eq!(body["error"]["code"], "NotImplemented", "{route}: {body}");
        }
    }

    /// The `/me` forms of the membership operations Learn documents for the signed-in user:
    /// `GET /me/memberOf` (user-list-memberof), `POST /me/checkMemberGroups`
    /// (directoryobject-checkmembergroups) and `POST /me/getMemberGroups`
    /// (directoryobject-getmembergroups). Each answers exactly as the `/users/{id}` form does for
    /// the user the delegated token's `oid` names.
    const ME_FORMS: [(&str, &str, &str); 3] = [
        ("me-member", "user-member", "memberOf"),
        ("me-check", "user-check", "checkMemberGroups"),
        ("me-get", "user-get", "getMemberGroups"),
    ];

    fn method_of(route: &str) -> Method {
        if route.ends_with("-member") {
            Method::GET
        } else {
            Method::POST
        }
    }

    #[test]
    fn me_membership_forms_are_routed() {
        use azure_double_provider::Provider;
        let graph = Graph::with_seed(Arc::new(Directory::new()), ServiceClock::new(), 0);
        let routes = graph.routes();
        for (me, _, suffix) in ME_FORMS {
            let path = format!("/v1.0/me/{suffix}");
            assert!(
                routes
                    .iter()
                    .any(|r| r.id == me && r.method == method_of(me) && r.path == path),
                "{me}: {path} is not routed"
            );
        }
    }

    #[test]
    fn me_membership_forms_answer_for_the_signed_in_user() {
        for (me, user, suffix) in ME_FORMS {
            let (status, mine) = call(me, method_of(me), &format!("/v1.0/me/{suffix}"), None);
            assert_eq!(status, StatusCode::OK, "{me}: {mine}");
            let path = format!("/v1.0/users/{ALEX}/{suffix}");
            let (_, theirs) = call(user, method_of(user), &path, Some(ALEX));
            assert_eq!(mine, theirs, "{me}");
        }
        let (_, groups) = call("me-get", Method::POST, "/v1.0/me/getMemberGroups", None);
        assert!(
            groups["value"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|id| id == ADMINS)),
            "{groups}"
        );
    }

    /// Learn: "Calling the `/me` endpoint requires a signed-in user and therefore a delegated
    /// permission. Application permissions aren't supported when using the `/me` endpoint." An
    /// app-only token gets the same refusal as `GET /me`.
    #[test]
    fn me_membership_forms_refuse_application_tokens() {
        let mut app = identity();
        app.delegated = false;
        let (me_status, me_body) = call_as(&app, "me", Method::GET, "/v1.0/me", None);
        assert_ne!(me_status, StatusCode::OK, "{me_body}");
        for (route, _, suffix) in ME_FORMS {
            let path = format!("/v1.0/me/{suffix}");
            let (status, body) = call_as(&app, route, method_of(route), &path, None);
            assert_eq!(status, me_status, "{route}: {body}");
            assert_eq!(body["error"]["code"], me_body["error"]["code"], "{route}");
            assert_eq!(
                body["error"]["message"], me_body["error"]["message"],
                "{route}"
            );
        }
    }

    /// Graph answers an app-only `GET https://graph.microsoft.com/v1.0/me` with `400 Bad Request`
    /// and `{"error":{"code":"BadRequest","message":"/me request is only valid with delegated
    /// authentication flow.",...}}`, as quoted in
    /// <https://github.com/microsoftgraph/msgraph-sdk-php/issues/1163>, and Microsoft.Graph v5
    /// reads the same code and message in
    /// <https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1681>. The `/me` membership
    /// forms give the same answer (inferred: the message names `/me`, not one path).
    #[test]
    fn application_tokens_on_me_get_the_documented_bad_request() {
        let mut app = identity();
        app.delegated = false;
        let forms =
            std::iter::once(("me", Method::GET, "/v1.0/me".to_owned())).chain(ME_FORMS.iter().map(
                |(route, _, suffix)| (*route, method_of(route), format!("/v1.0/me/{suffix}")),
            ));
        for (route, method, path) in forms {
            let (status, body) = call_as(&app, route, method, &path, None);
            assert_eq!(status, StatusCode::BAD_REQUEST, "{route}: {body}");
            assert_eq!(body["error"]["code"], "BadRequest", "{route}");
            assert_eq!(
                body["error"]["message"],
                "/me request is only valid with delegated authentication flow.",
                "{route}"
            );
        }
    }

    /// Graph dates its error bodies with the instance's service clock, the same clock that checks
    /// token lifetimes, so `azure-double time set` moves both.
    #[test]
    fn errors_carry_the_service_time() {
        use std::time::Duration;

        let clock = ServiceClock::new();
        clock.stop(None).expect("a fresh clock");
        clock
            .set(SystemTime::UNIX_EPOCH + Duration::from_hours(500_000), None)
            .expect("a fresh clock");
        let graph = Graph::with_seed(Arc::new(Directory::new()), clock, 0);
        let request = get("/v1.0/me", None);
        let origins = origins();
        let gate = Gate::standard();
        let call = Call::new("me", &[], &request, &origins, &gate);
        let response = graph.handle(&call);
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let body: Value = serde_json::from_slice(response.body()).expect("a JSON error body");
        assert_eq!(body["error"]["innerError"]["date"], "2027-01-15T08:00:00Z");
    }

    #[test]
    fn each_route_finds_an_object_by_its_percent_encoded_id() {
        let client = "95e7707b-531a-48ac-a141-60a70f92a794";
        let app = "'b3c8a1a1-2c5b-48a4-9964-acb43a12405f'";
        for (route, id) in [
            ("user", ALEX),
            ("group", ADMINS),
            ("object", ALEX),
            ("service-principal", client),
            ("service-principal-app", app),
            ("user-member", ALEX),
            ("user-transitive", ALEX),
            ("group-member", ADMINS),
            ("group-transitive", ADMINS),
            ("user-check", ALEX),
            ("group-check", ADMINS),
            ("object-check", ALEX),
            ("user-get", ALEX),
            ("group-get", ADMINS),
            ("object-get", ALEX),
        ] {
            let id = id.replace('-', "%2D");
            let (status, body) = call(route, Method::GET, "/v1.0/any", Some(&id));
            assert_eq!(status, StatusCode::OK, "{route}: {body}");
        }
    }

    #[test]
    fn an_undeclared_route_is_not_modeled() {
        let graph = Graph::with_seed(Arc::new(seeded()), ServiceClock::new(), 0);
        let request = get("/v1.0/devices", None);
        let (origins, gate) = (origins(), Gate::standard());
        let response = graph.handle(&Call::new("devices", &[], &request, &origins, &gate));
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
        assert_eq!(
            body(&response)["error"]["message"],
            "This Graph operation is not modeled."
        );
    }

    fn origins() -> Origins {
        Origins::new(vec![(Host::Graph, "https://localhost/".into())])
    }

    fn get(path: &str, token: Option<&str>) -> Request {
        let mut request = azure_double_provider::http::Request::builder().uri(path);
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        request.body(Vec::new().into()).expect("a valid request")
    }

    fn body(response: &azure_double_provider::Response) -> Value {
        serde_json::from_slice(response.body()).expect("a JSON body")
    }

    /// Stands in for a core that lets a refused request through: it allows each refusal that
    /// offers an identity, as that identity, and keeps every other verdict as it is.
    #[derive(Debug)]
    struct LetsRefusalsThrough;

    impl Authorizer for LetsRefusalsThrough {
        fn decide(&self, ask: Ask<'_>) -> Decision {
            match ask.verdict {
                Verdict::Refused(Refusal {
                    stage,
                    accept_all: Some(principal),
                    ..
                }) => Decision::Allow {
                    principal,
                    reason: Reason::AcceptAll { overridden: stage },
                },
                verdict => Standard.decide(Ask { verdict, ..ask }),
            }
        }
    }

    /// Stands in for a core that refuses every request with an answer of its own.
    #[derive(Debug)]
    struct RefusesEverything;

    impl Authorizer for RefusesEverything {
        fn decide(&self, _ask: Ask<'_>) -> Decision {
            Decision::Deny {
                response: azure_double_provider::http::Response::builder()
                    .status(StatusCode::IM_A_TEAPOT)
                    .body("the core's answer".into())
                    .expect("a valid response"),
                reason: Reason::Provider,
            }
        }
    }

    /// With the authorizer an instance starts with, a request without a token gets the same 401
    /// that Graph answered before it asked the core.
    #[test]
    fn a_request_without_a_token_gets_graphs_401_through_the_default_gate() {
        let graph = Graph::with_seed(Arc::new(seeded()), ServiceClock::new(), 0);
        let request = get("/v1.0/users", None);
        let origins = origins();
        let gate = Gate::standard();
        let call = Call::new("users", &[], &request, &origins, &gate);

        let response = graph.handle(&call);

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().contains_key("request-id"));
        let body = body(&response);
        assert_eq!(body["error"]["code"], "InvalidAuthenticationToken");
        assert_eq!(
            body["error"]["message"],
            "The bearer token is missing or invalid. Supply a valid token from the configured local authority."
        );
        assert!(!gate.overridden());
    }

    /// Graph draws request identifiers from its seed: two Graphs with one seed answer the same
    /// failing requests with the same identifiers, each request gets its own, and the header
    /// matches the body.
    #[test]
    fn request_identifiers_follow_the_seed() {
        let ids = |seed| {
            let graph = Graph::with_seed(Arc::new(seeded()), ServiceClock::new(), seed);
            let origins = origins();
            let gate = Gate::standard();
            (0..2)
                .map(|_| {
                    let request = get("/v1.0/users", None);
                    let response =
                        graph.handle(&Call::new("users", &[], &request, &origins, &gate));
                    let header = response.headers()["request-id"]
                        .to_str()
                        .expect("an ASCII header")
                        .to_owned();
                    assert_eq!(body(&response)["error"]["innerError"]["request-id"], header);
                    header
                })
                .collect::<Vec<_>>()
        };

        let first = ids(7);
        assert_eq!(first, ids(7));
        assert_ne!(first[0], first[1]);
        assert_ne!(first, ids(8));
        assert!(first.iter().all(|id| id.len() == 32), "{first:?}");
    }

    /// The first 256 request identifiers a fresh Graph with `seed` answers with.
    fn request_ids(seed: u64) -> std::collections::BTreeSet<String> {
        let graph = Graph::with_seed(Arc::new(Directory::new()), ServiceClock::new(), seed);
        (0..256).map(|_| graph.request_id()).collect()
    }

    /// Seeds 7 and 8 share none of their first 256 request identifiers, and each replays its own.
    /// Adding the position to the seed, as an earlier derivation did, shifts one seed's identifiers
    /// into its neighbor's.
    #[test]
    fn neighboring_seeds_share_no_request_identifier() {
        let seven = request_ids(7);
        assert_eq!(seven.len(), 256, "one seed repeats no identifier");
        assert_eq!(seven, request_ids(7), "one seed replays its identifiers");
        let eight = request_ids(8);
        assert!(
            seven.is_disjoint(&eight),
            "seeds 7 and 8 share {:?}",
            seven.intersection(&eight).collect::<Vec<_>>()
        );
    }

    /// Seeds 7 and 217186915379526042 share none of their first 256 request identifiers. An earlier
    /// derivation kept 64 bits of each seed's first GUID, where the version bits made these two
    /// seeds give the same identifier at every position.
    #[test]
    fn seeds_that_differ_only_in_version_bits_share_no_request_identifier() {
        let seven = request_ids(7);
        assert_eq!(seven, request_ids(7), "one seed replays its identifiers");
        let other = request_ids(217_186_915_379_526_042);
        assert_eq!(other.len(), 256, "one seed repeats no identifier");
        assert!(
            seven.is_disjoint(&other),
            "seeds 7 and 217186915379526042 share {:?}",
            seven.intersection(&other).collect::<Vec<_>>()
        );
    }

    /// `AZURE_DOUBLE_GRAPH_SEED` takes a whole number, and a value that isn't one stops Graph from
    /// starting with a message that names the variable.
    #[test]
    fn the_graph_seed_setting_takes_a_whole_number() {
        let settings = |seed: Option<&str>| super::Settings {
            authority: None,
            seed: seed.map(Into::into),
        };

        assert_eq!(settings(None).seed(), Ok(None));
        assert_eq!(
            settings(Some("18446744073709551615")).seed(),
            Ok(Some(u64::MAX))
        );
        let refused = settings(Some("0x2a"))
            .seed()
            .expect_err("a hexadecimal seed is refused");
        assert!(
            refused.starts_with("AZURE_DOUBLE_GRAPH_SEED is 0x2a,"),
            "{refused}"
        );
    }

    /// A configured seed is Graph's seed, and Graph draws from the host only without one.
    #[test]
    fn a_configured_graph_seed_draws_nothing_from_the_host() {
        let settings = |seed: Option<&str>| super::Settings {
            authority: None,
            seed: seed.map(Into::into),
        };
        let build = |settings: &super::Settings, host_seed: &dyn Fn() -> u64| {
            super::configured(
                Arc::new(Directory::new()),
                ServiceClock::new(),
                settings,
                true,
                host_seed,
            )
        };

        let graph = build(&settings(Some("42")), &|| {
            panic!("a configured seed draws nothing from the host")
        })
        .expect("a whole number is a seed");
        assert_eq!(graph.seed, 42);

        let draws = std::cell::Cell::new(0);
        let graph = build(&settings(None), &|| {
            draws.set(draws.get() + 1);
            7
        })
        .expect("no seed is a valid setting");
        assert_eq!((graph.seed, draws.get()), (7, 1));

        let draws = std::cell::Cell::new(0);
        assert!(
            build(&settings(Some("0x2a")), &|| {
                draws.set(draws.get() + 1);
                7
            })
            .is_err()
        );
        assert_eq!(draws.get(), 0, "a refused seed draws nothing from the host");
    }

    /// A command that answers no requests, such as `--version`, reads no seed setting, so a value
    /// that isn't a seed doesn't stop it.
    #[test]
    fn graph_reads_no_seed_setting_when_it_answers_no_requests() {
        let settings = super::Settings {
            authority: None,
            seed: Some("0x2a".into()),
        };

        let graph = super::configured(
            Arc::new(Directory::new()),
            ServiceClock::new(),
            &settings,
            false,
            || 7,
        )
        .expect("a command that answers no requests ignores the seed setting");
        assert_eq!(graph.seed, 7);
    }

    /// Graph asks the core and obeys it: when the core lets a refused request through, Graph
    /// answers from the tenant, as an application with no delegated permission.
    #[test]
    fn graph_answers_a_request_the_core_lets_through_as_an_app_only_caller() {
        let graph = Graph::with_seed(Arc::new(seeded()), ServiceClock::new(), 0);
        let origins = origins();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));

        let users = get("/v1.0/users", None);
        let response = graph.handle(&Call::new("users", &[], &users, &origins, &gate));
        assert_eq!(response.status(), StatusCode::OK);
        let users = body(&response);
        assert!(
            users["value"]
                .as_array()
                .is_some_and(|users| !users.is_empty()),
            "{users}"
        );
        assert!(gate.overridden());

        // The principal carries no roles, but the core let it through, so it isn't limited to
        // reading its own service principal: it lists every one.
        let principals = get("/v1.0/servicePrincipals", None);
        let response = graph.handle(&Call::new(
            "service-principals",
            &[],
            &principals,
            &origins,
            &gate,
        ));
        assert_eq!(response.status(), StatusCode::OK);
        let principals = body(&response);
        assert!(
            principals["value"]
                .as_array()
                .is_some_and(|principals| principals.len() > 1),
            "{principals}"
        );

        let me = get("/v1.0/me", None);
        let response = graph.handle(&Call::new("me", &[], &me, &origins, &gate));
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            body(&response)["error"]["message"],
            "/me request is only valid with delegated authentication flow."
        );
    }

    /// The unverified `tid` of a token the core lets through chooses only among imported tenants:
    /// a request that names none and finds no tenant to answer from stays refused.
    #[test]
    fn graph_keeps_the_refusal_when_there_is_no_tenant_to_answer_from() {
        let graph = Graph::with_seed(Arc::new(Directory::new()), ServiceClock::new(), 0);
        let request = get("/v1.0/users", None);
        let origins = origins();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));

        let response = graph.handle(&Call::new("users", &[], &request, &origins, &gate));

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(!gate.overridden());
    }

    #[test]
    fn graph_answers_as_the_core_decides_when_the_core_refuses() {
        let graph = Graph::with_seed(Arc::new(seeded()), ServiceClock::new(), 0);
        let request = get("/v1.0/users", None);
        let origins = origins();
        let gate = Gate::new(Arc::new(RefusesEverything));

        let response = graph.handle(&Call::new("users", &[], &request, &origins, &gate));

        assert_eq!(response.status(), StatusCode::IM_A_TEAPOT);
        assert_eq!(response.body().as_ref(), b"the core's answer");
    }
}
