//! The Resource Manager operations of Event Hubs at api-version 2026-01-01, as the pinned
//! specification `Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json` defines them:
//! namespaces, their `RootManageSharedAccessKey` rule and its keys, event hubs, and consumer
//! groups. A namespace exists only after a request creates it, and creating it generates the rule's
//! two keys from the operating system's random source. Nothing configures a namespace or a key at
//! startup, and no key is built in.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use azure_double_provider::http::StatusCode;
use azure_double_provider::namespaces::{
    Namespace, Neutral, ROOT_RULE, Service, Write, check_name, date_time, invalid_content,
    is_properties, location_and_sku, not_found, not_implemented, publish, served_sku, unserved,
    unserved_settings,
};
use azure_double_provider::resources::is_under;
use azure_double_provider::response::{self, error};
use azure_double_provider::{Access, Call, Host, Origins, Response, form, routes};
use azure_double_state::{Precondition, PutRefused, Snapshot};
use serde_json::{Value, json};

use crate::hubs::{DEFAULT_GROUP, EventHub, Group, Hubs, group_key, hub_key};
use crate::retention;

/// The api-version that Azure.ResourceManager.EventHubs 1.3.0 sends.
const API_VERSION: &str = "2026-01-01";
const NAMESPACE_TYPE: &str = "Microsoft.EventHub/Namespaces";
/// What tells an Event Hubs namespace from the namespaces of another service.
const SERVICE: Service = Service {
    provider: "Microsoft.EventHub",
    rules: "authorizationRules",
    listener: crate::LISTENER,
    default_host: "event-hubs.azure-double.localhost",
};
/// The most partitions an event hub of a Basic or Standard namespace has, as the
/// [Event Hubs quotas](https://learn.microsoft.com/azure/event-hubs/event-hubs-quotas) give it.
const MAX_PARTITIONS: u64 = 32;
/// The partitions of an event hub whose request names no count.
const DEFAULT_PARTITIONS: u32 = 4;
/// The code of a `400` for a value that the service refuses.
pub(crate) const BAD_REQUEST: &str = "MessagingGatewayBadRequest";
/// The most event hubs a Basic or Standard namespace has, from the same quotas.
const MAX_EVENT_HUBS: usize = 10;
/// The most namespaces in one page of a list.
const PAGE: usize = 100;
/// The writable properties of a namespace that Azure Double has no behavior for, each with the one
/// value that asks for none.
const NAMESPACE_DEFAULTS: [(&str, Neutral); 6] = [
    ("disableLocalAuth", Neutral::Flag(false)),
    ("isAutoInflateEnabled", Neutral::Flag(false)),
    ("kafkaEnabled", Neutral::Flag(false)),
    ("minimumTlsVersion", Neutral::Text("1.2")),
    ("publicNetworkAccess", Neutral::Text("Enabled")),
    ("zoneRedundant", Neutral::Flag(false)),
];
/// The event hub properties that [`put_event_hub`] reads, and the ones the specification marks as
/// read-only, which a client can send back as it read them.
const HUB_KNOWN: [&str; 7] = [
    "messageRetentionInDays",
    "partitionCount",
    "retentionDescription",
    "createdAt",
    "identifier",
    "partitionIds",
    "updatedAt",
];
/// The writable event hub properties that Azure Double has no behavior for, with the one value
/// that asks for none.
const HUB_DEFAULTS: [(&str, Neutral); 1] = [("status", Neutral::Text("Active"))];
/// The consumer group properties that the specification marks as read-only.
const GROUP_KNOWN: [&str; 2] = ["createdAt", "updatedAt"];
/// The fields of an event hub or a consumer group beside its properties, which the specification
/// marks as read-only.
const RESOURCE_KNOWN: [&str; 6] = ["properties", "id", "location", "name", "systemData", "type"];
/// The fields of a namespace that [`read_namespace`] reads, and the read-only ones.
const NAMESPACE_FIELDS: [&str; 8] = [
    "location",
    "properties",
    "sku",
    "tags",
    "id",
    "name",
    "systemData",
    "type",
];

