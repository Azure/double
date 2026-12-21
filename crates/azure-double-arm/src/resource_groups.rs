//! Resource groups in a subscription: `ResourceGroups_CreateOrUpdate`, `ResourceGroups_Get`,
//! `ResourceGroups_CheckExistence` and `ResourceGroups_List` from `Microsoft.Resources` at
//! api-version 2024-11-01, in
//! [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2024-11-01/resources.json).
//!
//! Each request first passes [`admit`]: the api-version, the gateway's token check, the
//! instance's authorization point, and the subscription checks, in that order. A group lives
//! only in a subscription that the tenant of the principal the authorization point names holds.
//! The answers follow the
//! [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml)
//! of `az group create` and `az group show`: a new group is `201`, a repeated create is `200`,
//! and a read is `200` with the group. A read of a missing group is the gateway's
//! `404 ResourceGroupNotFound`, as in
//! [another Azure CLI recording](https://github.com/Azure/azure-cli/blob/9e47218a137ba85eea7f952cd5bd5daa05e61761/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_no_wait.yaml#L100-L149),
//! and the existence check of `az group exists` and `az group wait` in the same recording is
//! `204` for a group and `404` for a missing one, each without a body.
//!
//! A request that no published Azure response covers gets Azure Double's own `501
//! NotImplemented`, naming the operation and the case, instead of an imitation of an Azure error.

use azure_double_ambient::ServiceClock;
use azure_double_bearer::{self as bearer, Checked};
use azure_double_directory::{Collection, Directory};
use azure_double_provider::http::{self, Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Host, Principal, Refusal, Response, Route, Stage, Verdict,
};
use azure_double_state::{Precondition, Store};
use serde_json::{Map, Value, json};

use crate::admission::{Asked, Checks};
use crate::{
    api_versions, challenge, field_name, fields, gateway, holder, json_response, wrong_tenant,
};

/// The one api-version the resource-group operations accept: the version Azure CLI 2.94.1 sends
/// for them (`MGMT_RESOURCE_RESOURCES` in its `profiles/_shared.py`) and the version of every
/// request in the Azure CLI recordings this module cites. Another version gets Azure Double's
/// `501`, because Azure's refusal lists every version it supports and no released-client run
/// shows another version's behavior here.
const VERSION: &str = "2024-11-01";

/// The locations a new group may name: the ones a published Azure response shows a group in.
/// `westus` is the location of the group in the Azure CLI recording, and `westindia` is the
/// location of the existing group in the Azure response quoted on
/// [Microsoft Q&A 1326643](https://learn.microsoft.com/en-us/answers/questions/1326643/f5-vm-launch-using-ansible-rm-deployment-error).
const LOCATIONS: [&str; 2] = ["westus", "westindia"];

const GROUP: &str = "/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}";
const GROUPS: &str = "/subscriptions/{subscriptionId}/resourcegroups";

/// The routes this module answers. The Resource Manager host matches literal segments in any
/// case, so `resourcegroups` also matches `resourceGroups`. See [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes) for why. They name no operation:
/// the `ResourceGroups` operations are in the `resources` specification at
/// api-version `2024-11-01`, and the spec pin of Resource Manager holds the `subscriptions` specification.
pub(crate) fn routes() -> Vec<Route> {
    [
        ("group-create", Method::PUT, GROUP),
        ("group-get", Method::GET, GROUP),
        ("group-check", Method::HEAD, GROUP),
        ("group-list", Method::GET, GROUPS),
    ]
    .into_iter()
    .map(|(id, method, path)| Route {
        id,
        host: Host::ResourceManager,
        method,
        path,
        operation: None,
    })
    .collect()
}

/// The Azure role-based access control action for `route`, as
/// [Azure permissions for management and governance](https://learn.microsoft.com/en-us/azure/role-based-access-control/permissions/management-and-governance)
/// lists it. Each operation passes its action to the authorization point.
fn action(route: &str) -> &'static str {
    match route {
        "group-create" => "Microsoft.Resources/subscriptions/resourceGroups/write",
        _ => "Microsoft.Resources/subscriptions/resourceGroups/read",
    }
}

/// Whether `route` changes a group, which a subscription's state may forbid.
fn writes(route: &str) -> bool {
    route == "group-create"
}

/// The resource groups of every subscription, each stored under its subscription and its name
/// in lowercase, because Resource Manager compares names without regard to case. The store lives
/// as long as the instance: nothing persists it, and a restart starts with no groups.
#[derive(Debug, Default)]
pub(crate) struct Groups {
    store: Store<Map<String, Value>>,
}

impl Groups {
    pub(crate) fn handle(
        &self,
        call: &Call<'_>,
        directory: &Directory,
        clock: &ServiceClock,
    ) -> Response {
        let subscription = call.param("subscriptionId").unwrap_or_default();
        if call.route == "group-list" {
            // A list reads the subscription's groups, so it asks at the subscription's scope.
            let scope = format!("/subscriptions/{subscription}");
            return match admit(call, directory, clock, &scope) {
                Ok(()) => self.list(call, subscription),
                Err(refused) => refused,
            };
        }
        let name = decode(call.param("resourceGroupName").unwrap_or_default());
        let scope = format!("/subscriptions/{subscription}/resourceGroups/{name}");
        if let Err(refused) = admit(call, directory, clock, &scope) {
            return if call.route == "group-check" {
                bodiless(refused)
            } else {
                refused
            };
        }
        match call.route {
            "group-create" => self.create(call, subscription, &name),
            "group-check" => self.check(subscription, &name),
            _ => self.get(subscription, &name),
        }
    }

