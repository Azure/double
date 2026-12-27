//! The mail system's management operations: list an inbox, show, read, and delete a message, list
//! the addresses that have inboxes, and import and export a mail document. In a build that serves
//! the provider, each one is an HTTP request under `/api/management`, an `azure-double mail ...`
//! command, and a row of the generated management reference.
//!
//! No operation keeps versions: a message's `read` flag is the only thing about it that changes,
//! and every operation gives the same result when it runs twice. The provider names each
//! write in [`Provider::unversioned_operations`], and a read needs no entry because its request
//! never carries `If-Match`, so the listing, the reference, and the command line offer no `If-Match` for any
//! operation, and the server refuses a write that sends one before this provider runs. Nothing
//! here reads `call.if_match`, and no reply carries an `ETag`.

use std::io::{self, Write};

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    BODY_LIMIT, Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider,
    Record, Reply, Response, Route,
};
use serde_json::{Map, Value};

use crate::document::{message_document, message_summary};
use crate::{MailError, Mailbox, Message};

const LIST: &str = "mail-list";
const SHOW: &str = "mail-show";
const READ: &str = "mail-read";
const DELETE: &str = "mail-delete";
const ADDRESS_LIST: &str = "mail-address-list";
const IMPORT: &str = "mail-import";
const EXPORT: &str = "mail-export";

/// The most messages one list call returns.
const MOST: i64 = 200;

/// How many messages a list call returns when it doesn't say.
const DEFAULT: usize = 50;

/// The bytes that `{"document":` and `}` add around a document in an import request.
const IMPORT_WRAPPER: usize = 13;

const ADDRESS: Field = Field {
    name: "address",
    kind: Kind::Text,
    required: true,
    summary: "The inbox's email address, such as alex.lee@contoso.example. Case doesn't matter.",
};

const ID_IN: Field = Field {
    name: "id",
    kind: Kind::Text,
    required: true,
    summary: "The message's id: the whole number from 1 that 'azure-double mail list' shows. An id is unique in its inbox, and a later delivery never gets an id that the instance gave the inbox before. An import can give an id to a different message than the one that had it.",
};

const LIMIT: Field = Field {
    name: "limit",
    kind: Kind::Integer,
    required: false,
    summary: "How many messages to return, from 1 to 200. The default is 50.",
};

const BEFORE: Field = Field {
    name: "before",
    kind: Kind::Integer,
    required: false,
    summary: "Return only messages with an id below this one, newest first. To read the next page, pass the smallest id the last page returned. A whole number from 1.",
};

const DOCUMENT_IN: Field = Field {
    name: "document",
    kind: Kind::Document,
    required: true,
    summary: "The inboxes as a mail document: {\"inboxes\": [{\"address\": \"alex.lee@contoso.example\", \"messages\": [{\"from\": \"...\", \"subject\": \"...\", \"text\": \"...\"}]}]}.",
};

/// A field that every item has.
const fn always(name: &'static str, kind: Kind, summary: &'static str) -> Field {
    Field {
        name,
        kind,
        required: true,
        summary,
    }
}