routes! {
    /// Resource Manager requests for namespaces and their resources.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum NamespaceRoute<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}", operation = "Namespaces_CreateOrUpdate")]
        PutNamespace { subscriptionId, resourceGroupName, namespaceName } = "event-hubs-namespace-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}", operation = "Namespaces_Get")]
        GetNamespace { subscriptionId, resourceGroupName, namespaceName } = "event-hubs-namespace-get",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}", operation = "Namespaces_Delete")]
        DeleteNamespace { subscriptionId, resourceGroupName, namespaceName } = "event-hubs-namespace-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.EventHub/namespaces", operation = "Namespaces_List")]
        ListNamespaces { subscriptionId } = "event-hubs-namespace-list",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces", operation = "Namespaces_ListByResourceGroup")]
        ListNamespacesByGroup { subscriptionId, resourceGroupName } = "event-hubs-namespace-list-by-group",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/authorizationRules/{authorizationRuleName}", operation = "Namespaces_GetAuthorizationRule")]
        GetAuthorizationRule { subscriptionId, resourceGroupName, namespaceName, authorizationRuleName } = "event-hubs-rule-get",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/authorizationRules/{authorizationRuleName}/listKeys", operation = "Namespaces_ListKeys")]
        ListKeys { subscriptionId, resourceGroupName, namespaceName, authorizationRuleName } = "event-hubs-rule-keys",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs/{eventHubName}", operation = "EventHubs_CreateOrUpdate")]
        PutHub { subscriptionId, resourceGroupName, namespaceName, eventHubName } = "event-hubs-event-hub-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs/{eventHubName}", operation = "EventHubs_Get")]
        GetHub { subscriptionId, resourceGroupName, namespaceName, eventHubName } = "event-hubs-event-hub-get",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs", operation = "EventHubs_ListByNamespace")]
        ListHubs { subscriptionId, resourceGroupName, namespaceName } = "event-hubs-event-hub-list",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs/{eventHubName}", operation = "EventHubs_Delete")]
        DeleteHub { subscriptionId, resourceGroupName, namespaceName, eventHubName } = "event-hubs-event-hub-delete",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups/{consumerGroupName}", operation = "ConsumerGroups_CreateOrUpdate")]
        PutGroup { subscriptionId, resourceGroupName, namespaceName, eventHubName, consumerGroupName } = "event-hubs-consumer-group-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups", operation = "ConsumerGroups_ListByEventHub")]
        ListGroups { subscriptionId, resourceGroupName, namespaceName, eventHubName } = "event-hubs-consumer-group-list",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups/{consumerGroupName}", operation = "ConsumerGroups_Get")]
        GetGroup { subscriptionId, resourceGroupName, namespaceName, eventHubName, consumerGroupName } = "event-hubs-consumer-group-get",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub/namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups/{consumerGroupName}", operation = "ConsumerGroups_Delete")]
        DeleteGroup { subscriptionId, resourceGroupName, namespaceName, eventHubName, consumerGroupName } = "event-hubs-consumer-group-delete",
    }
}

