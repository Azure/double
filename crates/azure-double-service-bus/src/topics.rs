//! The Resource Manager operations on topics, their subscriptions, and the subscriptions' rules, at
//! api-version 2026-01-01. The paths and the bodies follow `topics.json`, `subscriptions.json` and
//! `Rules.json` of the pinned specification. The defaults, the refusals and the error texts are the
//! ones the acceptance scenarios recorded from Azure: `topic-resource`, `topic-refused-settings`,
//! `subscription-resource`, `subscription-refused-settings`, `rule-resource`, `default-rule`,
//! `names-and-recreate` and `basic-tier`.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use azure_double_provider::http::StatusCode;
use azure_double_provider::namespaces::{date_time, invalid_content, not_implemented, unserved};
use azure_double_provider::resources::decode;
use azure_double_provider::response::{self, error};
use azure_double_provider::{Call, Origins, Response, routes};
use azure_double_state::Precondition;
use serde_json::{Value, json};

use crate::bus::{Bus, Contents, Entity, Namespace, Queue, Topic, TopicContents, entity_key};
use crate::namespaces::{
    DUPLICATE_WINDOW, LOCK_DURATION, LONGEST_DUPLICATE_WINDOW, LONGEST_LOCK_DURATION,
    MAX_DELIVERY_COUNT, NO_LIMIT, SERVICE, SHORTEST_DUPLICATE_WINDOW, format_duration,
    missing_namespace, name_taken, parse_duration, read_properties,
};
use crate::rules::{self, DEFAULT_RULE, Rule};

routes! {
    /// Resource Manager requests for topics, subscriptions, and rules.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum TopicRoute<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}", operation = "Topics_CreateOrUpdate")]
        PutTopic { subscriptionId, resourceGroupName, namespaceName, topicName } = "service-bus-topic-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}", operation = "Topics_Get")]
        GetTopic { subscriptionId, resourceGroupName, namespaceName, topicName } = "service-bus-topic-get",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics", operation = "Topics_ListByNamespace")]
        ListTopics { subscriptionId, resourceGroupName, namespaceName } = "service-bus-topic-list",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}", operation = "Topics_Delete")]
        DeleteTopic { subscriptionId, resourceGroupName, namespaceName, topicName } = "service-bus-topic-delete",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}", operation = "Subscriptions_CreateOrUpdate")]
        PutSubscription { subscriptionId, resourceGroupName, namespaceName, topicName, subscriptionName } = "service-bus-subscription-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}", operation = "Subscriptions_Get")]
        GetSubscription { subscriptionId, resourceGroupName, namespaceName, topicName, subscriptionName } = "service-bus-subscription-get",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions", operation = "Subscriptions_ListByTopic")]
        ListSubscriptions { subscriptionId, resourceGroupName, namespaceName, topicName } = "service-bus-subscription-list",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}", operation = "Subscriptions_Delete")]
        DeleteSubscription { subscriptionId, resourceGroupName, namespaceName, topicName, subscriptionName } = "service-bus-subscription-delete",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules/{ruleName}", operation = "Rules_CreateOrUpdate")]
        PutRule { subscriptionId, resourceGroupName, namespaceName, topicName, subscriptionName, ruleName } = "service-bus-topic-rule-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules/{ruleName}", operation = "Rules_Get")]
        GetRule { subscriptionId, resourceGroupName, namespaceName, topicName, subscriptionName, ruleName } = "service-bus-topic-rule-get",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules", operation = "Rules_ListBySubscriptions")]
        ListRules { subscriptionId, resourceGroupName, namespaceName, topicName, subscriptionName } = "service-bus-topic-rule-list",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules/{ruleName}", operation = "Rules_Delete")]
        DeleteRule { subscriptionId, resourceGroupName, namespaceName, topicName, subscriptionName, ruleName } = "service-bus-topic-rule-delete",
    }
}

const TOPIC_TYPE: &str = "Microsoft.ServiceBus/namespaces/topics";
const SUBSCRIPTION_TYPE: &str = "Microsoft.ServiceBus/namespaces/topics/subscriptions";
const RULE_TYPE: &str = "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules";
/// The `accessedAt` of an entity that no client used, as `topic-resource` recorded it.
const NEVER: &str = "0001-01-01T00:00:00";
/// The sizes a topic of a Standard namespace may have, as `topic-refused-settings` recorded them.
const SIZES: [u64; 5] = [1024, 2048, 3072, 4096, 5120];
/// The longest name of a subscription or a rule, as `subscription-resource` and `rule-resource`
/// recorded it.
const LONGEST_NAME: usize = 50;
/// The shortest `autoDeleteOnIdle` Azure takes.
const SHORTEST_IDLE: Duration = Duration::from_secs(300);
const GATEWAY: &str = "MessagingGatewayBadRequest";
const GATEWAY_NOT_FOUND: &str = "MessagingGatewayNotFoundStatusCode";

/// The read-only properties a client can send back as it read them.
const READ_ONLY: [&str; 7] = [
    "accessedAt",
    "countDetails",
    "createdAt",
    "messageCount",
    "sizeInBytes",
    "subscriptionCount",
    "updatedAt",
];

