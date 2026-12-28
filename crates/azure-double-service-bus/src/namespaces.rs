//! The Resource Manager operations of Service Bus at api-version 2026-01-01: namespaces, their
//! `RootManageSharedAccessKey` rule and its keys, and queues. A namespace exists only after a
//! request creates it, and creating it generates the rule's two keys from the operating system's
//! random source. Nothing configures a namespace or a key at startup, and no key is built in.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::resources::Admission;
use azure_double_provider::{Access, Call, Host, Origins, Response, Route, response, secret};
use azure_double_state::{Precondition, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::bus::{Bus, Contents, Namespace, Queue, ROOT_RULE, queue_key};

const NAMESPACE_PUT: &str = "service-bus-namespace-put";
const NAMESPACE_GET: &str = "service-bus-namespace-get";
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
/// The SKUs of a namespace without premium features, which the scope sets aside.
const SKUS: [&str; 2] = ["Basic", "Standard"];
/// The bytes in each generated key: 256 bits, which a 44-character base64 key holds.
const KEY_BYTES: usize = 32;
/// The lock duration and maximum delivery count a queue has when its request names none, as the
/// `SBQueueProperties` definition of the pinned specification gives them.
const LOCK_DURATION: Duration = Duration::from_secs(60);
const MAX_DELIVERY_COUNT: u32 = 10;
/// The duplicate detection history window a queue has when its request names none, and the
/// shortest and longest it allows, as `SBQueueProperties` of the pinned specification gives them.
const DUPLICATE_WINDOW: Duration = Duration::from_secs(600);
const SHORTEST_DUPLICATE_WINDOW: Duration = Duration::from_secs(20);
const LONGEST_DUPLICATE_WINDOW: Duration = Duration::from_hours(7 * 24);
/// The longest lock duration that `SBQueueProperties` allows.
const LONGEST_LOCK_DURATION: Duration = Duration::from_secs(300);
/// The longest time that a duration of the specification holds, which stands for no limit.
const NO_LIMIT: &str = "P10675199DT2H48M5.4775807S";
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
/// The namespace properties that the specification marks as read-only.
const NAMESPACE_KNOWN: [&str; 6] = [
    "createdAt",
    "metricId",
    "provisioningState",
    "serviceBusEndpoint",
    "status",
    "updatedAt",
];
/// The host name in a namespace's connection string when the Service Bus listener isn't running.
const DEFAULT_HOST: &str = "service-bus.azure-double.localhost";

/// A property's value that asks for no behavior, the same as leaving the property out.
#[derive(Clone, Copy)]
enum Neutral {
    Flag(bool),
    Number(u64),
    Text(&'static str),
}

impl Neutral {
    fn is(self, value: &Value) -> bool {
        match self {
            Self::Flag(flag) => value.as_bool() == Some(flag),
            Self::Number(number) => value.as_u64() == Some(number),
            Self::Text(text) => value
                .as_str()
                .is_some_and(|value| value.eq_ignore_ascii_case(text)),
        }
    }
}

/// The `501` for the first of `properties` that asks `operation` for something Azure Double
/// doesn't do: one that is neither in `known` nor null, and that `defaults` doesn't list with
/// that value.
fn unserved(
    operation: &str,
    properties: &Value,
    defaults: &[(&str, Neutral)],
    known: &[&str],
) -> Option<Response> {
    let (name, value) = properties.as_object()?.iter().find(|(name, value)| {
        !value.is_null()
            && !known.contains(&name.as_str())
            && !defaults
                .iter()
                .any(|(served, default)| served == name && default.is(value))
    })?;
    Some(error(
        StatusCode::NOT_IMPLEMENTED,
        "NotImplemented",
        &format!("Azure Double doesn't implement {operation} with {name} set to {value}."),
    ))
}

/// The Resource Manager routes of Service Bus.
pub(crate) fn routes() -> Vec<Route> {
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

/// The checks Resource Manager runs before [`handle`] answers `route`.
pub(crate) fn access(route: &str) -> Option<Access> {
    let action = match route {
        NAMESPACE_PUT => "Microsoft.ServiceBus/namespaces/write",
        NAMESPACE_GET | OPERATION_GET => "Microsoft.ServiceBus/namespaces/read",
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
    let id = format!(
        "/subscriptions/{}/resourceGroups/{}/providers/Microsoft.ServiceBus/namespaces/{}",
        param("subscriptionId"),
        param("resourceGroupName"),
        param("namespaceName")
    );
    let name = param("namespaceName");
    if call.route == NAMESPACE_PUT {
        return create_namespace(bus, &id, name, call.request.body(), call.origins);
    }
    let Some(namespace) = bus
        .namespace(name)
        .filter(|namespace| namespace.id.eq_ignore_ascii_case(&id))
    else {
        return not_found(&format!("{NAMESPACE_TYPE}/{name}"));
    };
    match call.route {
        NAMESPACE_GET => response::json(
            StatusCode::OK,
            &namespace_document(&namespace, call.origins),
        ),
        RULE_GET | KEYS_LIST => {
            let rule = param("authorizationRuleName");
            if !rule.eq_ignore_ascii_case(ROOT_RULE) {
                return not_found(&format!("{NAMESPACE_TYPE}/AuthorizationRules/{rule}"));
            }
            if call.route == RULE_GET {
                response::json(StatusCode::OK, &rule_document(&namespace))
            } else {
                response::json(StatusCode::OK, &keys_document(&namespace, call.origins))
            }
        }
        QUEUE_PUT => put_queue(bus, &namespace, param("queueName"), call.request.body()),
        QUEUE_LIST => list_queues(bus, &namespace),
        QUEUE_GET => bus.queue(&namespace.name, param("queueName")).map_or_else(
            || not_found(&format!("{NAMESPACE_TYPE}/Queues/{}", param("queueName"))),
            |queue| response::json(StatusCode::OK, &queue_document(&queue)),
        ),
        _ => delete_queue(bus, &namespace, param("queueName")),
    }
}

/// The answer to one namespace write: the namespace as stored, the version written, and whether
/// it replaced one; or an error's status, code and message.
type Written = Result<(Namespace, Version, bool), Refusal>;

/// The status, code and message of an error.
type Refusal = (StatusCode, &'static str, String);

/// Why a write at resource ID `id` can't replace the namespace `current`: `current` is another
/// resource of the same name, the resource group that admitted the write was deleted and created
/// again since, or the write names another `location`.
fn blocked(
    current: &Namespace,
    id: &str,
    location: &str,
    admission: &Admission,
) -> Option<Refusal> {
    let name = &current.name;
    if !current.id.eq_ignore_ascii_case(id) {
        let taken = format!("The namespace name '{name}' is already taken.");
        return Some((StatusCode::CONFLICT, "Conflict", taken));
    }
    if admission.predates(&current.admission) {
        let gone = "The resource group could not be found.".to_owned();
        return Some((StatusCode::NOT_FOUND, "ResourceGroupNotFound", gone));
    }
    (!current.location.eq_ignore_ascii_case(location)).then(|| {
        let fixed = format!(
            "The namespace '{name}' is in {}, and a namespace can't move.",
            current.location
        );
        (StatusCode::CONFLICT, "InvalidResourceLocation", fixed)
    })
}

/// Whether `name` is 6 to 50 letters, digits and hyphens that start with a letter and end with a
/// letter or a digit, as the naming rules of Resource Manager require of a namespace.
fn is_namespace_name(name: &str) -> bool {
    (6..=50).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && name.starts_with(|first: char| first.is_ascii_alphabetic())
        && !name.ends_with('-')
}

/// Whether `properties` is an object, null or absent.
fn is_properties(properties: &Value) -> bool {
    properties.is_null() || properties.is_object()
}

/// Reads the request to create the namespace `name`: its body, and the served SKU it names.
fn read_namespace(name: &str, body: &[u8]) -> Result<(Value, &'static str), Response> {
    if !is_namespace_name(name) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "BadRequest",
            &format!(
                "The namespace name '{name}' isn't 6 to 50 letters, digits and hyphens that start with a letter and end with a letter or a digit."
            ),
        ));
    }
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return Err(invalid_content(
            "The request body must be a JSON namespace.",
        ));
    };
    let (Some(_), Some(sku)) = (body["location"].as_str(), body["sku"]["name"].as_str()) else {
        return Err(invalid_content(
            "A namespace needs the strings location and sku.name.",
        ));
    };
    if !is_properties(&body["properties"]) {
        return Err(invalid_content(
            "The properties of a namespace must be a JSON object.",
        ));
    }
    let Some(sku) = SKUS
        .into_iter()
        .find(|served| served.eq_ignore_ascii_case(sku))
    else {
        return Err(error(
            StatusCode::NOT_IMPLEMENTED,
            "NotImplemented",
            &format!(
                "Azure Double doesn't implement Namespaces_CreateOrUpdate with the SKU {sku}; use one of {}.",
                SKUS.join(", ")
            ),
        ));
    };
    match unserved_namespace(&body, sku) {
        Some(refused) => Err(refused),
        None => Ok((body, sku)),
    }
}

/// The `501` for a namespace `body` that asks for an identity, a capacity, a tier other than
/// `sku`, or a property that Azure Double has no behavior for.
fn unserved_namespace(body: &Value, sku: &'static str) -> Option<Response> {
    const OPERATION: &str = "Namespaces_CreateOrUpdate";
    if !body["identity"].is_null() {
        return Some(error(
            StatusCode::NOT_IMPLEMENTED,
            "NotImplemented",
            &format!("Azure Double doesn't implement {OPERATION} with an identity."),
        ));
    }
    let tier = [("tier", Neutral::Text(sku))];
    unserved(OPERATION, &body["sku"], &tier, &["name"]).or_else(|| {
        unserved(
            OPERATION,
            &body["properties"],
            &NAMESPACE_DEFAULTS,
            &NAMESPACE_KNOWN,
        )
    })
}

/// Creates the namespace `name` at resource ID `id`, or updates its SKU and keeps its keys and
/// queues. A namespace name names one namespace across every subscription.
fn create_namespace(bus: &Bus, id: &str, name: &str, body: &[u8], origins: &Origins) -> Response {
    let (body, sku) = match read_namespace(name, body) {
        Ok(read) => read,
        Err(refused) => return refused,
    };
    let location = body["location"].as_str().unwrap_or_default();
    let keys = match generate_keys() {
        Ok(keys) => keys,
        Err(refused) => return refused,
    };
    let operation = bus.next_operation();
    let now = bus.clock.now();
    let key = name.to_ascii_lowercase();
    let published = bus.resources.commit(
        id,
        |admission| {
            let current = bus.namespaces.get(&key);
            if let Some(entry) = &current
                && let Some(refused) = blocked(&entry.value, id, location, &admission)
            {
                return (Err(refused), admission);
            }
            let stored = admission.replacing(current.as_ref().map(|entry| &entry.value.admission));
            let namespace = Namespace {
                id: id.to_owned(),
                name: name.to_owned(),
                location: location.to_owned(),
                sku: sku.to_owned(),
                tags: body["tags"].clone(),
                keys: current
                    .as_ref()
                    .map_or_else(|| keys.clone(), |entry| entry.value.keys.clone()),
                operation: current
                    .as_ref()
                    .map_or_else(|| operation.clone(), |entry| entry.value.operation.clone()),
                created: current.as_ref().map_or(now, |entry| entry.value.created),
                updated: now,
                admission: stored,
            };
            let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
                Precondition::Matches(entry.version)
            });
            match bus.namespaces.put(&key, namespace.clone(), precondition) {
                Ok(version) => (Ok((namespace, version, current.is_some())), stored),
                Err(_) => (
                    Err((
                        StatusCode::CONFLICT,
                        "Conflict",
                        format!("Another request changed the namespace '{name}'. Try again."),
                    )),
                    admission,
                ),
            }
        },
        |written: &Written| match written {
            Ok((namespace, version, existed)) => {
                let mut sealed = namespace.clone();
                sealed.admission.confirmed = true;
                let version = bus
                    .namespaces
                    .put(&key, sealed.clone(), Precondition::Matches(*version))
                    .unwrap_or(*version);
                Ok((sealed, version, *existed))
            }
            Err(refused) => Err(refused.clone()),
        },
        |written: &Written| {
            if let Ok((_, version, _)) = written {
                let _ = bus.namespaces.delete(&key, Precondition::Matches(*version));
            }
        },
    );
    match published {
        Ok(Ok((namespace, _, true))) => {
            response::json(StatusCode::OK, &namespace_document(&namespace, origins))
        }
        Ok(Ok((namespace, _, false))) => created(&namespace, origins),
        Ok(Err((status, code, message))) => error(status, code, &message),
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
    let mut answer = response::json(StatusCode::CREATED, &namespace_document(namespace, origins));
    let subscription = namespace.id.split('/').nth(2).unwrap_or_default();
    let origin = origins.get(Host::ResourceManager).unwrap_or_default();
    let url = format!(
        "{}/subscriptions/{subscription}/providers/Microsoft.ServiceBus/locations/{}/namespaceOperationResults/{}?api-version={API_VERSION}",
        origin.trim_end_matches('/'),
        namespace.location,
        namespace.operation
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
    let found = bus.namespaces.snapshot().iter().find_map(|(_, entry)| {
        let namespace = &entry.value;
        (namespace.operation == operation
            && namespace
                .id
                .to_ascii_lowercase()
                .starts_with(&prefix.to_ascii_lowercase()))
        .then(|| Arc::clone(namespace))
    });
    let query = call.request.uri().query().unwrap_or_default();
    let polled = query.split('&').any(|field| field == ASYNC_HEADER);
    match found.filter(|namespace| bus.namespace(&namespace.name).is_some()) {
        Some(_) if polled => response::json(
            StatusCode::OK,
            &json!({"name": operation, "status": "Succeeded"}),
        ),
        Some(namespace) => {
            let mut document = namespace_document(&namespace, call.origins);
            document["status"] = json!("Succeeded");
            response::json(StatusCode::OK, &document)
        }
        None => not_found(&format!("namespaceOperationResults/{operation}")),
    }
}

/// The namespace as Resource Manager returns it. Its properties hold the read-only fields of
/// `SBNamespaceProperties` in the pinned specification, in the forms the recording of the
/// namespace create that Azure.ResourceManager.ServiceBus 1.2.0 ships shows: the creation and
/// update times as UTC date-times, `metricId` as the subscription ID and the namespace's name
/// joined by a colon, and `serviceBusEndpoint` as the namespace's HTTPS address on port 443.
fn namespace_document(namespace: &Namespace, origins: &Origins) -> Value {
    let subscription = namespace.id.split('/').nth(2).unwrap_or_default();
    let host = namespace_host(namespace, origins);
    let mut document = json!({
        "id": namespace.id,
        "name": namespace.name,
        "type": NAMESPACE_TYPE,
        "location": namespace.location,
        "sku": {"name": namespace.sku, "tier": namespace.sku},
        "properties": {
            "provisioningState": "Succeeded",
            "status": "Active",
            "createdAt": date_time(namespace.created),
            "updatedAt": date_time(namespace.updated),
            "metricId": format!("{subscription}:{}", namespace.name.to_ascii_lowercase()),
            "serviceBusEndpoint": format!("https://{host}:443/"),
        },
    });
    if !namespace.tags.is_null() {
        document["tags"] = namespace.tags.clone();
    }
    document
}

/// The host name of `namespace`: its name, in lowercase, as the first label under the Service Bus
/// listener's host name. Under a wildcard origin such as
/// `amqps://*.service-bus.azure-double.localhost:5671`, it takes the place of the `*`.
fn namespace_host(namespace: &Namespace, origins: &Origins) -> String {
    let host = origins
        .get(crate::LISTENER)
        .and_then(|origin| origin.split_once("://"))
        .and_then(|(_, rest)| rest.split([':', '/']).next())
        .map(|host| host.strip_prefix("*.").unwrap_or(host))
        .filter(|host| !host.is_empty())
        .unwrap_or(DEFAULT_HOST);
    format!("{}.{host}", namespace.name.to_ascii_lowercase())
}

/// `instant` as an RFC 3339 UTC date-time to the second, such as `2026-07-13T23:44:03Z`.
fn date_time(instant: SystemTime) -> String {
    let seconds = instant
        .duration_since(SystemTime::UNIX_EPOCH)
        .as_ref()
        .map_or(0, Duration::as_secs);
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| OffsetDateTime::from_unix_timestamp(seconds).ok())
        .and_then(|date| date.format(&Rfc3339).ok())
        .unwrap_or_default()
}

