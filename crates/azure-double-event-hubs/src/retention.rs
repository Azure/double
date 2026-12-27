//! How long an event hub keeps its events, which a request gives in hours or in days and Resource
//! Manager returns in both. Azure Double stores the value and removes no event when it passes.

use azure_double_provider::Response;
use azure_double_provider::http::StatusCode;
use azure_double_provider::namespaces::not_implemented;
use azure_double_provider::response::error;
use serde_json::{Value, json};

use crate::namespaces::BAD_REQUEST;

const DAY: u64 = 24;
/// The hours of an event hub whose request names no retention, which are also the most that the
/// Standard tier allows.
const DEFAULT_HOURS: u64 = 7 * DAY;
/// The most hours that the Basic tier allows.
const BASIC_HOURS: u64 = DAY;
/// The one cleanup policy that Azure Double serves.
const DELETE: &str = "Delete";

/// The hours that the event hub `properties` ask for, in a namespace with the SKU `sku`. The hours
/// in `retentionDescription` win over `messageRetentionInDays`.
pub(crate) fn read(properties: &Value, sku: &str) -> Result<u64, Response> {
    let days = match &properties["messageRetentionInDays"] {
        Value::Null => None,
        days => Some(
            days.as_u64()
                .ok_or_else(|| unserved(&format!("messageRetentionInDays set to {days}")))?,
        ),
    };
    let hours = match (described(&properties["retentionDescription"])?, days) {
        (Described::Absent, None) => DEFAULT_HOURS,
        (Described::Absent, Some(days)) => days.saturating_mul(DAY),
        (Described::Hours(hours), _) => hours,
        (Described::Policy, None) => DAY,
        (Described::Policy, Some(_)) => {
            return Err(unserved(
                "messageRetentionInDays and a retentionDescription without retentionTimeInHours",
            ));
        }
    };
    let most = if sku == "Basic" {
        BASIC_HOURS
    } else {
        DEFAULT_HOURS
    };
    if (1..=most).contains(&hours) {
        Ok(hours)
    } else {
        Err(error(
            StatusCode::BAD_REQUEST,
            BAD_REQUEST,
            &format!(
                "The {sku} tier keeps events from 1 to {most} hours, and this event hub would keep them for {hours}."
            ),
        ))
    }
}

/// What a `retentionDescription` names.
enum Described {
    Absent,
    /// The cleanup policy alone.
    Policy,
    Hours(u64),
}

fn described(description: &Value) -> Result<Described, Response> {
    if description.is_null() {
        return Ok(Described::Absent);
    }
    let Some(fields) = description.as_object() else {
        return Err(unserved(&format!(
            "retentionDescription set to {description}"
        )));
    };
    let known = ["cleanupPolicy", "retentionTimeInHours"];
    if let Some((name, value)) = fields
        .iter()
        .find(|(name, value)| !known.contains(&name.as_str()) && !value.is_null())
    {
        return Err(unserved(&format!(
            "retentionDescription.{name} set to {value}"
        )));
    }
    match &description["cleanupPolicy"] {
        Value::Null => {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "RequestJsonDeserializationFailure",
                "The property 'cleanupPolicy' of properties.retentionDescription is required.",
            ));
        }
        policy if policy == DELETE => {}
        policy => {
            return Err(unserved(&format!(
                "retentionDescription.cleanupPolicy set to {policy}"
            )));
        }
    }
    match &description["retentionTimeInHours"] {
        Value::Null => Ok(Described::Policy),
        hours => hours.as_u64().map(Described::Hours).ok_or_else(|| {
            unserved(&format!(
                "retentionDescription.retentionTimeInHours set to {hours}"
            ))
        }),
    }
}

/// Adds the retention of `hours` to the `properties` of an event hub that Resource Manager returns.
/// The days are the hours rounded up.
pub(crate) fn write(properties: &mut Value, hours: u64) {
    properties["messageRetentionInDays"] = json!(hours.div_ceil(DAY));
    properties["retentionDescription"] = json!({
        "cleanupPolicy": DELETE,
        "retentionTimeInHours": hours,
    });
}

fn unserved(what: &str) -> Response {
    not_implemented(&format!(
        "Azure Double doesn't implement EventHubs_CreateOrUpdate with {what}."
    ))
}
