//! Checks the role assignments of a tenant document.
//!
//! Each assignment is in the shape Resource Manager returns, from `Microsoft.Authorization` API
//! version 2022-04-01. The check fills in what Resource Manager always returns and a document can
//! leave out: the `id` and `type`, the `principalType` of a principal the document holds, and the
//! nulls of the properties without a value.

use std::collections::{BTreeMap, BTreeSet};

use azure_double_guid::Guid;
use azure_double_provider::registry::Handle;
use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::{Collection, Problem};

type Object = Map<String, Value>;

/// Says whether a role definition has this GUID, in the lowercase hyphenated form. Resource
/// Manager's crate has the list of roles.
pub type RoleLookup = fn(&str) -> bool;

/// The roles an assignment can name, which the platform supplies.
pub const ROLES: Handle<RoleLookup> = Handle::new("platform.roles");

/// The type of every assignment.
const TYPE: &str = "Microsoft.Authorization/roleAssignments";

/// What comes between a scope and the name of a role assignment in the assignment's ID.
const ASSIGNMENTS: &str = "/providers/Microsoft.Authorization/roleAssignments/";

/// What comes between a subscription and the GUID of a role in the role's ID.
const DEFINITIONS: &str = "/providers/Microsoft.Authorization/roleDefinitions/";

/// The one version of the condition language, which Azure also uses for a condition without one.
const CONDITION_VERSION: &str = "2.0";

/// The most assignments a subscription holds, at it and below it: Azure's default limit.
const LIMIT: usize = 5_000;

/// The members of an assignment.
const MEMBERS: [&str; 4] = ["id", "name", "type", "properties"];

/// The properties of an assignment that hold text or nothing.
const TEXTS: [&str; 5] = [
    "condition",
    "conditionVersion",
    "createdBy",
    "description",
    "updatedBy",
];

/// The properties of an assignment that hold a time or nothing.
const TIMES: [&str; 2] = ["createdOn", "updatedOn"];

/// The other properties of an assignment.
const OTHERS: [&str; 5] = [
    "roleDefinitionId",
    "principalId",
    "principalType",
    "scope",
    "delegatedManagedIdentityResourceId",
];

/// A tenant's objects, which an assignment names.
pub(crate) struct Known<'a> {
    /// The collection of the directory object with an ID.
    pub(crate) object: &'a dyn Fn(&str) -> Option<Collection>,
    /// Whether the tenant holds a subscription.
    pub(crate) subscription: &'a dyn Fn(&str) -> bool,
    /// The roles, or `None` for a directory the platform gave none.
    pub(crate) roles: Option<RoleLookup>,
}

/// Checks the document's role assignments and returns each one, by its lowercase name, in the form
/// Resource Manager returns.
pub(crate) fn check(
    items: &[Value],
    known: &Known<'_>,
) -> Result<BTreeMap<String, Object>, Problem> {
    let mut found = BTreeMap::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut grants: BTreeMap<(String, String, String), String> = BTreeMap::new();
    let mut roles = BTreeSet::new();
    let mut held: BTreeMap<String, usize> = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{}[{index}]", Collection::RoleAssignments.name());
        let item = item.as_object().ok_or_else(|| {
            Problem::at(&at, "needs to be a JSON object: one ARM role assignment.")
        })?;
        let assignment = Assignment::read(item, &at, known, &mut roles)?;
        if let Some(other) = names.insert(assignment.name.clone(), at.clone()) {
            return Err(Problem::at(
                format!("{at}.name"),
                format!(
                    "is {}, which {other} already has. Give each assignment its own name.",
                    assignment.name
                ),
            ));
        }
        let grant = (
            assignment.scope.to_ascii_lowercase(),
            assignment.role.clone(),
            assignment.principal.clone(),
        );
        if let Some(other) = grants.insert(grant, at.clone()) {
            return Err(Problem::at(
                &at,
                format!(
                    "gives {} the role {} at {}, as {other} already does. Remove one of them.",
                    assignment.principal, assignment.role, assignment.scope
                ),
            ));
        }
        if let Some(subscription) = subscription(&assignment.scope) {
            let count = held.entry(subscription.to_owned()).or_default();
            *count += 1;
            if *count > LIMIT {
                return Err(Problem::at(
                    &at,
                    format!(
                        "is more than the {LIMIT} role assignments subscription {subscription} can have. Remove some of them."
                    ),
                ));
            }
        }
        let name = assignment.name.clone();
        found.insert(name, assignment.resource());
    }
    Ok(found)
}