/// The Azure role-based access control action that `route` requires.
pub(crate) fn action(route: TopicRoute<'_>) -> &'static str {
    match route {
        TopicRoute::PutTopic { .. } => "Microsoft.ServiceBus/namespaces/topics/write",
        TopicRoute::GetTopic { .. } | TopicRoute::ListTopics { .. } => {
            "Microsoft.ServiceBus/namespaces/topics/read"
        }
        TopicRoute::DeleteTopic { .. } => "Microsoft.ServiceBus/namespaces/topics/delete",
        TopicRoute::PutSubscription { .. } => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/write"
        }
        TopicRoute::GetSubscription { .. } | TopicRoute::ListSubscriptions { .. } => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/read"
        }
        TopicRoute::DeleteSubscription { .. } => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/delete"
        }
        TopicRoute::PutRule { .. } => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules/write"
        }
        TopicRoute::GetRule { .. } | TopicRoute::ListRules { .. } => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules/read"
        }
        TopicRoute::DeleteRule { .. } => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules/delete"
        }
    }
}

impl<'a> TopicRoute<'a> {
    /// The namespace, topic, subscription, and rule that the path names, each empty when the path
    /// doesn't name one. The topic, subscription, and rule are as the client escaped them.
    const fn names(self) -> [&'a str; 4] {
        match self {
            Self::ListTopics {
                namespaceName: namespace,
                ..
            } => [namespace, "", "", ""],
            Self::PutTopic {
                namespaceName: namespace,
                topicName: topic,
                ..
            }
            | Self::GetTopic {
                namespaceName: namespace,
                topicName: topic,
                ..
            }
            | Self::DeleteTopic {
                namespaceName: namespace,
                topicName: topic,
                ..
            }
            | Self::ListSubscriptions {
                namespaceName: namespace,
                topicName: topic,
                ..
            } => [namespace, topic, "", ""],
            Self::PutSubscription {
                namespaceName: namespace,
                topicName: topic,
                subscriptionName: subscription,
                ..
            }
            | Self::GetSubscription {
                namespaceName: namespace,
                topicName: topic,
                subscriptionName: subscription,
                ..
            }
            | Self::DeleteSubscription {
                namespaceName: namespace,
                topicName: topic,
                subscriptionName: subscription,
                ..
            }
            | Self::ListRules {
                namespaceName: namespace,
                topicName: topic,
                subscriptionName: subscription,
                ..
            } => [namespace, topic, subscription, ""],
            Self::PutRule {
                namespaceName: namespace,
                topicName: topic,
                subscriptionName: subscription,
                ruleName: rule,
                ..
            }
            | Self::GetRule {
                namespaceName: namespace,
                topicName: topic,
                subscriptionName: subscription,
                ruleName: rule,
                ..
            }
            | Self::DeleteRule {
                namespaceName: namespace,
                topicName: topic,
                subscriptionName: subscription,
                ruleName: rule,
                ..
            } => [namespace, topic, subscription, rule],
        }
    }

    /// The namespace that the path names.
    pub(crate) const fn namespace(self) -> &'a str {
        self.names()[0]
    }
}

/// Answers a request on a topic, a subscription or a rule of `namespace`.
pub(crate) fn handle(
    bus: &Bus,
    namespace: &Namespace,
    call: &Call<'_>,
    route: TopicRoute<'_>,
) -> Response {
    // A client escapes a name in the path, as Azure.ResourceManager.ServiceBus sends `$Default` as
    // `%24Default`, and the entity is the name it escapes.
    let [_, topic, subscription, rule] = route.names().map(decode);
    let body = call.request.body();
    let (topic, subscription, rule) = (topic.as_str(), subscription.as_str(), rule.as_str());
    match route {
        TopicRoute::PutTopic { .. } => put_topic(bus, namespace, topic, body),
        TopicRoute::GetTopic { .. } => get_topic(bus, namespace, topic),
        TopicRoute::ListTopics { .. } => list_topics(bus, namespace),
        TopicRoute::DeleteTopic { .. } => {
            deleted(bus.delete(&entity_key(namespace, topic), |entity| {
                matches!(entity, Entity::Topic(_))
            }))
        }
        TopicRoute::PutSubscription { .. } => {
            put_subscription(bus, namespace, topic, subscription, body, call.origins)
        }
        TopicRoute::GetSubscription { .. } => get_subscription(bus, namespace, topic, subscription),
        TopicRoute::ListSubscriptions { .. } => list_subscriptions(bus, namespace, topic),
        TopicRoute::DeleteSubscription { .. } => {
            delete_subscription(bus, namespace, topic, subscription)
        }
        TopicRoute::PutRule { .. } => put_rule(bus, namespace, topic, subscription, rule, body),
        TopicRoute::GetRule { .. } => get_rule(bus, namespace, topic, subscription, rule),
        TopicRoute::ListRules { .. } => list_rules(bus, namespace, topic, subscription),
        TopicRoute::DeleteRule { .. } => delete_rule(bus, namespace, topic, subscription, rule),
    }
}

