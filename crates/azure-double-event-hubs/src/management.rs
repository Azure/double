//! The `$management` node, which answers a request for the properties of an event hub or of one of
//! its partitions.

use std::time::UNIX_EPOCH;

use azure_double_amqp::serde_amqp::Value;
use azure_double_amqp::serde_amqp::primitives::Array;
use azure_double_amqp::types::primitives::{OrderedMap, SimpleValue, Symbol};
use azure_double_amqp::{Message, Response, StatusNames, missing_entity, timestamp};

use crate::access::{Tokens, covers};
use crate::hubs::Hubs;
use crate::messaging::partition_of;
use crate::position::START_OF_STREAM;

/// The node's address.
pub(crate) const MANAGEMENT: &str = "$management";

/// The response to `request`, with its status under the hyphenated names that
/// Azure.Messaging.EventHubs 5.12.2 reads.
pub(crate) fn respond(hubs: &Hubs, tokens: &Tokens, request: &Message) -> Response {
    let read = |name: &str| {
        let application = request.application_properties.as_ref()?;
        match application.0.get(name)? {
            SimpleValue::String(value) | SimpleValue::Symbol(Symbol(value)) => Some(value.clone()),
            _ => None,
        }
    };
    let (status, description, body) = match answer(hubs, tokens, &read) {
        Ok(body) => (200, "OK".to_owned(), body),
        Err((status, description)) => (status, description, Value::Null),
    };
    Response::new(status, body)
        .with_names(StatusNames::Hyphenated)
        .with_description(description)
}

/// The body of the answer to a `$management` request whose application properties `read` gives, or
/// its status code and description.
fn answer(
    hubs: &Hubs,
    tokens: &Tokens,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Value, (i32, String)> {
    let operation = read("operation").unwrap_or_default();
    let kind = read("type").unwrap_or_default();
    if operation != "READ"
        || !["com.microsoft:eventhub", "com.microsoft:partition"].contains(&kind.as_str())
    {
        return Err((
            501,
            format!(
                "Azure Double doesn't serve the $management operation '{operation}' on '{kind}'."
            ),
        ));
    }
    let hub = read("name").unwrap_or_default();
    let token = read("security_token").unwrap_or_default();
    let grant = tokens
        .verify(&token)
        .map_err(|reason| (401, reason.to_owned()))?;
    let namespace = &grant.namespace;
    if !covers(&grant.path, &hub.to_ascii_lowercase()) {
        return Err((
            401,
            format!("The security_token doesn't cover '{namespace}/{hub}'."),
        ));
    }
    let missing = |entity: &str| (404, format!("{} status-code: 404", missing_entity(entity)));
    let event_hub = hubs
        .event_hub(namespace, &hub)
        .ok_or_else(|| missing(&format!("{namespace}/{hub}")))?;
    let mut map = OrderedMap::new();
    let mut put = |key: &str, value: Value| {
        map.insert(Value::String(key.to_owned()), value);
    };
    put("name", Value::String(event_hub.name.clone()));
    if kind == "com.microsoft:eventhub" {
        put("created_at", Value::Timestamp(timestamp(event_hub.created)));
        let ids = (0..event_hub.partitions)
            .map(|id| Value::String(id.to_string()))
            .collect();
        put("partition_ids", Value::Array(Array(ids)));
        return Ok(Value::Map(map));
    }
    let id = read("partition").unwrap_or_default();
    let partition = partition_of(&id, event_hub.partitions)
        .ok_or_else(|| missing(&format!("{namespace}/{hub}/Partitions/{id}")))?;
    let log = hubs.log(&event_hub, partition);
    let first = log.first();
    let last = log.last();
    put("partition", Value::String(partition.to_string()));
    // `CreatePartitionPropertiesFromResponse` casts each of these fields, so an empty
    // partition still sends them. Azure answers -1 for both sequence numbers and the offset, and
    // 1970-01-01 for the time.
    put(
        "begin_sequence_number",
        Value::Long(first.map_or(-1, |event| event.sequence)),
    );
    put(
        "last_enqueued_sequence_number",
        Value::Long(last.map_or(-1, |event| event.sequence)),
    );
    put(
        "last_enqueued_offset",
        Value::String(last.map_or_else(
            || START_OF_STREAM.to_owned(),
            |event| event.offset.to_string(),
        )),
    );
    put(
        "last_enqueued_time_utc",
        Value::Timestamp(timestamp(last.map_or(UNIX_EPOCH, |event| event.enqueued))),
    );
    put("is_partition_empty", Value::Bool(log.is_empty()));
    Ok(Value::Map(map))
}
