//! The Resource Manager operations of Service Bus at api-version 2026-01-01: namespaces, their
//! `RootManageSharedAccessKey` rule and its keys, queues, and, through [`crate::topics`], topics,
//! subscriptions and rules. A namespace exists only after a
//! request creates it, and creating it generates the rule's two keys from the operating system's
//! random source. Nothing configures a namespace or a key at startup, and no key is built in.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::namespaces::{
    Neutral, Service, Write, check_name, invalid_content, is_properties, location_and_sku,
    not_found, not_implemented, publish, served_sku, unserved, unserved_settings,
};
use azure_double_provider::response::{self, error};
use azure_double_provider::{Access, Call, Host, Origins, Response, Route};
use azure_double_state::Precondition;
use serde_json::{Value, json};

use crate::bus::{Bus, Contents, Entity, Namespace, Queue, ROOT_RULE, entity_key};
use crate::topics::{
    self, RULE_DELETE as TOPIC_RULE_DELETE, RULE_GET as TOPIC_RULE_GET, RULE_LIST, RULE_PUT,
    SUBSCRIPTION_DELETE, SUBSCRIPTION_GET, SUBSCRIPTION_LIST, SUBSCRIPTION_PUT, TOPIC_DELETE,
    TOPIC_GET, TOPIC_LIST, TOPIC_PUT,
};

const NAMESPACE_PUT: &str = "service-bus-namespace-put";
const NAMESPACE_GET: &str = "service-bus-namespace-get";
const NAMESPACE_DELETE: &str = "service-bus-namespace-delete";
const NAMESPACE_LIST: &str = "service-bus-namespace-list";
const OPERATION_GET: &str = "service-bus-namespace-operation-get";
const RULE_GET: &str = "service-bus-rule-get";
const KEYS_LIST: &str = "service-bus-rule-keys";
const QUEUE_PUT: &str = "service-bus-queue-put";
const QUEUE_GET: &str = "service-bus-queue-get";
const QUEUE_LIST: &str = "service-bus-queue-list";
const QUEUE_DELETE: &str = "service-bus-queue-delete";

/// The api-version that Azure.ResourceManager.ServiceBus 1.2.0 sends.
const API_VERSION: &str = "2026-01-01";
const NAMESPACE_TYPE: &str = "Microsoft.ServiceBus/Namespaces";
pub(crate) const SERVICE: Service = Service {
    provider: "Microsoft.ServiceBus",
    rules: "AuthorizationRules",
    listener: crate::LISTENER,
    default_host: "service-bus.azure-double.localhost",
};
/// The lock duration and maximum delivery count a queue has when its request names none, as the
/// `SBQueueProperties` definition of the pinned specification gives them.
pub(crate) const LOCK_DURATION: Duration = Duration::from_secs(60);
pub(crate) const MAX_DELIVERY_COUNT: u32 = 10;
/// The duplicate detection history window a queue has when its request names none, and the
/// shortest and longest it allows, as `SBQueueProperties` of the pinned specification gives them.
pub(crate) const DUPLICATE_WINDOW: Duration = Duration::from_secs(600);
pub(crate) const SHORTEST_DUPLICATE_WINDOW: Duration = Duration::from_secs(20);
pub(crate) const LONGEST_DUPLICATE_WINDOW: Duration = Duration::from_hours(7 * 24);
/// The longest lock duration that `SBQueueProperties` allows.
pub(crate) const LONGEST_LOCK_DURATION: Duration = Duration::from_secs(300);
/// The longest time that a duration of the specification holds, which stands for no limit.
pub(crate) const NO_LIMIT: &str = "P10675199DT2H48M5.4775807S";
/// The writable properties of a queue that Azure Double has no behavior for, each with the one
/// value that asks for none: the default Azure gives a queue of a Standard namespace.
const QUEUE_DEFAULTS: [(&str, Neutral); 9] = [
    ("autoDeleteOnIdle", Neutral::Text(NO_LIMIT)),
    ("defaultMessageTimeToLive", Neutral::Text(NO_LIMIT)),
    ("enableBatchedOperations", Neutral::Flag(true)),
    ("enableExpress", Neutral::Flag(false)),
    ("enablePartitioning", Neutral::Flag(false)),
    ("maxMessageSizeInKilobytes", Neutral::Number(256)),
    ("maxSizeInMegabytes", Neutral::Number(1024)),
    ("requiresSession", Neutral::Flag(false)),
    ("status", Neutral::Text("Active")),
];
/// The queue properties that [`put_queue`] reads, and the ones the specification marks as
/// read-only, which a client can send back as it read them.
const QUEUE_KNOWN: [&str; 11] = [
    "lockDuration",
    "maxDeliveryCount",
    "deadLetteringOnMessageExpiration",
    "requiresDuplicateDetection",
    "duplicateDetectionHistoryTimeWindow",
    "accessedAt",
    "countDetails",
    "createdAt",
    "messageCount",
    "sizeInBytes",
    "updatedAt",
];
/// The writable properties of a namespace that Azure Double has no behavior for, as
/// [`QUEUE_DEFAULTS`] lists those of a queue.
const NAMESPACE_DEFAULTS: [(&str, Neutral); 4] = [
    ("disableLocalAuth", Neutral::Flag(false)),
    ("minimumTlsVersion", Neutral::Text("1.2")),
    ("publicNetworkAccess", Neutral::Text("Enabled")),
    ("zoneRedundant", Neutral::Flag(false)),
];
/// The Resource Manager routes of Service Bus.
pub(crate) fn routes() -> Vec<Route> {
    let mut routes = namespace_routes();
    routes.extend(topic_routes());
    routes
}

