//! Direct and transitive memberships from the shared tenant snapshot.

use std::collections::BTreeSet;

use azure_double_directory::{Collection, Resource, Tenant};
use azure_double_provider::Call;
use serde_json::{Value, json};

use super::{Failure, context, list, query::Query, unsupported};

/// Lists the groups that have `member` as a direct member.
pub(super) fn direct(
    call: &Call<'_>,
    tenant: &Tenant,
    member: &Resource,
    query: &Query,
) -> Result<Value, Failure> {
    let groups = tenant.resources(Collection::Groups).filter(|group| {
        tenant
            .members(group.id())
            .iter()
            .any(|id| id.eq_ignore_ascii_case(member.id()))
    });
    list(call, Collection::Groups, groups, query)
}

/// Lists the groups that `member` belongs to, directly or through other groups.
pub(super) fn transitive(
    call: &Call<'_>,
    tenant: &Tenant,
    member: &Resource,
    query: &Query,
) -> Result<Value, Failure> {
    let ids = tenant.transitive_groups(member.id());
    let groups = tenant
        .resources(Collection::Groups)
        .filter(|group| ids.contains(&group.id()));
    list(call, Collection::Groups, groups, query)
}

/// Answers checkMemberGroups with the body's `groupIds` that `target` belongs to.
pub(super) fn check(
    call: &Call<'_>,
    tenant: &Tenant,
    target: Option<&Resource>,
) -> Result<Value, Failure> {
    let (target, body) = action(call, target)?;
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
    let groups = tenant.transitive_groups(target.id());
    let mut unique = BTreeSet::new();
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
            matched.push(group.id());
        }
    }
    Ok(group_ids(call, &matched))
}

/// Answers getMemberGroups with the groups that `target` belongs to, or with only the
/// security-enabled ones when the body's `securityEnabledOnly` is true.
pub(super) fn get(
    call: &Call<'_>,
    tenant: &Tenant,
    target: Option<&Resource>,
) -> Result<Value, Failure> {
    let (target, body) = action(call, target)?;
    let security = body
        .get("securityEnabledOnly")
        .and_then(Value::as_bool)
        .ok_or_else(|| unsupported(call, "getMemberGroups requires securityEnabledOnly."))?;
    if security && tenant.user(target.id()).is_none() {
        return Err(unsupported(
            call,
            "securityEnabledOnly for non-user targets is not modeled.",
        ));
    }
    let ids: Vec<&str> = tenant
        .transitive_groups(target.id())
        .into_iter()
        .filter(|id| {
            !security
                || tenant
                    .resource(Collection::Groups, id)
                    .is_some_and(|group| {
                        group.graph().get("securityEnabled") == Some(&Value::Bool(true))
                    })
        })
        .collect();
    if ids.len() > 11_000 {
        return Err(unsupported(
            call,
            "Membership results above 11000 groups are not modeled.",
        ));
    }
    Ok(group_ids(call, &ids))
}

/// The object that a membership action is about, and the request's body. No published contract or
/// recorded result shows Graph's answer for an object that doesn't exist, so that case is reported
/// as not modeled.
fn action<'a>(
    call: &Call<'_>,
    target: Option<&'a Resource>,
) -> Result<(&'a Resource, Value), Failure> {
    let target = target.ok_or_else(|| {
        unsupported(
            call,
            "Membership actions on an object that doesn't exist are not modeled.",
        )
    })?;
    let body = serde_json::from_slice(call.request.body())
        .map_err(|_error| unsupported(call, "Membership actions require a JSON object."))?;
    Ok((target, body))
}

fn group_ids(call: &Call<'_>, ids: &[&str]) -> Value {
    json!({"@odata.context": context(call, "Collection(Edm.String)"), "value": ids})
}