/// The checks Resource Manager runs before [`handle`] answers `route`.
pub(crate) fn access(route: NamespaceRoute<'_>) -> Access {
    let action = match route {
        NamespaceRoute::PutNamespace { .. } => "Microsoft.EventHub/namespaces/write",
        NamespaceRoute::GetNamespace { .. }
        | NamespaceRoute::ListNamespaces { .. }
        | NamespaceRoute::ListNamespacesByGroup { .. } => "Microsoft.EventHub/namespaces/read",
        NamespaceRoute::DeleteNamespace { .. } => "Microsoft.EventHub/namespaces/delete",
        NamespaceRoute::GetAuthorizationRule { .. } => {
            "Microsoft.EventHub/namespaces/authorizationRules/read"
        }
        NamespaceRoute::ListKeys { .. } => {
            "Microsoft.EventHub/namespaces/authorizationRules/listkeys/action"
        }
        NamespaceRoute::PutHub { .. } => "Microsoft.EventHub/namespaces/eventhubs/write",
        NamespaceRoute::GetHub { .. } | NamespaceRoute::ListHubs { .. } => {
            "Microsoft.EventHub/namespaces/eventhubs/read"
        }
        NamespaceRoute::DeleteHub { .. } => "Microsoft.EventHub/namespaces/eventhubs/delete",
        NamespaceRoute::PutGroup { .. } => {
            "Microsoft.EventHub/namespaces/eventhubs/consumergroups/write"
        }
        NamespaceRoute::GetGroup { .. } | NamespaceRoute::ListGroups { .. } => {
            "Microsoft.EventHub/namespaces/eventhubs/consumergroups/read"
        }
        NamespaceRoute::DeleteGroup { .. } => {
            "Microsoft.EventHub/namespaces/eventhubs/consumergroups/delete"
        }
    };
    Access {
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
    }
}

/// Answers a request that passed the checks [`access`] declares.
pub(crate) fn handle(hubs: &Hubs, call: &Call<'_>, route: NamespaceRoute<'_>) -> Response {
    match route {
        NamespaceRoute::ListNamespaces {
            subscriptionId: subscription,
        } => return list_namespaces(hubs, call, &format!("/subscriptions/{subscription}")),
        NamespaceRoute::ListNamespacesByGroup {
            subscriptionId: subscription,
            resourceGroupName: group,
        } => {
            let scope = format!("/subscriptions/{subscription}/resourceGroups/{group}");
            return list_namespaces(hubs, call, &scope);
        }
        _ => {}
    }
    let id = SERVICE.id(call);
    let name = call
        .param("namespaceName")
        .expect("every route captures the namespace");
    if let NamespaceRoute::PutNamespace { .. } = route {
        return create_namespace(hubs, &id, name, call.request.body(), call.origins);
    }
    let Some(namespace) = hubs
        .namespace(name)
        .filter(|namespace| namespace.id.eq_ignore_ascii_case(&id))
    else {
        // The specification declares `204` for a delete of a resource that doesn't exist.
        if matches!(route, NamespaceRoute::DeleteNamespace { .. }) {
            return empty(StatusCode::NO_CONTENT);
        }
        return not_found(&format!("{NAMESPACE_TYPE}/{name}"));
    };
    match route {
        NamespaceRoute::PutNamespace { .. }
        | NamespaceRoute::ListNamespaces { .. }
        | NamespaceRoute::ListNamespacesByGroup { .. } => {
            unreachable!("these precede the namespace lookup")
        }
        NamespaceRoute::DeleteNamespace { .. } => deleted(hubs.delete_namespace(&namespace)),
        NamespaceRoute::GetNamespace { .. } => {
            response::json(StatusCode::OK, &SERVICE.document(&namespace, call.origins))
        }
        NamespaceRoute::GetAuthorizationRule {
            authorizationRuleName: rule,
            ..
        }
        | NamespaceRoute::ListKeys {
            authorizationRuleName: rule,
            ..
        } => {
            if !rule.eq_ignore_ascii_case(ROOT_RULE) {
                return not_found(&format!("{NAMESPACE_TYPE}/AuthorizationRules/{rule}"));
            }
            if matches!(route, NamespaceRoute::GetAuthorizationRule { .. }) {
                response::json(StatusCode::OK, &SERVICE.rule_document(&namespace))
            } else {
                response::json(
                    StatusCode::OK,
                    &SERVICE.keys_document(&namespace, call.origins),
                )
            }
        }
        NamespaceRoute::PutHub {
            eventHubName: hub, ..
        } => put_event_hub(hubs, &namespace, hub, call.request.body()),
        NamespaceRoute::ListHubs { .. } => list_event_hubs(hubs, &namespace),
        NamespaceRoute::DeleteHub {
            eventHubName: hub, ..
        } => deleted(hubs.delete_event_hub(&namespace.name, hub)),
        NamespaceRoute::GetHub {
            eventHubName: hub, ..
        } => with_hub(hubs, &namespace, hub, |event_hub| {
            response::json(StatusCode::OK, &hub_document(event_hub))
        }),
        NamespaceRoute::PutGroup {
            eventHubName: hub,
            consumerGroupName: group,
            ..
        } => with_hub(hubs, &namespace, hub, |event_hub| {
            put_group(hubs, &namespace, event_hub, group, call.request.body())
        }),
        NamespaceRoute::ListGroups {
            eventHubName: hub, ..
        } => with_hub(hubs, &namespace, hub, |event_hub| {
            list_groups(hubs, event_hub)
        }),
        NamespaceRoute::GetGroup {
            eventHubName: hub,
            consumerGroupName: group,
            ..
        } => with_hub(hubs, &namespace, hub, |event_hub| {
            get_group(hubs, event_hub, &group_name(group))
        }),
        NamespaceRoute::DeleteGroup {
            eventHubName: hub,
            consumerGroupName: group,
            ..
        } => with_hub(hubs, &namespace, hub, |event_hub| {
            delete_group(hubs, event_hub, &group_name(group))
        }),
    }
}

