//! The parts of a request and a response that every Event Grid data-plane route shares: the error
//! body, the bearer token check, and the check of a `CloudEvent`.

use azure_double_ambient::ServiceClock;
use azure_double_directory::Directory;
use azure_double_provider::http::StatusCode;
use azure_double_provider::http::header::HeaderValue;
use azure_double_provider::serde_json::{self, Value, json};
use azure_double_provider::{Call, Host, Principal, Response, response};

/// The audience of a Microsoft Entra ID token for Event Grid, whose scope
/// `https://eventgrid.azure.net/.default` `Azure.Messaging.EventGrid` 5.0.0 asks for
/// (<https://github.com/Azure/azure-sdk-for-net/blob/5caa16f29e5953d7c2fcd5949168ed1bc1e48c91/sdk/eventgrid/Azure.Messaging.EventGrid/src/EventGridPublisherClient.cs#L57-L67>).
const AUDIENCE: &str = "https://eventgrid.azure.net";

/// The largest event and the largest array of events, in bytes, for a custom topic and a namespace
/// (<https://learn.microsoft.com/azure/event-grid/quotas-limits>).
const MAX_BYTES: usize = 1024 * 1024;

/// A JSON response with the error body `{"error":{"code":...,"message":...}}`, which Post events
/// to custom topics (<https://learn.microsoft.com/azure/event-grid/post-to-custom-topic>) and the
/// namespace data plane's `Azure.Core.Foundations.ErrorResponse` both give. The namespace data
/// plane also names the code in `x-ms-error-code`.
pub(crate) fn error(status: StatusCode, code: &str, message: &str) -> Response {
    let mut answer = response::json(
        status,
        &json!({"error": {"code": code, "message": message}}),
    );
    if let Ok(value) = HeaderValue::from_str(code) {
        answer.headers_mut().insert("x-ms-error-code", value);
    }
    answer
}

/// The `400` for a request that Event Grid can't read.
pub(crate) fn bad_request(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "BadRequest", message)
}

/// The `501` for a request that Azure accepts and the service doesn't.
pub(crate) fn not_implemented(message: &str) -> Response {
    error(StatusCode::NOT_IMPLEMENTED, "NotImplemented", message)
}

/// The `500` for a secret that the operating system's random source couldn't give.
pub(crate) fn internal(problem: &str) -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "InternalServerError",
        problem,
    )
}

/// The caller whose bearer token passes the shared check for Event Grid's audience, from the
/// instance's authority, within its lifetime on `clock`.
pub(crate) fn bearer(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
) -> Option<Principal> {
    let audiences = azure_double_bearer::audiences(
        &[AUDIENCE, "https://eventgrid.azure.net/"],
        call.origins,
        crate::HOST,
    );
    let verified = azure_double_bearer::verify(
        call,
        directory,
        clock,
        || call.origins.get(Host::Authority).map(str::to_owned),
        &audiences,
        "Azure Event Grid",
    )?;
    let object = verified.claims["oid"]
        .as_str()
        .or_else(|| verified.claims["sub"].as_str())
        .unwrap_or_default()
        .to_owned();
    Some(Principal::verified(
        object,
        Some(verified.tenant.id().to_owned()),
    ))
}

/// The media type of the request's `Content-Type`, in lowercase, without its parameters.
fn media_type(call: &Call<'_>) -> String {
    call.request
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// The form of the events that a topic accepts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Schema {
    /// An array of events in the Event Grid schema.
    EventGrid,
    /// `CloudEvents` 1.0 in the JSON format: one event, or an array of them.
    CloudEvent,
}

impl Schema {
    /// The name that Resource Manager gives the schema.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::EventGrid => "EventGridSchema",
            Self::CloudEvent => "CloudEventSchemaV1_0",
        }
    }
}