fn rule_document(namespace: &Namespace) -> Value {
    json!({
        "id": format!("{}/AuthorizationRules/{ROOT_RULE}", namespace.id),
        "name": ROOT_RULE,
        "type": "Microsoft.ServiceBus/Namespaces/AuthorizationRules",
        "location": namespace.location,
        "properties": {"rights": ["Listen", "Manage", "Send"]},
    })
}

/// The rule's keys and the connection strings made with them, whose endpoint names the namespace
/// as a host under the Service Bus listener's name.
fn keys_document(namespace: &Namespace, origins: &Origins) -> Value {
    let host = namespace_host(namespace, origins);
    let connection = |key: &str| {
        format!("Endpoint=sb://{host}/;SharedAccessKeyName={ROOT_RULE};SharedAccessKey={key}")
    };
    json!({
        "primaryConnectionString": connection(&namespace.keys[0]),
        "secondaryConnectionString": connection(&namespace.keys[1]),
        "primaryKey": namespace.keys[0],
        "secondaryKey": namespace.keys[1],
        "keyName": ROOT_RULE,
    })
}

/// The queue `name` that `body` describes, or the response that refuses it.
fn read_queue(namespace: &Namespace, name: &str, body: &[u8]) -> Result<Queue, Response> {
    let served = |byte: u8| byte.is_ascii_alphanumeric() || b".-_".contains(&byte);
    if !name.bytes().all(served) {
        return Err(error(
            StatusCode::NOT_IMPLEMENTED,
            "NotImplemented",
            &format!(
                "Azure Double doesn't implement Queues_CreateOrUpdate with the name '{name}'; use letters, digits, periods, hyphens and underscores."
            ),
        ));
    }
    let body: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(body) {
            Ok(body) => body,
            Err(_) => return Err(invalid_content("The request body must be a JSON queue.")),
        }
    };
    let properties = &body["properties"];
    if !is_properties(properties) {
        return Err(invalid_content(
            "The properties of a queue must be a JSON object.",
        ));
    }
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
    let queue = match read_queue(namespace, name, body) {
        Ok(queue) => queue,
        Err(refused) => return refused,
    };
    let key = queue_key(&namespace.name, name);
    loop {
        let (contents, condition) = match bus.queues.get(&key) {
            None => (Contents::new(queue.clone()), Precondition::Absent),
            Some(existing) => {
                let old = &existing.value.queue;
                if let Some(setting) = fixed_setting(old, &queue) {
                    return error(
                        StatusCode::NOT_IMPLEMENTED,
                        "NotImplemented",
                        &format!(
                            "Azure Double doesn't implement Queues_CreateOrUpdate with a new {setting} for an existing queue."
                        ),
                    );
                }
                let mut contents = Contents::clone(&existing.value);
                // The old limit still applies to a delivery that failed before the update.
                contents.sweep(bus.clock.now(), false);
                if old.lock_duration != queue.lock_duration
                    || old.max_delivery_count != queue.max_delivery_count
                {
                    contents.unlock();
                    contents.queue = Arc::new(Queue {
                        lock_duration: queue.lock_duration,
                        max_delivery_count: queue.max_delivery_count,
                        ..Queue::clone(old)
                    });
                }
                (contents, Precondition::Matches(existing.version))
            }
        };
        let document = queue_document(&contents.queue);
        if bus.queues.put(&key, contents, condition).is_ok() {
            return response::json(StatusCode::OK, &document);
        }
    }
}