/// The routes of namespaces, their operations and authorization rules, and queues.
fn namespace_routes() -> Vec<Route> {
    vec![
        Route {
            id: NAMESPACE_PUT,
            host: Host::ResourceManager,
            method: Method::PUT,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}",
            operation: Some("Namespaces_CreateOrUpdate"),
        },
        Route {
            id: NAMESPACE_GET,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}",
            operation: Some("Namespaces_Get"),
        },
        Route {
            id: NAMESPACE_DELETE,
            host: Host::ResourceManager,
            method: Method::DELETE,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}",
            operation: Some("Namespaces_Delete"),
        },
        Route {
            id: NAMESPACE_LIST,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces",
            operation: Some("Namespaces_ListByResourceGroup"),
        },
        Route {
            id: OPERATION_GET,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/providers/Microsoft.ServiceBus/locations/{location}/namespaceOperationResults/{operationId}",
            operation: None,
        },
        Route {
            id: RULE_GET,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/AuthorizationRules/{authorizationRuleName}",
            operation: Some("Namespaces_GetAuthorizationRule"),
        },
        Route {
            id: KEYS_LIST,
            host: Host::ResourceManager,
            method: Method::POST,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/AuthorizationRules/{authorizationRuleName}/listKeys",
            operation: Some("Namespaces_ListKeys"),
        },
        Route {
            id: QUEUE_PUT,
            host: Host::ResourceManager,
            method: Method::PUT,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/queues/{queueName}",
            operation: Some("Queues_CreateOrUpdate"),
        },
        Route {
            id: QUEUE_GET,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/queues/{queueName}",
            operation: Some("Queues_Get"),
        },
        Route {
            id: QUEUE_LIST,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/queues",
            operation: Some("Queues_ListByNamespace"),
        },
        Route {
            id: QUEUE_DELETE,
            host: Host::ResourceManager,
            method: Method::DELETE,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/queues/{queueName}",
            operation: Some("Queues_Delete"),
        },
    ]
}