/// The consumer group a path segment names. The Azure SDKs send the `$` of [`DEFAULT_GROUP`] as
/// `%24`, and no other character a group name can have needs encoding.
fn group_name(segment: &str) -> Cow<'_, str> {
    segment.strip_prefix("%24").map_or_else(
        || Cow::Borrowed(segment),
        |rest| Cow::Owned(format!("${rest}")),
    )
}

/// Deletes a consumer group, except the [`DEFAULT_GROUP`] of the event hub.
fn delete_group(hubs: &Hubs, event_hub: &EventHub, group: &str) -> Response {
    if group.eq_ignore_ascii_case(DEFAULT_GROUP) {
        return not_implemented(&format!(
            "Azure Double doesn't implement ConsumerGroups_Delete of {DEFAULT_GROUP}."
        ));
    }
    deleted(hubs.delete_group(event_hub, group))
}

/// An answer with no body.
fn empty(status: StatusCode) -> Response {
    let mut answer = Response::default();
    *answer.status_mut() = status;
    answer
}

/// The answer to a delete: `200` when it removed the resource, and `204` when there was none.
fn deleted(existed: bool) -> Response {
    empty(if existed {
        StatusCode::OK
    } else {
        StatusCode::NO_CONTENT
    })
}

/// One page of the namespaces under `scope`, in name order, from the one after the
/// `continuation` of the request's `nextLink`.
fn list_namespaces(hubs: &Hubs, call: &Call<'_>, scope: &str) -> Response {
    let query = form::fields(call.request.uri().query().unwrap_or_default());
    let after = query.get("continuation");
    let snapshot = hubs.namespaces.snapshot();
    let mut found = snapshot.iter().filter(|(key, entry)| {
        let namespace = &entry.value;
        after.is_none_or(|last| *key > last.as_str())
            && is_under(&namespace.id, scope)
            && hubs
                .resources
                .reachable(&namespace.id, &namespace.admission)
    });
    let mut last = "";
    let value: Vec<_> = found
        .by_ref()
        .take(PAGE)
        .map(|(key, entry)| {
            last = key;
            SERVICE.document(&entry.value, call.origins)
        })
        .collect();
    let mut page = json!({ "value": value });
    if found.next().is_some() {
        let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
        page["nextLink"] = json!(format!(
            "{}{}?api-version={API_VERSION}&continuation={last}",
            origin.trim_end_matches('/'),
            call.request.uri().path()
        ));
    }
    response::json(StatusCode::OK, &page)
}

fn with_hub(
    hubs: &Hubs,
    namespace: &Namespace,
    name: &str,
    answer: impl FnOnce(&EventHub) -> Response,
) -> Response {
    match hubs.event_hub(&namespace.name, name) {
        Some(hub) => answer(&hub),
        None => not_found(&format!("{NAMESPACE_TYPE}/EventHubs/{name}")),
    }
}

