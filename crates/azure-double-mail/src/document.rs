//! The mail document: a JSON file that fills a mailbox, and the same shape read back from one.
//!
//! A document has one key, `inboxes`, an array with one object for each address:
//!
//! ```json
//! { "inboxes": [{
//!     "address": "alex@contoso.example",
//!     "messages": [{ "from": "azure-noreply@contoso.example", "subject": "Hi", "text": "Hello." }]
//! }] }
//! ```
//!
//! Each message has `from`, `subject`, and `text`, and may have `id`, `to`, `cc`, `bcc`,
//! `replyTo`, `html`, `headers`, `attachments`, `receivedAt`, `read`, `source`, and `related`. A
//! header is an object with `name` and `value`, and an attachment is an object with `name`,
//! `contentType`, and `content`, the file's bytes in Base64. A field the document doesn't list
//! is refused, at every level, with the path of the field to fix.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::mailbox::Inbox;
use crate::message::{HIGHEST_ID, LAST_RECEIVED, can_hold};
use crate::{Attachment, MailError, Mailbox, Message, address};

/// What is wrong with a mail document: the field to fix and how to fix it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where the field is, such as `inboxes[0].messages[1].receivedAt`, or the document key, such
    /// as `extra`.
    pub path: String,
    /// What is wrong and how to fix it. It names the path.
    pub message: String,
}

impl Problem {
    /// The problem with the field at `path`, whose message is the path followed by `rest`, such as
    /// `inboxes[0].address` and `is "alex", which isn't an email address.`
    fn at(path: impl Into<String>, rest: impl fmt::Display) -> Self {
        let path = path.into();
        let message = format!("{path} {rest}");
        Self { path, message }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// What an import stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Imported {
    /// How many inboxes the document held.
    pub inboxes: usize,
    /// How many messages the document held.
    pub messages: usize,
}

impl Mailbox {
    /// Stores the inboxes of a mail document, replacing the inbox of each address it lists and
    /// leaving every other inbox as it is. Each inbox's next id is one more than the highest id
    /// in the document, or the replaced inbox's next id when that is higher, so a later delivery
    /// to the inbox never gets an id that this mailbox gave it before. The document names the id
    /// of each message, so an import can give an id to a different message than the one that had
    /// it.
    ///
    /// A message without a `receivedAt` is stamped with the service clock's time when the import
    /// starts. The document is checked in full before any inbox changes, so a refused import
    /// changes nothing. An accepted import then replaces the listed inboxes one at a time, each
    /// against the version of the inbox it read, and is not one transaction: a reader can see some
    /// of the inboxes replaced and the others not yet, and a delivery that publishes to a listed
    /// inbox before the import replaces it is replaced with the inbox. An inbox's next id never
    /// moves back, whichever write publishes first.
    ///
    /// # Errors
    ///
    /// Returns the first [`Problem`] in the document. The mailbox is then unchanged.
    pub fn import(&self, document: &Map<String, Value>) -> Result<Imported, Problem> {
        let inboxes = parse(document, self.now())?;
        let imported = Imported {
            inboxes: inboxes.len(),
            messages: inboxes.iter().map(|(_, inbox)| inbox.messages.len()).sum(),
        };
        for (key, inbox) in inboxes {
            self.replace(&key, inbox);
        }
        Ok(imported)
    }