/// The routes of topics, their subscriptions, and the subscriptions' rules.
fn topic_routes() -> Vec<Route> {
    vec![
        Route {
            id: TOPIC_PUT,
            host: Host::ResourceManager,
            method: Method::PUT,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}",
            operation: Some("Topics_CreateOrUpdate"),
        },
        Route {
            id: TOPIC_GET,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}",
            operation: Some("Topics_Get"),
        },
        Route {
            id: TOPIC_LIST,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics",
            operation: Some("Topics_ListByNamespace"),
        },
        Route {
            id: TOPIC_DELETE,
            host: Host::ResourceManager,
            method: Method::DELETE,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}",
            operation: Some("Topics_Delete"),
        },
        Route {
            id: SUBSCRIPTION_PUT,
            host: Host::ResourceManager,
            method: Method::PUT,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}",
            operation: Some("Subscriptions_CreateOrUpdate"),
        },
        Route {
            id: SUBSCRIPTION_GET,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}",
            operation: Some("Subscriptions_Get"),
        },
        Route {
            id: SUBSCRIPTION_LIST,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions",
            operation: Some("Subscriptions_ListByTopic"),
        },
        Route {
            id: SUBSCRIPTION_DELETE,
            host: Host::ResourceManager,
            method: Method::DELETE,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}",
            operation: Some("Subscriptions_Delete"),
        },
        Route {
            id: RULE_PUT,
            host: Host::ResourceManager,
            method: Method::PUT,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules/{ruleName}",
            operation: Some("Rules_CreateOrUpdate"),
        },
        Route {
            id: TOPIC_RULE_GET,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules/{ruleName}",
            operation: Some("Rules_Get"),
        },
        Route {
            id: RULE_LIST,
            host: Host::ResourceManager,
            method: Method::GET,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules",
            operation: Some("Rules_ListBySubscriptions"),
        },
        Route {
            id: TOPIC_RULE_DELETE,
            host: Host::ResourceManager,
            method: Method::DELETE,
            path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus/namespaces/{namespaceName}/topics/{topicName}/subscriptions/{subscriptionName}/rules/{ruleName}",
            operation: Some("Rules_Delete"),
        },
    ]
}

/// The checks Resource Manager runs before [`handle`] answers `route`.
pub(crate) fn access(route: &str) -> Option<Access> {
    let action = match route {
        NAMESPACE_PUT => "Microsoft.ServiceBus/namespaces/write",
        NAMESPACE_GET | NAMESPACE_LIST | OPERATION_GET => "Microsoft.ServiceBus/namespaces/read",
        NAMESPACE_DELETE => "Microsoft.ServiceBus/namespaces/delete",
        TOPIC_PUT => "Microsoft.ServiceBus/namespaces/topics/write",
        TOPIC_GET | TOPIC_LIST => "Microsoft.ServiceBus/namespaces/topics/read",
        TOPIC_DELETE => "Microsoft.ServiceBus/namespaces/topics/delete",
        SUBSCRIPTION_PUT => "Microsoft.ServiceBus/namespaces/topics/subscriptions/write",
        SUBSCRIPTION_GET | SUBSCRIPTION_LIST => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/read"
        }
        SUBSCRIPTION_DELETE => "Microsoft.ServiceBus/namespaces/topics/subscriptions/delete",
        RULE_PUT => "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules/write",
        TOPIC_RULE_GET | RULE_LIST => {
            "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules/read"
        }
        TOPIC_RULE_DELETE => "Microsoft.ServiceBus/namespaces/topics/subscriptions/rules/delete",
        RULE_GET => "Microsoft.ServiceBus/namespaces/authorizationRules/read",
        KEYS_LIST => "Microsoft.ServiceBus/namespaces/authorizationRules/listkeys/action",
        QUEUE_PUT => "Microsoft.ServiceBus/namespaces/queues/write",
        QUEUE_GET | QUEUE_LIST => "Microsoft.ServiceBus/namespaces/queues/read",
        QUEUE_DELETE => "Microsoft.ServiceBus/namespaces/queues/delete",
        _ => return None,
    };
    Some(Access {
        action,
        api_versions: &[API_VERSION],
        unsupported_version: |_| {
            error(
                StatusCode::BAD_REQUEST,
                "UnsupportedApiVersion",
                &format!(
                    "Azure Double requires api-version={API_VERSION} exactly once for {NAMESPACE_TYPE}."
                ),
            )
        },
    })
}