const ID_OUT: Field = always(
    "id",
    Kind::Integer,
    "The message's id in its inbox, a whole number.",
);
const FROM: Field = always("from", Kind::Text, "The sender's email address.");
const TO: Field = always(
    "to",
    Kind::List,
    "A JSON array of the email addresses in 'to'.",
);
const CC: Field = always(
    "cc",
    Kind::List,
    "A JSON array of the email addresses in 'cc', empty when there are none.",
);
const BCC: Field = Field {
    name: "bcc",
    kind: Kind::List,
    required: false,
    summary: "A JSON array with the inbox's own address, when the sender wrote it in 'bcc'. A delivery never lists another recipient here. An import keeps the addresses its document gives.",
};
const REPLY_TO: Field = Field {
    name: "replyTo",
    kind: Kind::List,
    required: false,
    summary: "A JSON array of the email addresses a reply goes to, when the sender gave any.",
};
const SUBJECT: Field = always("subject", Kind::Text, "The subject line.");
const TEXT: Field = always("text", Kind::Text, "The plain-text body.");
const HTML: Field = Field {
    name: "html",
    kind: Kind::Text,
    required: false,
    summary: "The HTML body, when the sender gave one. It is untrusted markup: show it in a sandboxed frame or as text, never as part of the page.",
};
const HEADERS: Field = Field {
    name: "headers",
    kind: Kind::List,
    required: false,
    summary: "A JSON array of the sender's own headers, each an object with 'name' and 'value', when the sender gave any.",
};
const ATTACHMENTS: Field = Field {
    name: "attachments",
    kind: Kind::List,
    required: false,
    summary: "A JSON array of the files the message carries, each an object with 'name', 'contentType', and 'content', the file's bytes in Base64, when the sender gave any.",
};
const RECEIVED_AT: Field = always(
    "receivedAt",
    Kind::Text,
    "When the inbox received the message, as an RFC 3339 timestamp in UTC, read from the service clock.",
);
const READ_FLAG: Field = always("read", Kind::Boolean, "Whether the message is marked read.");
const SOURCE: Field = always(
    "source",
    Kind::Text,
    "The emulator that sent the message, such as monitor, or seed for a message a document gave without one.",
);
const RELATED: Field = Field {
    name: "related",
    kind: Kind::Text,
    required: false,
    summary: "The id of the Azure resource the message is about, when the sender gave one.",
};

const SUMMARY_OUT: &[Field] = &[
    ID_OUT,
    FROM,
    TO,
    SUBJECT,
    RECEIVED_AT,
    READ_FLAG,
    SOURCE,
    RELATED,
];

const MESSAGE_OUT: &[Field] = &[
    ID_OUT,
    FROM,
    TO,
    CC,
    BCC,
    REPLY_TO,
    SUBJECT,
    TEXT,
    HTML,
    HEADERS,
    ATTACHMENTS,
    RECEIVED_AT,
    READ_FLAG,
    SOURCE,
    RELATED,
];

const ADDRESS_OUT: &[Field] = &[
    always("address", Kind::Text, "The inbox's address, in lowercase."),
    always(
        "messages",
        Kind::Integer,
        "How many messages the inbox holds.",
    ),
    always("unread", Kind::Integer, "How many of them are unread."),
];

const IMPORTED_OUT: &[Field] = &[
    always(
        "inboxes",
        Kind::Integer,
        "How many inboxes the document held.",
    ),
    always(
        "messages",
        Kind::Integer,
        "How many messages the document held.",
    ),
];

const EXPORT_OUT: &[Field] = &[always(
    "inboxes",
    Kind::List,
    "A JSON array of every inbox with its messages. The whole reply is a mail document, so 'azure-double mail export --output json' output imports as it is, unless it is too large to import: an import takes at most 16 MiB, wrapper included, and an export that would not fit is refused with 413 TooLarge.",
)];

/// Serves the [`Mailbox`]'s management operations. A build that serves mail creates `Mail` from
/// one [`Mailbox`] and constructs every provider that sends mail with a clone of that mailbox.
#[derive(Clone, Debug)]
pub struct Mail {
    mailbox: Mailbox,
}

impl Mail {
    /// Serves the management operations of `mailbox`.
    #[must_use]
    pub fn new(mailbox: Mailbox) -> Self {
        Self { mailbox }
    }

    /// The mailbox this provider manages.
    #[must_use]
    pub fn mailbox(&self) -> &Mailbox {
        &self.mailbox
    }
}

impl Provider for Mail {
    /// None: the mail system has only management operations.
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        operations()
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[READ, DELETE, IMPORT]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        run(&self.mailbox, call)
    }
}

