//! The Azure Resource Manager provider: the public cloud metadata that `az cloud register`
//! reads before sign-in, the [subscription list](https://github.com/Azure/double/blob/main/docs/services/arm/README.md#list-subscriptions)
//! and [read](https://github.com/Azure/double/blob/main/docs/services/arm/README.md#read-a-subscription), `Subscriptions_List` and
//! `Subscriptions_Get`, the [regions of a subscription](https://github.com/Azure/double/blob/main/docs/services/arm/README.md#list-locations),
//! `Subscriptions_ListLocations`, the tenant list, `Tenants_List`, and the
//! [creation, reading, existence check, listing and deletion of resource groups](https://github.com/Azure/double/blob/main/docs/services/arm/README.md#create-and-read-resource-groups).
//!
//! It keeps the groups and their delete operations in versioned stores in memory, created with the
//! instance and gone when it stops. A deleted group and its operation stay there, as entries that
//! read as gone, until then. The provider doesn't implement other resource operations.

mod admission;
mod locations;
mod resource_groups;

use std::sync::{Arc, Weak};

use azure_double_ambient::ServiceClock;
use azure_double_bearer::{self as bearer, Checked};
use azure_double_directory::{Collection, DIRECTORY, Directory, Tenant};
use azure_double_provider::cloud::PIPELINE_CLOUD_NAME;
use azure_double_provider::http::{self, StatusCode};
use azure_double_provider::registry::{Built, CLOCK, Category, Declaration, Handle};
use azure_double_provider::resources::{RESOURCES, Resources, Scopes, group_of};
use azure_double_provider::{
    ADMISSION, Admission, Call, Host, Origins, Provider, Response, Route, routes,
};
use serde_json::{Map, Value, json};

/// Declares the Resource Manager provider.
///
/// It needs the tenant store, where it reads tenants and subscriptions, the service clock, which
/// checks token lifetimes and times deletes, and the platform's resource index, which says
/// whether a group still holds a resource.
///
/// It offers Resource Manager's checks under [`ADMISSION`], which the server runs for a route that
/// declares access, and its resource groups under [`RESOURCE_GROUPS`], which the management API's
/// search reads.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "arm",
        "Azure Resource Manager cloud metadata, subscription reads, the tenant list and resource groups.",
        |handles| {
            let directory = handles.require(&DIRECTORY)?;
            let clock = handles.require(&CLOCK)?;
            let resources = handles.require(&RESOURCES)?;
            let manager = ResourceManager::new(directory, clock).with_resources(resources);
            Ok(Built::new()
                .offer(&ADMISSION, manager.admission())
                .offer(&RESOURCE_GROUPS, manager.resource_groups())
                .provider(Box::new(manager)))
        },
    )
    .listed("Azure Resource Manager", Category::ManagementAndGovernance)
    .needs(&DIRECTORY)
    .needs(&CLOCK)
    .needs(&RESOURCES)
    .offers(&ADMISSION)
    .offers(&RESOURCE_GROUPS)
    .hosts(&[Host::ResourceManager])
}

/// The handle under which Resource Manager offers the resource groups it holds.
pub const RESOURCE_GROUPS: Handle<Arc<ResourceGroups>> = Handle::new("arm.resource-groups");

/// The resource groups Resource Manager holds, read the way `ResourceGroups_Get` reads each one.
#[derive(Debug)]
pub struct ResourceGroups {
    directory: Arc<Directory>,
    clock: ServiceClock,
    groups: Arc<resource_groups::Groups>,
    resources: Resources,
}

impl ResourceGroups {
    /// Every resource group that exists now, with the ID of the tenant that holds its
    /// subscription and that subscription's ID, in subscription and name order. It leaves out a
    /// group a delete deleted and every group of a subscription no tenant holds or whose state
    /// doesn't allow a read, as a Resource Manager read of it is refused; a group whose delete is
    /// in progress is in, as `ResourceGroups_Get` still reads it.
    #[must_use]
    pub fn list(&self) -> Vec<(String, String, Map<String, Value>)> {
        self.groups
            .existing(&self.clock.progress(), &self.resources, |subscription| {
                holder(&self.directory, subscription)
                    .filter(|_| resource_groups::readable(&self.directory, subscription))
                    .map(|tenant| (tenant, subscription.to_owned()))
            })
            .into_iter()
            .map(|((tenant, subscription), group)| (tenant, subscription, group))
            .collect()
    }
}