fn gateway(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, GATEWAY, message)
}

fn missing_topic() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "EntityNotFound",
        "Topic does not exist",
    )
}

fn missing_subscription() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "SubscriptionNotFound",
        "Subscription does not exist",
    )
}

/// `200` for a delete that removed something, and `204` for one that found nothing.
fn deleted(found: bool) -> Response {
    let mut answer = Response::default();
    *answer.status_mut() = if found {
        StatusCode::OK
    } else {
        StatusCode::NO_CONTENT
    };
    answer
}

/// Refuses a property that neither `known` nor the read-only ones name.
fn unknown(operation: &str, properties: &Value, known: &[&str]) -> Option<Response> {
    let known: Vec<&str> = known.iter().chain(&READ_ONLY).copied().collect();
    unserved(operation, properties, &[], &known)
}

/// The value of `name`, unless it is missing or null.
fn setting<'a>(properties: &'a Value, name: &str) -> Option<&'a Value> {
    properties.get(name).filter(|value| !value.is_null())
}

fn flag(properties: &Value, name: &str, default: bool) -> Result<bool, Response> {
    match properties.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(invalid_content(&format!(
            "The {name} must be true or false."
        ))),
    }
}

/// A time to live that is no limit (`None`) unless the property names a shorter one.
fn time_to_live(properties: &Value, name: &str) -> Result<Option<Duration>, Response> {
    match properties.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text == NO_LIMIT => Ok(None),
        Some(Value::String(text)) => parse_long_duration(text).map(Some).ok_or_else(|| {
            invalid_content(&format!(
                "The {name} '{text}' isn't an ISO 8601 duration, such as PT1H or P1D."
            ))
        }),
        Some(_) => Err(invalid_content(&format!(
            "The {name} must be an ISO 8601 duration."
        ))),
    }
}

/// Reads an ISO 8601 duration of whole days, hours, minutes and seconds, such as `P1DT2H` or
/// `PT90S`.
pub(crate) fn parse_long_duration(text: &str) -> Option<Duration> {
    let rest = text.strip_prefix('P')?;
    let (days, time) = match rest.split_once('T') {
        Some((days, time)) => (days, Some(time)),
        None => (rest, None),
    };
    let mut seconds = 0u64;
    if !days.is_empty() {
        let days = days.strip_suffix('D')?;
        if days.is_empty() || !days.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        seconds = days.parse::<u64>().ok()?.checked_mul(86_400)?;
    }
    if let Some(time) = time {
        seconds = seconds.checked_add(parse_duration(&format!("PT{time}"))?.as_secs())?;
    }
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

/// Writes a duration as ISO 8601 with whole days, as Azure writes one, such as `P1DT2H`.
pub(crate) fn format_long_duration(duration: Option<Duration>) -> String {
    let Some(duration) = duration else {
        return NO_LIMIT.to_owned();
    };
    let total = duration.as_secs();
    let (days, rest) = (total / 86_400, total % 86_400);
    let mut text = String::from("P");
    if days > 0 {
        let _ = write!(text, "{days}D");
    }
    if rest > 0 || days == 0 {
        text.push_str(&format_duration(Duration::from_secs(rest))[1..]);
    }
    text
}

/// A `0` count of each kind of message, as a new entity's `countDetails` has them.
fn count_details(active: usize, dead: usize, scheduled: usize) -> Value {
    json!({
        "activeMessageCount": active,
        "deadLetterMessageCount": dead,
        "scheduledMessageCount": scheduled,
        "transferMessageCount": 0,
        "transferDeadLetterMessageCount": 0,
    })
}

// ---- Topics ----

/// The properties of a topic that `put_topic` reads.
const TOPIC_KNOWN: [&str; 11] = [
    "defaultMessageTimeToLive",
    "maxSizeInMegabytes",
    "requiresDuplicateDetection",
    "duplicateDetectionHistoryTimeWindow",
    "enableBatchedOperations",
    "supportOrdering",
    "autoDeleteOnIdle",
    "enablePartitioning",
    "enableExpress",
    "maxMessageSizeInKilobytes",
    "status",
];

/// Whether Service Bus takes `name` for an entity: letters, digits, periods, hyphens and
/// underscores, which Microsoft documents in [Service Bus naming
/// rules](https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftservicebus).
fn is_entity_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
}

