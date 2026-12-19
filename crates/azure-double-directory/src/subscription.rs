//! Checks the subscriptions of a tenant document.
//!
//! Each subscription is in the shape of ARM's published `Subscription` model, from
//! `Microsoft.Resources` API version 2022-12-01. The model gives no property a default, so the document holds what the emulators return and the check fills in
//! only what ARM always returns and a seed can't get wrong: the `id`, which ARM builds from the
//! `subscriptionId`, the `tenantId` of the document's tenant, and `state`, which is `Enabled` until
//! something changes it.

use std::collections::BTreeMap;

use azure_double_guid::Guid;
use serde_json::{Map, Value};

use crate::{Collection, Problem};

type Object = Map<String, Value>;

/// The values of the model's `SubscriptionState` enum.
const STATES: [&str; 5] = ["Enabled", "Warned", "PastDue", "Disabled", "Deleted"];

/// The state of a subscription that doesn't give one: a new subscription is active, and ARM
/// reports an active subscription as `Enabled`.
const DEFAULT_STATE: &str = "Enabled";

/// The values of the model's `spendingLimit` enum.
const SPENDING_LIMITS: [&str; 3] = ["On", "Off", "CurrentPeriodOff"];

/// The properties of the model's `SubscriptionPolicies`.
const POLICIES: [&str; 3] = ["locationPlacementId", "quotaId", "spendingLimit"];

/// The properties of the model's `Subscription`.
const PROPERTIES: [&str; 9] = [
    "id",
    "subscriptionId",
    "displayName",
    "tenantId",
    "state",
    "subscriptionPolicies",
    "authorizationSource",
    "managedByTenants",
    "tags",
];

/// The subscription's resource id, as ARM writes it.
pub(crate) fn resource_id(subscription_id: &str) -> String {
    format!("/subscriptions/{subscription_id}")
}

/// Checks the document's subscriptions and returns each one, by its lowercase `subscriptionId`,
/// in the form the tenant keeps and the emulators return.
pub(crate) fn check(document: &Object, tenant: &str) -> Result<BTreeMap<String, Object>, Problem> {
    let name = Collection::Subscriptions.name();
    let items = match document.get(name) {
        None | Some(Value::Null) => return Ok(BTreeMap::new()),
        Some(Value::Array(items)) => items,
        Some(_) => {
            return Err(problem(format!(
                "{name} needs to be an array of ARM subscription resources, such as [{{\"subscriptionId\": \"00000000-0000-0000-0000-000000000000\"}}]."
            )));
        }
    };
    let mut found = BTreeMap::new();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{name}[{index}]");
        let Some(item) = item.as_object() else {
            return Err(problem(format!(
                "{at} needs to be a JSON object: one ARM subscription resource."
            )));
        };
        let id = subscription_id(item, &at)?;
        if let Some(other) = seen.get(&id) {
            return Err(problem(format!(
                "{at}.subscriptionId is {id}, which {other} already has. Give each subscription its own subscriptionId."
            )));
        }
        let subscription = one(item, &at, &id, tenant)?;
        seen.insert(id.clone(), at);
        found.insert(id, subscription);
    }
    Ok(found)
}

/// Checks one subscription whose `subscriptionId` is `id`.
fn one(item: &Object, at: &str, id: &str, tenant: &str) -> Result<Object, Problem> {
    if let Some(key) = item.keys().find(|key| !PROPERTIES.contains(&key.as_str())) {
        return Err(problem(format!(
            "{at} has {key}, which isn't a property of an ARM subscription. A subscription has {}.",
            PROPERTIES.join(", ")
        )));
    }
    let mut subscription = item.clone();
    let expected = resource_id(id);
    match item.get("id") {
        None | Some(Value::Null) => {}
        Some(Value::String(given)) if given.eq_ignore_ascii_case(&expected) => {}
        Some(given) => {
            return Err(problem(format!(
                "{at}.id is {given}, but its subscriptionId makes it {expected}. Leave id out, or make it match."
            )));
        }
    }
    match item.get("tenantId") {
        None | Some(Value::Null) => {}
        Some(Value::String(given)) if given.eq_ignore_ascii_case(tenant) => {}
        Some(given) => {
            return Err(problem(format!(
                "{at}.tenantId is {given}, but the document is tenant {tenant}. Leave tenantId out, or list the subscription in its own tenant's document."
            )));
        }
    }
    match item.get("state") {
        None | Some(Value::Null) => {}
        Some(Value::String(state)) if STATES.contains(&state.as_str()) => {}
        Some(given) => {
            return Err(problem(format!(
                "{at}.state is {given}. Use Enabled, Warned, PastDue, Disabled, or Deleted."
            )));
        }
    }
    for property in ["displayName", "authorizationSource"] {
        match item.get(property) {
            None | Some(Value::Null | Value::String(_)) => {}
            Some(given) => {
                return Err(problem(format!(
                    "{at}.{property} is {given}, which isn't text."
                )));
            }
        }
    }
    policies(item, at)?;
    if let Some(tenants) = managed_by_tenants(item, at)? {
        subscription.insert("managedByTenants".to_owned(), tenants);
    }
    tags(item, at)?;
    subscription.insert("id".to_owned(), Value::String(expected));
    subscription.insert("subscriptionId".to_owned(), Value::String(id.to_owned()));
    subscription.insert("tenantId".to_owned(), Value::String(tenant.to_owned()));
    if subscription.get("state").is_none_or(Value::is_null) {
        subscription.insert("state".to_owned(), Value::from(DEFAULT_STATE));
    }
    Ok(subscription)
}