/// Serves the cloud metadata document, the subscription reads, the regions of a subscription and
/// the tenant list at the Resource Manager listener.
///
/// It reads tenants and subscriptions from the shared `directory` and checks token lifetimes on
/// the instance's service `clock`.
#[derive(Debug)]
pub struct ResourceManager {
    directory: Arc<Directory>,
    clock: ServiceClock,
    groups: Arc<resource_groups::Groups>,
    resources: Resources,
    locations: locations::Locations,
}

impl ResourceManager {
    /// Serves the subscriptions in `directory`, checking token lifetimes on `clock`.
    #[must_use]
    pub fn new(directory: Arc<Directory>, clock: ServiceClock) -> Self {
        Self {
            directory,
            clock,
            groups: Arc::default(),
            resources: Resources::default(),
            locations: locations::Locations::recorded(),
        }
    }

    /// Reads which resources each provider holds from `resources`, so a group that still holds
    /// one isn't deleted, and registers the groups with it as scopes, so the gate of every
    /// provider refuses a write to a resource in a group whose delete is in progress. It also
    /// registers the subscriptions as a scope, so the resource inventory leaves out a resource
    /// whose subscription is missing, because no tenant holds it, or is in a state that disallows
    /// reads. A provider's own reads of its resources don't change. Without it, no provider's
    /// resources are known.
    #[must_use]
    pub fn with_resources(self, resources: Resources) -> Self {
        resources.govern("resourceGroups", self.groups.scopes(self.clock.clone()));
        resources.govern(
            "subscriptions",
            Arc::new(Membership {
                directory: Arc::downgrade(&self.directory),
            }),
        );
        Self { resources, ..self }
    }

    /// Resource Manager's checks for a route that declares access, over this service's tenant
    /// store, clock, resource groups and resource index, as [`ResourceManager::with_resources`]
    /// last set it.
    #[must_use]
    pub fn admission(&self) -> Arc<dyn Admission> {
        Arc::new(admission::Gateway {
            directory: Arc::clone(&self.directory),
            clock: self.clock.clone(),
            groups: Arc::clone(&self.groups),
            resources: self.resources.clone(),
        })
    }

    /// The resource groups this service holds, read over its tenant store, clock and resource
    /// index, as [`ResourceManager::with_resources`] last set it.
    #[must_use]
    pub fn resource_groups(&self) -> Arc<ResourceGroups> {
        Arc::new(ResourceGroups {
            directory: Arc::clone(&self.directory),
            clock: self.clock.clone(),
            groups: Arc::clone(&self.groups),
            resources: self.resources.clone(),
        })
    }
}

impl Provider for ResourceManager {
    fn routes(&self) -> Vec<Route> {
        let mut routes = ReadRoute::routes();
        routes.extend(resource_groups::GroupRoute::routes());
        routes
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(route) = ReadRoute::of(call) else {
            return self
                .groups
                .handle(call, &self.directory, &self.clock, &self.resources);
        };
        match route {
            ReadRoute::Metadata => get_metadata(call),
            ReadRoute::Subscriptions => list_subscriptions(call, &self.directory, &self.clock),
            ReadRoute::Subscription { subscriptionId } => {
                get_subscription(call, subscriptionId, &self.directory, &self.clock)
            }
            ReadRoute::Locations { subscriptionId } => list_locations(
                call,
                subscriptionId,
                &self.directory,
                &self.clock,
                &self.locations,
            ),
            ReadRoute::Tenants => list_tenants(call, &self.directory, &self.clock),
        }
    }
}

