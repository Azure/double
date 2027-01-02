//! The role definitions of Azure role-based access control: the built-in roles, read and listed
//! at the tenant, a subscription or a resource group.
//!
//! Every tenant has the same built-in roles, from `built-in-roles.jsonl`, which records what Azure
//! answered. `cargo xtask built-in-roles` writes that file: its first line describes the export,
//! and each other line holds one role. A request parses only the lines it needs, so the record
//! costs nothing when the service starts.
//!
//! The answers follow the responses recorded from Azure in
//! `crates/azure-double-arm/src/role_definitions/recorded.json`.

use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_guid::Guid;
use azure_double_provider::http::StatusCode;
use azure_double_provider::resources::decode;
use azure_double_provider::{
    Ask, Call, Decision, Host, Plane, Principal, Refusal, Response, Stage, Verdict, routes,
};
use serde_json::{Value, json};

use crate::admission::{Asked, Checks};
use crate::resource_groups::{caller, not_emulated};
use crate::{authorize, gateway, json_response};

/// The recorded built-in roles, one on each line after the first.
const RECORD: &str = include_str!("built-in-roles.jsonl");

/// The `api-version` whose permissions have no `condition` or `conditionVersion`.
const STABLE: &str = "2022-04-01";

/// The `api-version` the Azure CLI sends, whose permissions have both.
const PREVIEW: &str = "2022-05-01-preview";

/// The versions Azure serves role definitions at, in the order its `InvalidResourceType` error
/// lists them.
const AZURE_VERSIONS: [&str; 14] = [
    "2014-04-01-preview",
    "2014-07-01-preview",
    "2014-10-01-preview",
    "2015-05-01-preview",
    "2015-06-01",
    "2015-07-01",
    "2016-07-01",
    "2017-05-01",
    "2017-09-01",
    "2018-01-01-preview",
    "2018-07-01",
    PREVIEW,
    STABLE,
    "2023-07-01-preview",
];

/// The role definitions of the tenant.
const TENANT_ROLES: &str = "/providers/Microsoft.Authorization/roleDefinitions";

/// One role definition of the tenant.
const TENANT_ROLE: &str = "/providers/Microsoft.Authorization/roleDefinitions/{roleDefinitionId}";

/// The role definitions of a subscription.
const SUBSCRIPTION_ROLES: &str =
    "/subscriptions/{subscriptionId}/providers/Microsoft.Authorization/roleDefinitions";

/// One role definition at a subscription.
const SUBSCRIPTION_ROLE: &str = "/subscriptions/{subscriptionId}/providers/Microsoft.Authorization/roleDefinitions/{roleDefinitionId}";

/// The role definitions of a resource group.
const GROUP_ROLES: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Authorization/roleDefinitions";

/// One role definition at a resource group.
const GROUP_ROLE: &str = "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Authorization/roleDefinitions/{roleDefinitionId}";

routes! {
    /// A request for role definitions. The routes name no operation: the `RoleDefinitions`
    /// operations are in the `authorization` specification, and the spec pin of Resource Manager
    /// holds the `subscriptions` specification.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum RoleRoute<'a> on ResourceManager {
        #[route(GET, TENANT_ROLES)]
        ListTenant = "role-definitions-tenant-list",
        #[route(GET, TENANT_ROLE)]
        GetTenant { roleDefinitionId } = "role-definitions-tenant-get",
        #[route(PUT, TENANT_ROLE)]
        PutTenant { roleDefinitionId } = "role-definitions-tenant-put",
        #[route(DELETE, TENANT_ROLE)]
        DeleteTenant { roleDefinitionId } = "role-definitions-tenant-delete",
        #[route(GET, SUBSCRIPTION_ROLES)]
        ListSubscription { subscriptionId } = "role-definitions-subscription-list",
        #[route(GET, SUBSCRIPTION_ROLE)]
        GetSubscription { subscriptionId, roleDefinitionId } = "role-definitions-subscription-get",
        #[route(PUT, SUBSCRIPTION_ROLE)]
        PutSubscription { subscriptionId, roleDefinitionId } = "role-definitions-subscription-put",
        #[route(DELETE, SUBSCRIPTION_ROLE)]
        DeleteSubscription { subscriptionId, roleDefinitionId } = "role-definitions-subscription-delete",
        #[route(GET, GROUP_ROLES)]
        ListGroup { subscriptionId, resourceGroupName } = "role-definitions-group-list",
        #[route(GET, GROUP_ROLE)]
        GetGroup { subscriptionId, resourceGroupName, roleDefinitionId } = "role-definitions-group-get",
        #[route(PUT, GROUP_ROLE)]
        PutGroup { subscriptionId, resourceGroupName, roleDefinitionId } = "role-definitions-group-put",
        #[route(DELETE, GROUP_ROLE)]
        DeleteGroup { subscriptionId, resourceGroupName, roleDefinitionId } = "role-definitions-group-delete",
    }
}

