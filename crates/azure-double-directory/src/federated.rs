//! Checks an application's `federatedIdentityCredentials`, in the Microsoft Graph v1.0
//! federatedIdentityCredential shape, by the rules Microsoft Learn publishes:
//! <https://learn.microsoft.com/en-us/graph/api/resources/federatedidentitycredential?view=graph-rest-1.0>
//! gives the properties and their limits, and
//! <https://learn.microsoft.com/en-us/entra/workload-id/workload-identity-federation-considerations>
//! gives the name's characters and the limit of 20 per application.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::build::{GUID_FORM, is_guid};

type Object = Map<String, Value>;

/// The property that holds the credentials on an application.
pub(crate) const PROPERTY: &str = "federatedIdentityCredentials";
const MOST: usize = 20;
const NAME: std::ops::RangeInclusive<usize> = 3..=120;
const TEXT: usize = 600;

/// Checks each credential in `document`'s `federatedIdentityCredentials`, and writes each `id` in
/// lowercase.
pub(crate) fn check(document: &mut Object, at: &str) -> Result<(), String> {
    let credentials = match document.get_mut(PROPERTY) {
        None | Some(Value::Null) => return Ok(()),
        Some(Value::Array(credentials)) => credentials,
        Some(_) => {
            return Err(format!(
                "{at}.{PROPERTY} needs to be an array of Graph federatedIdentityCredential objects."
            ));
        }
    };
    if credentials.len() > MOST {
        return Err(format!(
            "{at}.{PROPERTY} has {} credentials. An application has at most {MOST}.",
            credentials.len()
        ));
    }
    let mut ids = BTreeMap::new();
    let mut names = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    for (index, credential) in credentials.iter_mut().enumerate() {
        let at = format!("{at}.{PROPERTY}[{index}]");
        let Value::Object(credential) = credential else {
            return Err(format!(
                "{at} needs to be a Graph federatedIdentityCredential object, such as {{\"id\": \"...\", \"name\": \"deploy\", \"issuer\": \"https://...\", \"subject\": \"...\", \"audiences\": [\"api://AzureADTokenExchange\"]}}."
            ));
        };
        let id = id(credential, &at)?;
        unique(&mut ids, id.clone(), &at, &format!("{at}.id is {id}"))?;
        credential.insert("id".to_owned(), Value::String(id));

        let name = name(credential, &at)?;
        unique(
            &mut names,
            name.clone(),
            &at,
            &format!("{at}.name is {name:?}"),
        )?;

        let issuer = required(
            credential,
            &at,
            "issuer",
            "the issuer of the external tokens",
        )?;
        let subject = required(
            credential,
            &at,
            "subject",
            "the subject of the external tokens",
        )?;
        if let Some(other) = pairs.insert((issuer, subject), at.clone()) {
            return Err(format!(
                "{at} has the issuer and subject of {other}. Each issuer and subject pair is unique within the application."
            ));
        }
        audiences(credential, &at)?;
        // A description is optional, so it may be empty; Learn limits only its length.
        match credential.get("description") {
            None | Some(Value::Null) => {}
            Some(Value::String(description)) if description.is_empty() => {}
            Some(description) => {
                text(description, &format!("{at}.description"))?;
            }
        }
    }
    Ok(())
}

/// Records `key` for the credential at `at`, or says which credential already has it.
fn unique(
    seen: &mut BTreeMap<String, String>,
    key: String,
    at: &str,
    what: &str,
) -> Result<(), String> {
    match seen.insert(key, at.to_owned()) {
        Some(other) => Err(format!("{what}, which {other} already has.")),
        None => Ok(()),
    }
}

fn id(credential: &Object, at: &str) -> Result<String, String> {
    match credential.get("id") {
        Some(Value::String(id)) if is_guid(id) => Ok(id.to_ascii_lowercase()),
        Some(other) => Err(format!(
            "{at}.id is {other}, which isn't a GUID. {GUID_FORM}"
        )),
        None => Err(format!(
            "{at} needs id: a GUID that names the credential. Graph chooses one when it adds a credential; a tenant document gives it, so the same document always makes the same directory. {GUID_FORM}"
        )),
    }
}

/// A name has 3 to 120 characters, starts with a letter or a digit, and holds only letters,
/// digits, hyphens, and underscores.
fn name(credential: &Object, at: &str) -> Result<String, String> {
    let name = match credential.get("name") {
        Some(Value::String(name)) => name,
        Some(_) => return Err(format!("{at}.name needs to be text.")),
        None => {
            return Err(format!(
                "{at} needs name: a URL-friendly name for the credential, unique within the application."
            ));
        }
    };
    let count = name.chars().count();
    if count < *NAME.start() {
        return Err(format!(
            "{at}.name is {name:?}, which has {count} characters. A name has {} to {}.",
            NAME.start(),
            NAME.end()
        ));
    }
    if count > *NAME.end() {
        return Err(format!(
            "{at}.name has {count} characters. A name has {} to {}.",
            NAME.start(),
            NAME.end()
        ));
    }
    let friendly = name
        .chars()
        .enumerate()
        .all(|(index, c)| c.is_ascii_alphanumeric() || (index > 0 && (c == '-' || c == '_')));
    if !friendly {
        return Err(format!(
            "{at}.name is {name:?}, which isn't URL friendly. A name starts with a letter or a digit, and holds only letters, digits, hyphens (-), and underscores (_)."
        ));
    }
    Ok(name.clone())
}

/// Returns a required, non-empty text property of at most 600 characters.
fn required(credential: &Object, at: &str, property: &str, what: &str) -> Result<String, String> {
    match credential.get(property) {
        None | Some(Value::Null) => Err(format!("{at} needs {property}: {what}.")),
        Some(value) => text(value, &format!("{at}.{property}")),
    }
}

fn text(value: &Value, at: &str) -> Result<String, String> {
    let Value::String(text) = value else {
        return Err(format!("{at} needs to be text."));
    };
    if text.is_empty() {
        return Err(format!("{at} is empty."));
    }
    let count = text.chars().count();
    if count > TEXT {
        return Err(format!(
            "{at} has {count} characters. It has at most {TEXT}."
        ));
    }
    Ok(text.clone())
}

/// `audiences` holds exactly one audience.
fn audiences(credential: &Object, at: &str) -> Result<(), String> {
    let example = "such as [\"api://AzureADTokenExchange\"]";
    match credential.get("audiences") {
        None | Some(Value::Null) => Err(format!(
            "{at} needs audiences: one audience the external tokens name, {example}."
        )),
        Some(Value::Array(audiences)) if audiences.len() == 1 => {
            text(&audiences[0], &format!("{at}.audiences[0]")).map(drop)
        }
        Some(Value::Array(audiences)) => Err(format!(
            "{at}.audiences has {} values. It needs exactly one, {example}.",
            audiences.len()
        )),
        Some(_) => Err(format!(
            "{at}.audiences needs to be an array with one audience, {example}."
        )),
    }
}