    /// Returns every inbox as a mail document, which [`Mailbox::import`] reads back unchanged.
    #[must_use]
    pub fn document(&self) -> Map<String, Value> {
        let inboxes: Vec<Value> = self
            .snapshot()
            .iter()
            .map(|(address, entry)| {
                let messages: Vec<Value> = entry
                    .value
                    .messages
                    .iter()
                    .map(|message| Value::Object(message_document(message)))
                    .collect();
                json!({ "address": address, "messages": messages })
            })
            .collect();
        let mut document = Map::new();
        document.insert("inboxes".to_owned(), Value::Array(inboxes));
        document
    }
}

/// What a list shows of one message: who sent it to whom, its subject, and its state, with
/// `related` only when it has one.
pub(crate) fn message_summary(message: &Message) -> Map<String, Value> {
    let mut fields = Map::new();
    fields.insert("id".to_owned(), json!(message.id));
    fields.insert("from".to_owned(), json!(message.from));
    fields.insert("to".to_owned(), json!(message.to));
    fields.insert("subject".to_owned(), json!(message.subject));
    fields.insert(
        "receivedAt".to_owned(),
        json!(timestamp(message.received_at)),
    );
    fields.insert("read".to_owned(), json!(message.read));
    fields.insert("source".to_owned(), json!(message.source));
    if let Some(related) = &message.related {
        fields.insert("related".to_owned(), json!(related));
    }
    fields
}

/// One message as a mail document holds it, with `bcc`, `replyTo`, `html`, `headers`,
/// `attachments`, and `related` only when it has them.
pub(crate) fn message_document(message: &Message) -> Map<String, Value> {
    let mut fields = message_summary(message);
    fields.insert("cc".to_owned(), json!(message.cc));
    if !message.bcc.is_empty() {
        fields.insert("bcc".to_owned(), json!(message.bcc));
    }
    if !message.reply_to.is_empty() {
        fields.insert("replyTo".to_owned(), json!(message.reply_to));
    }
    fields.insert("text".to_owned(), json!(message.text));
    if let Some(html) = &message.html {
        fields.insert("html".to_owned(), json!(html));
    }
    if !message.headers.is_empty() {
        let headers: Vec<Value> = message
            .headers
            .iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect();
        fields.insert("headers".to_owned(), Value::Array(headers));
    }
    if !message.attachments.is_empty() {
        let attachments: Vec<Value> = message
            .attachments
            .iter()
            .map(|attachment| {
                json!({
                    "name": attachment.name,
                    "contentType": attachment.content_type,
                    "content": STANDARD.encode(&attachment.content),
                })
            })
            .collect();
        fields.insert("attachments".to_owned(), Value::Array(attachments));
    }
    fields
}

/// An instant as an RFC 3339 timestamp in UTC, such as `2025-03-01T09:00:00Z`, with its fraction
/// of a second when it has one, such as `2025-03-01T09:00:00.5Z`.
///
/// # Panics
///
/// Panics if the instant is outside the range a message can hold. A delivery and an import refuse
/// every such instant, so a stored message never has one.
pub(crate) fn timestamp(instant: SystemTime) -> String {
    let elapsed = instant
        .duration_since(UNIX_EPOCH)
        .ok()
        .filter(|elapsed| *elapsed <= LAST_RECEIVED)
        .and_then(|elapsed| i128::try_from(elapsed.as_nanos()).ok())
        .and_then(|nanos| OffsetDateTime::from_unix_timestamp_nanos(nanos).ok())
        .and_then(|moment| moment.format(&Rfc3339).ok());
    elapsed.expect("a stored message's received time is in the range a message can hold")
}

/// The inboxes of `document`, each under its key, or the first problem in it. `now` stamps the
/// messages that have no `receivedAt`.
fn parse(document: &Map<String, Value>, now: SystemTime) -> Result<Vec<(String, Inbox)>, Problem> {
    if let Some(key) = document.keys().find(|key| *key != "inboxes") {
        return Err(Problem {
            path: key.clone(),
            message: format!(
                "The document has '{key}', which isn't a key Azure Double imports. A mail document has inboxes."
            ),
        });
    }
    let list = match document.get("inboxes") {
        Some(Value::Array(list)) => list,
        Some(other) => {
            return Err(Problem::at(
                "inboxes",
                format!(
                    "is {}, which isn't an array. Write the inboxes as an array with one object for each address.",
                    shown(other)
                ),
            ));
        }
        None => {
            return Err(Problem::at(
                "inboxes",
                "is missing. Add an inboxes array, even an empty one.",
            ));
        }
    };
    let mut inboxes: Vec<(String, Inbox)> = Vec::new();
    for (index, value) in list.iter().enumerate() {
        let fields = Fields::of(value, format!("inboxes[{index}]"), &INBOX)?;
        let path = fields.at("address");
        let text = fields.required_text("address", "Give the inbox's email address.")?;
        let key = checked(&path, "address", text)?;
        if let Some(first) = inboxes.iter().position(|(earlier, _)| *earlier == key) {
            return Err(Problem::at(
                path,
                format!(
                    "is {text:?}, which is also the address of inboxes[{first}], because an address is the same in any case. Put the address's messages in one inbox."
                ),
            ));
        }
        inboxes.push((key, inbox(&fields, text.trim(), now)?));
    }
    Ok(inboxes)
}

/// The inbox that `fields`, an inbox object, describes.
fn inbox(fields: &Fields<'_>, owner: &str, now: SystemTime) -> Result<Inbox, Problem> {
    let path = fields.at("messages");
    let messages = match fields.map.get("messages") {
        None => &[][..],
        Some(Value::Array(messages)) => messages,
        Some(other) => {
            return Err(Problem::at(
                path,
                format!(
                    "is {}, which isn't an array. Write the messages as an array with one object for each message.",
                    shown(other)
                ),
            ));
        }
    };
    let mut inbox = Inbox::new();
    for (index, value) in messages.iter().enumerate() {
        let message = message(value, format!("{path}[{index}]"), owner, inbox.next_id, now)?;
        inbox.next_id = message.id + 1;
        inbox.messages.push(Arc::new(message));
    }
    Ok(inbox)
}

/// The message that `value` describes, in the inbox of `owner`, whose id must be at least `next`.
fn message(
    value: &Value,
    path: String,
    owner: &str,
    next: u64,
    now: SystemTime,
) -> Result<Message, Problem> {
    let fields = Fields::of(value, path, &MESSAGE)?;
    let id = fields.id(next)?;
    let from_path = fields.at("from");
    let from = fields.required_text("from", "Give the sender's email address.")?;
    checked(&from_path, "from", from)?;
    let to = fields.addresses("to")?;
    let cc = fields.addresses("cc")?.unwrap_or_default();
    let bcc = fields.addresses("bcc")?.unwrap_or_default();
    let to = to.unwrap_or_else(|| vec![owner.to_owned()]);
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(Problem::at(
            fields.at("to"),
            "is empty and 'cc' and 'bcc' add no one, so the message has no recipients. Add an address, or leave 'to' out to address the message to the inbox.",
        ));
    }
    let reply_to = fields.addresses("replyTo")?.unwrap_or_default();
    let subject = fields.required_text("subject", "Give the subject line, even an empty one.")?;
    let text = fields.required_text("text", "Give the plain-text body, even an empty one.")?;
    let html = fields.text("html")?;
    let headers = fields.headers()?;
    let attachments = fields.attachments()?;
    let received_at = fields.received_at(now)?;
    let read = fields.flag("read")?.unwrap_or(false);
    let source = fields.source()?;
    let related = fields.text("related")?;
    Ok(Message {
        id,
        from: from.trim().to_owned(),
        to,
        cc,
        bcc,
        reply_to,
        subject: subject.to_owned(),
        text: text.to_owned(),
        html: html.map(str::to_owned),
        headers,
        attachments,
        received_at,
        read,
        source,
        related: related.map(str::to_owned),
    })
}