/// Where a request reads role definitions.
#[derive(Clone, Copy, Debug)]
enum Scope<'a> {
    Tenant,
    Subscription(&'a str),
    Group(&'a str, &'a str),
}

impl Scope<'_> {
    /// The path of the scope, empty for the tenant.
    fn path(self) -> String {
        match self {
            Self::Tenant => String::new(),
            Self::Subscription(subscription) => format!("/subscriptions/{subscription}"),
            Self::Group(subscription, group) => format!(
                "/subscriptions/{subscription}/resourceGroups/{}",
                decode(group)
            ),
        }
    }

    /// The ID Azure gives the role `name` at this scope: the subscription's form at a
    /// subscription or a resource group, and the tenant's form at the tenant.
    fn role_id(self, name: &str) -> String {
        let scope = match self {
            Self::Tenant => String::new(),
            Self::Subscription(subscription) | Self::Group(subscription, _) => {
                format!("/subscriptions/{subscription}")
            }
        };
        format!("{scope}{TENANT_ROLES}/{name}")
    }

    /// Whether Azure returns `role` at this scope. A role assignable only at a provider's scope,
    /// such as `/providers/Microsoft.Capacity`, is returned at the tenant and nowhere below it.
    fn returns(self, role: &Value) -> bool {
        matches!(self, Self::Tenant)
            || role["assignableScopes"]
                .as_array()
                .is_some_and(|scopes| scopes.iter().any(|scope| scope == "/"))
    }
}

/// Answers a request for role definitions.
///
/// Azure reads role definitions at a resource group that doesn't exist, so no check looks for the
/// group. In order, the first check that fails answers the request:
///
/// 1. A missing or empty `api-version` is the gateway's `400 MissingApiVersionParameter`, with or
///    without a token.
/// 2. The caller's token, the authorization point for `Microsoft.Authorization/roleDefinitions/read`
///    and, below the tenant, the subscription, as [`Checks::admit`] runs them.
/// 3. An `api-version` that Azure doesn't serve, or more than one, is `404 InvalidResourceType`.
///    One that Azure serves and Azure Double doesn't is Azure Double's `501`.
pub(crate) fn handle(
    call: &Call<'_>,
    route: RoleRoute<'_>,
    directory: &Directory,
    clock: &ServiceClock,
) -> Response {
    let (scope, role) = match route {
        RoleRoute::ListTenant => (Scope::Tenant, None),
        RoleRoute::GetTenant { roleDefinitionId } => (Scope::Tenant, Some(roleDefinitionId)),
        RoleRoute::ListSubscription { subscriptionId } => {
            (Scope::Subscription(subscriptionId), None)
        }
        RoleRoute::GetSubscription {
            subscriptionId,
            roleDefinitionId,
        } => (Scope::Subscription(subscriptionId), Some(roleDefinitionId)),
        RoleRoute::ListGroup {
            subscriptionId,
            resourceGroupName,
        } => (Scope::Group(subscriptionId, resourceGroupName), None),
        RoleRoute::GetGroup {
            subscriptionId,
            resourceGroupName,
            roleDefinitionId,
        } => (
            Scope::Group(subscriptionId, resourceGroupName),
            Some(roleDefinitionId),
        ),
        RoleRoute::PutTenant { .. }
        | RoleRoute::DeleteTenant { .. }
        | RoleRoute::PutSubscription { .. }
        | RoleRoute::DeleteSubscription { .. }
        | RoleRoute::PutGroup { .. }
        | RoleRoute::DeleteGroup { .. } => {
            return not_emulated(
                call,
                "because it serves only the built-in roles, which are read-only",
            );
        }
    };
    let role = role.map(decode);
    answer(call, scope, role.as_deref(), directory, clock).unwrap_or_else(|refused| refused)
}

