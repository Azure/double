//! `Email_Send` and `Email_GetSendResult` of the pinned specification: a send delivers one copy of
//! the message to each recipient's inbox and records its operation, and a status read returns the
//! operation's result.
//!
//! The send is a long-running operation: it answers `202 Accepted` with an `Operation-Location`
//! header and an `EmailSendResult` whose status is `Running`, and each status read answers `200`
//! with the status `Succeeded`, because the mailbox has delivered every copy before the send
//! answers. A read that arrives while the send is still delivering answers `Running`. The released client polls `GET /emails/operations/{id}` with the `id` of the `202`
//! body until a terminal status, as `EmailSendOperation` in
//! [Azure.Communication.Email 1.1.0](https://github.com/Azure/azure-sdk-for-net/blob/3620d1a5ac0c80d1bd7061c65e7a54583ca53f22/sdk/communication/Azure.Communication.Email/src/EmailSendOperation.cs#L164-L185)
//! does.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use azure_double_ambient::Randomness;
use azure_double_guid::Guid;
use azure_double_mail::{Attachment, Draft, MailError, Mailbox};
use azure_double_provider::http::{HeaderMap, HeaderValue, StatusCode};
use azure_double_provider::resources::decode;
use azure_double_provider::serde_json::{Value, json};
use azure_double_provider::{Call, Response, response};
use azure_double_state::{Precondition, Store, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::HOST;
use crate::resources::Resource;
use crate::routes::EmailRoute;
use crate::wire::{API_VERSION, not_implemented};

/// The name the mailbox records as each message's source.
const SOURCE: &str = "communication-services";

/// The most recipients one message can have, across To, Cc and Bcc, from the
/// [size limits for email](https://learn.microsoft.com/en-us/azure/communication-services/concepts/service-limits#size-limits-for-email).
const RECIPIENT_LIMIT: usize = 50;

/// The most bytes one request can have, attachments included: the 10 MB of the same table.
const REQUEST_LIMIT: usize = 10 * 1024 * 1024;

/// One send: its operation ID, as the send gave it, and whether the mailbox has the message.
#[derive(Debug)]
struct Sent {
    id: String,
    delivered: Arc<AtomicBool>,
}

/// The email operations and the sends they accepted, by resource and operation ID.
pub(crate) struct Email {
    mailbox: Mailbox,
    sent: Store<Sent>,
    seed: u64,
    generated: AtomicU64,
}

impl Email {
    /// No sends yet, delivering to `mailbox`.
    pub(crate) fn new(mailbox: Mailbox) -> Self {
        Self {
            mailbox,
            sent: Store::new(),
            seed: Randomness::new().seed(),
            generated: AtomicU64::new(0),
        }
    }

    /// Answers an authorized request for `resource`.
    pub(crate) fn handle(
        &self,
        call: &Call<'_>,
        route: EmailRoute<'_>,
        resource: &Resource,
    ) -> Response {
        match route {
            EmailRoute::Send { .. } => self.send(call, resource),
            EmailRoute::Result { operationId, .. } => self.result(&decode(operationId), resource),
        }
    }

    fn send(&self, call: &Call<'_>, resource: &Resource) -> Response {
        let size = call.request.body().len();
        if size > REQUEST_LIMIT {
            return not_implemented(&format!(
                "The request has {size} bytes, over the 10 MB that Azure Communication Services accepts with attachments included, and no Microsoft source gives the error code that Azure's email service answers then. Send a smaller message."
            ));
        }
        let body: Value = match serde_json::from_slice(call.request.body()) {
            Ok(body @ Value::Object(_)) => body,
            _ => {
                return not_implemented(
                    "The request body isn't a JSON EmailMessage, and no Microsoft source gives the error code that Azure's email service answers then. Send a JSON EmailMessage.",
                );
            }
        };
        let draft = match draft(&body) {
            Ok(draft) => draft,
            Err(problem) => {
                return not_implemented(&format!(
                    "{problem} No Microsoft source gives the error code that Azure's email service answers then."
                ));
            }
        };
        if !resource.sends_from(&draft.from) {
            return not_implemented(&format!(
                "The resource '{}' has no sender address '{}', and no Microsoft source gives the error code that Azure's email service answers then. Send from one of: {}.",
                resource.name,
                draft.from,
                resource.senders.join(", ")
            ));
        }
        let id = match operation_id(call.request.headers()) {
            Ok(Some(given)) => given,
            Ok(None) => {
                Randomness::guid_at(self.seed, self.generated.fetch_add(1, Ordering::Relaxed))
                    .to_string()
            }
            Err(problem) => return not_implemented(&problem),
        };
        let Some((version, delivered)) = self.record(resource, &id) else {
            return not_implemented(&format!(
                "Another send already used the operation ID '{id}'. No Microsoft source documents what Azure answers to a repeated Operation-Id, so Azure Double delivers nothing again. Read its status with GET /emails/operations/{id}."
            ));
        };
        if let Err(refused) = self.mailbox.deliver(draft) {
            let _ = self
                .sent
                .delete(&key(resource, &id), Precondition::Matches(version));
            return match refused {
                MailError::InvalidAddress { .. } | MailError::NoRecipients => {
                    not_implemented(&format!(
                        "The mailbox refused the message: {refused} No Microsoft source gives the error code that Azure's email service answers then."
                    ))
                }
                other => not_implemented(&format!(
                    "The mailbox couldn't deliver the message: {other} No Microsoft source gives the error code that Azure's email service answers then."
                )),
            };
        }
        delivered.store(true, Ordering::Release);
        let mut accepted = response::json(
            StatusCode::ACCEPTED,
            &json!({"id": id, "status": "Running"}),
        );
        let origin = call.origins.get(HOST).unwrap_or_default();
        let location = format!(
            "{origin}{}/emails/operations/{id}?api-version={API_VERSION}",
            resource.name
        );
        if let Ok(value) = HeaderValue::from_str(&location) {
            accepted.headers_mut().insert("operation-location", value);
        }
        accepted
    }

    /// Records the send `id` before its delivery, and returns the record's version and the mark to
    /// set once the mailbox has the message, or `None` when a send already used the ID.
    fn record(&self, resource: &Resource, id: &str) -> Option<(Version, Arc<AtomicBool>)> {
        let delivered = Arc::new(AtomicBool::new(false));
        let record = Sent {
            id: id.to_owned(),
            delivered: Arc::clone(&delivered),
        };
        let put = self
            .sent
            .put(&key(resource, id), record, Precondition::Absent);
        put.ok().map(|version| (version, delivered))
    }

    fn result(&self, id: &str, resource: &Resource) -> Response {
        let Some(sent) = self.sent.get(&key(resource, id)) else {
            return not_implemented(&format!(
                "The resource '{}' has no send operation '{id}', and no Microsoft source gives the error code that Azure's email service answers then. Use the id of the EmailSendResult that the send returned.",
                resource.name
            ));
        };
        // A read can arrive between the record and the delivery, which can still fail.
        let status = if sent.value.delivered.load(Ordering::Acquire) {
            "Succeeded"
        } else {
            "Running"
        };
        response::json(
            StatusCode::OK,
            &json!({"id": sent.value.id, "status": status}),
        )
    }
}

/// The key of the send `id` on `resource`. An operation ID is a GUID, so its letter case doesn't
/// make it another one.
fn key(resource: &Resource, id: &str) -> String {
    format!("{}/{}", resource.name, id.to_ascii_lowercase())
}

/// The request's `Operation-Id`, which the specification declares as an optional UUID, or `None`
/// when the request has none.
fn operation_id(headers: &HeaderMap) -> Result<Option<String>, String> {
    let mut values = headers.get_all("operation-id").iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    match first.to_str() {
        Ok(id) if id.parse::<Guid>().is_ok() && values.next().is_none() => Ok(Some(id.to_owned())),
        _ => Err(
            "The Operation-Id header isn't one GUID, and no Microsoft source gives the error code that Azure's email service answers then. Send a GUID such as 00000000-0000-0000-0000-000000000000, or leave the header out."
                .to_owned(),
        ),
    }
}

/// The properties that the specification gives `EmailMessage` and the objects inside it.
const MESSAGE: &[&str] = &[
    "headers",
    "senderAddress",
    "content",
    "recipients",
    "attachments",
    "replyTo",
    "userEngagementTrackingDisabled",
];
const CONTENT: &[&str] = &["subject", "plainText", "html"];
const RECIPIENTS: &[&str] = &["to", "cc", "bcc"];
const ADDRESS: &[&str] = &["address", "displayName"];
const ATTACHMENT: &[&str] = &["name", "contentType", "contentInBase64", "contentId"];

/// Refuses `value`, which the message has at `place`, when it isn't an object or has a property
/// that isn't in `known`. A property with the value `null` counts as not set.
fn object(value: &Value, place: &str, known: &[&str]) -> Result<(), String> {
    let Some(properties) = value.as_object() else {
        return Err(format!("{place} must be an object."));
    };
    match properties
        .iter()
        .find(|(name, value)| !value.is_null() && !known.contains(&name.as_str()))
    {
        Some((name, _)) => Err(format!(
            "{place} has the property '{name}', which the {API_VERSION} specification doesn't define."
        )),
        None => Ok(()),
    }
}

/// The mailbox draft of an `EmailMessage` body, as `EmailMessage.Serialization.cs` in
/// [Azure.Communication.Email 1.1.0](https://github.com/Azure/azure-sdk-for-net/blob/3620d1a5ac0c80d1bd7061c65e7a54583ca53f22/sdk/communication/Azure.Communication.Email/src/Generated/Models/EmailMessage.Serialization.cs#L20-L57)
/// writes it: `senderAddress`, `content` with `subject`, `plainText` and `html`, `recipients`
/// with `to`, `cc` and `bcc`, `replyTo`, `headers`, and `attachments`. The mailbox keeps no
/// display name, no inline attachment's `contentId`, and no engagement tracking setting.
fn draft(body: &Value) -> Result<Draft, String> {
    object(body, "The message", MESSAGE)?;
    let Some(sender) = body["senderAddress"].as_str() else {
        return Err("The message needs senderAddress, a string.".to_owned());
    };
    let content = &body["content"];
    object(content, "content", CONTENT)?;
    let Some(subject) = content["subject"].as_str() else {
        return Err("The message needs content.subject, a string.".to_owned());
    };
    let text = optional_text(&content["plainText"], "content.plainText")?;
    let mut draft = Draft::new(SOURCE, sender, subject, text.unwrap_or_default());
    if let Some(html) = optional_text(&content["html"], "content.html")? {
        draft = draft.html(html);
    }
    if !matches!(
        body["userEngagementTrackingDisabled"],
        Value::Null | Value::Bool(_)
    ) {
        return Err("userEngagementTrackingDisabled must be true or false.".to_owned());
    }
    let recipients = &body["recipients"];
    object(recipients, "recipients", RECIPIENTS)?;
    if recipients["to"].is_null() {
        return Err(
            "The message needs recipients.to, an array, which can be empty when cc or bcc has an address."
                .to_owned(),
        );
    }
    draft.to = addresses(&recipients["to"], "recipients.to")?;
    draft.cc = addresses(&recipients["cc"], "recipients.cc")?;
    draft.bcc = addresses(&recipients["bcc"], "recipients.bcc")?;
    let count = draft.to.len() + draft.cc.len() + draft.bcc.len();
    if count > RECIPIENT_LIMIT {
        return Err(format!(
            "The message has {count} recipients, over the {RECIPIENT_LIMIT} that Azure Communication Services accepts."
        ));
    }
    draft.reply_to = addresses(&body["replyTo"], "replyTo")?;
    match &body["headers"] {
        Value::Null => {}
        Value::Object(headers) => {
            for (name, value) in headers {
                let Some(value) = value.as_str() else {
                    return Err(format!("The header '{name}' must have a string value."));
                };
                draft = draft.header(name.clone(), value);
            }
        }
        _ => return Err("The headers must be an object of strings.".to_owned()),
    }
    match &body["attachments"] {
        Value::Null => {}
        Value::Array(attachments) => {
            for attachment in attachments {
                draft = draft.attach(file(attachment)?);
            }
        }
        _ => return Err("The attachments must be an array.".to_owned()),
    }
    Ok(draft)
}

fn optional_text(value: &Value, field: &str) -> Result<Option<String>, String> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.clone())),
        _ => Err(format!("{field} must be a string.")),
    }
}