/// `GET /metadata/endpoints`: the cloud metadata as the requested api-version gives it.
fn get_metadata(call: &Call<'_>) -> Response {
    let query = call.request.uri().query().unwrap_or_default();
    let versions: Vec<&str> = query
        .split('&')
        .filter(|field| field.split('=').next() == Some("api-version"))
        .collect();
    let shape: Option<fn(Value) -> Value> = match versions.as_slice() {
        ["api-version=2022-09-01"] => Some(std::convert::identity),
        ["api-version=2019-05-01"] => Some(cloud_list),
        _ => None,
    };
    let (status, body) = match shape.map(|shape| metadata(call.origins).map(shape)) {
        None => (
            StatusCode::BAD_REQUEST,
            json!({"error": {
                "code": "UnsupportedApiVersion",
                "message": "Azure Double requires api-version=2022-09-01 or api-version=2019-05-01 exactly once for GET /metadata/endpoints."
            }}),
        ),
        Some(Some(document)) => (StatusCode::OK, document),
        Some(None) => (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error": {
                "code": "ServiceUnavailable",
                "message": "Azure Double needs complete local service addresses for GET /metadata/endpoints."
            }}),
        ),
    };
    json_response(status, &body)
}

/// The cloud metadata: the running listeners' addresses, and the cloud profile's name and
/// Resource Manager audiences, the first of which the printed `az cloud register` command names
/// too. The Key Vault DNS suffix follows the Key Vault origin, and only a wildcard origin has one.
fn metadata(origins: &Origins) -> Option<Value> {
    let cloud = origins.cloud();
    let resource_manager = origins.get(Host::ResourceManager)?;
    let mut document = json!({
        "name": cloud.name,
        "resourceManager": resource_manager,
        "microsoftGraphResourceId": origins.get(Host::Graph)?,
        "authentication": {
            "loginEndpoint": origins.get(Host::Authority)?,
            "audiences": cloud.resource_manager_audiences
        },
        "suffixes": {}
    });
    origins.get(Host::KeyVault)?;
    if let Some(suffix) = origins.key_vault_dns_suffix() {
        document["suffixes"]["keyVaultDns"] = Value::from(suffix);
    }
    Some(document)
}

/// The metadata as api-version 2019-05-01 gives it, the list that the Azure CLI reads from
/// `ARM_CLOUD_METADATA_URL`: the cloud, then the same cloud under [`PIPELINE_CLOUD_NAME`].
fn cloud_list(cloud: Value) -> Value {
    let mut pipeline = cloud.clone();
    pipeline["name"] = Value::from(PIPELINE_CLOUD_NAME);
    Value::Array(vec![cloud, pipeline])
}

/// The api-versions the subscription reads and the tenant list accept, newest first, as a refusal
/// lists them. The Azure CLI sends 2022-12-01. Azure PowerShell's Az.Accounts sends 2021-01-01,
/// and 2016-06-01 when Resource Manager refuses that, for both operations.
const VERSIONS: &[&str] = &["2022-12-01", "2021-01-01", "2016-06-01"];

/// The api-version the region list accepts, which the Azure CLI and the Azure SDK for Python send.
const LOCATION_VERSIONS: &[&str] = &["2022-12-01"];

/// The `Subscription` properties that the 2016-06-01 model doesn't have, so a read or list at
/// that version leaves them out.
const NOT_IN_2016: [&str; 3] = ["tenantId", "managedByTenants", "tags"];

/// `GET /subscriptions` (`Subscriptions_List`, api-versions 2022-12-01, 2021-01-01 and 2016-06-01).
///
/// The caller's token passes the same checks as for [`get_subscription`]. The answer lists every
/// subscription of the token's verified tenant, each as [`shape`] gives it for the requested
/// version, in one page with no `nextLink`, and an empty `value` for a tenant with none. The
/// 2021-01-01 and 2016-06-01 models mark `nextLink` required but give no value for the last page,
/// and their pageable contract ends at a page without one, so every version leaves it out.
/// Role-based access control isn't modeled, so a token sees all of its tenant's subscriptions.
/// An unauthenticated challenge names `common`, since no subscription names a tenant.
fn list_subscriptions(call: &Call<'_>, directory: &Directory, clock: &ServiceClock) -> Response {
    let verified = match authorize(call, directory, clock, || "common".to_owned()) {
        Ok(verified) => verified,
        Err(refused) => return refused,
    };
    let version = match check_version(call, VERSIONS) {
        Ok(version) => version,
        Err(refused) => return refused,
    };
    let value: Vec<Value> = verified
        .tenant
        .resources(Collection::Subscriptions)
        .map(|subscription| shape(subscription.graph().clone(), version))
        .collect();
    json_response(StatusCode::OK, &json!({ "value": value }))
}