/// One checked assignment.
struct Assignment {
    name: String,
    scope: String,
    role: String,
    principal: String,
    properties: Object,
}

impl Assignment {
    fn read(
        item: &Object,
        at: &str,
        known: &Known<'_>,
        roles: &mut BTreeSet<String>,
    ) -> Result<Self, Problem> {
        takes(item, at, &[&MEMBERS])?;
        let name = name(item, at)?;
        let at_properties = format!("{at}.properties");
        let Some(Value::Object(given)) = item.get("properties") else {
            return Err(Problem::at(
                at_properties,
                "needs to be an object with roleDefinitionId, principalId, and scope.",
            ));
        };
        takes(given, &at_properties, &[&OTHERS, &TEXTS, &TIMES])?;
        let scope = scope(given, &at_properties, known)?;
        let role = role(given, &at_properties, &scope, known, roles)?;
        let (principal, kind) = principal(given, &at_properties, known)?;
        let mut properties = optional(given, &at_properties)?;
        properties.insert("scope".to_owned(), Value::from(scope.clone()));
        properties.insert(
            "roleDefinitionId".to_owned(),
            Value::from(role_id(&scope, &role)),
        );
        properties.insert("principalId".to_owned(), Value::from(principal.clone()));
        properties.insert("principalType".to_owned(), Value::from(kind));
        let assignment = Self {
            name,
            scope,
            role,
            principal,
            properties,
        };
        matches(item, at, "id", &assignment.id())?;
        matches(item, at, "type", TYPE)?;
        Ok(assignment)
    }

    fn id(&self) -> String {
        format!(
            "{}{ASSIGNMENTS}{}",
            self.scope.trim_end_matches('/'),
            self.name
        )
    }

    /// The assignment as Resource Manager returns it.
    fn resource(self) -> Object {
        Object::from_iter([
            ("id".to_owned(), Value::from(self.id())),
            ("name".to_owned(), Value::from(self.name)),
            ("type".to_owned(), Value::from(TYPE)),
            ("properties".to_owned(), Value::Object(self.properties)),
        ])
    }
}

/// The ID of the role with the GUID `role` for an assignment at `scope`: in the form of the scope's
/// subscription, or the tenant's form at `/`.
fn role_id(scope: &str, role: &str) -> String {
    subscription(scope).map_or_else(
        || format!("{DEFINITIONS}{role}"),
        |id| format!("/subscriptions/{id}{DEFINITIONS}{role}"),
    )
}

/// The ID of the subscription that holds `scope`, or `None` for `/`.
pub(crate) fn subscription(scope: &str) -> Option<&str> {
    let mut segments = scope.strip_prefix('/')?.split('/');
    segments
        .next()
        .filter(|segment| segment.eq_ignore_ascii_case("subscriptions"))?;
    segments.next()
}

/// The GUID at the end of a role's ID, in lowercase, and the subscription the ID names.
pub(crate) fn role_of(id: &str) -> Option<(String, Option<&str>)> {
    let split = id.len().checked_sub(36)?;
    let guid = id.get(split..)?;
    let before = id.get(..split)?.strip_suffix_ignoring_case(DEFINITIONS)?;
    guid.parse::<Guid>().ok()?;
    let holder = match before {
        "" => None,
        _ => Some(
            subscription(before).filter(|id| before.len() == "/subscriptions/".len() + id.len())?,
        ),
    };
    Some((guid.to_ascii_lowercase(), holder))
}

/// [`str::strip_suffix`] in any letter case, which Resource Manager reads an ID in.
trait StripSuffixIgnoringCase {
    fn strip_suffix_ignoring_case(&self, suffix: &str) -> Option<&str>;
}

