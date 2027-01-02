//! Local management of the queues shared with Queue Storage.

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use azure_double_state::{Store, Version};
use serde_json::{Map, Value, json};

use super::{
    MESSAGE_LIMIT, Metadata, Precondition, Progress, Queue, Queues, Randomness, WEEK, valid_name,
    wire,
};
use crate::accounts::{ACCOUNT_VERSION, NAME};

const LIST: &str = "storage-queue-list";
pub(crate) const CREATE: &str = "storage-queue-create";
const DELETE: &str = "storage-queue-delete";
const PEEK: &str = "storage-message-peek";
const SEND: &str = "storage-message-send";
const DEQUEUE: &str = "storage-message-dequeue";
const CLEAR: &str = "storage-message-clear";

const CONTENTS: &[Field] = &[
    Field {
        name: "messages",
        kind: Kind::List,
        required: true,
        summary: "Up to 32 visible messages in queue order, without changing their visibility.",
    },
    Field {
        name: "count",
        kind: Kind::Integer,
        required: true,
        summary: "The number of unexpired messages, including invisible messages.",
    },
];
const TEXT: Field = Field {
    name: "text",
    kind: Kind::Text,
    required: true,
    summary: "The message text, up to 64 KiB in UTF-8.",
};
const ID: Field = Field {
    name: "id",
    kind: Kind::Text,
    required: true,
    summary: "The ID of the first visible message you read.",
};

const QUEUE: Field = Field {
    name: "queue",
    kind: Kind::Text,
    required: true,
    summary: "The queue name, from 3 to 63 lowercase letters, digits and single internal hyphens.",
};
const FIELDS: &[Field] = &[
    QUEUE,
    Field {
        name: "messages",
        kind: Kind::Integer,
        required: true,
        summary: "The number of messages that have not expired, including invisible messages.",
    },
];

pub(crate) fn operations() -> Vec<Operation> {
    let item = "/storage/accounts/{name}/queues/{queue}";
    let messages = "/storage/accounts/{name}/queues/{queue}/messages";
    vec![
        Operation {
            id: LIST,
            summary: "List an account's queues in name order.",
            noun: "storage queue",
            verb: "list",
            method: Method::GET,
            path: "/storage/accounts/{name}/queues",
            input: &[NAME, ACCOUNT_VERSION],
            output: Output::List(FIELDS),
        },
        Operation {
            id: CREATE,
            summary: "Create an empty queue without replacing an existing one.",
            noun: "storage queue",
            verb: "create",
            method: Method::PUT,
            path: item,
            input: &[NAME, QUEUE, ACCOUNT_VERSION],
            output: Output::Item(FIELDS),
        },
        Operation {
            id: DELETE,
            summary: "Delete a queue and all its messages at the version you read.",
            noun: "storage queue",
            verb: "delete",
            method: Method::DELETE,
            path: item,
            input: &[NAME, QUEUE, ACCOUNT_VERSION],
            output: Output::Nothing,
        },
        Operation {
            id: PEEK,
            summary: "Peek at visible messages without receiving them.",
            noun: "storage message",
            verb: "peek",
            method: Method::GET,
            path: messages,
            input: &[NAME, QUEUE, ACCOUNT_VERSION],
            output: Output::Item(CONTENTS),
        },
        Operation {
            id: SEND,
            summary: "Send an immediately visible message with a seven-day lifetime.",
            noun: "storage message",
            verb: "send",
            method: Method::PUT,
            path: messages,
            input: &[NAME, QUEUE, ACCOUNT_VERSION, TEXT],
            output: Output::Item(CONTENTS),
        },
        Operation {
            id: DEQUEUE,
            summary: "Permanently remove the first visible message if its ID still matches.",
            noun: "storage message",
            verb: "dequeue",
            method: Method::DELETE,
            path: "/storage/accounts/{name}/queues/{queue}/messages/front",
            input: &[NAME, QUEUE, ACCOUNT_VERSION, ID],
            output: Output::Nothing,
        },
        Operation {
            id: CLEAR,
            summary: "Remove all messages, including invisible messages, without deleting the queue.",
            noun: "storage message",
            verb: "clear",
            method: Method::DELETE,
            path: messages,
            input: &[NAME, QUEUE, ACCOUNT_VERSION],
            output: Output::Nothing,
        },
    ]
}

pub(crate) fn handles(operation: &str) -> bool {
    matches!(
        operation,
        LIST | CREATE | DELETE | PEEK | SEND | DEQUEUE | CLEAR
    )
}

fn record(name: &str, count: usize, version: Version) -> Record {
    Record {
        fields: Map::from_iter([
            (QUEUE.name.to_owned(), Value::from(name)),
            ("messages".to_owned(), Value::from(count)),
        ]),
        version: Some(version.get()),
    }
}