    /// `ResourceGroups_CreateOrUpdate`: `201` with the new group, or `200` with the updated
    /// one, whose sent `tags` and `managedBy` replace the stored ones. Another location than the
    /// existing group's is `409 InvalidResourceGroupLocation`, with the status, code and message
    /// of the Azure response quoted on Microsoft Q&A 1326643.
    ///
    /// No published response shows Azure's answer to a name outside the supported subset of the
    /// naming rule, to a body that isn't a group, to a location no Azure response shows a group
    /// in, to an update that omits a stored `tags` or `managedBy`, or to a name or location in
    /// other letter case than the stored group's, so those get Azure Double's `501`.
    fn create(&self, call: &Call<'_>, subscription: &str, name: &str) -> Response {
        if !valid_name(name) {
            return not_emulated(
                call,
                "with a name outside 1 to 90 ASCII letters, digits, '_', '-', '.', '(' and ')' \
                 that doesn't end in '.'",
            );
        }
        let Some(sent) = content(call.request.body()) else {
            return not_emulated(
                call,
                "with a body other than a JSON object with a string location, string tag \
                 values and a string managedBy",
            );
        };
        let location = sent
            .get("location")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !LOCATIONS.contains(&location) {
            return not_emulated(
                call,
                &format!(
                    "in location '{location}'; the supported locations are {}",
                    LOCATIONS.join(", ")
                ),
            );
        }
        let key = key(subscription, name);
        loop {
            let current = self.store.get(&key);
            let (mut group, status, precondition) = match &current {
                Some(stored) => (
                    Map::clone(&stored.value),
                    StatusCode::OK,
                    Precondition::Matches(stored.version),
                ),
                None => (
                    entity(subscription, name, location),
                    StatusCode::CREATED,
                    Precondition::Absent,
                ),
            };
            if group.get("name").and_then(Value::as_str) != Some(name) {
                return not_emulated(
                    call,
                    "with a name in other letter case than the existing group's",
                );
            }
            let stored = group
                .get("location")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if stored != location {
                if stored.eq_ignore_ascii_case(location) {
                    return not_emulated(
                        call,
                        "with the existing group's location in other letter case",
                    );
                }
                return json_response(
                    StatusCode::CONFLICT,
                    &json!({"error": {"code": "InvalidResourceGroupLocation", "message": format!(
                        "Invalid resource group location '{location}'. The Resource group \
                         already exists in location '{stored}'.")}}),
                );
            }
            for field in ["managedBy", "tags"] {
                match sent.get(field) {
                    Some(value) => {
                        group.insert(field.to_owned(), value.clone());
                    }
                    None if group.contains_key(field) => {
                        return not_emulated(
                            call,
                            "that omits the existing group's tags or managedBy",
                        );
                    }
                    None => {}
                }
            }
            // The write names the version it read, so a concurrent create or update makes it
            // fail and the next pass reads the result.
            if self.store.put(&key, group.clone(), precondition).is_ok() {
                return json_response(status, &Value::Object(group));
            }
        }
    }

    /// `ResourceGroups_CheckExistence`: `204` for a group and the gateway's `404` for a missing
    /// one, each without a body or a content type, as the
    /// [Azure CLI recording](https://github.com/Azure/azure-cli/blob/9e47218a137ba85eea7f952cd5bd5daa05e61761/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_no_wait.yaml#L150-L294)
    /// of `az group exists` and `az group wait` shows.
    fn check(&self, subscription: &str, name: &str) -> Response {
        let status = if self.store.get(&key(subscription, name)).is_some() {
            StatusCode::NO_CONTENT
        } else {
            StatusCode::NOT_FOUND
        };
        let mut response = http::Response::new(Bytes::new());
        *response.status_mut() = status;
        if status == StatusCode::NOT_FOUND {
            response.headers_mut().insert(
                "x-ms-failure-cause",
                http::HeaderValue::from_static("gateway"),
            );
        }
        response
    }

