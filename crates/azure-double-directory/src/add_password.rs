//! Adds a client secret to an application, as Microsoft Graph's
//! [application: addPassword](https://learn.microsoft.com/en-us/graph/api/application-addpassword?view=graph-rest-1.0)
//! does. The directory generates the secret, returns it once, and keeps it only to check a
//! client's `client_secret`: no document or resource holds it.

use std::cell::Cell;
use std::time::SystemTime;

use azure_double_provider::{ManagementError, secret};
use serde_json::{Map, Value};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::tenant::ClientSecret;
use crate::{Collection, Directory, missing_resource, resource_id};

impl Directory {
    /// Adds a secret to the application with object id `id`, from the request's
    /// `passwordCredential`, and returns the Graph passwordCredential with its `secretText`.
    pub(crate) fn add_password(
        &self,
        tenant: &str,
        id: &str,
        request: &Map<String, Value>,
        now: SystemTime,
    ) -> Result<Map<String, Value>, ManagementError> {
        let id = resource_id(Collection::Applications, id)?;
        let mut credential = dated(request, now)?;
        let secret_text = secret::opaque().map_err(|error| {
            ManagementError::new(
                azure_double_provider::http::StatusCode::INTERNAL_SERVER_ERROR,
                "InternalServerError",
                error,
            )
        })?;
        // The keyId the credential takes, until a write attempt finds the application already has it.
        let candidate = Cell::new(self.key_ids.next_guid());
        // Graph's passwordCredential hint is the first three characters of the secret.
        let hint: String = secret_text.chars().take(3).collect();
        credential.insert("hint".to_owned(), Value::from(hint));

        let text = |name: &str| {
            credential
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let kept = ClientSecret {
            secret: secret_text.clone(),
            start: text("startDateTime"),
            end: text("endDateTime"),
            generated: None,
        };
        self.change_amended(
            tenant,
            |current| {
                if current.resource(Collection::Applications, &id).is_none() {
                    return Err(missing_resource(
                        current.id(),
                        Collection::Applications,
                        &id,
                    ));
                }
                let mut document = current.document();
                if let Some(application) = document
                    .get_mut(Collection::Applications.name())
                    .and_then(Value::as_array_mut)
                    .and_then(|items| items.iter_mut().find(|item| item["id"] == id.as_str()))
                {
                    let held = &mut application["passwordCredentials"];
                    let mut credentials = held.as_array().cloned().unwrap_or_default();
                    // A document from an earlier run with this seed can hold the same keyId.
                    while credentials
                        .iter()
                        .any(|held| held["keyId"] == candidate.get().to_string())
                    {
                        candidate.set(self.key_ids.next_guid());
                    }
                    let mut added = credential.clone();
                    added.insert("keyId".to_owned(), Value::from(candidate.get().to_string()));
                    credentials.push(Value::Object(added));
                    *held = Value::Array(credentials);
                }
                Ok(document)
            },
            |next| {
                let app_id = next
                    .resource(Collection::Applications, &id)
                    .and_then(|application| application.graph().get("appId"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                if let Some(app_id) = app_id {
                    next.client_secrets
                        .entry(app_id)
                        .or_default()
                        .push(ClientSecret {
                            generated: Some(candidate.get().to_string()),
                            ..kept.clone()
                        });
                }
            },
        )?;

        credential.insert("keyId".to_owned(), Value::from(candidate.get().to_string()));
        for absent in ["customKeyIdentifier", "displayName"] {
            credential.entry(absent).or_insert(Value::Null);
        }
        credential.insert("secretText".to_owned(), Value::from(secret_text));
        Ok(credential)
    }
}

/// The request's `displayName`, with its `startDateTime` and `endDateTime` in UTC to the second.
/// As in Graph, a secret starts now and ends two years after it starts unless the request says
/// otherwise.
fn dated(
    request: &Map<String, Value>,
    now: SystemTime,
) -> Result<Map<String, Value>, ManagementError> {
    let invalid = |message: String| ManagementError::invalid_input(message);
    let mut credential = Map::new();
    let mut start = None;
    let mut end = None;
    for (name, value) in request {
        if !matches!(
            name.as_str(),
            "displayName" | "startDateTime" | "endDateTime"
        ) {
            return Err(invalid(format!(
                "passwordCredential.{name} isn't a property the request takes. Give only displayName, startDateTime, and endDateTime."
            )));
        }
        if value.is_null() {
            continue;
        }
        let Value::String(text) = value else {
            return Err(invalid(format!(
                "passwordCredential.{name} needs to be text."
            )));
        };
        if name == "displayName" {
            credential.insert(name.clone(), value.clone());
            continue;
        }
        let time = OffsetDateTime::parse(text, &Rfc3339)
            .ok()
            .and_then(|time| time.checked_to_offset(UtcOffset::UTC))
            .ok_or_else(|| {
                invalid(format!(
                    "passwordCredential.{name} is '{text}', which isn't an RFC 3339 time such as 2030-01-31T00:00:00Z."
                ))
            })?;
        if name == "startDateTime" {
            start = Some(time);
        } else {
            end = Some(time);
        }
    }
    let start = start.unwrap_or_else(|| OffsetDateTime::from(now));
    let end = match end {
        Some(end) => end,
        None => two_years_after(start).ok_or_else(|| {
            invalid(
                "passwordCredential.startDateTime is too late to end two years after it."
                    .to_owned(),
            )
        })?,
    };
    for (name, time) in [("startDateTime", start), ("endDateTime", end)] {
        // The authority compares these times as text, so they have one form.
        let text = time
            .replace_nanosecond(0)
            .ok()
            .and_then(|time| time.format(&Rfc3339).ok())
            .ok_or_else(|| invalid(format!("passwordCredential.{name} is out of range.")))?;
        credential.insert(name.to_owned(), Value::from(text));
    }
    Ok(credential)
}

/// The same day two years later, or February 28 for February 29.
fn two_years_after(time: OffsetDateTime) -> Option<OffsetDateTime> {
    let year = time.year().checked_add(2)?;
    time.replace_year(year)
        .or_else(|_| time.replace_day(28)?.replace_year(year))
        .ok()
}