/// The operations, in the order the reference, the help, and the portal list them.
fn operations() -> Vec<Operation> {
    let message = "/mail/{address}/messages/{id}";
    vec![
        Operation {
            id: LIST,
            summary: "List the messages in an inbox, newest first, in pages.",
            noun: "mail",
            verb: "list",
            method: Method::GET,
            path: "/mail/{address}/messages",
            input: &[ADDRESS, LIMIT, BEFORE],
            output: Output::List(SUMMARY_OUT),
        },
        Operation {
            id: SHOW,
            summary: "Show one message in an inbox, with its bodies, headers, and attachments.",
            noun: "mail",
            verb: "show",
            method: Method::GET,
            path: message,
            input: &[ADDRESS, ID_IN],
            output: Output::Item(MESSAGE_OUT),
        },
        Operation {
            id: READ,
            summary: "Mark a message read and show it. Reading a message that is read changes nothing.",
            noun: "mail",
            verb: "read",
            method: Method::POST,
            path: "/mail/{address}/messages/{id}/read",
            input: &[ADDRESS, ID_IN],
            output: Output::Item(MESSAGE_OUT),
        },
        Operation {
            id: DELETE,
            summary: "Delete a message from an inbox.",
            noun: "mail",
            verb: "delete",
            method: Method::DELETE,
            path: message,
            input: &[ADDRESS, ID_IN],
            output: Output::Nothing,
        },
        Operation {
            id: ADDRESS_LIST,
            summary: "List the addresses that have inboxes, with how many messages each holds and how many are unread.",
            noun: "mail address",
            verb: "list",
            method: Method::GET,
            path: "/mail/addresses",
            input: &[],
            output: Output::List(ADDRESS_OUT),
        },
        Operation {
            id: IMPORT,
            summary: "Fill inboxes from a JSON mail document, replacing the inbox of each address it lists and leaving the others as they are.",
            noun: "mail",
            verb: "import",
            method: Method::POST,
            path: "/mail",
            input: &[DOCUMENT_IN],
            output: Output::Item(IMPORTED_OUT),
        },
        Operation {
            id: EXPORT,
            summary: "Show every inbox as a mail document, which 'azure-double mail import' reads back.",
            noun: "mail",
            verb: "export",
            method: Method::GET,
            path: "/mail",
            input: &[],
            output: Output::Item(EXPORT_OUT),
        },
    ]
}

fn run(mailbox: &Mailbox, call: &Manage<'_>) -> Result<Reply, ManagementError> {
    let address = call.text(ADDRESS.name).unwrap_or_default();
    match call.operation {
        LIST => list(mailbox, call, address),
        SHOW | READ | DELETE => {
            let id = message_id(call.text(ID_IN.name).unwrap_or_default())?;
            match call.operation {
                SHOW => mailbox.get(address, id).map(whole).map_err(refused),
                READ => mailbox.mark_read(address, id).map(whole).map_err(refused),
                _ => mailbox
                    .delete(address, id)
                    .map(|()| Reply::Nothing)
                    .map_err(refused),
            }
        }
        ADDRESS_LIST => Ok(Reply::List(
            mailbox
                .addresses()
                .into_iter()
                .map(|summary| {
                    let mut fields = Map::new();
                    fields.insert("address".to_owned(), Value::from(summary.address));
                    fields.insert("messages".to_owned(), Value::from(summary.messages));
                    fields.insert("unread".to_owned(), Value::from(summary.unread));
                    unversioned(fields)
                })
                .collect(),
        )),
        IMPORT => {
            let empty = Map::new();
            let document = call.document(DOCUMENT_IN.name).unwrap_or(&empty);
            let imported = mailbox
                .import(document)
                .map_err(|problem| ManagementError::invalid_input(problem.message))?;
            let mut fields = Map::new();
            fields.insert("inboxes".to_owned(), Value::from(imported.inboxes));
            fields.insert("messages".to_owned(), Value::from(imported.messages));
            Ok(Reply::Item(unversioned(fields)))
        }
        EXPORT => export(mailbox),
        other => Err(ManagementError::new(
            StatusCode::NOT_FOUND,
            "UnknownOperation",
            format!("The mail system has no management operation '{other}'."),
        )),
    }
}