/// `GET /subscriptions/{subscriptionId}` (`Subscriptions_Get`, api-versions 2022-12-01, 2021-01-01
/// and 2016-06-01).
///
/// The caller's bearer token passes the [shared check](azure_double_bearer) against the instance's
/// authority for one of Resource Manager's audiences. The read then looks only in the token's
/// verified tenant. A subscription that another tenant holds is
/// `InvalidAuthenticationTokenTenant`, with a challenge at that tenant's authority; one no tenant
/// holds is `SubscriptionNotFound`. A found subscription is as [`shape`] gives it for the
/// requested version. Role-based access control isn't modeled. The bodies, headers
/// and codes of the missing-token, expired-token, missing-api-version and not-found answers
/// follow Azure's published answers. The other-tenant code is published, and its status, message
/// and challenge follow a response quoted on Microsoft Q&A. The `common` challenge for a
/// subscription no tenant holds and the answer to a repeated api-version are Azure Double's own
/// rules.
fn get_subscription(
    call: &Call<'_>,
    id: &str,
    directory: &Directory,
    clock: &ServiceClock,
) -> Response {
    match find_subscription(call, id, directory, clock, VERSIONS) {
        Ok((subscription, version)) => json_response(StatusCode::OK, &shape(subscription, version)),
        Err(refused) => refused,
    }
}

/// `GET /subscriptions/{subscriptionId}/locations` (`Subscriptions_ListLocations`, api-version
/// 2022-12-01).
///
/// The request passes the same checks as [`get_subscription`] and is refused with the same
/// answers. `includeExtendedLocations` doesn't change the answer, since the recorded regions hold
/// no extended location.
fn list_locations(
    call: &Call<'_>,
    id: &str,
    directory: &Directory,
    clock: &ServiceClock,
    locations: &locations::Locations,
) -> Response {
    match find_subscription(call, id, directory, clock, LOCATION_VERSIONS) {
        Ok((subscription, _)) => {
            let id = subscription["subscriptionId"].as_str().unwrap_or_default();
            json_response(StatusCode::OK, &locations.list(id))
        }
        Err(refused) => refused,
    }
}