/// The events in the request's body, when all of them have `schema` and there are at most `most`.
///
/// Post events to custom topics answers `400` for an incorrect event format and `413` for an array
/// or an event that is too large.
pub(crate) fn events(call: &Call<'_>, schema: Schema, most: usize) -> Result<Vec<Value>, Response> {
    const ONE: &str = "application/cloudevents+json";
    const MANY: &str = "application/cloudevents-batch+json";
    if call.request.body().len() > MAX_BYTES {
        return Err(too_large(&format!(
            "The request body is larger than {MAX_BYTES} bytes."
        )));
    }
    let media = media_type(call);
    if schema == Schema::CloudEvent
        && ![ONE, MANY].contains(&media.as_str())
        && call.request.headers().contains_key("ce-specversion")
    {
        return Err(not_implemented(
            "Azure Double doesn't implement the binary content mode of CloudEvents, which sends an event's attributes in ce- headers. Send the event as application/cloudevents+json.",
        ));
    }
    let (single, served) = match schema {
        Schema::EventGrid => (false, media == "application/json"),
        Schema::CloudEvent => (media == ONE, media == ONE || media == MANY),
    };
    if !served {
        let expected = match schema {
            Schema::EventGrid => "application/json".to_owned(),
            Schema::CloudEvent => format!("{ONE} or {MANY}"),
        };
        return Err(bad_request(&format!(
            "The topic's input schema is {}, which takes the content type {expected}, and the request sent '{media}'.",
            schema.name()
        )));
    }
    let body = serde_json::from_slice(call.request.body())
        .map_err(|problem| bad_request(&format!("The request body isn't JSON: {problem}.")))?;
    let events = match body {
        Value::Array(events) if !single => events,
        event @ Value::Object(_) if single => vec![event],
        _ => {
            return Err(bad_request(&format!(
                "The content type '{media}' takes {}.",
                if single {
                    "one JSON object"
                } else {
                    "a JSON array of events"
                }
            )));
        }
    };
    if events.len() > most {
        return Err(too_large(&format!(
            "The request has {} events, and Event Grid takes at most {most}.",
            events.len()
        )));
    }
    for (index, event) in events.iter().enumerate() {
        check(event, schema).map_err(|problem| {
            bad_request(&format!(
                "Event {index} doesn't match the topic's input schema {}: {problem}.",
                schema.name()
            ))
        })?;
    }
    Ok(events)
}

fn too_large(message: &str) -> Response {
    error(StatusCode::PAYLOAD_TOO_LARGE, "PayloadTooLarge", message)
}

/// Checks the members that `schema` requires: those of the
/// [Event Grid event schema](https://learn.microsoft.com/azure/event-grid/event-schema), or the
/// required attributes of a `CloudEvent` 1.0, none of which may be empty
/// (<https://github.com/cloudevents/spec/blob/v1.0.2/cloudevents/spec.md#required-attributes>).
fn check(event: &Value, schema: Schema) -> Result<(), String> {
    let (required, filled): (&[&str], &[&str]) = match schema {
        Schema::EventGrid => (&["id", "subject", "eventType", "eventTime"], &[]),
        Schema::CloudEvent => (
            &["id", "source", "type", "specversion"],
            &["id", "source", "type"],
        ),
    };
    if let Some(member) = required.iter().find(|member| !event[**member].is_string()) {
        return Err(format!("it needs the string {member}"));
    }
    if let Some(member) = filled.iter().find(|member| event[**member] == "") {
        return Err(format!("{member} is empty"));
    }
    if schema == Schema::CloudEvent && event["specversion"] != "1.0" {
        return Err("specversion isn't 1.0".to_owned());
    }
    if schema == Schema::EventGrid && event.get("data").is_none() {
        return Err("it needs data".to_owned());
    }
    Ok(())
}

/// Gives `events`, in the Event Grid schema, the members that Event Grid stamps on an event that
/// leaves them out: the topic's ID as `topic`, an empty `dataVersion`, and `1` as
/// `metadataVersion`. Refuses an event that has another topic or `metadataVersion`, as the
/// [event schema](https://learn.microsoft.com/azure/event-grid/event-schema) says. The schema lets
/// an event leave out `dataVersion`, which the 2018-01-01 specification requires.
pub(crate) fn stamp(events: &mut [Value], topic: &str) -> Result<(), Response> {
    for (index, event) in events.iter_mut().enumerate() {
        for (member, value, fixed) in [
            ("topic", topic, true),
            ("dataVersion", "", false),
            ("metadataVersion", "1", true),
        ] {
            let problem = match event.get(member) {
                None => {
                    event[member] = json!(value);
                    continue;
                }
                Some(Value::String(sent)) if !fixed || sent == value => continue,
                Some(Value::String(_)) => format!("isn't '{value}'"),
                Some(_) => "isn't a string".to_owned(),
            };
            return Err(bad_request(&format!(
                "Event {index} doesn't match the topic's input schema EventGridSchema: {member} {problem}."
            )));
        }
    }
    Ok(())
}