/// Whether `name` is 1 to `longest` letters, digits, periods, hyphens and underscores that start
/// and end with a letter or a digit, as the naming rules of Resource Manager require of an event
/// hub (256) and a consumer group (50).
fn is_entity_name(name: &str, longest: usize) -> bool {
    (1..=longest).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
        && name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && name.ends_with(|last: char| last.is_ascii_alphanumeric())
}

/// Whether `tags` is null, absent, or an object of strings.
fn is_tags(tags: &Value) -> bool {
    tags.is_null()
        || tags
            .as_object()
            .is_some_and(|tags| tags.values().all(Value::is_string))
}

/// The JSON body of a request, or an empty object for an empty body.
fn read_body(body: &[u8], what: &str, operation: &str, known: &[&str]) -> Result<Value, Response> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(body) if body.is_object() && is_properties(&body["properties"]) => {
            unserved(operation, &body, &[], known).map_or(Ok(body), Err)
        }
        _ => Err(invalid_content(&format!(
            "The request body must be a JSON {what} whose properties are an object."
        ))),
    }
}

/// The operations that create or update a namespace, an event hub, and a consumer group.
const OPERATION: &str = "Namespaces_CreateOrUpdate";
const HUB_OPERATION: &str = "EventHubs_CreateOrUpdate";
const GROUP_OPERATION: &str = "ConsumerGroups_CreateOrUpdate";

/// Reads the request to create the namespace `name`: its body, and the served SKU it names.
fn read_namespace(name: &str, body: &[u8]) -> Result<(Value, &'static str), Response> {
    check_name(name)?;
    let body = read_body(body, "namespace", OPERATION, &NAMESPACE_FIELDS)?;
    let (_, sku) = location_and_sku(&body)?;
    if !is_tags(&body["tags"]) {
        return Err(invalid_content(
            "The tags of a namespace must be an object of strings.",
        ));
    }
    let sku = served_sku(sku)?;
    match unserved_settings(&body, sku, &NAMESPACE_DEFAULTS) {
        Some(refused) => Err(refused),
        None => Ok((body, sku)),
    }
}

/// Creates the namespace `name` at resource ID `id`, or updates its SKU and keeps its keys and
/// event hubs. A namespace name names one namespace across every subscription. The specification
/// declares `200` for the operation, and the namespace it returns has finished provisioning, so the
/// client's long-running operation ends with the first answer.
fn create_namespace(hubs: &Hubs, id: &str, name: &str, body: &[u8], origins: &Origins) -> Response {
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
        operation: &hubs.next_incarnation().to_string(),
        now: hubs.clock.now(),
    };
    match publish(&hubs.namespaces, &hubs.resources, &write) {
        Ok((namespace, _)) => {
            response::json(StatusCode::OK, &SERVICE.document(&namespace, origins))
        }
        Err(refused) => refused,
    }
}

/// The partition count that the event hub `properties` ask for.
fn read_partitions(properties: &Value) -> Result<u32, Response> {
    let count = &properties["partitionCount"];
    if count.is_null() {
        return Ok(DEFAULT_PARTITIONS);
    }
    match count.as_u64() {
        Some(count) if (1..=MAX_PARTITIONS).contains(&count) => {
            Ok(u32::try_from(count).unwrap_or(DEFAULT_PARTITIONS))
        }
        asked => Err(error(
            StatusCode::BAD_REQUEST,
            if asked == Some(0) {
                "InvalidResourceDefinitionBadRequest"
            } else {
                BAD_REQUEST
            },
            &format!("The property partitionCount must be from 1 to {MAX_PARTITIONS}."),
        )),
    }
}