/// Answers a request that passed the checks [`access`] declares.
pub(crate) fn handle(bus: &Bus, call: &Call<'_>) -> Response {
    let param = |name| call.param(name).unwrap_or_default();
    if call.route == OPERATION_GET {
        return operation(bus, param("subscriptionId"), param("operationId"), call);
    }
    if call.route == NAMESPACE_LIST {
        return list_namespaces(bus, call);
    }
    let id = SERVICE.id(call);
    let name = param("namespaceName");
    if call.route == NAMESPACE_PUT {
        return create_namespace(bus, &id, name, call.request.body(), call.origins);
    }
    let Some(namespace) = bus
        .namespace(name)
        .filter(|namespace| namespace.id.eq_ignore_ascii_case(&id))
    else {
        // Azure answers a read of a namespace that doesn't exist with `NamespaceNotFound`, as
        // the `namespace-lifecycle` scenario recorded it.
        if call.route == NAMESPACE_GET {
            return error(
                StatusCode::NOT_FOUND,
                "NamespaceNotFound",
                &format!("Namespace '{name}' not found"),
            );
        }
        return missing_namespace(name);
    };
    match call.route {
        NAMESPACE_DELETE => delete_namespace(bus, &namespace, call.origins),
        TOPIC_PUT | TOPIC_GET | TOPIC_LIST | TOPIC_DELETE | SUBSCRIPTION_PUT | SUBSCRIPTION_GET
        | SUBSCRIPTION_LIST | SUBSCRIPTION_DELETE | RULE_PUT | TOPIC_RULE_GET | RULE_LIST
        | TOPIC_RULE_DELETE => topics::handle(bus, &namespace, call),
        NAMESPACE_GET => {
            response::json(StatusCode::OK, &SERVICE.document(&namespace, call.origins))
        }
        RULE_GET | KEYS_LIST => {
            let rule = param("authorizationRuleName");
            if !rule.eq_ignore_ascii_case(ROOT_RULE) {
                return not_found(&format!("{NAMESPACE_TYPE}/AuthorizationRules/{rule}"));
            }
            if call.route == RULE_GET {
                response::json(StatusCode::OK, &SERVICE.rule_document(&namespace))
            } else {
                response::json(
                    StatusCode::OK,
                    &SERVICE.keys_document(&namespace, call.origins),
                )
            }
        }
        QUEUE_PUT => put_queue(bus, &namespace, param("queueName"), call.request.body()),
        QUEUE_LIST => list_queues(bus, &namespace),
        QUEUE_GET => bus.queue(&namespace, param("queueName")).map_or_else(
            || not_found(&format!("{NAMESPACE_TYPE}/Queues/{}", param("queueName"))),
            |queue| response::json(StatusCode::OK, &queue_document(&queue)),
        ),
        _ => delete_queue(bus, &namespace, param("queueName")),
    }
}

/// The refusal of a request on something in the namespace `name`, which doesn't exist.
pub(crate) fn missing_namespace(name: &str) -> Response {
    not_found(&format!("{NAMESPACE_TYPE}/{name}"))
}

/// Reads the request to create the namespace `name`: its body, and the served SKU it names.
fn read_namespace(name: &str, body: &[u8]) -> Result<(Value, &'static str), Response> {
    check_name(name)?;
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return Err(invalid_content(
            "The request body must be a JSON namespace.",
        ));
    };
    let (_, sku) = location_and_sku(&body)?;
    if !is_properties(&body["properties"]) {
        return Err(invalid_content(
            "The properties of a namespace must be a JSON object.",
        ));
    }
    let sku = served_sku(sku)?;
    if !body["identity"].is_null() {
        return Err(not_implemented(
            "Azure Double doesn't implement Namespaces_CreateOrUpdate with an identity.",
        ));
    }
    match unserved_settings(&body, sku, &NAMESPACE_DEFAULTS) {
        Some(refused) => Err(refused),
        None => Ok((body, sku)),
    }
}