fn list_queues(bus: &Bus, namespace: &Namespace) -> Response {
    let prefix = queue_key(&namespace.name, "");
    let mut queues: Vec<_> = bus
        .queues
        .snapshot()
        .iter()
        .filter(|(key, _)| key.starts_with(&prefix))
        .map(|(key, entry)| (key.to_owned(), queue_document(&entry.value.queue)))
        .collect();
    queues.sort_by(|left, right| left.0.cmp(&right.0));
    let value: Vec<_> = queues.into_iter().map(|(_, document)| document).collect();
    response::json(StatusCode::OK, &json!({ "value": value }))
}

/// Deletes the queue and every message in it. A queue that doesn't exist gets `204`.
pub(crate) fn delete_queue(bus: &Bus, namespace: &Namespace, name: &str) -> Response {
    let key = queue_key(&namespace.name, name);
    let deleted = bus.queues.delete(&key, Precondition::None).unwrap_or(false);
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
fn parse_duration(text: &str) -> Option<Duration> {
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

fn format_duration(duration: Duration) -> String {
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

fn generate_keys() -> Result<[String; 2], Response> {
    let mut keys = [String::new(), String::new()];
    for key in &mut keys {
        let bytes = secret::bytes::<KEY_BYTES>().map_err(|failure| random_failed(&failure))?;
        *key = STANDARD.encode(bytes);
    }
    Ok(keys)
}

fn random_failed(failure: &str) -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "InternalError",
        &format!("The operating system's random source failed: {failure}."),
    )
}

fn not_found(resource: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        "ResourceNotFound",
        &format!("The Resource '{resource}' was not found."),
    )
}