/// Checks an address that the document gives at `path`, and returns its inbox key.
fn checked(path: &str, field: &'static str, text: &str) -> Result<String, Problem> {
    address::key(field, text).map_err(|error| match error {
        MailError::InvalidAddress {
            address, reason, ..
        } => Problem::at(
            path,
            format!(
                "is {address:?}, which isn't an email address: {reason}. Use an address such as name@contoso.example."
            ),
        ),
        other => Problem::at(path, other),
    })
}

/// The fields a kind of JSON object in a document can have.
struct Shape {
    /// The object as a sentence names it after "a field of", such as `an inbox`.
    indefinite: &'static str,
    /// The object as a sentence names it first, such as `An inbox`.
    capitalized: &'static str,
    /// The field names, in the order the document describes them.
    fields: &'static [&'static str],
}

const INBOX: Shape = Shape {
    indefinite: "an inbox",
    capitalized: "An inbox",
    fields: &["address", "messages"],
};

const MESSAGE: Shape = Shape {
    indefinite: "a message",
    capitalized: "A message",
    fields: &[
        "id",
        "from",
        "to",
        "cc",
        "bcc",
        "replyTo",
        "subject",
        "text",
        "html",
        "headers",
        "attachments",
        "receivedAt",
        "read",
        "source",
        "related",
    ],
};

const HEADER: Shape = Shape {
    indefinite: "a header",
    capitalized: "A header",
    fields: &["name", "value"],
};

const ATTACHMENT: Shape = Shape {
    indefinite: "an attachment",
    capitalized: "An attachment",
    fields: &["name", "contentType", "content"],
};