    /// `ResourceGroups_List`: `200` with `value`, the subscription's groups sorted by name. The
    /// order is Azure Double's own: the specification defines none. `$top`, one integer from 1 to
    /// 2147483647, sets the page size, as the specification's `$top` parameter describes and the
    /// [azure-sdk-for-python recording](https://github.com/Azure/azure-sdk-for-python/blob/fd43b8ff67354faf9173ea31576d249e9a40403a/sdk/resources/azure-mgmt-resource/tests/recordings/test_mgmt_resource.test_resource_groups.yaml#L224-L227)
    /// shows, and a page with more groups after it has a `nextLink`, which the specification's
    /// `x-ms-pageable` names. The link keeps the request's query and adds Azure Double's own
    /// `continuation` cursor, the last group returned, so the version, filter and page size carry
    /// to the next page, and the next page starts after that group in name order: a group
    /// created between pages before the cursor doesn't repeat one already returned.
    /// `az group list --tag` sends one of two `$filter` forms, as the
    /// [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L337-L430)
    /// shows, and [`tag_filter`] reads them. The tag name matches in any case and the value
    /// exactly, as the
    /// [tag documentation](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/tag-resources#limitations)
    /// describes tags.
    ///
    /// The pinned specification defines `$top` as `int32`, so a page size is one integer from 1
    /// to 2147483647 on every build. A `continuation` is honored whoever made it, if it is one
    /// lowercase hexadecimal spelling of a valid group name in UTF-8; the page starts after that
    /// name. No published response shows Azure's answer to another `$filter`, an empty or
    /// repeated one, a percent-encoded field name, another `$top`, Azure's `$skiptoken`, or
    /// another or repeated `continuation`, so those get Azure Double's `501`.
    fn list(&self, call: &Call<'_>, subscription: &str) -> Response {
        let query = call.request.uri().query().unwrap_or_default();
        let known = ["$filter", "$top", "$skiptoken", CURSOR];
        if query
            .split('&')
            .map(field_name)
            .any(|name| name != decode(name) && known.contains(&decode(name).as_str()))
        {
            return not_emulated(call, "with a percent-encoded query field name");
        }
        if !fields(query, "$skiptoken").is_empty() {
            return not_emulated(call, "with $skiptoken");
        }
        let top = match fields(query, "$top").as_slice() {
            [] => usize::MAX,
            [top] => match top
                .parse::<i32>()
                .ok()
                .and_then(|top| usize::try_from(top).ok())
            {
                Some(top) if top > 0 => top,
                _ => {
                    return not_emulated(
                        call,
                        "with a $top that isn't one integer from 1 to 2147483647",
                    );
                }
            },
            _ => return not_emulated(call, "with more than one $top"),
        };
        let after = match fields(query, CURSOR).as_slice() {
            [] => None,
            [cursor] => match unhex(cursor) {
                Some(name) if valid_name(&name) => Some(key(subscription, &name)),
                _ => {
                    return not_emulated(
                        call,
                        "with a continuation that isn't lowercase hexadecimal spelling a valid \
                         group name",
                    );
                }
            },
            _ => return not_emulated(call, "with more than one continuation"),
        };
        let tag = match fields(query, "$filter").as_slice() {
            [] => None,
            [filter] => match tag_filter(&decode(filter)) {
                Some(tag) => Some(tag),
                None => {
                    return not_emulated(
                        call,
                        "with a $filter other than tagName eq '<name>', optionally followed by \
                         and tagValue eq '<value>', with no quote in either literal",
                    );
                }
            },
            _ => return not_emulated(call, "with more than one $filter"),
        };
        let prefix = key(subscription, "");
        let snapshot = self.store.snapshot();
        let mut groups = snapshot
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .filter(|(key, _)| after.as_deref().is_none_or(|after| *key > after))
            .filter(|(_, stored)| tag.as_ref().is_none_or(|tag| tag.selects(&stored.value)))
            .peekable();
        let mut page = Vec::new();
        let mut last = "";
        while page.len() < top {
            let Some((key, stored)) = groups.next() else {
                break;
            };
            last = key.get(prefix.len()..).unwrap_or_default();
            page.push(Value::Object(Map::clone(&stored.value)));
        }
        let mut body = json!({"value": page});
        if groups.peek().is_some() {
            body["nextLink"] = next_link(call, query, last).into();
        }
        json_response(StatusCode::OK, &body)
    }

    /// `ResourceGroups_Get`: `200` with the group, or `404 ResourceGroupNotFound`.
    fn get(&self, subscription: &str, name: &str) -> Response {
        match self.store.get(&key(subscription, name)) {
            Some(stored) => {
                json_response(StatusCode::OK, &Value::Object(Map::clone(&stored.value)))
            }
            None => not_found(name),
        }
    }
}

/// Makes the checks that Resource Manager's gateway makes before a request under
/// `/subscriptions/{subscriptionId}` reaches a resource provider, and asks the instance's
/// authorization point for the route's action on `scope`. The first check that fails answers the
/// request instead. In order:
///
/// 1. The request sends at most one `api-version`, and a sent one is [`VERSION`]. A repeated,
///    bare or other version is Azure Double's `501`, before any other check.
/// 2. The caller's bearer token passes the [shared check](azure_double_bearer) for one of
///    Resource Manager's audiences. A missing or expired token is refused with the gateway's
///    published `401` and a challenge at the tenant that holds the subscription, the answers the
///    subscription read gives. A token from another tenant than the one that holds the
///    subscription is `InvalidAuthenticationTokenTenant`. A refusal with no published answer for
///    this path (a subscription no tenant holds, or a token that fails for another reason) is
///    Azure Double's `501`, and doesn't reach the authorization point.
/// 3. When the token is refused and the `api-version` is missing, no published response shows
///    which error comes first, so the request gets Azure Double's `501`.
/// 4. The authorization point decides, with what the check found as the provider's verdict. The
///    standard authorizer keeps that verdict and checks no Azure role assignments. A refusal it
///    overrides runs as the synthetic principal of the subscription's tenant.
/// 5. A missing api-version is the gateway's `MissingApiVersionParameter`, as on the
///    subscription-scoped path in
///    [azure-sdk-for-python#34456](https://github.com/Azure/azure-sdk-for-python/issues/34456).
/// 6. The principal's tenant holds the subscription, or the answer is the gateway's
///    `404 SubscriptionNotFound`, as for a resource under a resource group in an
///    [azure-sdk-for-python recording](https://github.com/Azure/azure-sdk-for-python/blob/600c8e7eb68d9e87973d0903beb1459274579b54/azure-mgmt-batchai/tests/recordings/test_mgmt_batchai_experiments.test_workspaces_isolation.yaml#L1-L29).
/// 7. The subscription's state allows the operation, as [`in_state`] decides.
///
/// Steps 2 to 7 are [`Checks::admit`], which a route of another service can run too.
fn admit(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
    scope: &str,
) -> Result<(), Response> {
    let missing = match api_versions(call.request.uri().query().unwrap_or_default()).as_slice() {
        [] => true,
        [version] if *version == VERSION => false,
        [version] => return Err(not_emulated(call, &format!("at api-version '{version}'"))),
        _ => return Err(not_emulated(call, "with more than one api-version")),
    };
    Checks { directory, clock }
        .admit(
            call,
            Asked {
                action: action(call.route),
                scope,
                writes: writes(call.route),
                missing_version: missing.then(|| {
                    gateway(
                        StatusCode::BAD_REQUEST,
                        "MissingApiVersionParameter",
                        "The api-version query parameter (?api-version=) is required for all requests.",
                    )
                }),
            },
        )
        .map(drop)
}

