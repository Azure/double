//! The events a custom topic accepted, and the management operation that lists them.
//!
//! Azure offers no way to read an accepted event back, and the service delivers none to a handler,
//! so a test reads them here.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use azure_double_provider::namespaces::date_time;
use azure_double_provider::serde_json::{Map, Value};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use azure_double_state::{Precondition, Store};

use crate::arm::{Arm, Kind as ResourceKind, Target};
use crate::wire::Schema;

/// The first segment of the service's management paths.
pub(crate) const ROOT: &str = "event-grid";

const LIST: &str = "listEventGridEvents";

/// An accepted event never changes, so it has no version.
pub(crate) const UNVERSIONED: &[&str] = &[LIST];

/// The operation that lists a topic's events.
pub(crate) fn operations() -> Vec<Operation> {
    const INPUT: &[Field] = &[
        Field {
            name: "subscription",
            kind: Kind::Text,
            required: true,
            summary: "The ID of the topic's subscription.",
        },
        Field {
            name: "group",
            kind: Kind::Text,
            required: true,
            summary: "The name of the topic's resource group.",
        },
        Field {
            name: "topic",
            kind: Kind::Text,
            required: true,
            summary: "The name of the custom topic.",
        },
    ];
    const OUTPUT: &[Field] = &[
        Field {
            name: "id",
            kind: Kind::Text,
            required: true,
            summary: "The event's ID, as its publisher set it.",
        },
        Field {
            name: "type",
            kind: Kind::Text,
            required: true,
            summary: "The event's type.",
        },
        Field {
            name: "acceptedAt",
            kind: Kind::Text,
            required: true,
            summary: "When the topic accepted the event, on the service clock.",
        },
        Field {
            name: "event",
            kind: Kind::Document,
            required: true,
            summary: "The event, with the members that Event Grid adds.",
        },
    ];
    vec![Operation {
        id: LIST,
        summary: "List the events that a custom topic accepted, oldest first.",
        noun: "event-grid event",
        verb: "list",
        method: azure_double_provider::http::Method::GET,
        path: "/event-grid/subscriptions/{subscription}/groups/{group}/topics/{topic}/events",
        input: INPUT,
        output: Output::List(OUTPUT),
    }]
}

/// Answers the operation that [`operations`] declares.
pub(crate) fn manage(call: &Manage<'_>, arm: &Arm) -> Result<Reply, ManagementError> {
    let text = |name| call.text(name).unwrap_or_default();
    let target = Target::topic(text("subscription"), text("group"), text("topic"));
    let found = arm.find(&target);
    let Some(ResourceKind::Topic {
        schema, accepted, ..
    }) = found.as_ref().map(|resource| &resource.kind)
    else {
        return Err(ManagementError::not_found(format!(
            "No custom topic has the ID {}.",
            target.id
        )));
    };
    Ok(Reply::List(accepted.records(*schema)))
}

/// The events that one topic accepted, in order.
#[derive(Debug, Default)]
pub(crate) struct Accepted {
    events: Store<Entry>,
    next: AtomicU64,
}

#[derive(Debug)]
struct Entry {
    at: SystemTime,
    event: Value,
}

impl Accepted {
    /// Keeps `events`, which the topic accepted at `at`.
    pub(crate) fn add(&self, events: Vec<Value>, at: SystemTime) {
        for event in events {
            let key = sequence(&self.next);
            let _ = self
                .events
                .put(&key, Entry { at, event }, Precondition::None);
        }
    }

    fn records(&self, schema: Schema) -> Vec<Record> {
        let kind = match schema {
            Schema::EventGrid => "eventType",
            Schema::CloudEvent => "type",
        };
        self.events
            .snapshot()
            .iter()
            .map(|(_, entry)| {
                let Entry { at, event } = &*entry.value;
                let mut fields = Map::new();
                fields.insert("id".to_owned(), event["id"].clone());
                fields.insert("type".to_owned(), event[kind].clone());
                fields.insert("acceptedAt".to_owned(), date_time(*at).into());
                fields.insert("event".to_owned(), event.clone());
                Record {
                    fields,
                    version: None,
                }
            })
            .collect()
    }
}

/// The next key from `next`, which sorts after every key it gave before.
pub(crate) fn sequence(next: &AtomicU64) -> String {
    format!("{:020}", next.fetch_add(1, Ordering::Relaxed))
}