fn invalid_content(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "InvalidRequestContent", message)
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    response::json(
        status,
        &json!({"error": {"code": code, "message": message}}),
    )
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use azure_double_provider::http::StatusCode;
    use azure_double_provider::resources::Admission;
    use serde_json::Value;

    use super::{blocked, date_time, format_duration, is_namespace_name, parse_duration};
    use crate::bus::Namespace;

    fn admission(incarnation: u64) -> Admission {
        Admission {
            incarnation: Some(incarnation),
            write: incarnation,
            confirmed: true,
        }
    }

    #[test]
    fn a_write_that_a_deleted_resource_group_admitted_replaces_nothing() {
        let current = Namespace {
            id: "/namespaces/orders-bus".to_owned(),
            name: "orders-bus".to_owned(),
            location: "westus".to_owned(),
            sku: "Standard".to_owned(),
            tags: Value::Null,
            keys: [String::new(), String::new()],
            operation: String::new(),
            created: SystemTime::UNIX_EPOCH,
            updated: SystemTime::UNIX_EPOCH,
            admission: admission(2),
        };
        let refusal = |incarnation| {
            blocked(&current, &current.id, "WestUS", &admission(incarnation))
                .map(|(status, code, _)| (status, code))
        };
        assert_eq!(
            refusal(1),
            Some((StatusCode::NOT_FOUND, "ResourceGroupNotFound"))
        );
        assert_eq!(refusal(2), None);
        assert_eq!(refusal(3), None);
    }

    #[test]
    fn a_namespace_name_follows_the_naming_rules() {
        for valid in ["orders", "Orders-1", &"a".repeat(50)] {
            assert!(is_namespace_name(valid), "{valid}");
        }
        for invalid in [
            "short",
            "1orders",
            "-orders",
            "orders-",
            "or_ders",
            &"a".repeat(51),
        ] {
            assert!(!is_namespace_name(invalid), "{invalid}");
        }
    }

    #[test]
    fn times_are_utc_date_times_to_the_second() {
        let instant = SystemTime::UNIX_EPOCH + Duration::from_millis(1_783_986_243_793);
        assert_eq!(date_time(instant), "2026-07-13T23:44:03Z");
        assert_eq!(date_time(SystemTime::UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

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