impl Shape {
    /// The field names as a sentence lists them, such as `address and messages`.
    fn list(&self) -> String {
        match self.fields {
            [] => String::new(),
            [only] => (*only).to_owned(),
            [first, second] => format!("{first} and {second}"),
            [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
        }
    }
}

/// The most characters of a refused value that a message repeats.
const SHOWN: usize = 100;

/// A refused `value` as a message shows it: the JSON itself, or only its kind when the JSON is
/// long, as it is when a file's bytes are in the wrong place.
fn shown(value: &Value) -> String {
    let json = value.to_string();
    if json.chars().nth(SHOWN).is_none() {
        return json;
    }
    match value {
        Value::Array(_) => "a long array",
        Value::Object(_) => "a long object",
        Value::String(_) => "a long text",
        Value::Number(_) => "a long number",
        Value::Bool(_) | Value::Null => return json,
    }
    .to_owned()
}

/// A JSON object of a known shape, read field by field. Each read says where the field is when it
/// refuses a value.
struct Fields<'a> {
    map: &'a Map<String, Value>,
    path: String,
}

impl<'a> Fields<'a> {
    /// Reads `value`, which is at `path`, as an object that has only the fields of `shape`.
    fn of(value: &'a Value, path: String, shape: &Shape) -> Result<Self, Problem> {
        let Value::Object(map) = value else {
            return Err(Problem::at(
                path,
                format!(
                    "is {}, which isn't an object. Write {} as an object.",
                    shown(value),
                    shape.indefinite
                ),
            ));
        };
        let fields = Self { map, path };
        if let Some(key) = map.keys().find(|key| !shape.fields.contains(&key.as_str())) {
            return Err(Problem::at(
                fields.at(key),
                format!(
                    "isn't a field of {}. {} has {}.",
                    shape.indefinite,
                    shape.capitalized,
                    shape.list()
                ),
            ));
        }
        Ok(fields)
    }

    /// The path of field `key`.
    fn at(&self, key: &str) -> String {
        format!("{}.{key}", self.path)
    }