fn read_topic(
    namespace: &Namespace,
    name: &str,
    body: &[u8],
    now: SystemTime,
) -> Result<Topic, Response> {
    if namespace.sku == "Basic" {
        let refusal = format!(
            "Cannot operate on type Topic because the namespace '{}' is using 'Basic' tier.",
            namespace.name
        );
        return Err(gateway(&format!(
            "SubCode=40000. {refusal} ExceptionDescription: {refusal}"
        )));
    }
    if !is_entity_name(name) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "InvalidEntityName",
            &format!("EntityName '{name}' is Invalid."),
        ));
    }
    let properties = read_properties(body, "topic")?;
    if let Some(refused) = unknown("Topics_CreateOrUpdate", &properties, &TOPIC_KNOWN) {
        return Err(refused);
    }
    if properties
        .get("maxMessageSizeInKilobytes")
        .is_some_and(|value| !value.is_null())
    {
        return Err(gateway("SubCode=40000. Bad Request."));
    }
    match setting(&properties, "status") {
        None => {}
        Some(status) if status == "Active" => {}
        Some(status) if status == "ReceiveDisabled" => {
            let refusal = format!(
                "Entity 'Status' cannot be set to 'ReceiveDisabled' for '{}:Topic:{name}'.",
                namespace.name
            );
            return Err(gateway(&format!(
                "SubCode=40000. {refusal} ExceptionDescription: {refusal}"
            )));
        }
        Some(status) => {
            return Err(not_implemented(&format!(
                "Azure Double doesn't implement Topics_CreateOrUpdate with the status {status}."
            )));
        }
    }
    idle(&properties, "Topics_CreateOrUpdate")?;
    for name in ["enablePartitioning", "enableExpress"] {
        if flag(&properties, name, false)? {
            return Err(not_implemented(&format!(
                "Azure Double doesn't implement Topics_CreateOrUpdate with {name} true."
            )));
        }
    }
    let max_size_megabytes = match properties.get("maxSizeInMegabytes") {
        None | Some(Value::Null) => 1024,
        Some(value) => match value.as_u64() {
            Some(size) if SIZES.contains(&size) => size,
            _ => {
                return Err(gateway(&format!(
                    "SubCode=40000. The specified value {value} is invalid. The property MaxSizeInMegabytes, must be one of the following values: 1024;2048;3072;4096;5120."
                )));
            }
        },
    };
    let duplicate_window = match properties.get("duplicateDetectionHistoryTimeWindow") {
        None | Some(Value::Null) => DUPLICATE_WINDOW,
        Some(value) => match value.as_str().and_then(parse_long_duration) {
            Some(window)
                if (SHORTEST_DUPLICATE_WINDOW..=LONGEST_DUPLICATE_WINDOW).contains(&window) =>
            {
                window
            }
            _ => {
                return Err(invalid_content(&format!(
                    "The duplicateDetectionHistoryTimeWindow {value} isn't an ISO 8601 duration from 20 seconds to 7 days, such as PT10M."
                )));
            }
        },
    };
    Ok(Topic {
        id: format!("{}/topics/{name}", namespace.id),
        name: name.to_owned(),
        default_ttl: time_to_live(&properties, "defaultMessageTimeToLive")?,
        max_size_megabytes,
        requires_duplicate_detection: flag(&properties, "requiresDuplicateDetection", false)?,
        duplicate_window,
        enable_batched_operations: flag(&properties, "enableBatchedOperations", true)?,
        support_ordering: flag(&properties, "supportOrdering", true)?,
        created: now,
        updated: now,
    })
}