/// Creates the event hub `name` with the partition count and retention its request names, or
/// rewrites one with the same count. Its partitions are `0` up to the count.
fn put_event_hub(hubs: &Hubs, namespace: &Namespace, name: &str, body: &[u8]) -> Response {
    if !is_entity_name(name, 256) {
        return not_implemented(&format!(
            "Azure Double doesn't implement EventHubs_CreateOrUpdate with the name '{name}'; use 1 to 256 letters, digits, periods, hyphens and underscores that start and end with a letter or a digit."
        ));
    }
    let body = match read_body(body, "event hub", HUB_OPERATION, &RESOURCE_KNOWN) {
        Ok(body) => body,
        Err(refused) => return refused,
    };
    let properties = &body["properties"];
    if let Some(refused) = unserved(HUB_OPERATION, properties, &HUB_DEFAULTS, &HUB_KNOWN) {
        return refused;
    }
    let asked = read_partitions(properties)
        .and_then(|partitions| Ok((partitions, retention::read(properties, &namespace.sku)?)));
    let (partitions, retention) = match asked {
        Ok(asked) => asked,
        Err(refused) => return refused,
    };
    let key = hub_key(&namespace.name, name);
    let now = hubs.clock.now();
    let current = hubs.entities.get(&key);
    if let Some(entry) = &current
        && entry.value.partitions != partitions
    {
        return error(
            StatusCode::BAD_REQUEST,
            BAD_REQUEST,
            &format!(
                "The event hub '{name}' has {} partitions, and the {} tier can't change the count.",
                entry.value.partitions, namespace.sku
            ),
        );
    }
    let event_hub = current.as_ref().map_or_else(
        || EventHub {
            id: format!("{}/eventhubs/{name}", namespace.id),
            namespace: namespace.name.clone(),
            name: name.to_owned(),
            incarnation: hubs.next_incarnation(),
            partitions,
            retention,
            turns: Arc::new(AtomicU64::new(0)),
            created: now,
            updated: now,
        },
        |entry| EventHub {
            retention,
            updated: now,
            ..EventHub::clone(&entry.value)
        },
    );
    let precondition = current.as_ref().map_or(Precondition::Absent, |entry| {
        Precondition::Matches(entry.version)
    });
    let prefix = hub_key(&namespace.name, "");
    let within = |held: &Snapshot<EventHub>| {
        let others = held
            .iter()
            .filter(|(other, _)| other.starts_with(&prefix) && *other != key);
        if others.count() < MAX_EVENT_HUBS {
            Ok(())
        } else {
            Err(over_limit(&format!(
                "The namespace '{}' has {MAX_EVENT_HUBS} event hubs, the most it can have.",
                namespace.name
            )))
        }
    };
    match hubs
        .entities
        .put_checked(&key, event_hub.clone(), precondition, within)
    {
        Ok(version) => {
            // A delete removes the namespace before its event hubs, so an event hub stored after
            // that removal is still there now.
            if hubs
                .namespace(&namespace.name)
                .is_none_or(|current| current.operation != namespace.operation)
            {
                let _ = hubs.entities.delete(&key, Precondition::Matches(version));
                return not_found(&format!("{NAMESPACE_TYPE}/{}", namespace.name));
            }
            response::json(StatusCode::OK, &hub_document(&event_hub))
        }
        Err(PutRefused::Check(refused)) => refused,
        Err(PutRefused::Precondition(_)) => error(
            StatusCode::CONFLICT,
            "Conflict",
            &format!("Another request changed the event hub '{name}'. Try again."),
        ),
    }
}

fn list_event_hubs(hubs: &Hubs, namespace: &Namespace) -> Response {
    let prefix = hub_key(&namespace.name, "");
    let mut found: Vec<_> = hubs
        .entities
        .snapshot()
        .iter()
        .filter(|(key, _)| key.starts_with(&prefix))
        .map(|(key, entry)| (key.to_owned(), hub_document(&entry.value)))
        .collect();
    found.sort_by(|left, right| left.0.cmp(&right.0));
    let value: Vec<_> = found.into_iter().map(|(_, document)| document).collect();
    response::json(StatusCode::OK, &json!({ "value": value }))
}