impl StripSuffixIgnoringCase for str {
    fn strip_suffix_ignoring_case(&self, suffix: &str) -> Option<&str> {
        let split = self.len().checked_sub(suffix.len())?;
        self.get(split..)
            .filter(|end| end.eq_ignore_ascii_case(suffix))?;
        self.get(..split)
    }
}

/// Refuses a member of `item` that none of `allowed` lists.
fn takes(item: &Object, at: &str, allowed: &[&[&str]]) -> Result<(), Problem> {
    let allowed = allowed.concat();
    match item.keys().find(|key| !allowed.contains(&key.as_str())) {
        None => Ok(()),
        Some(key) => Err(Problem::at(
            at,
            format!(
                "has {key}, which a role assignment doesn't take. It takes {}.",
                allowed.join(", ")
            ),
        )),
    }
}

/// Checks that `item` leaves `key` out or gives it as `expected`, in any letter case.
fn matches(item: &Object, at: &str, key: &str, expected: &str) -> Result<(), Problem> {
    match item.get(key) {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(given)) if given.eq_ignore_ascii_case(expected) => Ok(()),
        Some(given) => Err(Problem::at(
            format!("{at}.{key}"),
            format!(
                "is {given}, but the assignment makes it {expected}. Leave {key} out, or make it match."
            ),
        )),
    }
}

/// The assignment's name, in lowercase.
fn name(item: &Object, at: &str) -> Result<String, Problem> {
    match item.get("name") {
        Some(Value::String(name)) if name.parse::<Guid>().is_ok() => Ok(name.to_ascii_lowercase()),
        None | Some(Value::Null) => Err(Problem::at(
            at,
            "needs a name: a GUID that no other role assignment of the tenant has.",
        )),
        Some(given) => Err(Problem::at(
            format!("{at}.name"),
            format!("is {given}, which isn't a GUID. Name each role assignment with a GUID."),
        )),
    }
}

/// The assignment's scope, whose subscription the tenant holds, without a slash at the end and with
/// the subscription ID in lowercase.
fn scope(properties: &Object, at: &str, known: &Known<'_>) -> Result<String, Problem> {
    let at = format!("{at}.scope");
    let Some(Value::String(given)) = properties.get("scope") else {
        return Err(Problem::at(
            at,
            "needs to be the ID of what the role applies to: /, a subscription, a resource group, or a resource.",
        ));
    };
    if given == "/" {
        return Ok(given.clone());
    }
    let given = given.strip_suffix('/').unwrap_or(given);
    let Some(id) = subscription(given).filter(|_| well_formed(given)) else {
        return Err(Problem::at(
            at,
            format!(
                "is {given:?}, which isn't a scope Azure Double assigns roles at. Use /, or the ID of a subscription, a resource group, or a resource."
            ),
        ));
    };
    let lowercase = id.to_ascii_lowercase();
    if !(known.subscription)(&lowercase) {
        return Err(Problem::at(
            at,
            format!(
                "is in subscription {id}, which the tenant doesn't have. Add the subscription to subscriptions, or use one of the tenant's."
            ),
        ));
    }
    Ok(given.replacen(id, &lowercase, 1))
}

/// Whether `scope` has the form of the ID of a subscription, a resource group or a resource.
fn well_formed(scope: &str) -> bool {
    let Some(path) = scope.strip_prefix('/') else {
        return false;
    };
    let mut rest: Vec<&str> = path.split('/').collect();
    if rest.iter().any(|segment| segment.trim().is_empty()) || rest.len() < 2 {
        return false;
    }
    let mut next = |literal: &str| {
        let found = rest
            .first()
            .is_some_and(|segment| segment.eq_ignore_ascii_case(literal))
            && rest.len() > 1;
        if found {
            rest.drain(..2);
        }
        found
    };
    if !next("subscriptions") {
        return false;
    }
    next("resourceGroups");
    if next("providers") {
        // The namespace is gone, and each type comes with a name.
        return !rest.is_empty()
            && rest.len().is_multiple_of(2)
            && !rest
                .iter()
                .step_by(2)
                .any(|segment| segment.eq_ignore_ascii_case("providers"));
    }
    rest.is_empty()
}