impl Queues {
    pub(crate) fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let account = self.accounts.data(call)?;
        let store = &account.queues.store;
        let prefix = format!("{}/", call.text(NAME.name).unwrap_or_default());
        if call.operation == LIST {
            let clock = self.clock.progress();
            let rows = store
                .snapshot()
                .iter()
                .filter_map(|(key, entry)| {
                    let name = key.strip_prefix(&prefix)?;
                    Some(record(name, entry.value.count(&clock), entry.version))
                })
                .collect();
            return Ok(Reply::List(rows));
        }
        let name = call.text(QUEUE.name).unwrap_or_default();
        if !valid_name(name) {
            return Err(ManagementError::invalid_input(
                "Use 3 to 63 lowercase letters, digits and single internal hyphens.",
            ));
        }
        let key = format!("{prefix}{name}");
        if matches!(call.operation, PEEK | SEND | DEQUEUE | CLEAR) {
            return messages(call, store, &key, &self.clock.progress());
        }
        if call.operation == CREATE {
            let queue = Queue {
                metadata: Metadata::new(),
                randomness: Randomness::new(),
                messages: Vec::new(),
            };
            let Ok(version) = store.put(&key, queue, Precondition::Absent) else {
                return Err(ManagementError::new(
                    StatusCode::CONFLICT,
                    "QueueAlreadyExists",
                    "This queue already exists. Choose another name.",
                ));
            };
            return Ok(Reply::Item(record(name, 0, version)));
        }
        let target = format!("Queue '{name}'");
        let Some(sent) = call.if_match else {
            let current = store.get(&key).map(|entry| entry.version.get());
            return Err(ManagementError::stale(&target, None, current));
        };
        store
            .delete(&key, Precondition::Matches(Version::new(sent)))
            .map_err(|failed| {
                ManagementError::stale(&target, call.if_match, failed.current.map(Version::get))
            })?;
        Ok(Reply::Nothing)
    }
}

fn contents(queue: &Queue, clock: &Progress) -> Map<String, Value> {
    let visible = queue
        .messages
        .iter()
        .filter(|message| message.available(clock))
        .take(32)
        .map(|message| {
            json!({
                "id": message.id, "text": message.text,
                "inserted": wire::timestamp(message.inserted), "dequeues": message.dequeues,
            })
        })
        .collect();
    Map::from_iter([
        ("messages".to_owned(), Value::Array(visible)),
        ("count".to_owned(), Value::from(queue.count(clock))),
    ])
}

fn messages(
    call: &Manage<'_>,
    store: &Store<Queue>,
    key: &str,
    clock: &Progress,
) -> Result<Reply, ManagementError> {
    let current = store.get(key).ok_or_else(|| {
        ManagementError::not_found("Queue not found. Refresh the list of queues.")
    })?;
    if call.operation == PEEK {
        return Ok(Reply::Item(Record {
            fields: contents(&current.value, clock),
            version: Some(current.version.get()),
        }));
    }
    if call.if_match != Some(current.version.get()) {
        return Err(ManagementError::stale(
            "Queue",
            call.if_match,
            Some(current.version.get()),
        ));
    }
    let mut queue = current.value.as_ref().clone();
    match call.operation {
        SEND => {
            let text = call.text(TEXT.name).unwrap_or_default();
            let xml = |c| matches!(c, '\t' | '\r' | '\n' | ' '..='\u{fffd}' | '\u{10000}'..);
            if text.len() > MESSAGE_LIMIT || !text.chars().all(xml) {
                return Err(ManagementError::invalid_input(
                    "Enter up to 64 KiB of XML-compatible message text.",
                ));
            }
            let message = queue
                .new_message(text.to_owned(), Some(WEEK), 0, clock)
                .map_err(|error| {
                    ManagementError::new(
                        error.status(),
                        "MessageNotSent",
                        "Unable to create the message. Check the service clock.",
                    )
                })?;
            queue.messages.retain(|message| !message.expired(clock));
            queue.messages.push(message);
        }
        DEQUEUE => {
            // The service clock can expire or reveal a message without a write to the queue.
            let first = queue
                .messages
                .iter()
                .position(|message| message.available(clock));
            let Some(index) =
                first.filter(|&i| Some(queue.messages[i].id.as_str()) == call.text(ID.name))
            else {
                return Err(ManagementError::new(
                    StatusCode::PRECONDITION_FAILED,
                    "MessageChanged",
                    "The first visible message changed. Refresh and review it again.",
                ));
            };
            queue.messages.remove(index);
        }
        _ => queue.messages.clear(),
    }
    let sent = (call.operation == SEND).then(|| contents(&queue, clock));
    let version = store
        .put(key, queue, Precondition::Matches(current.version))
        .map_err(|failed| {
            ManagementError::stale("Queue", call.if_match, failed.current.map(Version::get))
        })?;
    if let Some(fields) = sent {
        Ok(Reply::Item(Record {
            fields,
            version: Some(version.get()),
        }))
    } else {
        Ok(Reply::Nothing)
    }
}
