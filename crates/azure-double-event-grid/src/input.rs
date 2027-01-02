//! Reads the bodies of the requests that write a topic, a namespace, or an event subscription, and
//! refuses by name what the service can't honor.

use std::ops::RangeInclusive;
use std::time::Duration;

use azure_double_provider::Response;
use azure_double_provider::duration::parse_long_duration;
use azure_double_provider::namespaces::{
    Neutral, invalid_content, is_properties, not_implemented, unserved,
};
use azure_double_provider::serde_json::{self, Value};

use crate::arm::Target;
use crate::wire::Schema;

/// The fields of a resource that only Azure writes, which a client sends back after it read them.
const READ_ONLY: [&str; 4] = ["id", "name", "type", "systemData"];

const DAY: u64 = 24 * 60 * 60;

/// The fields of a topic or a namespace that a body gives.
#[derive(Clone, Debug)]
pub(crate) struct Tracked {
    pub(crate) location: String,
    pub(crate) tags: Option<Value>,
}

/// How a subscription's queue delivers an event.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Delivery {
    pub(crate) lock: Duration,
    pub(crate) most: u64,
    /// The time to live, as the body wrote it and as a duration.
    pub(crate) lifetime: Option<(String, Duration)>,
}

/// A body that asks to write a resource, and the operation's name for a refusal.
struct Body {
    operation: &'static str,
    json: Value,
}

impl Body {
    /// Reads `body` as a write of `target`. `fields` are the members it may have next to
    /// `properties` and the read-only ones.
    fn read(
        operation: &'static str,
        target: &Target,
        body: &[u8],
        fields: &[&str],
    ) -> Result<Self, Response> {
        check_name(&target.name)?;
        let json: Value = serde_json::from_slice(body)
            .map_err(|problem| invalid_content(&format!("The body isn't JSON: {problem}.")))?;
        if !json.is_object() {
            return Err(invalid_content("The body must be a JSON object."));
        }
        if !is_properties(&json["properties"]) {
            return Err(invalid_content("The properties must be a JSON object."));
        }
        let known = [&READ_ONLY[..], &["properties"], fields].concat();
        if let Some(refused) = unserved(operation, &json, &[], &known) {
            return Err(refused);
        }
        let read = Self { operation, json };
        for (member, expected) in [
            ("id", &target.id),
            ("name", &target.name),
            ("type", &target.kind.to_owned()),
        ] {
            match &read.json[member] {
                Value::Null => {}
                Value::String(sent) if sent.eq_ignore_ascii_case(expected) => {}
                sent => {
                    return Err(invalid_content(&format!(
                        "The body's {member} is {sent}, and the path names '{expected}'."
                    )));
                }
            }
        }
        Ok(read)
    }

    fn properties(&self) -> &Value {
        &self.json["properties"]
    }

    /// Refuses a property that isn't in `known` and doesn't have its value in `defaults`.
    fn only(&self, defaults: &[(&str, Neutral)], known: &[&str]) -> Result<(), Response> {
        unserved(self.operation, self.properties(), defaults, known).map_or(Ok(()), Err)
    }

    fn tracked(&self) -> Result<Tracked, Response> {
        let location = self.json["location"]
            .as_str()
            .filter(|location| !location.trim().is_empty())
            .ok_or_else(|| {
                invalid_content(&format!("{} needs the string location.", self.operation))
            })?;
        let tags = match &self.json["tags"] {
            Value::Null => None,
            Value::Object(tags) if tags.values().all(Value::is_string) => {
                Some(self.json["tags"].clone())
            }
            _ => return Err(invalid_content("The tags must be an object of strings.")),
        };
        Ok(Tracked {
            location: location.to_owned(),
            tags,
        })
    }
}

/// Reads a `Topics_CreateOrUpdate` body: the topic's fields, and its input schema when the body
/// names one.
pub(crate) fn topic(target: &Target, body: &[u8]) -> Result<(Tracked, Option<Schema>), Response> {
    let body = Body::read("Topics_CreateOrUpdate", target, body, &["location", "tags"])?;
    body.only(
        &[
            ("publicNetworkAccess", Neutral::Text("Enabled")),
            ("disableLocalAuth", Neutral::Flag(false)),
            ("minimumTlsVersionAllowed", Neutral::Text("1.2")),
        ],
        &[
            "inputSchema",
            "provisioningState",
            "endpoint",
            "metricResourceId",
        ],
    )?;
    let schema = match &body.properties()["inputSchema"] {
        Value::Null => None,
        Value::String(name) => Some(
            [Schema::EventGrid, Schema::CloudEvent]
                .into_iter()
                .find(|schema| schema.name() == name)
                .ok_or_else(|| {
                    not_implemented(&format!(
                        "Azure Double doesn't implement Topics_CreateOrUpdate with the inputSchema {name}; use EventGridSchema or CloudEventSchemaV1_0."
                    ))
                })?,
        ),
        _ => return Err(invalid_content("The inputSchema must be a string.")),
    };
    Ok((body.tracked()?, schema))
}