/// Checks that `item.subscriptionId` is a GUID, and returns it in lowercase.
fn subscription_id(item: &Object, at: &str) -> Result<String, Problem> {
    match item.get("subscriptionId") {
        Some(Value::String(id)) if id.parse::<Guid>().is_ok() => Ok(id.to_ascii_lowercase()),
        None | Some(Value::Null) => Err(problem(format!(
            "{at} needs subscriptionId: the GUID that names the subscription. Azure Double never chooses one, so the same document always makes the same subscriptions."
        ))),
        Some(other) => Err(problem(format!(
            "{at}.subscriptionId is {other}, which isn't a GUID. Write it as 32 hexadecimal digits in the form 00000000-0000-0000-0000-000000000000."
        ))),
    }
}

fn policies(item: &Object, at: &str) -> Result<(), Problem> {
    let policies = match item.get("subscriptionPolicies") {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Object(policies)) => policies,
        Some(_) => {
            return Err(problem(format!(
                "{at}.subscriptionPolicies needs to be an object with locationPlacementId, quotaId, and spendingLimit."
            )));
        }
    };
    for (key, value) in policies {
        let at = format!("{at}.subscriptionPolicies.{key}");
        if !POLICIES.contains(&key.as_str()) {
            return Err(Problem::at(
                at,
                "isn't a subscription policy. The policies are locationPlacementId, quotaId, and spendingLimit.",
            ));
        }
        match value {
            Value::Null => {}
            Value::String(limit)
                if key != "spendingLimit" || SPENDING_LIMITS.contains(&limit.as_str()) => {}
            _ if key == "spendingLimit" => {
                return Err(Problem::at(
                    at,
                    format_args!("is {value}. Use On, Off, or CurrentPeriodOff."),
                ));
            }
            _ => {
                return Err(Problem::at(
                    at,
                    format_args!("is {value}, which isn't text."),
                ));
            }
        }
    }
    Ok(())
}

/// Checks `managedByTenants` and returns it with each tenant id in lowercase.
fn managed_by_tenants(item: &Object, at: &str) -> Result<Option<Value>, Problem> {
    let tenants = match item.get("managedByTenants") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(tenants)) => tenants,
        Some(_) => {
            return Err(problem(format!(
                "{at}.managedByTenants needs to be an array of objects, each with the tenantId of a managing tenant."
            )));
        }
    };
    let mut normalized = Vec::with_capacity(tenants.len());
    for (index, tenant) in tenants.iter().enumerate() {
        let at = format!("{at}.managedByTenants[{index}]");
        let Some(tenant) = tenant.as_object() else {
            return Err(problem(format!(
                "{at} needs to be an object with the tenantId of a managing tenant."
            )));
        };
        if let Some(key) = tenant.keys().find(|key| key.as_str() != "tenantId") {
            return Err(problem(format!(
                "{at} has {key}. A managing tenant has only tenantId."
            )));
        }
        match tenant.get("tenantId") {
            Some(Value::String(id)) if id.parse::<Guid>().is_ok() => {
                normalized.push(serde_json::json!({ "tenantId": id.to_ascii_lowercase() }));
            }
            Some(other) => {
                return Err(problem(format!(
                    "{at}.tenantId is {other}, which isn't a GUID."
                )));
            }
            None => {
                return Err(problem(format!(
                    "{at} needs tenantId: the GUID of the managing tenant."
                )));
            }
        }
    }
    Ok(Some(Value::Array(normalized)))
}

fn tags(item: &Object, at: &str) -> Result<(), Problem> {
    match item.get("tags") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(tags)) => match tags.iter().find(|(_, value)| !value.is_string()) {
            Some((key, value)) => Err(Problem::at(
                format!("{at}.tags.{key}"),
                format_args!("is {value}. A tag's value is text."),
            )),
            None => Ok(()),
        },
        Some(_) => Err(problem(format!(
            "{at}.tags needs to be an object of text values, such as {{\"environment\": \"test\"}}."
        ))),
    }
}

/// The problem a message describes. The message starts with the path of the field it names, such
/// as `subscriptions[0].state`, and that path holds no key from the document, so it has no space.
fn problem(message: String) -> Problem {
    let path = message
        .split_once(' ')
        .map_or(message.as_str(), |(path, _)| path)
        .to_owned();
    Problem::new(path, message)
}
