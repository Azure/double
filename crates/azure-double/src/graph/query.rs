//! The selected equality filters and collection options in the supported Graph scenarios.

use azure_double_provider::Request;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Map, Value};

#[derive(Clone, Copy)]
pub(super) enum Scope {
    /// A collection read whose `$filter` may name these fields.
    Collection(&'static [&'static str]),
    Single,
    None,
}

/// The fields that user, group and membership collections filter on.
pub(super) const DIRECTORY_FIELDS: &[&str] = &[
    "displayName",
    "mailNickname",
    "mail",
    "userPrincipalName",
    "onPremisesUserPrincipalName",
];

/// The service principal fields that clients filter on: the `appId` alternate key, and
/// `servicePrincipalNames`, a collection that a filter reads through `any`
/// (<https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal?view=graph-rest-1.0#properties>).
pub(super) const SERVICE_PRINCIPAL_FIELDS: &[&str] = &["appId", ANY_NAME];

const ANY_NAME: &str = "servicePrincipalNames";

pub(super) struct Query {
    pub select: Option<Vec<String>>,
    pub top: Option<usize>,
    pub offset: usize,
    pub count: bool,
    filter: Vec<(String, String)>,
    raw: Vec<String>,
}

impl Query {
    pub fn parse(request: &Request, scope: Scope) -> Result<Self, &'static str> {
        let fields = match scope {
            Scope::Collection(fields) => fields,
            Scope::Single | Scope::None => &[],
        };
        let mut query = Self {
            select: None,
            top: None,
            offset: 0,
            count: false,
            filter: Vec::new(),
            raw: Vec::new(),
        };
        for part in request
            .uri()
            .query()
            .unwrap_or_default()
            .split('&')
            .filter(|p| !p.is_empty())
        {
            let (name, value) = part
                .split_once('=')
                .ok_or("Query parameters require values.")?;
            let name = decode(name)?;
            match scope {
                Scope::None => return Err("This Graph operation does not model query options."),
                Scope::Single if name != "$select" => {
                    return Err("Single-resource reads only model the $select query option.");
                }
                Scope::Single | Scope::Collection(_) => {}
            }
            // Translate raw filter spaces before decoding so %2B stays a literal plus.
            let value = if name == "$filter" && value.contains('+') {
                decode(&value.replace('+', " "))?
            } else {
                decode(value)?
            };
            match name.as_str() {
                "$select" => query.select = Some(value.split(',').map(str::to_owned).collect()),
                "$top" => {
                    let top = value
                        .parse()
                        .map_err(|_error| "The $top value must be positive.")?;
                    if top == 0 {
                        return Err("The $top value must be positive.");
                    }
                    query.top = Some(top);
                }
                "$count" if value == "true" || value == "false" => query.count = value == "true",
                "$filter" => query.filter = filter_terms(&value, fields)?,
                "$skiptoken" => {
                    let bytes = URL_SAFE_NO_PAD
                        .decode(value)
                        .map_err(|_error| "Invalid continuation token.")?;
                    query.offset = std::str::from_utf8(&bytes)
                        .map_err(|_error| "Invalid continuation token.")?
                        .parse()
                        .map_err(|_error| "Invalid continuation token.")?;
                }
                _ => return Err("This query option is not modeled."),
            }
            if name != "$skiptoken" {
                query.raw.push(part.to_owned());
            }
        }
        Ok(query)
    }

    pub fn matches(&self, resource: &Map<String, Value>) -> bool {
        self.filter.is_empty()
            || self
                .filter
                .iter()
                .any(|(name, expected)| match resource.get(name) {
                    Some(Value::Array(values)) if name == ANY_NAME => {
                        values.iter().any(|value| value.as_str() == Some(expected))
                    }
                    value => value
                        .and_then(Value::as_str)
                        .is_some_and(|value| value == expected),
                })
    }

    pub fn continuation(&self, cursor: &str) -> String {
        let mut parameters = self.raw.clone();
        parameters.push(format!("$skiptoken={cursor}"));
        parameters.join("&")
    }
}

/// Reads `field eq 'literal'` terms joined by ` or `. A term on the `servicePrincipalNames`
/// collection is written `servicePrincipalNames/any(c:c eq 'literal')`, with any lambda variable.
fn filter_terms(mut text: &str, fields: &[&str]) -> Result<Vec<(String, String)>, &'static str> {
    let mut terms = Vec::new();
    loop {
        let (field, rest) = text
            .split_once(" eq ")
            .ok_or("Only equality filters joined by or are modeled.")?;
        let (field, lambda) = match field.split_once("/any(") {
            Some((field, lambda)) => (field, Some(lambda)),
            None => (field, None),
        };
        if !fields.contains(&field) || lambda.is_some() != (field == ANY_NAME) {
            return Err("This filter field is not modeled.");
        }
        if let Some(lambda) = lambda {
            let (variable, body) = lambda
                .split_once(':')
                .ok_or("Only equality filters joined by or are modeled.")?;
            if variable.is_empty() || variable != body {
                return Err("Only equality filters joined by or are modeled.");
            }
        }
        let mut rest = rest
            .strip_prefix('\'')
            .ok_or("Filter literals must be quoted.")?;
        let mut value = String::new();
        loop {
            let end = rest.find('\'').ok_or("Unterminated filter literal.")?;
            value.push_str(&rest[..end]);
            rest = &rest[end + 1..];
            if let Some(escaped) = rest.strip_prefix('\'') {
                value.push('\'');
                rest = escaped;
            } else {
                break;
            }
        }
        if lambda.is_some() {
            rest = rest
                .strip_prefix(')')
                .ok_or("Only equality filters joined by or are modeled.")?;
        }
        terms.push((field.to_owned(), value));
        if rest.is_empty() {
            return Ok(terms);
        }
        text = rest
            .strip_prefix(" or ")
            .ok_or("Only equality filters joined by or are modeled.")?;
    }
}

pub(super) fn decode(value: &str) -> Result<String, &'static str> {
    let mut output = Vec::with_capacity(value.len());
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = bytes
                .next()
                .and_then(hex)
                .ok_or("Invalid percent encoding.")?;
            let low = bytes
                .next()
                .and_then(hex)
                .ok_or("Invalid percent encoding.")?;
            output.push(high * 16 + low);
        } else {
            output.push(byte);
        }
    }
    String::from_utf8(output).map_err(|_error| "Query text must be UTF-8.")
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