/// The stored subscription with the path's `id`, and the api-version the request sends, or the
/// refusal that [`get_subscription`] describes. `supported` lists the api-versions the operation
/// accepts.
fn find_subscription(
    call: &Call<'_>,
    id: &str,
    directory: &Directory,
    clock: &ServiceClock,
    supported: &[&'static str],
) -> Result<(Map<String, Value>, &'static str), Response> {
    // An unauthenticated challenge names the tenant that holds the subscription, so a client can
    // sign in to it; when no tenant holds it the challenge names `common`.
    let owner = || holder(directory, id).unwrap_or_else(|| "common".to_owned());
    let verified = authorize(call, directory, clock, owner)?;
    let version = check_version(call, supported)?;
    if let Some(subscription) = verified.tenant.resource(Collection::Subscriptions, id) {
        return Ok((subscription.graph().clone(), version));
    }
    let owner = owner();
    if owner == "common" {
        return Err(gateway(
            StatusCode::NOT_FOUND,
            "SubscriptionNotFound",
            &format!("The subscription '{id}' could not be found."),
        ));
    }
    Err(wrong_tenant(call, &verified, &owner))
}

/// `GET /tenants` (`Tenants_List`, api-versions 2022-12-01, 2021-01-01 and 2016-06-01).
///
/// The caller's token passes the same checks as for [`list_subscriptions`], with a challenge at
/// `common`. The answer lists one tenant, the token's verified tenant, as [`describe`] gives it
/// for the requested version, in one page with no `nextLink`. A guest's other tenants aren't
/// listed.
fn list_tenants(call: &Call<'_>, directory: &Directory, clock: &ServiceClock) -> Response {
    let verified = match authorize(call, directory, clock, || "common".to_owned()) {
        Ok(verified) => verified,
        Err(refused) => return refused,
    };
    let version = match check_version(call, VERSIONS) {
        Ok(version) => version,
        Err(refused) => return refused,
    };
    json_response(
        StatusCode::OK,
        &json!({ "value": [describe(&verified.tenant, version)] }),
    )
}

/// A tenant in the `TenantIdDescription` model of `version`. Every version has `id` and
/// `tenantId`. The 2022-12-01 and 2021-01-01 models add the `Home` category, since the token
/// signs in to this tenant, and the organization's properties that the store holds:
/// `displayName`, `countryLetterCode` as `countryCode`, `country`, `tenantType`, the
/// `verifiedDomains` names as `domains`, and the default one as `defaultDomain`. A property the
/// store doesn't hold is left out.
fn describe(tenant: &Tenant, version: &str) -> Value {
    let id = tenant.id();
    let mut description = Map::new();
    description.insert("id".to_owned(), Value::from(format!("/tenants/{id}")));
    description.insert("tenantId".to_owned(), Value::from(id));
    if version == "2016-06-01" {
        return Value::Object(description);
    }
    description.insert("tenantCategory".to_owned(), Value::from("Home"));
    let organization = tenant
        .resources(Collection::Organization)
        .next()
        .map(azure_double_directory::Resource::graph);
    for (stored, property) in [
        ("displayName", "displayName"),
        ("countryLetterCode", "countryCode"),
        ("country", "country"),
        ("tenantType", "tenantType"),
    ] {
        if let Some(value) = organization
            .and_then(|organization| organization.get(stored))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            description.insert(property.to_owned(), Value::from(value));
        }
    }
    let domains: Vec<&str> = tenant.domains().collect();
    if !domains.is_empty() {
        description.insert("domains".to_owned(), Value::from(domains));
    }
    let default = organization
        .and_then(|organization| organization.get("verifiedDomains"))
        .and_then(Value::as_array)
        .and_then(|domains| {
            domains
                .iter()
                .find(|domain| domain["isDefault"] == true)
                .and_then(|domain| domain["name"].as_str())
        });
    if let Some(default) = default {
        description.insert("defaultDomain".to_owned(), Value::from(default));
    }
    Value::Object(description)
}

/// Checks the caller's bearer token for one of Resource Manager's audiences, or refuses it with a
/// challenge at the local authority for the tenant that `owner` names.
fn authorize(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
    owner: impl Fn() -> String,
) -> Result<bearer::Verified, Response> {
    if !call
        .request
        .headers()
        .contains_key(http::header::AUTHORIZATION)
    {
        return Err(challenge(
            call,
            &owner(),
            "AuthenticationFailed",
            "Authentication failed. The 'Authorization' header is missing.",
            "The authentication failed because of missing 'Authorization' header.",
        ));
    }
    let authority = || call.origins.get(Host::Authority).map(str::to_owned);
    match bearer::check(
        call,
        directory,
        clock,
        authority,
        &audiences(call.origins),
        "Resource Manager",
    ) {
        Some(Checked::Current(verified)) => Ok(verified),
        Some(Checked::Expired { exp, now }) => Err(challenge(
            call,
            &owner(),
            "ExpiredAuthenticationToken",
            &format!(
                "The access token expiry UTC time '{}' is earlier than current UTC time '{}'.",
                invariant(exp),
                invariant(now)
            ),
            "The access token has expired.",
        )),
        None => Err(challenge(
            call,
            &owner(),
            "InvalidAuthenticationToken",
            "The access token is invalid.",
            "The access token is invalid.",
        )),
    }
}

/// A stored subscription in the `Subscription` model of `version`: the 2022-12-01 and 2021-01-01
/// models have every stored property, and the 2016-06-01 model lacks [`NOT_IN_2016`].
fn shape(mut subscription: Map<String, Value>, version: &str) -> Value {
    if version == "2016-06-01" {
        for property in NOT_IN_2016 {
            subscription.remove(property);
        }
    }
    Value::Object(subscription)
}