/// Refuses an `autoDeleteOnIdle` other than no limit: Azure refuses one shorter than five minutes,
/// and Azure Double has no behavior for a longer one.
fn idle(properties: &Value, operation: &str) -> Result<(), Response> {
    let Some(value) = setting(properties, "autoDeleteOnIdle") else {
        return Ok(());
    };
    let Some(text) = value.as_str() else {
        return Err(invalid_content(
            "The autoDeleteOnIdle must be an ISO 8601 duration, such as PT1H.",
        ));
    };
    if text == NO_LIMIT {
        return Ok(());
    }
    match parse_long_duration(text) {
        Some(idle) if idle < SHORTEST_IDLE => {
            let seconds = idle.as_secs();
            let actual = format!(
                "{:02}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            );
            let refusal = format!(
                "The value supplied must be between 00:05:00 and 10675199.02:48:05.4775807. Parameter name: AutoDeleteOnIdle Actual value was {actual}."
            );
            Err(gateway(&format!(
                "SubCode=40000. {refusal} ExceptionDescription: {refusal}"
            )))
        }
        _ => Err(not_implemented(&format!(
            "Azure Double doesn't implement {operation} with an autoDeleteOnIdle of '{text}'."
        ))),
    }
}

pub(crate) fn put_topic(bus: &Bus, namespace: &Namespace, name: &str, body: &[u8]) -> Response {
    let now = bus.clock.now();
    let topic = match read_topic(namespace, name, body, now) {
        Ok(topic) => topic,
        Err(refused) => return refused,
    };
    let key = entity_key(namespace, name);
    loop {
        let current = bus.entities.get(&key);
        let (next, condition) = match &current {
            Some(entry) => {
                let Entity::Topic(existing) = &*entry.value else {
                    return name_taken();
                };
                let old = &existing.topic;
                if old.requires_duplicate_detection != topic.requires_duplicate_detection {
                    return gateway(
                        "SubCode=40000. The value for the requires duplicate detection property of an existing Topic cannot be changed.",
                    );
                }
                let mut next = existing.clone();
                next.topic = Arc::new(Topic {
                    created: old.created,
                    ..topic.clone()
                });
                (next, Precondition::Matches(entry.version))
            }
            None => (TopicContents::new(topic.clone()), Precondition::Absent),
        };
        let document = topic_document(&next, name, &namespace.location);
        if bus
            .entities
            .put(&key, Entity::Topic(next), condition)
            .is_ok()
        {
            return if bus.keeps(&key) {
                response::json(StatusCode::OK, &document)
            } else {
                missing_namespace(&namespace.name)
            };
        }
    }
}

fn get_topic(bus: &Bus, namespace: &Namespace, name: &str) -> Response {
    bus.topic_contents(&entity_key(namespace, name))
        .map_or_else(missing_topic, |contents| {
            response::json(
                StatusCode::OK,
                &topic_document(&contents, name, &namespace.location),
            )
        })
}

fn list_topics(bus: &Bus, namespace: &Namespace) -> Response {
    let prefix = entity_key(namespace, "");
    let mut topics: Vec<_> = bus
        .entities
        .snapshot()
        .iter()
        .filter(|(key, _)| key.starts_with(&prefix))
        .filter_map(|(key, entry)| match &*entry.value {
            Entity::Topic(contents) => {
                let document = topic_document(contents, &contents.topic.name, &namespace.location);
                Some((key.to_owned(), document))
            }
            Entity::Queue(_) => None,
        })
        .collect();
    topics.sort_by(|left, right| left.0.cmp(&right.0));
    let value: Vec<_> = topics.into_iter().map(|(_, document)| document).collect();
    response::json(StatusCode::OK, &json!({ "value": value }))
}

/// The topic as Resource Manager returns it, named `name` as the request spelled it.
fn topic_document(contents: &TopicContents, name: &str, location: &str) -> Value {
    let topic = &contents.topic;
    let id = topic
        .id
        .rsplit_once('/')
        .map_or(topic.id.as_str(), |(parent, _)| parent);
    json!({
        "id": format!("{id}/{name}"),
        "name": name,
        "type": TOPIC_TYPE,
        "location": location,
        "properties": {
            "maxMessageSizeInKilobytes": 256,
            "defaultMessageTimeToLive": format_long_duration(topic.default_ttl),
            "maxSizeInMegabytes": topic.max_size_megabytes,
            "requiresDuplicateDetection": topic.requires_duplicate_detection,
            "duplicateDetectionHistoryTimeWindow": format_duration(topic.duplicate_window),
            "enableBatchedOperations": topic.enable_batched_operations,
            "sizeInBytes": 0,
            "status": "Active",
            "supportOrdering": topic.support_ordering,
            "autoDeleteOnIdle": NO_LIMIT,
            "enablePartitioning": false,
            "enableExpress": false,
            "createdAt": date_time(topic.created),
            "updatedAt": date_time(topic.updated),
            "accessedAt": NEVER,
            "subscriptionCount": contents.subscriptions.len(),
            "countDetails": count_details(0, 0, 0),
        },
    })
}

// ---- Subscriptions ----

const SUBSCRIPTION_KNOWN: [&str; 14] = [
    "lockDuration",
    "requiresSession",
    "defaultMessageTimeToLive",
    "deadLetteringOnMessageExpiration",
    "deadLetteringOnFilterEvaluationExceptions",
    "maxDeliveryCount",
    "enableBatchedOperations",
    "isClientAffine",
    "autoDeleteOnIdle",
    "status",
    "forwardTo",
    "forwardDeadLetteredMessagesTo",
    "clientAffineProperties",
    "duplicateDetectionHistoryTimeWindow",
];

/// The characters that stay as they are in the address of an entity, which Azure quotes in the
/// refusal of a name.
fn quoted(name: &str) -> String {
    let mut text = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&byte) {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

#[expect(clippy::too_many_lines, reason = "each setting's refusal is one step")]
fn read_subscription(
    bus: &Bus,
    namespace: &Namespace,
    topic: &Topic,
    name: &str,
    body: &[u8],
    origins: &Origins,
) -> Result<Queue, Response> {
    if name.chars().count() > LONGEST_NAME {
        return Err(gateway("Value cannot be null. Parameter name: entityInfo."));
    }
    if !is_entity_name(name) {
        let document = SERVICE.document(namespace, origins);
        let endpoint = document["properties"]["serviceBusEndpoint"]
            .as_str()
            .unwrap_or_default();
        let host = endpoint
            .trim_start_matches("https://")
            .split([':', '/'])
            .next()
            .unwrap_or_default();
        return Err(gateway(&format!(
            "'sb://{host}/{}/subscriptions/{}?api-version=2024-05' contains character(s) that is not allowed by Service Bus. Entity segments can contain only letters, numbers, periods (.), hyphens (-), and underscores (_).",
            topic.name,
            quoted(name)
        )));
    }
    let properties = read_properties(body, "subscription")?;
    if let Some(refused) = unknown(
        "Subscriptions_CreateOrUpdate",
        &properties,
        &SUBSCRIPTION_KNOWN,
    ) {
        return Err(refused);
    }
    if flag(&properties, "requiresSession", false)? {
        if bus.subscription(namespace, &topic.name, name).is_some() {
            return Err(gateway(
                "BR0012The value for the RequiresSession property of an existing Subscription cannot be changed.",
            ));
        }
        return Err(not_implemented(
            "Azure Double doesn't implement Subscriptions_CreateOrUpdate with requiresSession true.",
        ));
    }
    if flag(&properties, "isClientAffine", false)? {
        return Err(gateway(
            "Client-Affine subscriptions are not supported in the current tier. Parameter name: IsClientAffine.",
        ));
    }
    let lock_duration = match properties.get("lockDuration") {
        None | Some(Value::Null) => LOCK_DURATION,
        Some(value) => match value.as_str().and_then(parse_long_duration) {
            Some(duration) if duration <= LONGEST_LOCK_DURATION => duration,
            Some(_) => {
                return Err(gateway(
                    "The supplied lock time exceeds the allowed maximum of '5' minutes.",
                ));
            }
            None => {
                return Err(invalid_content(&format!(
                    "The lockDuration {value} isn't an ISO 8601 duration, such as PT30S."
                )));
            }
        },
    };
    let max_delivery_count = match properties.get("maxDeliveryCount") {
        None | Some(Value::Null) => MAX_DELIVERY_COUNT,
        Some(value) => match value.as_u64().and_then(|count| u32::try_from(count).ok()) {
            Some(count) if count > 0 => count,
            _ => {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "InvalidResourceDefinitionBadRequest",
                    "Error mapping types. Mapping types: SubscriptionArmDescription -> SubscriptionDescription Microsoft.AzureMessaging.ResourceProvider.Gateway.ArmEntities.ServiceBus.V202401.SubscriptionArmDescription -> Microsoft.ServiceBus.Messaging.SubscriptionDescription Type Map configurati",
                ));
            }
        },
    };
    match setting(&properties, "status") {
        None => {}
        Some(status) if status == "Active" => {}
        Some(status) => {
            return Err(not_implemented(&format!(
                "Azure Double doesn't implement Subscriptions_CreateOrUpdate with the status {status}."
            )));
        }
    }
    for forward in [
        "forwardTo",
        "forwardDeadLetteredMessagesTo",
        "clientAffineProperties",
    ] {
        let set = match properties.get(forward) {
            None | Some(Value::Null) => false,
            Some(Value::String(text)) => !text.is_empty(),
            Some(_) => true,
        };
        if set {
            return Err(not_implemented(&format!(
                "Azure Double doesn't implement Subscriptions_CreateOrUpdate with {forward}."
            )));
        }
    }
    idle(&properties, "Subscriptions_CreateOrUpdate")?;
    let now = bus.clock.now();
    Ok(Queue {
        id: format!("{}/subscriptions/{name}", topic.id),
        name: name.to_owned(),
        lock_duration,
        max_delivery_count,
        dead_letter_on_expiry: flag(&properties, "deadLetteringOnMessageExpiration", false)?,
        requires_duplicate_detection: false,
        duplicate_window: DUPLICATE_WINDOW,
        default_ttl: time_to_live(&properties, "defaultMessageTimeToLive")?,
        dead_letter_on_filter_exceptions: flag(
            &properties,
            "deadLetteringOnFilterEvaluationExceptions",
            true,
        )?,
        enable_batched_operations: flag(&properties, "enableBatchedOperations", true)?,
        created: now,
        updated: now,
    })
}