/// The role `role` at `scope`, or every role there that the request's `$filter` selects when
/// `role` is `None`.
fn answer(
    call: &Call<'_>,
    scope: Scope<'_>,
    role: Option<&str>,
    directory: &Directory,
    clock: &ServiceClock,
) -> Result<Response, Response> {
    let sent = values(call, "api-version").join(",");
    if sent.is_empty() {
        return Err(gateway(
            StatusCode::BAD_REQUEST,
            "MissingApiVersionParameter",
            "The api-version query parameter (?api-version=) is required for all requests.",
        ));
    }
    let resource = role.map_or_else(
        || format!("{}{TENANT_ROLES}", scope.path()),
        |role| format!("{}{TENANT_ROLES}/{role}", scope.path()),
    );
    admit(call, scope, &resource, directory, clock)?;
    let conditions = conditions(call, &sent)?;
    let Some(role) = role else {
        let filter = Filter::read(&values(call, "$filter").join(","))?;
        let value: Vec<Value> = recorded()
            .filter(|role| scope.returns(role) && filter.selects(role))
            .map(|role| describe(role, scope, conditions))
            .collect();
        return Ok(json_response(StatusCode::OK, &json!({ "value": value })));
    };
    let Some(name) = guid(role) else {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "InvalidRoleDefinitionId",
            &format!("The role definition ID '{role}' is not valid."),
        ));
    };
    find(&name)
        .filter(|role| scope.returns(role))
        .map(|role| json_response(StatusCode::OK, &describe(role, scope, conditions)))
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "RoleDefinitionDoesNotExist",
                &format!("The specified role definition with ID '{name}' does not exist."),
            )
        })
}

/// Runs the checks of the caller for a read of `resource` at `scope`.
///
/// The tenant has no subscription to check. Its built-in roles are the same for every caller, so a
/// request the authorization point lets through with a refused token runs without a tenant.
fn admit(
    call: &Call<'_>,
    scope: Scope<'_>,
    resource: &str,
    directory: &Directory,
    clock: &ServiceClock,
) -> Result<(), Response> {
    let action = "Microsoft.Authorization/roleDefinitions/read";
    if !matches!(scope, Scope::Tenant) {
        let asked = Asked {
            action,
            scope: resource,
            writes: false,
            dispatched: None,
            missing_version: None,
        };
        return Checks { directory, clock }.admit(call, asked).map(drop);
    }
    let verdict = match authorize(call, directory, clock, || "common".to_owned()) {
        Ok(verified) => Verdict::Accepted(caller(&verified)),
        Err(response) => Verdict::Refused(Refusal {
            response,
            stage: Stage::Authentication,
            accept_all: Some(Principal::accept_all(None)),
        }),
    };
    match call.gate.decide(Ask {
        plane: Plane::Control,
        host: Host::ResourceManager,
        request: call.request,
        action,
        scope: resource,
        verdict,
    }) {
        Decision::Allow { .. } => Ok(()),
        Decision::Deny { response, .. } => Err(response),
    }
}

/// Whether the permissions at the version `sent` have conditions, or the answer to a version that
/// has none of the supported values. Azure reads the version in any letter case.
fn conditions(call: &Call<'_>, sent: &str) -> Result<bool, Response> {
    if sent.eq_ignore_ascii_case(PREVIEW) {
        return Ok(true);
    }
    if sent.eq_ignore_ascii_case(STABLE) {
        return Ok(false);
    }
    if AZURE_VERSIONS
        .iter()
        .any(|version| version.eq_ignore_ascii_case(sent))
    {
        return Err(not_emulated(
            call,
            &format!("at api-version {sent}; it serves {STABLE} and {PREVIEW}"),
        ));
    }
    Err(gateway(
        StatusCode::NOT_FOUND,
        "InvalidResourceType",
        &format!(
            "The resource type 'roleDefinitions' could not be found in the namespace \
             'Microsoft.Authorization' for api version '{sent}'. The supported api-versions are \
             '{}'.",
            AZURE_VERSIONS.join(",")
        ),
    ))
}

/// The decoded values of the query fields named `name`, in the order sent. Azure reads a field's
/// name in any letter case and percent-encoded, and reads `+` as a space.
fn values(call: &Call<'_>, name: &str) -> Vec<String> {
    let text = |raw: &str| decode(&raw.replace('+', " "));
    call.request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .map(|field| field.split_once('=').unwrap_or((field, "")))
        .filter(|(sent, _)| text(sent).eq_ignore_ascii_case(name))
        .map(|(_, value)| text(value))
        .collect()
}

/// The roles a list's `$filter` selects.
#[derive(Debug, PartialEq, Eq)]
enum Filter {
    /// Every role, without a filter or with an empty one.
    All,
    /// The roles with this name, in any letter case.
    Name(String),
    /// The roles whose `type` is this one, in any letter case.
    Type(String),
}