/// The `address` of each `EmailAddress` in the array `value`, which may be absent.
fn addresses(value: &Value, field: &str) -> Result<Vec<String>, String> {
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                object(item, &format!("Each entry of {field}"), ADDRESS)?;
                optional_text(&item["displayName"], &format!("{field} displayName"))?;
                item["address"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("Each entry of {field} needs address, a string."))
            })
            .collect(),
        _ => Err(format!("{field} must be an array.")),
    }
}

/// The mailbox attachment of an `EmailAttachment`: its `name`, `contentType`, and the bytes of
/// `contentInBase64`.
fn file(attachment: &Value) -> Result<Attachment, String> {
    object(attachment, "Each attachment", ATTACHMENT)?;
    optional_text(&attachment["contentId"], "An attachment's contentId")?;
    let (Some(name), Some(content_type), Some(content)) = (
        attachment["name"].as_str(),
        attachment["contentType"].as_str(),
        attachment["contentInBase64"].as_str(),
    ) else {
        return Err(
            "Each attachment needs name, contentType and contentInBase64, all strings.".to_owned(),
        );
    };
    let bytes = STANDARD.decode(content).map_err(|_malformed| {
        format!("The attachment '{name}' has contentInBase64 that isn't Base64.")
    })?;
    Ok(Attachment::new(name, content_type, bytes))
}

#[cfg(test)]
mod tests {
    use azure_double_ambient::ServiceClock;

    use super::*;

    #[test]
    fn a_status_read_answers_running_until_the_mailbox_has_the_message() {
        let email = Email::new(Mailbox::with_clock(ServiceClock::new()));
        let resource = Resource {
            name: "contoso-email".to_owned(),
            senders: Vec::new(),
            keys: [Vec::new(), Vec::new()],
            grants: Vec::new(),
        };
        let id = "5e6f7a8b-0000-4000-8000-000000000001";
        let status = || {
            let answer = email.result(id, &resource);
            assert_eq!(answer.status(), StatusCode::OK);
            serde_json::from_slice::<Value>(answer.body()).expect("JSON")["status"].clone()
        };
        let (_, delivered) = email.record(&resource, id).expect("an unused ID");
        assert_eq!(status(), "Running");
        assert!(
            email.record(&resource, id).is_none(),
            "a send that is still delivering holds its ID"
        );
        delivered.store(true, Ordering::Release);
        assert_eq!(status(), "Succeeded");
    }
}
