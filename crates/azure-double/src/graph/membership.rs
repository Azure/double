//! Direct and transitive memberships from the shared tenant snapshot.

use azure_double_directory::{Collection, Resource, Tenant};
use azure_double_provider::{Call, Response};
use serde_json::{Value, json};

use azure_double_provider::http::StatusCode;

use super::{collection_page, context, error, object, project, query::Query, unsupported};

pub(super) fn read(
    call: &Call<'_>,
    tenant: &Tenant,
    id: &str,
    query: &Query,
) -> Result<Value, Response> {
    let resource = target(call, tenant, id).ok_or_else(|| missing(call, id))?;
    let transitive = call.route.ends_with("-transitive");
    let groups = tenant.transitive_groups(resource.id());
    let values = tenant
        .resources(Collection::Groups)
        .filter(|group| {
            if transitive {
                groups.contains(&group.id())
            } else {
                tenant
                    .members(group.id())
                    .iter()
                    .any(|member| member.eq_ignore_ascii_case(resource.id()))
            }
        })
        .filter(|group| query.matches(group.graph()))
        .map(|group| project(group, Collection::Groups, query))
        .collect();
    collection_page(call, query, values)
}

pub(super) fn action(call: &Call<'_>, tenant: &Tenant, id: &str) -> Result<Value, Response> {
    let resource = target(call, tenant, id).ok_or_else(|| missing(call, id))?;
    let body: Value = serde_json::from_slice(call.request.body())
        .map_err(|_error| unsupported(call, "Membership actions require a JSON object."))?;
    let groups = tenant.transitive_groups(resource.id());
    let ids = if call.route.ends_with("-check") {
        check(call, tenant, &body, &groups)?
    } else {
        let security = body
            .get("securityEnabledOnly")
            .and_then(Value::as_bool)
            .ok_or_else(|| unsupported(call, "getMemberGroups requires securityEnabledOnly."))?;
        if security && tenant.user(resource.id()).is_none() {
            return Err(unsupported(
                call,
                "securityEnabledOnly for non-user targets is not modeled.",
            ));
        }
        groups
            .into_iter()
            .filter(|id| {
                !security
                    || tenant
                        .resource(Collection::Groups, id)
                        .is_some_and(|group| {
                            group.graph().get("securityEnabled") == Some(&Value::Bool(true))
                        })
            })
            .map(str::to_owned)
            .collect()
    };
    if ids.len() > 11_000 {
        return Err(unsupported(
            call,
            "Membership results above 11000 groups are not modeled.",
        ));
    }
    Ok(json!({"@odata.context": context(call, "Collection(Edm.String)"), "value": ids}))
}

/// Graph's answer when the user, group or directory object in the path doesn't exist,
/// as a real tenant returns it for a missing membership target:
/// <https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435>.
fn missing(call: &Call<'_>, id: &str) -> Response {
    error(
        call,
        StatusCode::NOT_FOUND,
        "Request_ResourceNotFound",
        &format!(
            "Resource '{id}' does not exist or one of its queried reference-property objects are not present."
        ),
    )
}

fn target<'a>(call: &Call<'_>, tenant: &'a Tenant, id: &str) -> Option<&'a Resource> {
    if call.route.starts_with("user-") {
        tenant.user(id)
    } else if call.route.starts_with("group-") {
        tenant.resource(Collection::Groups, id)
    } else {
        object(tenant, id).map(|(resource, _)| resource)
    }
}

fn check(
    call: &Call<'_>,
    tenant: &Tenant,
    body: &Value,
    groups: &std::collections::BTreeSet<&str>,
) -> Result<Vec<String>, Response> {
    let candidates = body
        .get("groupIds")
        .and_then(Value::as_array)
        .ok_or_else(|| unsupported(call, "checkMemberGroups requires groupIds."))?;
    if candidates.len() > 20 {
        return Err(unsupported(
            call,
            "checkMemberGroups with more than 20 groupIds is not modeled.",
        ));
    }
    let mut unique = std::collections::BTreeSet::new();
    let mut matched = Vec::new();
    for candidate in candidates {
        let candidate = candidate
            .as_str()
            .ok_or_else(|| unsupported(call, "groupIds must be strings."))?;
        let group = tenant
            .resource(Collection::Groups, candidate)
            .ok_or_else(|| unsupported(call, "Unknown groupIds are not modeled."))?;
        if !unique.insert(group.id()) {
            return Err(unsupported(call, "Duplicate groupIds are not modeled."));
        }
        if groups.contains(&group.id()) {
            matched.push(group.id().to_owned());
        }
    }
    Ok(matched)
}