    /// The text in `key`, or `None` if the object has no such field.
    fn text(&self, key: &str) -> Result<Option<&'a str>, Problem> {
        match self.map.get(key) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(other) => Err(Problem::at(
                self.at(key),
                format!(
                    "is {}, which isn't text. Write it as a JSON string.",
                    shown(other)
                ),
            )),
        }
    }

    /// The text in `key`, which the object must have. `hint` says what to give if it is missing.
    fn required_text(&self, key: &str, hint: &str) -> Result<&'a str, Problem> {
        self.text(key)?
            .ok_or_else(|| Problem::at(self.at(key), format!("is missing. {hint}")))
    }

    /// The Boolean in `key`, or `None` if the object has no such field.
    fn flag(&self, key: &str) -> Result<Option<bool>, Problem> {
        match self.map.get(key) {
            None => Ok(None),
            Some(Value::Bool(flag)) => Ok(Some(*flag)),
            Some(other) => Err(Problem::at(
                self.at(key),
                format!("is {}, which isn't true or false.", shown(other)),
            )),
        }
    }

    /// The email addresses in the array `key`, or `None` if the object has no such field.
    fn addresses(&self, key: &'static str) -> Result<Option<Vec<String>>, Problem> {
        let Some(value) = self.map.get(key) else {
            return Ok(None);
        };
        let Value::Array(items) = value else {
            return Err(Problem::at(
                self.at(key),
                format!(
                    "is {}, which isn't an array. Write a list of email addresses.",
                    shown(value)
                ),
            ));
        };
        let mut addresses = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let path = format!("{}[{index}]", self.at(key));
            let Value::String(text) = item else {
                return Err(Problem::at(
                    path,
                    format!(
                        "is {}, which isn't text. Write an email address as a JSON string.",
                        shown(item)
                    ),
                ));
            };
            checked(&path, key, text)?;
            addresses.push(text.trim().to_owned());
        }
        Ok(Some(addresses))
    }

    /// The objects of `shape` in the array `key`, or none if the object has no such field.
    fn objects(&self, key: &str, shape: &Shape) -> Result<Vec<Self>, Problem> {
        let Some(value) = self.map.get(key) else {
            return Ok(Vec::new());
        };
        let Value::Array(items) = value else {
            return Err(Problem::at(
                self.at(key),
                format!(
                    "is {}, which isn't an array. Write a list with one object for each of the message's {key}.",
                    shown(value)
                ),
            ));
        };
        items
            .iter()
            .enumerate()
            .map(|(index, item)| Self::of(item, format!("{}[{index}]", self.at(key)), shape))
            .collect()
    }

    /// The text in `key`, which the object must have and which must name something.
    fn name(&self, key: &str, hint: &str) -> Result<&'a str, Problem> {
        let name = self.required_text(key, hint)?;
        if name.trim().is_empty() {
            return Err(Problem::at(self.at(key), format!("is empty. {hint}")));
        }
        Ok(name)
    }

    /// The sender's own headers in `headers`, each a name and a value, or none.
    fn headers(&self) -> Result<Vec<(String, String)>, Problem> {
        self.objects("headers", &HEADER)?
            .iter()
            .map(|header| {
                let name = header.name("name", "Give the header's name, such as x-order-id.")?;
                let value =
                    header.required_text("value", "Give the header's value, even an empty one.")?;
                Ok((name.to_owned(), value.to_owned()))
            })
            .collect()
    }

    /// The files in `attachments`, or none.
    fn attachments(&self) -> Result<Vec<Attachment>, Problem> {
        self.objects("attachments", &ATTACHMENT)?
            .iter()
            .map(|file| {
                let name = file.name("name", "Give the file's name, such as invoice.txt.")?;
                let content_type = file.required_text(
                    "contentType",
                    "Give the file's media type, such as text/plain.",
                )?;
                let encoded = file.required_text(
                    "content",
                    "Give the file's bytes in Base64, even an empty string.",
                )?;
                let content = STANDARD.decode(encoded).map_err(|_malformed| {
                    Problem::at(
                        file.at("content"),
                        "isn't Base64. Write the file's bytes in Base64 with padding and no line breaks, such as SW52b2ljZSAxMDAx.",
                    )
                })?;
                Ok(Attachment::new(name, content_type, content))
            })
            .collect()
    }

    /// The message's id: the one the object gives, which must be at least `next`, or `next`.
    fn id(&self, next: u64) -> Result<u64, Problem> {
        let Some(value) = self.map.get("id") else {
            if next > HIGHEST_ID {
                return Err(Problem::at(
                    self.at("id"),
                    format!(
                        "is missing, and the message before it has id {HIGHEST_ID}, the highest id, so none is left to give this one. Remove the message, or give the messages before it lower ids."
                    ),
                ));
            }
            return Ok(next);
        };
        let id = value
            .as_u64()
            .filter(|id| (1..=HIGHEST_ID).contains(id))
            .ok_or_else(|| {
                Problem::at(
                    self.at("id"),
                    format!(
                        "is {}, which isn't a positive whole number up to {HIGHEST_ID}. Give the message an id such as 1, or leave it out.",
                        shown(value)
                    ),
                )
            })?;
        if id < next {
            return Err(Problem::at(
                self.at("id"),
                format!(
                    "is {id}, which isn't greater than {}, the id before it. Give the ids in increasing order, or leave them out.",
                    next - 1
                ),
            ));
        }
        Ok(id)
    }

    /// When the message arrived: the time the object gives, or `now`. A time is in the range a
    /// message can hold, 1970-01-01T00:00:00Z through 9999-12-31T23:59:59.999999999Z, in UTC.
    fn received_at(&self, now: SystemTime) -> Result<SystemTime, Problem> {
        let Some(text) = self.text("receivedAt")? else {
            return if can_hold(now) {
                Ok(now)
            } else {
                Err(Problem::at(
                    self.at("receivedAt"),
                    "is missing, and the service clock is before 1970 or after 9999, so the message has no time to get. Write a time such as 2025-03-01T09:00:00Z, or set the service clock to a time from 1970 through 9999.",
                ))
            };
        };
        let problem = |reason: &str| {
            Problem::at(
                self.at("receivedAt"),
                format!("is {text:?}, which {reason}. Write a time such as 2025-03-01T09:00:00Z."),
            )
        };
        let Ok(moment) = OffsetDateTime::parse(text, &Rfc3339) else {
            return Err(problem("isn't a time in RFC 3339 form"));
        };
        let Ok(nanos) = u128::try_from(moment.unix_timestamp_nanos()) else {
            return Err(problem("is before 1970 in UTC"));
        };
        let elapsed = u64::try_from(nanos / 1_000_000_000)
            .ok()
            .zip(u32::try_from(nanos % 1_000_000_000).ok())
            .map(|(seconds, subsecond)| Duration::new(seconds, subsecond))
            .filter(|elapsed| *elapsed <= LAST_RECEIVED)
            .and_then(|elapsed| UNIX_EPOCH.checked_add(elapsed));
        elapsed.ok_or_else(|| problem("is after 9999 in UTC"))
    }

    /// The name of the emulator that sent the message: the one the object gives, or `seed`.
    fn source(&self) -> Result<String, Problem> {
        match self.text("source")? {
            None => Ok("seed".to_owned()),
            Some(source) if source.trim().is_empty() => Err(Problem::at(
                self.at("source"),
                "is empty. Name the emulator that sent the message, or leave 'source' out.",
            )),
            Some(source) => Ok(source.trim().to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use serde_json::{Value, json};

    use super::{Imported, Problem};
    use crate::Mailbox;
    use crate::mailbox::race::{POINTS, inbox, note, race_at, racing_mailbox};

    const ALEX: &str = "alex@contoso.example";

    fn imports(mailbox: &Mailbox, document: &Value) -> Result<Imported, Problem> {
        mailbox.import(document.as_object().expect("a JSON object"))
    }

    /// A document that lists Alex's inbox with messages 1 through `count`, subjects `I1`, `I2`, ...
    fn alex_with_imported(count: u64) -> Value {
        let messages: Vec<Value> = (1..=count)
            .map(|id| {
                json!({
                    "id": id,
                    "from": "azure-noreply@contoso.example",
                    "subject": format!("I{id}"),
                    "text": "t"
                })
            })
            .collect();
        json!({ "inboxes": [{ "address": ALEX, "messages": messages }] })
    }

    fn alex_has(mailbox: &Mailbox, subjects: &[&str]) {
        for subject in subjects {
            mailbox.deliver(note(ALEX, subject)).expect("delivered");
        }
    }

    #[test]
    fn an_import_supersedes_a_delivery_that_published_first_and_no_id_moves_back() {
        for existing in [true, false] {
            for point in POINTS {
                let context = format!("inbox exists: {existing}, race at point {point}");
                let mailbox = racing_mailbox();
                if existing {
                    alex_has(&mailbox, &["Before1", "Before2"]);
                }
                let rival = mailbox.clone();
                let rival_id = Rc::new(Cell::new(0));
                let seen = Rc::clone(&rival_id);
                let ran = race_at(point, move || {
                    let delivered = rival.deliver(note(ALEX, "Rival")).expect("delivered");
                    seen.set(delivered[0].id);
                });

                let stored = imports(&mailbox, &alex_with_imported(1))
                    .expect("the import retries and succeeds");

                assert!(ran.get(), "{context}: the delivery published first");
                assert_eq!(
                    stored,
                    Imported {
                        inboxes: 1,
                        messages: 1
                    },
                    "{context}"
                );
                assert_eq!(
                    inbox(&mailbox, ALEX),
                    [(1, "I1".to_owned(), false)],
                    "{context}: the import replaced the inbox, and the delivery with it"
                );
                let next = mailbox.deliver(note(ALEX, "After")).expect("delivered")[0].id;
                assert_eq!(
                    next,
                    rival_id.get() + 1,
                    "{context}: the next id follows the id of the delivery the import superseded"
                );
            }
        }
    }

    #[test]
    fn a_delivery_that_lost_its_write_to_an_import_appends_after_the_imported_messages() {
        for (existing, imported, expected_id) in
            [(true, 5, 6), (false, 5, 6), (true, 1, 3), (false, 1, 2)]
        {
            for point in POINTS {
                let context =
                    format!("inbox exists: {existing}, {imported} imported, race at point {point}");
                let mailbox = racing_mailbox();
                if existing {
                    alex_has(&mailbox, &["Before1", "Before2"]);
                }
                let rival = mailbox.clone();
                let document = alex_with_imported(imported);
                let ran = race_at(point, move || {
                    imports(&rival, &document).expect("the import publishes");
                });

                let ours = mailbox
                    .deliver(note(ALEX, "Ours"))
                    .expect("the delivery retries and succeeds");

                assert!(ran.get(), "{context}: the import published first");
                assert_eq!(ours[0].id, expected_id, "{context}");
                let mut expected = vec![(expected_id, "Ours".to_owned(), false)];
                expected.extend((1..=imported).rev().map(|id| (id, format!("I{id}"), false)));
                assert_eq!(inbox(&mailbox, ALEX), expected, "{context}");
                let next = mailbox.deliver(note(ALEX, "After")).expect("delivered")[0].id;
                assert_eq!(next, expected_id + 1, "{context}: ids only move forward");
            }
        }
    }
}