/// Returns the one `api-version` the request sends when it is one of `supported`,
/// or refuses the request.
fn check_version(call: &Call<'_>, supported: &[&'static str]) -> Result<&'static str, Response> {
    let versions = api_versions(call.request.uri().query().unwrap_or_default());
    if versions.is_empty() {
        return Err(gateway(
            StatusCode::BAD_REQUEST,
            "MissingApiVersionParameter",
            "The api-version query parameter (?api-version=) is required for all requests.",
        ));
    }
    // A repeated api-version names every value the request sent, joined with a comma.
    let version = versions.join(",");
    supported
        .iter()
        .copied()
        .find(|supported| *supported == version)
        .ok_or_else(|| {
            gateway(
                StatusCode::BAD_REQUEST,
                "InvalidApiVersionParameter",
                &format!(
                    "The api-version '{version}' is invalid. The supported versions are '{}'.",
                    supported.join(",")
                ),
            )
        })
}

/// The values of the `api-version` fields in `query`, in the order sent, as [`fields`] reads
/// them. Every Resource Manager operation reads its version this way and decides for itself what
/// a missing, repeated or unsupported version gets.
fn api_versions(query: &str) -> Vec<&str> {
    fields(query, "api-version")
}

/// The raw values of the fields named `name` in `query`, in the order sent. A field counts
/// with or without a value: `name` alone sends an empty one. Only the literal name counts, so a
/// field whose name is percent-encoded isn't one of them.
fn fields<'a>(query: &'a str, name: &str) -> Vec<&'a str> {
    query
        .split('&')
        .filter(|field| field_name(field) == name)
        .map(|field| field.split_once('=').map_or("", |(_, value)| value))
        .collect()
}

/// The raw name of the query field `field`: the text before its first `=`, or all of it.
fn field_name(field: &str) -> &str {
    field.split_once('=').map_or(field, |(name, _)| name)
}

/// The ID of the tenant that holds the subscription `id`, if a tenant does.
fn holder(directory: &Directory, id: &str) -> Option<String> {
    directory
        .tenants()
        .into_iter()
        .find(|tenant| tenant.resource(Collection::Subscriptions, id).is_some())
        .map(|tenant| tenant.id().to_owned())
}

/// The subscriptions' answer about listing a resource in the inventory: a resource under a
/// resource group is listed only while a tenant holds its subscription and the subscription's
/// state allows reads, as [`resource_groups::readable`] decides. It checks nothing about the
/// caller. It holds the tenant store weakly, so the
/// resource index it registers with doesn't keep it alive.
struct Membership {
    directory: Weak<Directory>,
}

impl Scopes for Membership {
    /// A subscription refuses no write here: Resource Manager's checks refuse a request for a
    /// subscription no tenant holds before it writes anything.
    fn refuse_write(&self, _path: &str, _resources: &Resources) -> Option<Response> {
        None
    }

    fn listed(&self, id: &str, _resources: &Resources) -> bool {
        group_of(id).is_none_or(|(subscription, _)| {
            self.directory
                .upgrade()
                .is_some_and(|directory| resource_groups::readable(&directory, &subscription))
        })
    }
}

/// Azure's answer to a token from one tenant for a subscription that `owner` holds. The
/// message names the token's issuer, the issuer of `owner`, and the authority to sign in to.
fn wrong_tenant(call: &Call<'_>, verified: &bearer::Verified, owner: &str) -> Response {
    let issuer = verified.claims["iss"].as_str().unwrap_or_default();
    let expected = issuer.replace(verified.tenant.id(), owner);
    let authority = call
        .origins
        .get(Host::Authority)
        .unwrap_or_default()
        .trim_end_matches('/');
    challenge(
        call,
        owner,
        "InvalidAuthenticationTokenTenant",
        &format!(
            "The access token is from the wrong issuer '{issuer}'. It must match the tenant \
             '{expected}' associated with this subscription. Please use the authority (URL) \
             '{authority}/{owner}' to get the token. Note, if the subscription is transferred to \
             another tenant there is no impact to the services, but information about new tenant \
             could take time to propagate (up to an hour). If you just transferred your \
             subscription and see this error message, please try back later."
        ),
        "The access token is from the wrong issuer. It must match the tenant associated with \
         this subscription. Please use correct authority to get the token.",
    )
}