/// Reads a `Namespaces_CreateOrUpdate` body.
pub(crate) fn namespace(target: &Target, body: &[u8]) -> Result<Tracked, Response> {
    const OPERATION: &str = "Namespaces_CreateOrUpdate";
    let body = Body::read(OPERATION, target, body, &["location", "tags", "sku"])?;
    let sku = &body.json["sku"];
    if !is_properties(sku) {
        return Err(invalid_content("The sku must be a JSON object."));
    }
    let standard = [
        ("name", Neutral::Text("Standard")),
        ("capacity", Neutral::Number(1)),
    ];
    if let Some(refused) = unserved(OPERATION, sku, &standard, &[]) {
        return Err(refused);
    }
    body.only(
        &[
            ("publicNetworkAccess", Neutral::Text("Enabled")),
            ("minimumTlsVersionAllowed", Neutral::Text("1.2")),
            ("isZoneRedundant", Neutral::Flag(false)),
        ],
        &["provisioningState", "topicsConfiguration"],
    )?;
    // A client sends back the host name it read. Any other setting of the topics has no behavior.
    let topics = &body.properties()["topicsConfiguration"];
    if !is_properties(topics) {
        return Err(invalid_content(
            "The topicsConfiguration must be a JSON object.",
        ));
    }
    if let Some(refused) = unserved(OPERATION, topics, &[], &["hostname"]) {
        return Err(refused);
    }
    body.tracked()
}

/// Reads a `NamespaceTopics_CreateOrUpdate` body: the days the topic keeps an event. The
/// specification allows one day, and
/// [Azure's retry documentation](https://learn.microsoft.com/azure/event-grid/namespace-delivery-retry)
/// seven.
pub(crate) fn namespace_topic(target: &Target, body: &[u8]) -> Result<u64, Response> {
    let body = Body::read("NamespaceTopics_CreateOrUpdate", target, body, &[])?;
    body.only(
        &[
            ("publisherType", Neutral::Text("Custom")),
            ("inputSchema", Neutral::Text("CloudEventSchemaV1_0")),
        ],
        &["provisioningState", "eventRetentionInDays"],
    )?;
    within(body.properties(), "eventRetentionInDays", 1, 1..=7)
}

/// Reads a `NamespaceTopicEventSubscriptions_CreateOrUpdate` body: how the subscription's queue
/// delivers.
pub(crate) fn subscription(target: &Target, body: &[u8]) -> Result<Delivery, Response> {
    const OPERATION: &str = "NamespaceTopicEventSubscriptions_CreateOrUpdate";
    let body = Body::read(OPERATION, target, body, &[])?;
    body.only(
        &[("eventDeliverySchema", Neutral::Text("CloudEventSchemaV1_0"))],
        &["provisioningState", "deliveryConfiguration"],
    )?;
    let delivery = &body.properties()["deliveryConfiguration"];
    if !is_properties(delivery) {
        return Err(invalid_content(
            "The deliveryConfiguration must be a JSON object.",
        ));
    }
    if let Some(refused) = unserved(OPERATION, delivery, &[], &["deliveryMode", "queue"]) {
        return Err(refused);
    }
    match &delivery["deliveryMode"] {
        Value::String(mode) if mode == "Queue" => {}
        Value::String(_) | Value::Null => {
            return Err(not_implemented(&format!(
                "Azure Double implements {OPERATION} only with the deliveryMode Queue."
            )));
        }
        _ => return Err(invalid_content("The deliveryMode must be a string.")),
    }
    let queue = &delivery["queue"];
    if !is_properties(queue) {
        return Err(invalid_content("The queue must be a JSON object."));
    }
    let known = [
        "receiveLockDurationInSeconds",
        "maxDeliveryCount",
        "eventTimeToLive",
    ];
    if let Some(refused) = unserved(OPERATION, queue, &[], &known) {
        return Err(refused);
    }
    Ok(Delivery {
        lock: Duration::from_secs(within(queue, "receiveLockDurationInSeconds", 60, 60..=300)?),
        most: within(queue, "maxDeliveryCount", 10, 1..=10)?,
        lifetime: lifetime(&queue["eventTimeToLive"])?,
    })
}

/// A time to live of whole minutes, from one minute to seven days
/// (<https://learn.microsoft.com/azure/event-grid/namespace-delivery-retry>).
fn lifetime(value: &Value) -> Result<Option<(String, Duration)>, Response> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_str()
        .and_then(|text| Some((text.to_owned(), parse_long_duration(text)?)))
        .filter(|(_, time)| time.as_secs() % 60 == 0 && time.as_secs() <= 7 * DAY)
        .map(Some)
        .ok_or_else(|| {
            invalid_content(&format!(
                "The eventTimeToLive {value} isn't an ISO 8601 duration of whole minutes from PT1M to P7D."
            ))
        })
}

/// The whole number `name` of `object`, or `default` when it has none.
fn within(
    object: &Value,
    name: &str,
    default: u64,
    allowed: RangeInclusive<u64>,
) -> Result<u64, Response> {
    let value = &object[name];
    if value.is_null() {
        return Ok(default);
    }
    value
        .as_u64()
        .filter(|number| allowed.contains(number))
        .ok_or_else(|| {
            invalid_content(&format!(
                "The {name} {value} isn't a whole number from {} to {}.",
                allowed.start(),
                allowed.end()
            ))
        })
}

/// Refuses a name that isn't 3 to 50 letters, digits and hyphens
/// (<https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsofteventgrid>).
fn check_name(name: &str) -> Result<(), Response> {
    if (3..=50).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Ok(());
    }
    Err(invalid_content(&format!(
        "The name '{name}' isn't 3 to 50 letters, digits and hyphens."
    )))
}