/// The GUID of the assignment's role. `seen` holds the roles that earlier assignments name, which
/// saves looking each one up again.
fn role(
    properties: &Object,
    at: &str,
    scope: &str,
    known: &Known<'_>,
    seen: &mut BTreeSet<String>,
) -> Result<String, Problem> {
    let at = format!("{at}.roleDefinitionId");
    let given = properties.get("roleDefinitionId").and_then(Value::as_str);
    let Some((role, holder)) = given.and_then(role_of) else {
        return Err(Problem::at(
            at,
            "needs to be the ID of a role definition, such as /subscriptions/{subscriptionId}/providers/Microsoft.Authorization/roleDefinitions/acdd72a7-3385-48ef-bd42-f606fba81ae7 for Reader.",
        ));
    };
    if let Some(holder) = holder {
        let problem = match subscription(scope) {
            Some(own) if !holder.eq_ignore_ascii_case(own) => Some(format!(
                "names subscription {holder}, but the scope is in {own}. Use the scope's subscription."
            )),
            None if !(known.subscription)(&holder.to_ascii_lowercase()) => Some(format!(
                "names subscription {holder}, which the tenant doesn't have. Use one of the tenant's subscriptions, or leave the subscription out of the ID."
            )),
            _ => None,
        };
        if let Some(problem) = problem {
            return Err(Problem::at(at, problem));
        }
    }
    if seen.contains(&role) {
        return Ok(role);
    }
    let Some(exists) = known.roles else {
        return Err(Problem::at(
            at,
            "can't be checked, because this directory has no list of roles.",
        ));
    };
    if !exists(&role) {
        return Err(Problem::at(
            at,
            format!(
                "names role {role}, which isn't an Azure built-in role. Run 'az role definition list' to see the roles."
            ),
        ));
    }
    seen.insert(role.clone());
    Ok(role)
}

/// The assignment's principal, in lowercase, and its `principalType`.
fn principal(
    properties: &Object,
    at: &str,
    known: &Known<'_>,
) -> Result<(String, &'static str), Problem> {
    let id = properties
        .get("principalId")
        .and_then(Value::as_str)
        .filter(|id| id.parse::<Guid>().is_ok())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| {
            Problem::at(
                format!("{at}.principalId"),
                "needs to be the object ID of a user, group, or service principal.",
            )
        })?;
    let kind = match (known.object)(&id) {
        Some(Collection::Users) => "User",
        Some(Collection::Groups) => "Group",
        Some(Collection::ServicePrincipals) => "ServicePrincipal",
        Some(Collection::Applications) => {
            return Err(Problem::at(
                format!("{at}.principalId"),
                format!("is {id}, an application. Use the id of its service principal."),
            ));
        }
        _ => {
            return Err(Problem::at(
                format!("{at}.principalId"),
                format!(
                    "is {id}, which no user, group, or service principal of the tenant has. Add the principal first."
                ),
            ));
        }
    };
    match properties.get("principalType") {
        None | Some(Value::Null) => {}
        Some(Value::String(given)) if given.eq_ignore_ascii_case(kind) => {}
        Some(given) => {
            return Err(Problem::at(
                format!("{at}.principalType"),
                format!(
                    "is {given}, but {id} is a {kind}. Leave principalType out, or make it match."
                ),
            ));
        }
    }
    Ok((id, kind))
}