impl Filter {
    /// Reads `text`, or answers as Azure does for a filter that isn't one comparison of
    /// `roleName` or `type`. The property and `eq` match in any letter case, with any number of
    /// spaces around them. Each needs a space after it. A literal with a quote in it isn't read.
    fn read(text: &str) -> Result<Self, Response> {
        if text.is_empty() {
            return Ok(Self::All);
        }
        Self::parse(text.trim()).ok_or_else(|| {
            error(
                StatusCode::BAD_REQUEST,
                "UnsupportedFilter",
                &format!(
                    "The filter '{text}' is not supported. Supported filters are either roleName \
                     eq '{{value}}' or type eq 'BuiltInRole|CustomRole'."
                ),
            )
        })
    }

    fn parse(text: &str) -> Option<Self> {
        let (property, rest) = text.split_once(' ')?;
        let (operator, literal) = rest.trim_start().split_once(' ')?;
        let value = literal
            .trim_start()
            .strip_prefix('\'')?
            .strip_suffix('\'')?;
        if !operator.eq_ignore_ascii_case("eq") || value.is_empty() || value.contains('\'') {
            return None;
        }
        if property.eq_ignore_ascii_case("roleName") {
            return Some(Self::Name(value.to_owned()));
        }
        let known = ["BuiltInRole", "CustomRole"]
            .iter()
            .any(|known| value.eq_ignore_ascii_case(known));
        (known && property.eq_ignore_ascii_case("type")).then(|| Self::Type(value.to_owned()))
    }

    fn selects(&self, role: &Value) -> bool {
        let is = |property: &str, value: &str| {
            role[property]
                .as_str()
                .is_some_and(|held| held.eq_ignore_ascii_case(value))
        };
        match self {
            Self::All => true,
            Self::Name(name) => is("roleName", name),
            Self::Type(name) => is("type", name),
        }
    }
}

/// The GUID that `text` spells, in the lowercase hyphenated form, if it spells one. Azure also
/// reads a GUID without hyphens, and one in braces or parentheses.
fn guid(text: &str) -> Option<String> {
    let inner = [('{', '}'), ('(', ')')]
        .iter()
        .find_map(|&(open, close)| text.strip_prefix(open)?.strip_suffix(close))
        .filter(|inner| inner.contains('-'));
    let text = inner.unwrap_or(text);
    if text.len() == 32 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let parts = [0..8, 8..12, 12..16, 16..20, 20..32].map(|part| &text[part]);
        return guid(&parts.join("-"));
    }
    text.parse::<Guid>().ok().map(|guid| guid.to_string())
}

/// The lines of the record that hold roles.
fn lines() -> impl Iterator<Item = &'static str> {
    RECORD.lines().skip(1)
}

/// Every recorded role. `each_recorded_line_is_a_built_in_role` reads each line, so none is
/// skipped here.
fn recorded() -> impl Iterator<Item = Value> {
    lines().filter_map(|line| serde_json::from_str(line).ok())
}

/// Whether an Azure built-in role has the GUID `name`, in the lowercase hyphenated form.
#[must_use]
pub fn is_role(name: &str) -> bool {
    find(name).is_some()
}

/// The recorded role whose GUID is `name`, in the lowercase hyphenated form. Each line starts with
/// the role's name, so this parses only the line it finds.
fn find(name: &str) -> Option<Value> {
    let start = format!("{{\"name\":\"{name}\"");
    lines()
        .find(|line| line.starts_with(&start))
        .and_then(|line| serde_json::from_str(line).ok())
}

/// The `RoleDefinition` resource Azure answers at `scope` for the recorded `role`, whose
/// permissions have their conditions only if `conditions` says so. No account created a built-in
/// role, so `createdBy` and `updatedBy` are `null`.
fn describe(mut role: Value, scope: Scope<'_>, conditions: bool) -> Value {
    let name = role["name"].take();
    let id = scope.role_id(name.as_str().unwrap_or_default());
    if let Some(properties) = role.as_object_mut() {
        properties.remove("name");
        properties.insert("createdBy".to_owned(), Value::Null);
        properties.insert("updatedBy".to_owned(), Value::Null);
    }
    if !conditions {
        for permission in role["permissions"].as_array_mut().into_iter().flatten() {
            if let Some(permission) = permission.as_object_mut() {
                permission.remove("condition");
                permission.remove("conditionVersion");
            }
        }
    }
    json!({
        "id": id,
        "name": name,
        "properties": role,
        "type": "Microsoft.Authorization/roleDefinitions",
    })
}

/// An error that the authorization resource provider answers.
fn error(status: StatusCode, code: &str, message: &str) -> Response {
    json_response(
        status,
        &json!({"error": {"code": code, "message": message}}),
    )
}

#[cfg(test)]
mod tests;