/// Every inbox as a mail document, if an import would take the document back.
///
/// An import request is `{"document": <document>}` and the API refuses a body over
/// [`BODY_LIMIT`], so an export of `BODY_LIMIT - IMPORT_WRAPPER + 1` bytes or more could never be
/// replayed. It is refused here with 413 `TooLarge` instead, which leaves every inbox as it was.
fn export(mailbox: &Mailbox) -> Result<Reply, ManagementError> {
    let fields = mailbox.document();
    let mut count = Count(0);
    serde_json::to_writer(&mut count, &fields).map_err(|problem| {
        ManagementError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "InternalError",
            format!("The mail document could not be measured: {problem}"),
        )
    })?;
    if count.0 + IMPORT_WRAPPER > BODY_LIMIT {
        return Err(ManagementError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "TooLarge",
            format!(
                "The mail document is {} bytes. An import takes at most 16 MiB ({BODY_LIMIT} bytes) including its {IMPORT_WRAPPER}-byte wrapper, so this export would not import back. The inboxes are unchanged: read them with 'azure-double mail list --address <address>' and 'azure-double mail show', or delete messages to make the document smaller.",
                count.0
            ),
        ));
    }
    Ok(Reply::Item(unversioned(fields)))
}

/// A writer that keeps only how many bytes it was given.
struct Count(usize);

impl Write for Count {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// One page of the inbox `address`, as summaries.
fn list(mailbox: &Mailbox, call: &Manage<'_>, address: &str) -> Result<Reply, ManagementError> {
    let limit = match call.integer(LIMIT.name) {
        None => DEFAULT,
        Some(limit) if (1..=MOST).contains(&limit) => usize::try_from(limit).unwrap_or(DEFAULT),
        Some(limit) => {
            return Err(ManagementError::invalid_input(format!(
                "The limit {limit} isn't between 1 and {MOST}. Ask for 1 to {MOST} messages, or leave --limit out for {DEFAULT}."
            )));
        }
    };
    let before = match call.integer(BEFORE.name) {
        None => None,
        Some(before) => Some(
            u64::try_from(before)
                .ok()
                .filter(|before| *before >= 1)
                .ok_or_else(|| {
                    ManagementError::invalid_input(format!(
                        "The 'before' value {before} isn't a message id: ids are whole numbers from 1. Pass the smallest id the last page returned, or leave --before out for the newest messages."
                    ))
                })?,
        ),
    };
    let page = mailbox.list(address, before, limit).map_err(refused)?;
    Ok(Reply::List(
        page.messages
            .iter()
            .map(|message| unversioned(message_summary(message)))
            .collect(),
    ))
}

/// The reply that shows `message` whole.
fn whole(message: impl AsRef<Message>) -> Reply {
    Reply::Item(unversioned(message_document(message.as_ref())))
}

/// A record with no version: mail operations send no `ETag`.
fn unversioned(fields: Map<String, Value>) -> Record {
    Record {
        fields,
        version: None,
    }
}

/// The id in a path: a whole number from 1, written with digits only.
fn message_id(text: &str) -> Result<u64, ManagementError> {
    Some(text)
        .filter(|text| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|digits| digits.parse().ok())
        .filter(|id| *id >= 1)
        .ok_or_else(|| {
            ManagementError::invalid_input(format!(
                "'{text}' isn't a message id. Use the whole number that 'azure-double mail list --address <address>' shows for the message."
            ))
        })
}

/// What a mailbox refusal is to a management caller.
fn refused(error: MailError) -> ManagementError {
    match error {
        MailError::NoMessage { address, id } => ManagementError::not_found(format!(
            "The inbox '{address}' has no message {id}: it was never delivered or was deleted. Run 'azure-double mail list --address {address}' to see its message ids."
        )),
        other => ManagementError::invalid_input(other.to_string()),
    }
}