/// The event hub as Resource Manager returns it: the fields of the `Eventhub` definition in the
/// pinned specification that Azure Double has behavior for.
fn hub_document(event_hub: &EventHub) -> Value {
    let ids: Vec<String> = (0..event_hub.partitions).map(|id| id.to_string()).collect();
    let mut document = json!({
        "id": event_hub.id,
        "name": event_hub.name,
        "type": "Microsoft.EventHub/Namespaces/EventHubs",
        "properties": {
            "partitionCount": event_hub.partitions,
            "partitionIds": ids,
            "status": "Active",
            "createdAt": date_time(event_hub.created),
            "updatedAt": date_time(event_hub.updated),
        },
    });
    retention::write(&mut document["properties"], event_hub.retention);
    document
}

/// The most consumer groups an event hub of a namespace with the SKU `sku` has besides `$Default`,
/// as the [Event Hubs quotas](https://learn.microsoft.com/azure/event-hubs/event-hubs-quotas)
/// give it.
fn max_groups(sku: &str) -> usize {
    if sku == "Basic" { 0 } else { 20 }
}

/// Creates the consumer group `name` on the event hub, or rewrites it.
fn put_group(
    hubs: &Hubs,
    namespace: &Namespace,
    event_hub: &EventHub,
    name: &str,
    body: &[u8],
) -> Response {
    if !is_entity_name(name, 50) && !name.eq_ignore_ascii_case(DEFAULT_GROUP) {
        return not_implemented(&format!(
            "Azure Double doesn't implement ConsumerGroups_CreateOrUpdate with the name '{name}'; use 1 to 50 letters, digits, periods, hyphens and underscores that start and end with a letter or a digit."
        ));
    }
    let body = match read_body(body, "consumer group", GROUP_OPERATION, &RESOURCE_KNOWN) {
        Ok(body) => body,
        Err(refused) => return refused,
    };
    if let Some(refused) = unserved(GROUP_OPERATION, &body["properties"], &[], &GROUP_KNOWN) {
        return refused;
    }
    let now = hubs.clock.now();
    let key = group_key(event_hub, name);
    let default = group_key(event_hub, DEFAULT_GROUP);
    let group = hubs.groups.get(&key).map_or_else(
        || {
            if key == default {
                Group {
                    updated: now,
                    ..default_group(event_hub)
                }
            } else {
                Group {
                    id: format!("{}/consumergroups/{name}", event_hub.id),
                    name: name.to_owned(),
                    created: now,
                    updated: now,
                }
            }
        },
        |entry| Group {
            updated: now,
            ..Group::clone(&entry.value)
        },
    );
    let prefix = group_key(event_hub, "");
    let limit = max_groups(&namespace.sku);
    let within = |held: &Snapshot<Group>| {
        let others = held
            .iter()
            .filter(|(other, _)| other.starts_with(&prefix) && *other != key && *other != default);
        if key == default || others.count() < limit || held.get(&key).is_some() {
            Ok(())
        } else {
            let refused = format!(
                "The {} tier allows {limit} consumer groups besides {DEFAULT_GROUP}, and the event hub '{}' has them.",
                namespace.sku, event_hub.name
            );
            Err(if limit == 0 {
                error(StatusCode::BAD_REQUEST, BAD_REQUEST, &refused)
            } else {
                over_limit(&refused)
            })
        }
    };
    if let Err(PutRefused::Check(refused)) =
        hubs.groups
            .put_checked(&key, group.clone(), Precondition::None, within)
    {
        return refused;
    }
    // A delete removes the event hub before its consumer groups, so a group stored after that
    // removal is still there now.
    if !hubs.exists(event_hub) {
        let _ = hubs.groups.delete(&key, Precondition::None);
        return not_found(&format!("{NAMESPACE_TYPE}/EventHubs/{}", event_hub.name));
    }
    response::json(StatusCode::OK, &group_document(&group))
}