/// Creates the namespace `name` at resource ID `id`, or updates its SKU and keeps its keys and
/// queues.
fn create_namespace(bus: &Bus, id: &str, name: &str, body: &[u8], origins: &Origins) -> Response {
    let (body, sku) = match read_namespace(name, body) {
        Ok(read) => read,
        Err(refused) => return refused,
    };
    let write = Write {
        id,
        name,
        location: body["location"].as_str().unwrap_or_default(),
        sku,
        tags: &body["tags"],
        operation: &bus.next_operation(),
        now: bus.clock.now(),
    };
    match publish(&bus.namespaces, &bus.resources, &write) {
        Ok((namespace, true)) => {
            response::json(StatusCode::OK, &SERVICE.document(&namespace, origins))
        }
        Ok((namespace, false)) => created(&namespace, origins),
        Err(refused) => refused,
    }
}

/// The query field that tells the two addresses of an operation apart. The address in
/// `Azure-AsyncOperation` has it. The address in `Location` leaves it out, where Azure sends
/// `isAsyncHeader=false`.
const ASYNC_HEADER: &str = "isAsyncHeader=true";

/// The first answer to a new namespace: `201` with the address of the operation that created
/// it, in `Azure-AsyncOperation` and `Location`, as the recording of the namespace create that
/// Azure.ResourceManager.ServiceBus 1.2.0 ships shows.
fn created(namespace: &Namespace, origins: &Origins) -> Response {
    let answer = response::json(StatusCode::CREATED, &SERVICE.document(namespace, origins));
    with_operation(answer, namespace, &namespace.operation, origins)
}

/// `answer` with the address of the operation `operation` on `namespace`, in
/// `Azure-AsyncOperation` and `Location`.
fn with_operation(
    mut answer: Response,
    namespace: &Namespace,
    operation: &str,
    origins: &Origins,
) -> Response {
    let subscription = namespace.id.split('/').nth(2).unwrap_or_default();
    let origin = origins.get(Host::ResourceManager).unwrap_or_default();
    let url = format!(
        "{}/subscriptions/{subscription}/providers/Microsoft.ServiceBus/locations/{}/namespaceOperationResults/{}?api-version={API_VERSION}",
        origin.trim_end_matches('/'),
        namespace.location,
        operation
    );
    for (header, address) in [
        ("Azure-AsyncOperation", format!("{url}&{ASYNC_HEADER}")),
        ("Location", url),
    ] {
        if let Ok(value) = HeaderValue::from_str(&address) {
            answer.headers_mut().insert(header, value);
        }
    }
    answer
}

/// The result of the operation that created a namespace. A client polls the
/// `Azure-AsyncOperation` address, which answers with the operation's name and status, as in
/// the recording of a namespace create:
/// <https://github.com/Azure/azure-sdk-assets/blob/e12a01ee91fd65f2ef9b0f1b6c820302bc6b6b0c/net/sdk/servicebus/Azure.ResourceManager.ServiceBus/tests/SessionRecords/QueueTests/CreateDeleteQueue.json>
///
/// No recording reads the `Location` address. It answers with the namespace, since the
/// specification finishes the operation with `final-state-via: location`.
fn operation(bus: &Bus, subscription: &str, operation: &str, call: &Call<'_>) -> Response {
    let prefix = format!("/subscriptions/{subscription}/");
    let query = call.request.uri().query().unwrap_or_default();
    let polled = query.split('&').any(|field| field == ASYNC_HEADER);
    // A deletion is over by the time its first answer leaves, so its operation has succeeded.
    if let Some(deletion) = bus.deletions.get(operation)
        && *deletion.value == subscription.to_ascii_lowercase()
    {
        if polled {
            return response::json(
                StatusCode::OK,
                &json!({"name": operation, "status": "Succeeded"}),
            );
        }
        let mut answer = Response::default();
        *answer.status_mut() = StatusCode::NO_CONTENT;
        return answer;
    }
    let found = bus.namespaces.snapshot().iter().find_map(|(_, entry)| {
        let namespace = &entry.value;
        (namespace.operation == operation
            && namespace
                .id
                .to_ascii_lowercase()
                .starts_with(&prefix.to_ascii_lowercase()))
        .then(|| Arc::clone(namespace))
    });
    match found.filter(|namespace| bus.namespace(&namespace.name).is_some()) {
        Some(_) if polled => response::json(
            StatusCode::OK,
            &json!({"name": operation, "status": "Succeeded"}),
        ),
        Some(namespace) => {
            let mut document = SERVICE.document(&namespace, call.origins);
            document["status"] = json!("Succeeded");
            response::json(StatusCode::OK, &document)
        }
        None => not_found(&format!("namespaceOperationResults/{operation}")),
    }
}