/// Creates the subscription `name` with the rule `$Default`, or gives the subscription that exists
/// the settings of the request. No run recorded what Azure does with the locks and the open receivers
/// of a subscription when an update changes a setting, so that update is refused while there are any.
pub(crate) fn put_subscription(
    bus: &Bus,
    namespace: &Namespace,
    topic: &str,
    name: &str,
    body: &[u8],
    origins: &Origins,
) -> Response {
    let key = entity_key(namespace, topic);
    let Some(found) = bus.topic(namespace, topic) else {
        return error(
            StatusCode::NOT_FOUND,
            GATEWAY_NOT_FOUND,
            "The incoming request is not recognized as a namespace policy put request.",
        );
    };
    let queue = match read_subscription(bus, namespace, &found, name, body, origins) {
        Ok(queue) => queue,
        Err(refused) => return refused,
    };
    let lower = name.to_ascii_lowercase();
    let changed = bus.change_topic(&key, |contents, now, _| {
        let subscriptions = Arc::make_mut(&mut contents.subscriptions);
        if let Some(existing) = subscriptions.get_mut(&lower) {
            let old = &existing.queue;
            let same = Queue {
                id: old.id.clone(),
                name: old.name.clone(),
                created: old.created,
                updated: old.updated,
                ..queue.clone()
            };
            if same != **old {
                let next = Queue {
                    created: old.created,
                    ..queue.clone()
                };
                // The old limit still applies to a delivery that failed before the update.
                existing.sweep(now, false);
                if existing.is_in_use() {
                    return Err(not_implemented(
                        "Azure Double doesn't implement Subscriptions_CreateOrUpdate with a changed setting while a receiver is open or a message is locked.",
                    ));
                }
                existing.queue = Arc::new(next);
            }
        } else {
            let mut created = Contents::new(queue.clone());
            created.rules = Arc::new(vec![Rule::default_rule(now)]);
            subscriptions.insert(lower.clone(), created);
        }
        Ok(subscriptions
            .get(&lower)
            .map(|contents| subscription_document(contents, name, &namespace.location)))
    });
    match changed.transpose().map(Option::flatten) {
        Err(refused) => refused,
        Ok(Some(document)) => response::json(StatusCode::OK, &document),
        Ok(None) => error(
            StatusCode::NOT_FOUND,
            GATEWAY_NOT_FOUND,
            "The incoming request is not recognized as a namespace policy put request.",
        ),
    }
}