/// The consumer group `name` of the event hub.
fn get_group(hubs: &Hubs, event_hub: &EventHub, name: &str) -> Response {
    let stored = hubs.groups.get(&group_key(event_hub, name));
    match stored {
        Some(entry) => response::json(StatusCode::OK, &group_document(&entry.value)),
        None if name.eq_ignore_ascii_case(DEFAULT_GROUP) => {
            response::json(StatusCode::OK, &group_document(&default_group(event_hub)))
        }
        None => not_found(&format!("{NAMESPACE_TYPE}/EventHubs/ConsumerGroups/{name}")),
    }
}

/// The consumer group `$Default`, which the event hub has from its creation.
fn default_group(event_hub: &EventHub) -> Group {
    Group {
        id: format!("{}/consumergroups/{DEFAULT_GROUP}", event_hub.id),
        name: DEFAULT_GROUP.to_owned(),
        created: event_hub.created,
        updated: event_hub.created,
    }
}

/// The event hub's consumer groups: `$Default`, which the event hub has from its creation, and
/// each one a request created.
fn list_groups(hubs: &Hubs, event_hub: &EventHub) -> Response {
    let prefix = group_key(event_hub, "");
    let mut found: Vec<(String, Arc<Group>)> = hubs
        .groups
        .snapshot()
        .iter()
        .filter(|(key, _)| key.starts_with(&prefix))
        .map(|(key, entry)| (key.to_owned(), Arc::clone(&entry.value)))
        .collect();
    found.sort_by(|left, right| left.0.cmp(&right.0));
    let mut value = Vec::new();
    if !found
        .iter()
        .any(|(_, group)| group.name.eq_ignore_ascii_case(DEFAULT_GROUP))
    {
        value.push(group_document(&default_group(event_hub)));
    }
    value.extend(found.iter().map(|(_, group)| group_document(group)));
    response::json(StatusCode::OK, &json!({ "value": value }))
}

fn group_document(group: &Group) -> Value {
    json!({
        "id": group.id,
        "name": group.name,
        "type": "Microsoft.EventHub/Namespaces/EventHubs/ConsumerGroups",
        "properties": {
            "createdAt": date_time(group.created),
            "updatedAt": date_time(group.updated),
        },
    })
}

/// The answer to a write over one of the tier's limits.
fn over_limit(message: &str) -> Response {
    error(StatusCode::CONFLICT, "MessagingGatewayForbidden", message)
}

#[cfg(test)]
mod tests {
    use azure_double_provider::http::StatusCode;
    use azure_double_provider::namespaces::Namespace;
    use azure_double_state::Precondition;

    use super::{is_entity_name, put_event_hub};
    use crate::hubs::fixture::{event_hub, hubs};

    #[test]
    fn a_namespace_delete_leaves_the_event_hubs_of_a_namespace_created_again() {
        let hubs = hubs("Standard");
        let old = hubs.namespace("orders").unwrap();
        event_hub(&hubs, "telemetry", 1);
        assert!(hubs.remove_namespace(&old));
        // Other requests create both again before the delete goes on.
        let again = Namespace {
            operation: "again".to_owned(),
            ..Namespace::clone(&old)
        };
        hubs.namespaces
            .put("orders", again.clone(), Precondition::Absent)
            .unwrap();
        let body = br#"{"properties":{"partitionCount":2}}"#;
        assert_eq!(
            put_event_hub(&hubs, &again, "telemetry", body).status(),
            StatusCode::OK
        );
        hubs.remove_event_hubs(&old);
        let kept = hubs.event_hub("orders", "telemetry").expect("the new hub");
        assert_eq!(kept.partitions, 2);
        assert_eq!(hubs.entities.snapshot().iter().count(), 1);
    }

    #[test]
    fn names_follow_the_naming_rules() {
        for valid in ["a", "telemetry.v1", "audit_log-2"] {
            assert!(is_entity_name(valid, 50), "{valid}");
        }
        for invalid in ["", "-a", "a-", "a/b", "$Default", &"a".repeat(51)] {
            assert!(!is_entity_name(invalid, 50), "{invalid}");
        }
    }
}