/// The audiences a token may name: the cloud profile's, which the cloud metadata publishes, and
/// the local Resource Manager origin.
fn audiences(origins: &Origins) -> Vec<&str> {
    bearer::audiences(
        &origins.cloud().accepted_resource_manager_audiences(),
        origins,
        Host::ResourceManager,
    )
}

/// A `401` with a `Bearer` challenge at the instance's authority for `tenant`.
fn challenge(
    call: &Call<'_>,
    tenant: &str,
    code: &str,
    message: &str,
    description: &str,
) -> Response {
    let mut response = gateway(StatusCode::UNAUTHORIZED, code, message);
    let authority = call
        .origins
        .get(Host::Authority)
        .unwrap_or_default()
        .trim_end_matches('/');
    let header = format!(
        "Bearer authorization_uri=\"{authority}/{tenant}\", error=\"invalid_token\", error_description=\"{description}\""
    );
    if let Ok(value) = header.parse() {
        response
            .headers_mut()
            .insert(http::header::WWW_AUTHENTICATE, value);
    }
    response
}

/// An error that Resource Manager's gateway answers, before any resource provider.
fn gateway(status: StatusCode, code: &str, message: &str) -> Response {
    let mut response = json_response(
        status,
        &json!({"error": {"code": code, "message": message}}),
    );
    response.headers_mut().insert(
        "x-ms-failure-cause",
        http::HeaderValue::from_static("gateway"),
    );
    response
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    let mut response = azure_double_provider::response::json(status, body);
    response.headers_mut().insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("application/json; charset=utf-8"),
    );
    response
}

/// Unix seconds as the invariant culture's `M/d/yyyy h:mm:ss tt` in UTC.
fn invariant(seconds: u64) -> String {
    let Some(time) = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| time::OffsetDateTime::from_unix_timestamp(seconds).ok())
    else {
        return seconds.to_string();
    };
    let hour = match time.hour() % 12 {
        0 => 12,
        hour => hour,
    };
    format!(
        "{}/{}/{} {hour}:{:02}:{:02} {}",
        u8::from(time.month()),
        time.day(),
        time.year(),
        time.minute(),
        time.second(),
        if time.hour() < 12 { "AM" } else { "PM" }
    )
}