/// The properties an assignment can leave out, with `null` for each one that has no value.
fn optional(given: &Object, at: &str) -> Result<Object, Problem> {
    let mut properties = Object::new();
    for name in TEXTS.into_iter().chain(TIMES) {
        let value = match given.get(name) {
            None | Some(Value::Null) => Value::Null,
            Some(Value::String(text)) => {
                if TIMES.contains(&name) && OffsetDateTime::parse(text, &Rfc3339).is_err() {
                    return Err(Problem::at(
                        format!("{at}.{name}"),
                        format!("is {text:?}, which isn't a time such as 2026-01-31T09:30:00Z."),
                    ));
                }
                Value::from(text.clone())
            }
            Some(other) => {
                return Err(Problem::at(
                    format!("{at}.{name}"),
                    format!("is {other}, which isn't text."),
                ));
            }
        };
        properties.insert(name.to_owned(), value);
    }
    let delegated = "delegatedManagedIdentityResourceId";
    if given.get(delegated).is_some_and(|value| !value.is_null()) {
        return Err(Problem::at(
            format!("{at}.{delegated}"),
            "names a managed identity in another tenant, which Azure Double doesn't support. Leave it out.",
        ));
    }
    properties.insert(delegated.to_owned(), Value::Null);
    let version = &properties["conditionVersion"];
    if !version.is_null() && version != CONDITION_VERSION {
        return Err(Problem::at(
            format!("{at}.conditionVersion"),
            format!("is {version}. Azure accepts only {CONDITION_VERSION:?}."),
        ));
    }
    if properties["condition"].is_null() {
        if !version.is_null() {
            return Err(Problem::at(
                format!("{at}.conditionVersion"),
                "has no condition to apply to. Add the condition, or leave conditionVersion out.",
            ));
        }
    } else {
        properties.insert(
            "conditionVersion".to_owned(),
            Value::from(CONDITION_VERSION),
        );
    }
    Ok(properties)
}

#[cfg(test)]
mod tests {
    use super::{role_of, subscription, well_formed};

    const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const READER: &str = "acdd72a7-3385-48ef-bd42-f606fba81ae7";

    #[test]
    fn a_scope_has_the_form_of_a_resource_id() {
        let root = format!("/subscriptions/{SUBSCRIPTION}");
        for (path, expected) in [
            ("", true),
            ("/resourceGroups/rg", true),
            (
                "/RESOURCEGROUPS/rg/Providers/Contoso.Widgets/widgets/w",
                true,
            ),
            (
                "/resourceGroups/rg/providers/Contoso.Widgets/widgets/w/parts/p",
                true,
            ),
            ("/providers/Contoso.Widgets/widgets/w", true),
            ("/resourceGroups", false),
            ("/resourceGroups/", false),
            ("/resourceGroups/rg/providers", false),
            ("/resourceGroups/rg/providers/Contoso.Widgets", false),
            (
                "/resourceGroups/rg/providers/Contoso.Widgets/widgets",
                false,
            ),
            ("/resourceGroups/rg/widgets/w", false),
            (
                "/resourceGroups//providers/Contoso.Widgets/widgets/w",
                false,
            ),
            (
                "/resourceGroups/rg/providers/Contoso.Widgets/widgets/w/providers/Contoso.Locks",
                false,
            ),
        ] {
            assert_eq!(well_formed(&format!("{root}{path}")), expected, "{path}");
        }
        for scope in [
            "",
            "/",
            "subscriptions/x",
            "/subscriptions",
            "/providers/Contoso.Widgets/widgets/w",
        ] {
            assert!(!well_formed(scope), "{scope}");
        }
        for before in ["x", "management.azure.com", "https://management.azure.com"] {
            let scope = format!("{before}{root}/resourceGroups/rg");
            assert!(!well_formed(&scope), "{scope}");
            assert_eq!(subscription(&scope), None, "{scope}");
        }
    }

    #[test]
    fn a_role_id_names_a_role_of_the_tenant_or_of_one_subscription() {
        let tenant = format!("/providers/Microsoft.Authorization/roleDefinitions/{READER}");
        assert_eq!(role_of(&tenant), Some((READER.to_owned(), None)));
        let own = format!("/subscriptions/{SUBSCRIPTION}{tenant}");
        assert_eq!(role_of(&own), Some((READER.to_owned(), Some(SUBSCRIPTION))));
        assert_eq!(
            role_of(&own.to_uppercase()).map(|(role, _)| role),
            Some(READER.to_owned())
        );
        for id in [
            "",
            READER,
            "Reader",
            "/providers/Microsoft.Authorization/roleDefinitions/Reader",
            &format!("{tenant}/"),
            &format!("/subscriptions/{SUBSCRIPTION}/resourceGroups/rg{tenant}"),
            &format!("é{}", "a".repeat(35)),
        ] {
            assert_eq!(role_of(id), None, "{id}");
        }
    }
}