/// The `properties` of the JSON body of a request that writes a `what`, such as a queue, null when
/// the body or its properties are missing, or the response that refuses a body it can't read.
pub(crate) fn read_properties(body: &[u8], what: &str) -> Result<Value, Response> {
    if body.is_empty() {
        return Ok(Value::Null);
    }
    let mut body: Value = serde_json::from_slice(body)
        .map_err(|_problem| invalid_content(&format!("The request body must be a JSON {what}.")))?;
    let properties = body
        .get_mut("properties")
        .map(Value::take)
        .unwrap_or_default();
    if !is_properties(&properties) {
        return Err(invalid_content(&format!(
            "The properties of a {what} must be a JSON object."
        )));
    }
    Ok(properties)
}

/// The queue `name` that `body` describes, or the response that refuses it.
fn read_queue(
    namespace: &Namespace,
    name: &str,
    body: &[u8],
    now: SystemTime,
) -> Result<Queue, Response> {
    let served = |byte: u8| byte.is_ascii_alphanumeric() || b".-_".contains(&byte);
    if !name.bytes().all(served) {
        return Err(not_implemented(&format!(
            "Azure Double doesn't implement Queues_CreateOrUpdate with the name '{name}'; use letters, digits, periods, hyphens and underscores."
        )));
    }
    let properties = &read_properties(body, "queue")?;
    if let Some(refused) = unserved(
        "Queues_CreateOrUpdate",
        properties,
        &QUEUE_DEFAULTS,
        &QUEUE_KNOWN,
    ) {
        return Err(refused);
    }
    let lock_duration = match &properties["lockDuration"] {
        Value::Null => LOCK_DURATION,
        value => match value.as_str().and_then(parse_duration) {
            Some(duration) if duration <= LONGEST_LOCK_DURATION => duration,
            _ => {
                return Err(invalid_content(&format!(
                    "The lockDuration {value} isn't an ISO 8601 duration of up to 5 minutes, such as PT30S."
                )));
            }
        },
    };
    let max_delivery_count = match &properties["maxDeliveryCount"] {
        Value::Null => MAX_DELIVERY_COUNT,
        value => match value.as_u64().and_then(|count| u32::try_from(count).ok()) {
            Some(count) if count > 0 => count,
            _ => {
                return Err(invalid_content(
                    "The maxDeliveryCount must be a positive integer.",
                ));
            }
        },
    };
    let flag = |name: &str| match &properties[name] {
        Value::Null => Ok(false),
        Value::Bool(value) => Ok(*value),
        _ => Err(invalid_content(&format!(
            "The {name} must be true or false."
        ))),
    };
    let dead_letter_on_expiry = flag("deadLetteringOnMessageExpiration")?;
    let requires_duplicate_detection = flag("requiresDuplicateDetection")?;
    let duplicate_window = match &properties["duplicateDetectionHistoryTimeWindow"] {
        Value::Null => DUPLICATE_WINDOW,
        value => match value.as_str().and_then(parse_duration) {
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
    if requires_duplicate_detection && namespace.sku == "Basic" {
        return Err(invalid_content(
            "A queue in a Basic namespace can't set requiresDuplicateDetection to true.",
        ));
    }
    Ok(Queue {
        id: format!("{}/queues/{name}", namespace.id),
        name: name.to_owned(),
        lock_duration,
        max_delivery_count,
        dead_letter_on_expiry,
        requires_duplicate_detection,
        duplicate_window,
        default_ttl: None,
        dead_letter_on_filter_exceptions: false,
        enable_batched_operations: true,
        created: now,
        updated: now,
    })
}

/// The first setting that `new` changes from `old` and that an update can't change.
fn fixed_setting(old: &Queue, new: &Queue) -> Option<&'static str> {
    [
        (
            old.dead_letter_on_expiry != new.dead_letter_on_expiry,
            "deadLetteringOnMessageExpiration",
        ),
        (
            old.requires_duplicate_detection != new.requires_duplicate_detection,
            "requiresDuplicateDetection",
        ),
        (
            old.duplicate_window != new.duplicate_window,
            "duplicateDetectionHistoryTimeWindow",
        ),
    ]
    .into_iter()
    .find_map(|(changed, name)| changed.then_some(name))
}

/// Creates the queue `name`, or gives the queue that exists the lock duration and the delivery
/// limit of the request. An update keeps the queue's identity, so its messages stay. As Azure does,
/// an update that changes a setting ends the messages' locks, without counting a delivery, and the
/// links that receive from the queue. An update to the same settings ends nothing.
pub(crate) fn put_queue(bus: &Bus, namespace: &Namespace, name: &str, body: &[u8]) -> Response {
    let queue = match read_queue(namespace, name, body, bus.clock.now()) {
        Ok(queue) => queue,
        Err(refused) => return refused,
    };
    let key = entity_key(namespace, name);
    loop {
        let (contents, condition) = match bus.entities.get(&key) {
            None => (Contents::new(queue.clone()), Precondition::Absent),
            Some(existing) => {
                // A queue and a topic of one namespace can't share a name, as the
                // `names-and-recreate` scenario recorded it.
                let Entity::Queue(contents) = &*existing.value else {
                    return name_taken();
                };
                let old = &contents.queue;
                if let Some(setting) = fixed_setting(old, &queue) {
                    return not_implemented(&format!(
                        "Azure Double doesn't implement Queues_CreateOrUpdate with a new {setting} for an existing queue."
                    ));
                }
                if old.lock_duration == queue.lock_duration
                    && old.max_delivery_count == queue.max_delivery_count
                {
                    return response::json(StatusCode::OK, &queue_document(old));
                }
                let mut contents = Contents::clone(contents);
                // The old limit still applies to a delivery that failed before the update.
                contents.sweep(bus.clock.now(), false);
                contents.unlock();
                contents.queue = Arc::new(Queue {
                    lock_duration: queue.lock_duration,
                    max_delivery_count: queue.max_delivery_count,
                    updated: queue.updated,
                    ..Queue::clone(old)
                });
                (contents, Precondition::Matches(existing.version))
            }
        };
        let document = queue_document(&contents.queue);
        if bus
            .entities
            .put(&key, Entity::Queue(contents), condition)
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

/// The refusal of a queue whose name a topic has, or of a topic whose name a queue has.
pub(crate) fn name_taken() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "MessagingGatewayBadRequest",
        "SubCode=40000. Bad Request.",
    )
}

/// The namespaces of the request's resource group, as `Namespaces_ListByResourceGroup` returns
/// them, in one page.
fn list_namespaces(bus: &Bus, call: &Call<'_>) -> Response {
    let param = |name| call.param(name).unwrap_or_default();
    let scope = format!(
        "/subscriptions/{}/resourceGroups/{}",
        param("subscriptionId"),
        param("resourceGroupName")
    );
    let mut namespaces: Vec<_> = bus
        .namespaces
        .snapshot()
        .iter()
        .filter(|(_, entry)| azure_double_provider::resources::is_under(&entry.value.id, &scope))
        .filter_map(|(key, entry)| {
            bus.namespace(&entry.value.name)
                .map(|namespace| (key.to_owned(), SERVICE.document(&namespace, call.origins)))
        })
        .collect();
    namespaces.sort_by(|left, right| left.0.cmp(&right.0));
    let value: Vec<_> = namespaces
        .into_iter()
        .map(|(_, document)| document)
        .collect();
    response::json(StatusCode::OK, &json!({ "value": value }))
}

/// Deletes `namespace` with its queues and topics, and answers `202` with the address of an
/// operation that has already succeeded, as the `namespace-lifecycle` scenario recorded it.
fn delete_namespace(bus: &Bus, namespace: &Namespace, origins: &Origins) -> Response {
    bus.delete_namespace(namespace);
    let operation = bus.next_operation();
    let subscription = namespace.id.split('/').nth(2).unwrap_or_default();
    let _ = bus.deletions.put(
        &operation,
        subscription.to_ascii_lowercase(),
        Precondition::Absent,
    );
    let mut answer = Response::default();
    *answer.status_mut() = StatusCode::ACCEPTED;
    with_operation(answer, namespace, &operation, origins)
}

fn list_queues(bus: &Bus, namespace: &Namespace) -> Response {
    let prefix = entity_key(namespace, "");
    let mut queues: Vec<_> = bus
        .entities
        .snapshot()
        .iter()
        .filter(|(key, _)| key.starts_with(&prefix))
        .filter_map(|(key, entry)| match &*entry.value {
            Entity::Queue(contents) => Some((key.to_owned(), queue_document(&contents.queue))),
            Entity::Topic(_) => None,
        })
        .collect();
    queues.sort_by(|left, right| left.0.cmp(&right.0));
    let value: Vec<_> = queues.into_iter().map(|(_, document)| document).collect();
    response::json(StatusCode::OK, &json!({ "value": value }))
}

/// Deletes the queue and every message in it. A queue that doesn't exist gets `204`.
pub(crate) fn delete_queue(bus: &Bus, namespace: &Namespace, name: &str) -> Response {
    let deleted = bus.delete(&entity_key(namespace, name), |entity| {
        matches!(entity, Entity::Queue(_))
    });
    let mut answer = Response::default();
    *answer.status_mut() = if deleted {
        StatusCode::OK
    } else {
        StatusCode::NO_CONTENT
    };
    answer
}

fn queue_document(queue: &Queue) -> Value {
    json!({
        "id": queue.id,
        "name": queue.name,
        "type": "Microsoft.ServiceBus/Namespaces/Queues",
        "properties": {
            "lockDuration": format_duration(queue.lock_duration),
            "maxDeliveryCount": queue.max_delivery_count,
            "deadLetteringOnMessageExpiration": queue.dead_letter_on_expiry,
            "requiresDuplicateDetection": queue.requires_duplicate_detection,
            "duplicateDetectionHistoryTimeWindow": format_duration(queue.duplicate_window),
            "requiresSession": false,
            "status": "Active",
        },
    })
}

/// Reads an ISO 8601 duration of whole hours, minutes and seconds, such as `PT30S` or `PT1M`.
pub(crate) fn parse_duration(text: &str) -> Option<Duration> {
    let mut rest = text.strip_prefix("PT")?;
    if rest.is_empty() {
        return None;
    }
    let mut seconds = 0u64;
    for (unit, scale) in [('H', 3600), ('M', 60), ('S', 1)] {
        if let Some((number, after)) = rest.split_once(unit) {
            if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            seconds = seconds.checked_add(number.parse::<u64>().ok()?.checked_mul(scale)?)?;
            rest = after;
        }
    }
    (rest.is_empty() && seconds > 0).then(|| Duration::from_secs(seconds))
}

pub(crate) fn format_duration(duration: Duration) -> String {
    let total = duration.as_secs();
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    let mut text = String::from("PT");
    for (value, unit) in [(hours, 'H'), (minutes, 'M'), (seconds, 'S')] {
        if value > 0 {
            let _ = write!(text, "{value}{unit}");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{format_duration, parse_duration};

    #[test]
    fn durations_read_and_write_iso_8601() {
        assert_eq!(parse_duration("PT30S"), Some(Duration::from_secs(30)));
        assert_eq!(parse_duration("PT1M"), Some(Duration::from_secs(60)));
        assert_eq!(parse_duration("PT1H2M3S"), Some(Duration::from_secs(3723)));
        for invalid in ["", "PT", "30S", "PT0S", "PT1.5S", "PTXS", "PT1D"] {
            assert_eq!(parse_duration(invalid), None, "{invalid}");
        }
        assert_eq!(format_duration(Duration::from_secs(30)), "PT30S");
        assert_eq!(format_duration(Duration::from_secs(3723)), "PT1H2M3S");
    }
}