/// The subscription `name` of the topic `topic`, with what's in it, after the scheduled messages
/// that are due reach it.
fn subscription_contents(
    bus: &Bus,
    namespace: &Namespace,
    topic: &str,
    name: &str,
) -> Option<Contents> {
    let lower = name.to_ascii_lowercase();
    bus.change_topic(&entity_key(namespace, topic), |contents, _, _| {
        contents.subscriptions.get(&lower).cloned()
    })
    .flatten()
}

fn get_subscription(bus: &Bus, namespace: &Namespace, topic: &str, name: &str) -> Response {
    subscription_contents(bus, namespace, topic, name).map_or_else(missing_subscription, |found| {
        response::json(
            StatusCode::OK,
            &subscription_document(&found, name, &namespace.location),
        )
    })
}

fn list_subscriptions(bus: &Bus, namespace: &Namespace, topic: &str) -> Response {
    let value: Vec<Value> = bus
        .change_topic(&entity_key(namespace, topic), |contents, _, _| {
            contents
                .subscriptions
                .values()
                .map(|contents| {
                    subscription_document(contents, &contents.queue.name, &namespace.location)
                })
                .collect()
        })
        .unwrap_or_default();
    response::json(StatusCode::OK, &json!({ "value": value }))
}

pub(crate) fn delete_subscription(
    bus: &Bus,
    namespace: &Namespace,
    topic: &str,
    name: &str,
) -> Response {
    let lower = name.to_ascii_lowercase();
    let removed = bus.change_topic(&entity_key(namespace, topic), |contents, _, _| {
        if contents.subscriptions.contains_key(&lower) {
            Arc::make_mut(&mut contents.subscriptions).remove(&lower);
            true
        } else {
            false
        }
    });
    deleted(removed.unwrap_or(false))
}

/// The subscription as Resource Manager returns it, named `name` as the request spelled it.
fn subscription_document(contents: &Contents, name: &str, location: &str) -> Value {
    let queue = &contents.queue;
    let parent = queue
        .id
        .rsplit_once('/')
        .map_or(queue.id.as_str(), |(parent, _)| parent);
    let (active, dead, scheduled) = contents.counts();
    json!({
        "id": format!("{parent}/{name}"),
        "name": name,
        "type": SUBSCRIPTION_TYPE,
        "location": location,
        "properties": {
            "isClientAffine": false,
            "lockDuration": format_duration(queue.lock_duration),
            "requiresSession": false,
            "defaultMessageTimeToLive": format_long_duration(queue.default_ttl),
            "deadLetteringOnMessageExpiration": queue.dead_letter_on_expiry,
            "deadLetteringOnFilterEvaluationExceptions": queue.dead_letter_on_filter_exceptions,
            "messageCount": active + dead + scheduled,
            "maxDeliveryCount": queue.max_delivery_count,
            "status": "Active",
            "enableBatchedOperations": queue.enable_batched_operations,
            "createdAt": date_time(queue.created),
            "updatedAt": date_time(queue.updated),
            "accessedAt": NEVER,
            "countDetails": count_details(active, dead, scheduled),
            "autoDeleteOnIdle": NO_LIMIT,
        },
    })
}

// ---- Rules ----

