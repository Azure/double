//! The secret properties that `SetSecret` and `UpdateSecret` read from a request body.

use std::collections::BTreeMap;

use serde_json::Value;

/// A request's secret properties. `None` is a property the request leaves out.
pub(crate) struct Properties {
    pub(crate) content_type: Option<String>,
    pub(crate) enabled: Option<bool>,
    pub(crate) not_before: Option<i64>,
    pub(crate) expires: Option<i64>,
    pub(crate) tags: Option<BTreeMap<String, String>>,
}

/// Reads the properties of `body`, or says why it can't: a property of a type the pinned
/// contract doesn't give it is refused, so that no request succeeds with part of it ignored.
/// A `null` property counts as left out, except that `null` tags are no tags.
pub(crate) fn read(body: &Value) -> Result<Properties, String> {
    let body = body
        .as_object()
        .ok_or("The request body must be a JSON object.")?;
    let attributes = typed(
        body.get("attributes"),
        "attributes",
        "an object",
        Value::as_object,
    )?;
    let attribute = |name| attributes.and_then(|attributes| attributes.get(name));
    Ok(Properties {
        content_type: typed(
            body.get("contentType"),
            "contentType",
            "a string",
            Value::as_str,
        )?
        .map(str::to_owned),
        enabled: typed(
            attribute("enabled"),
            "attributes.enabled",
            "a boolean",
            Value::as_bool,
        )?,
        not_before: typed(
            attribute("nbf"),
            "attributes.nbf",
            "an integer",
            Value::as_i64,
        )?,
        expires: typed(
            attribute("exp"),
            "attributes.exp",
            "an integer",
            Value::as_i64,
        )?,
        tags: match body.get("tags") {
            Some(Value::Null) => Some(BTreeMap::new()),
            tags => typed(tags, "tags", "an object with string values", strings)?,
        },
    })
}

fn typed<'a, T>(
    value: Option<&'a Value>,
    property: &str,
    expected: &str,
    convert: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => convert(value).map(Some).ok_or_else(|| {
            format!("Property {property} has invalid value. Azure Double requires {expected}.")
        }),
    }
}

fn strings(value: &Value) -> Option<BTreeMap<String, String>> {
    value
        .as_object()?
        .iter()
        .map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
        .collect()
}