/// What the token check of steps 2 and 3 of [`admit`] concludes about the request's caller in the
/// subscription the route names, as the verdict the authorization point receives, or Azure
/// Double's `501` for a token outcome that no published Azure answer covers.
pub(crate) fn verdict(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
) -> Result<Verdict, Response> {
    let subscription = call.param("subscriptionId").unwrap_or_default();
    let owner = holder(directory, subscription);
    let owner = owner.as_deref();
    Ok(match judge(call, directory, clock, owner) {
        Found::Unsupported(case) => return Err(not_emulated(call, case)),
        Found::Refused(response) => refused(response, owner),
        Found::Verified(verified) => match owner {
            // A subscription that only another tenant holds is that tenant's to authorize.
            Some(owner)
                if owner != verified.tenant.id()
                    && verified
                        .tenant
                        .resource(Collection::Subscriptions, subscription)
                        .is_none() =>
            {
                refused(wrong_tenant(call, &verified, owner), Some(owner))
            }
            _ => Verdict::Accepted(Principal::verified(
                verified.claims["oid"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                Some(verified.tenant.id().to_owned()),
            )),
        },
    })
}

/// The state of `subscription` in the tenant of `principal`, as step 6 of [`admit`] reads it, or
/// the gateway's `404 SubscriptionNotFound` when that tenant doesn't hold it.
pub(crate) fn subscription_state(
    directory: &Directory,
    principal: &Principal,
    subscription: &str,
) -> Result<String, Response> {
    principal
        .tenant_id
        .as_deref()
        .and_then(|tenant| directory.tenant(tenant))
        .and_then(|tenant| {
            tenant
                .resource(Collection::Subscriptions, subscription)
                .map(|held| {
                    held.graph()
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or("Enabled")
                        .to_owned()
                })
        })
        .ok_or_else(|| {
            gateway(
                StatusCode::NOT_FOUND,
                "SubscriptionNotFound",
                &format!("The subscription '{subscription}' could not be found."),
            )
        })
}

/// Whether an operation may run in a subscription in `state`, where `writes` says whether it
/// changes a resource, as
/// [Azure subscription states](https://learn.microsoft.com/en-us/azure/cost-management-billing/manage/subscription-states)
/// describes them: every operation runs in an `Enabled` or `PastDue` subscription, and a read
/// also runs in a `Disabled` or `Warned` one. A write to a `Disabled` subscription is
/// `409 ReadOnlyDisabledSubscription`, with the status, code and message of the Azure response
/// in [microsoft/foundry-dev-tools#475](https://github.com/microsoft/foundry-dev-tools/issues/475),
/// which the gateway gives every write in such a subscription. No published response shows the
/// refusal of a write to a `Warned` subscription or of any operation in a `Deleted` one, so those
/// get Azure Double's `501`.
pub(crate) fn in_state(
    call: &Call<'_>,
    subscription: &str,
    state: &str,
    writes: bool,
) -> Result<(), Response> {
    match (state, writes) {
        ("Enabled" | "PastDue", _) | ("Disabled" | "Warned", false) => Ok(()),
        ("Disabled", true) => Err(json_response(
            StatusCode::CONFLICT,
            &json!({"error": {"code": "ReadOnlyDisabledSubscription", "message": format!(
                "The subscription '{subscription}' is disabled and therefore marked as read \
                 only. You cannot perform any write actions on this subscription until it is \
                 re-enabled.")}}),
        )),
        (state, _) => Err(not_emulated(
            call,
            &format!("in a subscription in the {state} state"),
        )),
    }
}

/// What the token check found, before the authorization point decides.
enum Found {
    /// The token verified for a Resource Manager audience.
    Verified(bearer::Verified),
    /// A refusal that a published Azure response defines, as the gateway's `401`.
    Refused(Response),
    /// A token outcome that no published Azure response defines, as the case to name.
    Unsupported(&'static str),
}

/// Checks the token of a request under a subscription that the tenant `owner` holds, or no
/// tenant when `owner` is `None`.
fn judge(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
    owner: Option<&str>,
) -> Found {
    if !call
        .request
        .headers()
        .contains_key(http::header::AUTHORIZATION)
    {
        return match owner {
            Some(owner) => Found::Refused(challenge(
                call,
                owner,
                "AuthenticationFailed",
                "Authentication failed. The 'Authorization' header is missing.",
                "The authentication failed because of missing 'Authorization' header.",
            )),
            None => Found::Unsupported("without a token for a subscription that no tenant holds"),
        };
    }
    let authority = || call.origins.get(Host::Authority).map(str::to_owned);
    match bearer::check(
        call,
        directory,
        clock,
        authority,
        &crate::audiences(call.origins),
        "Resource Manager",
    ) {
        Some(Checked::Current(verified)) => Found::Verified(verified),
        Some(Checked::Expired { exp, now }) => match owner {
            Some(owner) => Found::Refused(challenge(
                call,
                owner,
                "ExpiredAuthenticationToken",
                &format!(
                    "The access token expiry UTC time '{}' is earlier than current UTC time '{}'.",
                    crate::invariant(exp),
                    crate::invariant(now)
                ),
                "The access token has expired.",
            )),
            None => {
                Found::Unsupported("with an expired token for a subscription that no tenant holds")
            }
        },
        None => Found::Unsupported("with a token that fails the check other than by expiring"),
    }
}

/// A refusal of the token that the authorization point may override. The request then runs as
/// the synthetic principal of `owner`, the tenant that holds the subscription, if one does.
fn refused(response: Response, owner: Option<&str>) -> Verdict {
    Verdict::Refused(Refusal {
        response,
        stage: Stage::Authentication,
        accept_all: owner.map(|owner| Principal::accept_all(Some(owner.to_owned()))),
    })
}

/// The query field of the cursor in a list's `nextLink`: Azure Double's own, because a client
/// follows the link as it is and Azure's `$skiptoken` value is opaque.
const CURSOR: &str = "continuation";

/// The link to the page after the group `last`: the request's path and query, without its
/// cursor, and a cursor for `last`. It drops exactly the cursor fields that [`fields`] reads, so
/// no earlier cursor survives.
fn next_link(call: &Call<'_>, query: &str, last: &str) -> String {
    let kept: Vec<&str> = query
        .split('&')
        .filter(|field| field_name(field) != CURSOR)
        .collect();
    let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
    format!(
        "{}{}?{}&{CURSOR}={}",
        origin.trim_end_matches('/'),
        call.request.uri().path(),
        kept.join("&"),
        hex(last)
    )
}

/// `text` as lowercase hexadecimal bytes, so a group name travels in a query unescaped.
fn hex(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// The text that [`hex`] encoded, or `None` if `hex` isn't such an encoding: an even number of
/// lowercase hexadecimal digits that spell UTF-8.
fn unhex(hex: &str) -> Option<String> {
    if !hex.len().is_multiple_of(2)
        || !hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

/// The groups a list's `$filter` selects: those with a tag named `name`, in any case, and, if
/// `value` is given, exactly that value.
#[derive(Debug, PartialEq, Eq)]
struct Tag {
    name: String,
    value: Option<String>,
}

impl Tag {
    fn selects(&self, group: &Map<String, Value>) -> bool {
        group
            .get("tags")
            .and_then(Value::as_object)
            .is_some_and(|tags| {
                tags.iter().any(|(name, value)| {
                    name.eq_ignore_ascii_case(&self.name)
                        && self
                            .value
                            .as_deref()
                            .is_none_or(|expected| value.as_str() == Some(expected))
                })
            })
    }
}

/// The tag a decoded `$filter` selects, if it's one of the two forms the Azure CLI sends:
/// `tagname eq '<name>'`, or that followed by ` and tagvalue eq '<value>'`, with single spaces, the
/// property names in lowercase or as the REST reference spells them (`tagName`, `tagValue`), a
/// nonempty name, a nonempty value if one is given, and no quote in either literal. No recording
/// shows what Azure answers for an empty value, so it gets Azure Double's `501`. Each literal is read to its closing quote
/// before the rest of the filter, so a value may contain ` and `.
fn tag_filter(filter: &str) -> Option<Tag> {
    let (name, rest) = literal(filter, ["tagname", "tagName"])?;
    if name.is_empty() {
        return None;
    }
    if rest.is_empty() {
        return Some(Tag {
            name: name.to_owned(),
            value: None,
        });
    }
    let (value, rest) = literal(rest.strip_prefix(" and ")?, ["tagvalue", "tagValue"])?;
    (rest.is_empty() && !value.is_empty()).then(|| Tag {
        name: name.to_owned(),
        value: Some(value.to_owned()),
    })
}

/// Reads `<property> eq '<literal>'` from the start of `text`, where `<property>` is one of
/// `spellings`, and returns the literal and the text after its closing quote. A literal with a
/// quote in it, such as a doubled `''`, isn't read.
fn literal<'a>(text: &'a str, spellings: [&str; 2]) -> Option<(&'a str, &'a str)> {
    let rest = spellings
        .iter()
        .find_map(|property| text.strip_prefix(property))?
        .strip_prefix(" eq '")?;
    let (value, rest) = rest.split_once('\'')?;
    (!rest.starts_with('\'')).then_some((value, rest))
}

/// The stored form of a new group in `subscription`, before the request's other fields are
/// added: the fields the Azure CLI recording's create returns.
fn entity(subscription: &str, name: &str, location: &str) -> Map<String, Value> {
    Map::from_iter([
        (
            "id".to_owned(),
            format!("/subscriptions/{subscription}/resourceGroups/{name}").into(),
        ),
        ("name".to_owned(), name.into()),
        ("location".to_owned(), location.into()),
        (
            "type".to_owned(),
            "Microsoft.Resources/resourceGroups".into(),
        ),
        (
            "properties".to_owned(),
            json!({"provisioningState": "Succeeded"}),
        ),
    ])
}

/// Whether `name` is in the supported part of the naming rule for resource groups: 1 to 90
/// characters, each an ASCII letter, an ASCII digit, `_`, `-`, `.`, `(` or `)`, and no final
/// period. The
/// [published rule](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftresources)
/// also allows the other characters that
/// [`Char.IsLetterOrDigit`](https://learn.microsoft.com/en-us/dotnet/api/system.char.isletterordigit)
/// accepts; no released-client run here covers them, so they get Azure Double's `501`.
fn valid_name(name: &str) -> bool {
    (1..=90).contains(&name.len())
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '(' | ')'))
}

/// The request's JSON object, if it's a resource group: `location` is a string, `tags` an object
/// of string values and `managedBy` a string.
fn content(body: &[u8]) -> Option<Map<String, Value>> {
    let Ok(Value::Object(sent)) = serde_json::from_slice::<Value>(body) else {
        return None;
    };
    let location = sent.get("location").is_some_and(Value::is_string);
    let tags = sent.get("tags").is_none_or(|tags| {
        tags.as_object()
            .is_some_and(|tags| tags.values().all(Value::is_string))
    });
    let managed_by = sent.get("managedBy").is_none_or(Value::is_string);
    (location && tags && managed_by).then_some(sent)
}

fn key(subscription: &str, name: &str) -> String {
    format!(
        "{}/{}",
        subscription.to_ascii_lowercase(),
        name.to_ascii_lowercase()
    )
}

/// The gateway's answer for a group that doesn't exist.
fn not_found(name: &str) -> Response {
    gateway(
        StatusCode::NOT_FOUND,
        "ResourceGroupNotFound",
        &format!("Resource group '{name}' could not be found."),
    )
}

/// `response` without its body, for an existence check: the status and every header, including
/// the content type of a refusal the authorization point wrote, stay as they are.
fn bodiless(response: Response) -> Response {
    let (parts, _) = response.into_parts();
    Response::from_parts(parts, Bytes::new())
}

/// Azure Double's own answer to a resource-group request it doesn't emulate: `501
/// NotImplemented`, naming the method, the path and the `case`.
pub(crate) fn not_emulated(call: &Call<'_>, case: &str) -> Response {
    json_response(
        StatusCode::NOT_IMPLEMENTED,
        &json!({"error": {"code": "NotImplemented", "message": format!(
            "Azure Double doesn't emulate {} {} {case}.",
            call.request.method(),
            call.request.uri().path()
        )}}),
    )
}

/// `text` with its percent-encoded bytes decoded. A `%` that doesn't start an escape stays.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes
            .get(index + 1..index + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[index], escaped) {
            (b'%', Some(byte)) => {
                decoded.push(byte);
                index += 3;
            }
            (byte, _) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    //! The authorization point decides every resource-group request, after the token check and
    //! before any group is read or written.

    use super::Groups;
    use azure_double_ambient::ServiceClock;
    use azure_double_directory::Directory;
    use azure_double_provider::http::{Method, StatusCode};
    use azure_double_provider::{
        Ask, Authorizer, Call, Decision, Gate, Host, Origins, Reason, Refusal, Request, Response,
        Standard, Verdict,
    };
    use serde_json::{Value, json};
    use std::sync::{Arc, mpsc};

    const TENANT: &str = "11111111-1111-4111-8111-111111111111";
    const SUB: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const VERSION: &str = "api-version=2024-11-01";

    fn directory(state: &str) -> Directory {
        let document = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "subscriptions": [{"subscriptionId": SUB, "displayName": "First", "state": state}]
        });
        let directory = Directory::new();
        directory
            .import(document.as_object().expect("an object"), None)
            .expect("the tenant imports");
        directory
    }

    fn origins() -> Origins {
        Origins::new(vec![
            (Host::Authority, "https://localhost:7400/".to_owned()),
            (Host::ResourceManager, "https://localhost:7401/".to_owned()),
        ])
    }

    /// Sends `method` for the group `name`, without a token, through `gate`, to a subscription
    /// in `state`.
    fn send_in(
        groups: &Groups,
        gate: &Gate,
        state: &str,
        method: &Method,
        name: &str,
        body: &Value,
    ) -> Response {
        let route = match *method {
            Method::PUT => "group-create",
            Method::HEAD => "group-check",
            _ => "group-get",
        };
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("resourceGroupName", name.to_owned()),
        ];
        let body = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let request: Request = azure_double_provider::http::Request::builder()
            .method(method.clone())
            .uri(format!(
                "/subscriptions/{SUB}/resourcegroups/{name}?{VERSION}"
            ))
            .body(body.into())
            .expect("a valid request");
        let origins = origins();
        let call = Call::new(route, &params, &request, &origins, gate);
        groups.handle(&call, &directory(state), &ServiceClock::new())
    }

    fn send(groups: &Groups, gate: &Gate, method: &Method, name: &str, body: &Value) -> Response {
        send_in(groups, gate, "Enabled", method, name, body)
    }

    fn body(response: &Response) -> Value {
        serde_json::from_slice(response.body()).expect("a JSON body")
    }

    fn westus() -> Value {
        json!({"location": "westus"})
    }

    /// Lets each refusal that offers an identity through, as that identity.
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

    /// Refuses every request with an answer of its own.
    #[derive(Debug)]
    struct RefusesEverything;

    impl Authorizer for RefusesEverything {
        fn decide(&self, _ask: Ask<'_>) -> Decision {
            Decision::Deny {
                response: azure_double_provider::http::Response::builder()
                    .status(StatusCode::IM_A_TEAPOT)
                    .header("content-type", "text/plain")
                    .body("the core's answer".into())
                    .expect("a valid response"),
                reason: Reason::Provider,
            }
        }
    }

    /// Sends each question's action and scope down a channel, then lets refusals through.
    #[derive(Debug)]
    struct Records(mpsc::Sender<(String, String)>);

    impl Authorizer for Records {
        fn decide(&self, ask: Ask<'_>) -> Decision {
            self.0
                .send((ask.action.to_owned(), ask.scope.to_owned()))
                .expect("a waiting receiver");
            LetsRefusalsThrough.decide(ask)
        }
    }

    /// With the gate an instance starts with, a request without a token gets the gateway's `401`
    /// with a challenge at the tenant that holds the subscription.
    #[test]
    fn the_standard_gate_keeps_the_gateways_refusal() {
        let groups = Groups::default();
        let gate = Gate::standard();
        let refused = send(&groups, &gate, &Method::PUT, "g", &westus());
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body(&refused)["error"]["code"], "AuthenticationFailed");
        let challenge = refused.headers()["www-authenticate"]
            .to_str()
            .expect("a text header");
        assert!(challenge.contains(&format!("/{TENANT}\"")), "{challenge}");
        assert!(!gate.overridden());
    }

    /// When the authorization point refuses, each operation sends its answer, headers and body,
    /// and writes nothing. The existence check sends the answer's status and headers, including
    /// its content type, without the body.
    #[test]
    fn each_operation_answers_as_a_refusing_gate_decides() {
        let groups = Groups::default();
        let refusing = Gate::new(Arc::new(RefusesEverything));
        let checked = send(&groups, &refusing, &Method::HEAD, "g", &Value::Null);
        assert_eq!(checked.status(), StatusCode::IM_A_TEAPOT);
        assert_eq!(checked.headers()["content-type"], "text/plain");
        assert!(checked.body().is_empty());
        for method in [Method::PUT, Method::GET] {
            let answer = send(&groups, &refusing, &method, "g", &westus());
            assert_eq!(answer.status(), StatusCode::IM_A_TEAPOT, "{method}");
            assert_eq!(answer.headers()["content-type"], "text/plain", "{method}");
            assert_eq!(&**answer.body(), b"the core's answer", "{method}");
        }
        let through = Gate::new(Arc::new(LetsRefusalsThrough));
        let absent = send(&groups, &through, &Method::GET, "g", &Value::Null);
        assert_eq!(absent.status(), StatusCode::NOT_FOUND);
    }

    /// When the authorization point lets a refused request through, the request runs as the
    /// synthetic principal of the tenant that holds the subscription.
    #[test]
    fn an_overridden_refusal_runs_in_the_subscriptions_tenant() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        let created = send(&groups, &gate, &Method::PUT, "g", &westus());
        assert_eq!(created.status(), StatusCode::CREATED);
        assert!(gate.overridden());
        let read = send(&groups, &gate, &Method::GET, "g", &Value::Null);
        assert_eq!(read.status(), StatusCode::OK);
        assert_eq!(body(&read)["location"], "westus");
    }

    /// Each operation asks for its role-based access control action on the group's scope.
    #[test]
    fn each_operation_asks_for_its_action_on_the_group() {
        let groups = Groups::default();
        let (sender, asked) = mpsc::channel();
        let gate = Gate::new(Arc::new(Records(sender)));
        for method in [Method::PUT, Method::GET, Method::HEAD] {
            let _ = send(&groups, &gate, &method, "My%28Group%29", &westus());
        }
        let scope = format!("/subscriptions/{SUB}/resourceGroups/My(Group)");
        let asked: Vec<_> = asked.try_iter().collect();
        assert_eq!(
            asked,
            [
                "Microsoft.Resources/subscriptions/resourceGroups/write",
                "Microsoft.Resources/subscriptions/resourceGroups/read",
                "Microsoft.Resources/subscriptions/resourceGroups/read",
            ]
            .map(|action| (action.to_owned(), scope.clone()))
        );
    }

    /// A write to a `Disabled` subscription is Azure's `409 ReadOnlyDisabledSubscription` and
    /// leaves no group; a read still runs. A write to a `Warned` subscription and any request in
    /// a `Deleted` one are Azure Double's `501`; a `PastDue` subscription takes writes.
    #[test]
    fn the_subscription_state_decides_which_operations_run() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        let refused = send_in(&groups, &gate, "Disabled", &Method::PUT, "g", &westus());
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        assert_eq!(
            body(&refused),
            json!({"error": {"code": "ReadOnlyDisabledSubscription", "message": format!(
                "The subscription '{SUB}' is disabled and therefore marked as read only. You \
                 cannot perform any write actions on this subscription until it is re-enabled.")}})
        );
        let read = send_in(&groups, &gate, "Disabled", &Method::GET, "g", &Value::Null);
        assert_eq!(
            read.status(),
            StatusCode::NOT_FOUND,
            "the refused write left no group"
        );

        let warned = send_in(&groups, &gate, "Warned", &Method::PUT, "g", &westus());
        assert_eq!(warned.status(), StatusCode::NOT_IMPLEMENTED);
        let deleted = send_in(&groups, &gate, "Deleted", &Method::GET, "g", &Value::Null);
        assert_eq!(deleted.status(), StatusCode::NOT_IMPLEMENTED);

        let created = send_in(&groups, &gate, "PastDue", &Method::PUT, "g", &westus());
        assert_eq!(created.status(), StatusCode::CREATED);
    }

    /// The authorization point answers before the subscription's state is read: a refusing
    /// point's answer comes for a write to a `Disabled` subscription and for a read in a
    /// `Deleted` one, where a point that lets refusals through gets `409` and `501`.
    #[test]
    fn the_authorization_point_answers_before_the_subscription_state() {
        let groups = Groups::default();
        let refusing = Gate::new(Arc::new(RefusesEverything));
        for (state, method) in [("Disabled", Method::PUT), ("Deleted", Method::GET)] {
            let answer = send_in(&groups, &refusing, state, &method, "g", &westus());
            assert_eq!(answer.status(), StatusCode::IM_A_TEAPOT, "{state} {method}");
            assert_eq!(&**answer.body(), b"the core's answer", "{state} {method}");
        }
    }

    /// The supported names are ASCII letters, digits and five marks. `½`, which Rust counts as
    /// numeric but `Char.IsLetterOrDigit` doesn't, and a letter outside ASCII, which the
    /// published rule allows, both get Azure Double's `501`.
    #[test]
    fn names_outside_the_supported_subset_are_not_emulated() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        for name in ["a%C2%BD", "%C3%A9t%C3%A9", "trailing.", ""] {
            let answer = send(&groups, &gate, &Method::PUT, name, &westus());
            assert_eq!(answer.status(), StatusCode::NOT_IMPLEMENTED, "{name}");
        }
        let longest = "a".repeat(90);
        assert_eq!(
            send(&groups, &gate, &Method::PUT, &longest, &westus()).status(),
            StatusCode::CREATED
        );
        let longer = "a".repeat(91);
        assert_eq!(
            send(&groups, &gate, &Method::PUT, &longer, &westus()).status(),
            StatusCode::NOT_IMPLEMENTED
        );
        assert_eq!(
            send(&groups, &gate, &Method::PUT, "a-b_c.d(e)9", &westus()).status(),
            StatusCode::CREATED
        );
    }

    /// The existence check is `204` for a group and the gateway's `404` for a missing one, each
    /// without a body or a content type, and the check writes nothing.
    #[test]
    fn the_existence_check_answers_without_a_body() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        let absent = send(&groups, &gate, &Method::HEAD, "g", &Value::Null);
        assert_eq!(absent.status(), StatusCode::NOT_FOUND);
        assert_eq!(absent.headers()["x-ms-failure-cause"], "gateway");
        assert!(absent.headers().get("content-type").is_none());
        assert!(absent.body().is_empty());
        assert_eq!(
            send(&groups, &gate, &Method::GET, "g", &Value::Null).status(),
            StatusCode::NOT_FOUND
        );

        let _ = send(&groups, &gate, &Method::PUT, "g", &westus());
        let present = send(&groups, &gate, &Method::HEAD, "G", &Value::Null);
        assert_eq!(present.status(), StatusCode::NO_CONTENT);
        assert!(present.headers().get("x-ms-failure-cause").is_none());
        assert!(present.headers().get("content-type").is_none());
        assert!(present.body().is_empty());
    }

    /// Lists the groups of the subscription with `query` after the version, through `gate`.
    fn list(groups: &Groups, gate: &Gate, query: &str) -> Response {
        let params = [("subscriptionId", SUB.to_owned())];
        let request: Request = azure_double_provider::http::Request::builder()
            .uri(format!(
                "/subscriptions/{SUB}/resourcegroups?{VERSION}{query}"
            ))
            .body(Vec::new().into())
            .expect("a valid request");
        let origins = origins();
        let call = Call::new("group-list", &params, &request, &origins, gate);
        groups.handle(&call, &directory("Enabled"), &ServiceClock::new())
    }

    /// A list asks to read groups at the subscription's scope, not at a group's, and a refusing
    /// authorization point's answer is the list's answer.
    #[test]
    fn a_list_asks_to_read_groups_on_the_subscription() {
        let groups = Groups::default();
        let (sender, asked) = mpsc::channel();
        let listed = list(&groups, &Gate::new(Arc::new(Records(sender))), "");
        assert_eq!(listed.status(), StatusCode::OK);
        assert_eq!(body(&listed), json!({"value": []}));
        assert_eq!(
            asked.try_iter().collect::<Vec<_>>(),
            [(
                "Microsoft.Resources/subscriptions/resourceGroups/read".to_owned(),
                format!("/subscriptions/{SUB}")
            )]
        );
        let refused = list(&groups, &Gate::new(Arc::new(RefusesEverything)), "");
        assert_eq!(refused.status(), StatusCode::IM_A_TEAPOT);
        assert_eq!(&**refused.body(), b"the core's answer");
    }

    /// The filter reads each quoted literal to its closing quote before the rest, so a value may
    /// contain ` and `; any form the Azure CLI doesn't send is unread.
    #[test]
    fn a_filter_is_read_literal_by_literal() {
        let tag = |name: &str, value: Option<&str>| {
            Some(super::Tag {
                name: name.to_owned(),
                value: value.map(str::to_owned),
            })
        };
        for (filter, expected) in [
            ("tagname eq 'a'", tag("a", None)),
            ("tagName eq 'a'", tag("a", None)),
            ("tagname eq 'a' and tagvalue eq 'b'", tag("a", Some("b"))),
            ("tagName eq 'a' and tagValue eq 'b'", tag("a", Some("b"))),
            (
                "tagname eq 'team' and tagvalue eq 'research and development'",
                tag("team", Some("research and development")),
            ),
            (
                "tagname eq 'x and tagvalue eq y'",
                tag("x and tagvalue eq y", None),
            ),
            ("tagname eq ''", None),
            ("TAGNAME eq 'a'", None),
            ("tagname  eq 'a'", None),
            ("tagname eq a", None),
            ("tagname eq 'it''s'", None),
            ("tagname eq 'a' or tagvalue eq 'b'", None),
            (
                "tagname eq 'a' and tagvalue eq 'b' and tagvalue eq 'c'",
                None,
            ),
            ("tagvalue eq 'b'", None),
            ("", None),
        ] {
            assert_eq!(super::tag_filter(filter), expected, "{filter:?}");
        }
    }
}