fn put_rule(
    bus: &Bus,
    namespace: &Namespace,
    topic: &str,
    subscription: &str,
    name: &str,
    body: &[u8],
) -> Response {
    if name.chars().count() > LONGEST_NAME {
        return gateway(
            "The entity name 'Rule' cannot exceed '50' characters. Parameter name: entityName.",
        );
    }
    let missing = || {
        error(
            StatusCode::NOT_FOUND,
            GATEWAY_NOT_FOUND,
            &format!(
                "The messaging entity '{}:Topic:{topic}|{subscription}|{name}' could not be found.",
                namespace.name
            ),
        )
    };
    let properties = match read_properties(body, "rule") {
        Ok(properties) => properties,
        Err(refused) => return refused,
    };
    let rule = match rules::from_arm(name, &properties, bus.clock.now()) {
        Ok(rule) => rule,
        Err(refusal) => {
            let status = StatusCode::from_u16(refusal.status).unwrap_or(StatusCode::BAD_REQUEST);
            return error(status, refusal.code, &refusal.message);
        }
    };
    let document = rule_document(
        &rule,
        &subscription_id(namespace, topic, subscription),
        false,
        &namespace.location,
    );
    let lower = subscription.to_ascii_lowercase();
    let changed = bus.change_topic(&entity_key(namespace, topic), |contents, _, _| {
        let subscriptions = Arc::make_mut(&mut contents.subscriptions);
        let found = subscriptions.get_mut(&lower)?;
        let rules = Arc::make_mut(&mut found.rules);
        // A rule written through Resource Manager replaces `$Default`, and a write of `$Default`
        // itself leaves none, as the `default-rule` scenario recorded it.
        rules.retain(|kept| {
            !kept.name.eq_ignore_ascii_case(DEFAULT_RULE) && !kept.name.eq_ignore_ascii_case(name)
        });
        if !name.eq_ignore_ascii_case(DEFAULT_RULE) {
            rules.push(rule.clone());
        }
        Some(())
    });
    match changed.flatten() {
        Some(()) => response::json(StatusCode::OK, &document),
        None => missing(),
    }
}

fn subscription_id(namespace: &Namespace, topic: &str, subscription: &str) -> String {
    format!(
        "{}/topics/{topic}/subscriptions/{subscription}",
        namespace.id
    )
}

fn get_rule(
    bus: &Bus,
    namespace: &Namespace,
    topic: &str,
    subscription: &str,
    name: &str,
) -> Response {
    let Some(contents) = subscription_contents(bus, namespace, topic, subscription) else {
        return missing_subscription();
    };
    let parent = subscription_id(namespace, topic, subscription);
    contents
        .rules
        .iter()
        .find(|rule| rule.name.eq_ignore_ascii_case(name))
        .map_or_else(
            || {
                // Azure answers with the subscription's code.
                error(
                    StatusCode::NOT_FOUND,
                    "SubscriptionNotFound",
                    "Rule does not exist",
                )
            },
            |rule| {
                response::json(
                    StatusCode::OK,
                    &rule_document(rule, &parent, true, &namespace.location),
                )
            },
        )
}

fn list_rules(bus: &Bus, namespace: &Namespace, topic: &str, subscription: &str) -> Response {
    let Some(contents) = subscription_contents(bus, namespace, topic, subscription) else {
        return missing_subscription();
    };
    let parent = subscription_id(namespace, topic, subscription);
    let mut rules: Vec<&Rule> = contents.rules.iter().collect();
    rules.sort_by_key(|rule| rule.name.to_lowercase());
    let value: Vec<Value> = rules
        .into_iter()
        .map(|rule| rule_document(rule, &parent, true, &namespace.location))
        .collect();
    response::json(StatusCode::OK, &json!({ "value": value }))
}

fn delete_rule(
    bus: &Bus,
    namespace: &Namespace,
    topic: &str,
    subscription: &str,
    name: &str,
) -> Response {
    let lower = subscription.to_ascii_lowercase();
    let removed = bus.change_topic(&entity_key(namespace, topic), |contents, _, _| {
        let found = contents.subscriptions.get(&lower)?;
        let index = found
            .rules
            .iter()
            .position(|rule| rule.name.eq_ignore_ascii_case(name))?;
        let subscriptions = Arc::make_mut(&mut contents.subscriptions);
        let found = subscriptions.get_mut(&lower)?;
        Arc::make_mut(&mut found.rules).remove(index);
        Some(())
    });
    deleted(removed.flatten().is_some())
}

/// The rule as Resource Manager returns it. A read adds an empty `parameters` to a SQL filter.
fn rule_document(rule: &Rule, parent: &str, read: bool, location: &str) -> Value {
    json!({
        "id": format!("{parent}/rules/{}", rule.name),
        "name": rule.name,
        "type": RULE_TYPE,
        "location": location,
        "properties": rules::arm_properties(rule, read),
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{format_long_duration, parse_long_duration, quoted};

    #[test]
    fn long_durations_read_and_write_days() {
        assert_eq!(parse_long_duration("P1D"), Some(Duration::from_hours(24)));
        assert_eq!(
            parse_long_duration("P1DT2H3M4S"),
            Some(Duration::from_secs(93_784))
        );
        assert_eq!(parse_long_duration("PT90S"), Some(Duration::from_secs(90)));
        for invalid in ["", "P", "PT", "1D", "P1.5D", "PXD", "P1H"] {
            assert_eq!(parse_long_duration(invalid), None, "{invalid}");
        }
        assert_eq!(
            format_long_duration(Some(Duration::from_secs(93_784))),
            "P1DT2H3M4S"
        );
        assert_eq!(format_long_duration(Some(Duration::from_hours(24))), "P1D");
        assert_eq!(
            format_long_duration(Some(Duration::from_secs(3600))),
            "PT1H"
        );
        assert_eq!(format_long_duration(None), "P10675199DT2H48M5.4775807S");
    }

    #[test]
    fn names_are_quoted_as_azure_quotes_them() {
        assert_eq!(quoted("bad name!"), "bad%20name!");
    }
}