routes! {
    /// A read of the cloud metadata, of the subscriptions, of a subscription's regions or of the
    /// tenants, with the operation that each route answers.
    #[derive(Clone, Copy, Debug)]
    enum ReadRoute<'a> on ResourceManager {
        #[route(GET, "/metadata/endpoints")]
        Metadata = "metadata",
        #[route(GET, "/subscriptions", operation = "Subscriptions_List")]
        Subscriptions = "subscriptions",
        #[route(GET, "/subscriptions/{subscriptionId}", operation = "Subscriptions_Get")]
        Subscription { subscriptionId } = "subscription",
        #[route(GET, "/subscriptions/{subscriptionId}/locations", operation = "Subscriptions_ListLocations")]
        Locations { subscriptionId } = "locations",
        #[route(GET, "/tenants", operation = "Tenants_List")]
        Tenants = "tenants",
    }
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Host, Origins};

    fn origins() -> Origins {
        Origins::new(vec![
            (Host::ResourceManager, "http://localhost:7401/".to_owned()),
            (Host::Authority, "http://localhost:7402/".to_owned()),
            (Host::Graph, "http://localhost:7403/".to_owned()),
            (Host::KeyVault, "http://localhost:7404/".to_owned()),
        ])
    }

    /// Each subscription and tenant route names the operation it answers in the 2022-12-01
    /// specification, and the metadata route, which no specification defines, names none.
    #[test]
    fn each_route_names_the_operation_it_answers() {
        let named: Vec<(&str, Option<&str>)> = super::ReadRoute::routes()
            .iter()
            .map(|route| (route.path, route.operation))
            .collect();
        assert_eq!(
            named,
            [
                ("/metadata/endpoints", None),
                ("/subscriptions", Some("Subscriptions_List")),
                ("/subscriptions/{subscriptionId}", Some("Subscriptions_Get")),
                (
                    "/subscriptions/{subscriptionId}/locations",
                    Some("Subscriptions_ListLocations")
                ),
                ("/tenants", Some("Tenants_List")),
            ]
        );
    }

    /// Every audience the metadata publishes is one Resource Manager accepts, with and without
    /// its final `/`, and so is the local origin.
    #[test]
    fn every_published_audience_is_accepted() {
        let origins = origins();
        let document = super::metadata(&origins).expect("complete origins");
        let published = document["authentication"]["audiences"]
            .as_array()
            .expect("published audiences");
        assert_eq!(published[0], "https://management.core.windows.net/");
        let accepted = super::audiences(&origins);
        for audience in published {
            let audience = audience.as_str().expect("an audience");
            assert!(accepted.contains(&audience), "{audience}");
            assert!(
                accepted.contains(&audience.trim_end_matches('/')),
                "{audience}"
            );
        }
        assert!(accepted.contains(&"http://localhost:7401/"));
        assert!(accepted.contains(&"http://localhost:7401"));
    }

    /// Only a wildcard Key Vault origin serves vaults by name, so only it publishes a DNS suffix.
    #[test]
    fn the_key_vault_suffix_follows_a_wildcard_origin() {
        assert_eq!(
            super::metadata(&origins()).expect("complete origins")["suffixes"],
            serde_json::json!({})
        );
        let mut entries = vec![
            (Host::ResourceManager, "http://localhost:7401/".to_owned()),
            (Host::Authority, "http://localhost:7402/".to_owned()),
            (Host::Graph, "http://localhost:7403/".to_owned()),
        ];
        entries.push((
            Host::KeyVault,
            "https://*.vault.azure-double.localhost:7404/".to_owned(),
        ));
        let document = super::metadata(&Origins::new(entries)).expect("complete origins");
        assert_eq!(
            document["suffixes"]["keyVaultDns"],
            "vault.azure-double.localhost:7404"
        );
    }

    /// Each `api-version` field counts once, in order; a bare field sends an empty value, and a
    /// field whose name only starts with `api-version` or is percent-encoded doesn't count.
    #[test]
    fn api_version_fields_are_read_one_way() {
        assert_eq!(super::api_versions(""), Vec::<&str>::new());
        assert_eq!(
            super::api_versions("api-version=2022-12-01"),
            ["2022-12-01"]
        );
        assert_eq!(super::api_versions("api-version"), [""]);
        assert_eq!(super::api_versions("api-version="), [""]);
        assert_eq!(
            super::api_versions("api-version=a&x=1&api-version=b"),
            ["a", "b"]
        );
        assert_eq!(
            super::api_versions("api-versions=a&api%2Dversion=b&x=api-version"),
            Vec::<&str>::new()
        );
    }

    /// The holder of a subscription is the tenant whose store has it, and no tenant otherwise.
    #[test]
    fn the_holder_is_the_tenant_with_the_subscription() {
        let directory = azure_double_directory::Directory::new();
        let document = serde_json::json!({
            "organization": {"id": "11111111-1111-4111-8111-111111111111",
                "displayName": "Contoso", "verifiedDomains": [{"name": "contoso.example"}]},
            "subscriptions": [{"subscriptionId": "aaaaaaaa-0000-4000-8000-000000000001",
                "displayName": "First"}]
        });
        directory
            .import(document.as_object().expect("an object"), None)
            .expect("the tenant imports");
        assert_eq!(
            super::holder(&directory, "aaaaaaaa-0000-4000-8000-000000000001").as_deref(),
            Some("11111111-1111-4111-8111-111111111111")
        );
        assert_eq!(
            super::holder(&directory, "cccccccc-0000-4000-8000-000000000004"),
            None
        );
    }

    #[test]
    fn times_use_the_invariant_twelve_hour_form() {
        // 2030-01-02T03:04:05Z and 2030-01-02T15:04:05Z.
        assert_eq!(super::invariant(1_893_553_445), "1/2/2030 3:04:05 AM");
        assert_eq!(super::invariant(1_893_596_645), "1/2/2030 3:04:05 PM");
        assert_eq!(super::invariant(0), "1/1/1970 12:00:00 AM");
    }
}
