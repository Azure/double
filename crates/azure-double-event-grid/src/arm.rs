//! The Resource Manager routes, and the topics, namespaces, namespace topics and event
//! subscriptions that they write.

use std::sync::{Arc, Weak};
use std::time::Duration;

use azure_double_provider::http::StatusCode;
use azure_double_provider::namespaces::{invalid_content, not_found, not_implemented};
use azure_double_provider::resources::{Admission, Holdings, Resources, decode, is_under};
use azure_double_provider::serde_json::{Map, Value, json};
use azure_double_provider::{Call, Origins, Response, response, secret};
use azure_double_state::{Precondition, Store, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::accepted::Accepted;
use crate::input::{self, Delivery, Tracked};
use crate::queue::Queue;
use crate::routes::ResourceRoute;
use crate::wire::Schema;

/// The version of the Resource Manager API that `Azure.ResourceManager.EventGrid` 1.1.0 sends.
pub(crate) const API_VERSION: &str = "2025-02-15";

const TOPIC: &str = "Microsoft.EventGrid/topics";
const NAMESPACE: &str = "Microsoft.EventGrid/namespaces";
const NAMESPACE_TOPIC: &str = "Microsoft.EventGrid/namespaces/topics";
const SUBSCRIPTION: &str = "Microsoft.EventGrid/namespaces/topics/eventSubscriptions";

/// The resource that a path names.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    /// The ID, with each part decoded except for a slash in it.
    pub(crate) id: String,
    /// The last part of the ID.
    pub(crate) name: String,
    /// The resource type.
    pub(crate) kind: &'static str,
    group: String,
}

/// The decoded `part` of a path. A slash stays encoded, so that one part never names the parts of
/// another resource's ID. No resource has such a name.
fn segment(part: &str) -> String {
    decode(part).replace('/', "%2F")
}

impl Target {
    fn new(kind: &'static str, subscription: &str, group: &str, names: &[&str]) -> Self {
        let group = segment(group);
        let mut id = format!(
            "/subscriptions/{}/resourceGroups/{group}/providers/Microsoft.EventGrid",
            segment(subscription)
        );
        let mut name = String::new();
        for (collection, part) in kind.split('/').skip(1).zip(names) {
            name = segment(part);
            id.push('/');
            id.push_str(collection);
            id.push('/');
            id.push_str(&name);
        }
        Self {
            id,
            name,
            kind,
            group,
        }
    }

    /// The custom topic that the encoded parts of a path name.
    pub(crate) fn topic(subscription: &str, group: &str, topic: &str) -> Self {
        Self::new(TOPIC, subscription, group, &[topic])
    }

    /// The topic of a namespace that the encoded parts of a path name.
    pub(crate) fn namespace_topic(
        subscription: &str,
        group: &str,
        namespace: &str,
        topic: &str,
    ) -> Self {
        Self::new(NAMESPACE_TOPIC, subscription, group, &[namespace, topic])
    }

    /// The event subscription of a namespace topic that the encoded parts of a path name.
    pub(crate) fn subscription(
        subscription: &str,
        group: &str,
        namespace: &str,
        topic: &str,
        name: &str,
    ) -> Self {
        Self::new(SUBSCRIPTION, subscription, group, &[namespace, topic, name])
    }
}

/// A resource, which the service renders as JSON when it answers.
#[derive(Clone)]
pub(crate) struct Resource {
    /// The ID, as its creator spelled it.
    pub(crate) id: String,
    name: String,
    pub(crate) kind: Kind,
    admission: Admission,
}

/// What each type of resource holds.
#[derive(Clone)]
pub(crate) enum Kind {
    Topic {
        tracked: Tracked,
        schema: Schema,
        keys: Arc<[String; 2]>,
        accepted: Arc<Accepted>,
    },
    Namespace(Tracked),
    NamespaceTopic {
        days: u64,
    },
    Subscription {
        delivery: Delivery,
        queue: Arc<Queue>,
    },
}

/// What a request asks a resource to be, once its body is read.
#[derive(Clone)]
enum Wanted {
    Topic(Tracked, Option<Schema>, Arc<[String; 2]>),
    Namespace(Tracked),
    NamespaceTopic(u64),
    Subscription(Delivery),
}

/// The ID of the resource that holds `id`, for a topic of a namespace or its subscription.
fn parent(target: &Target) -> Option<&str> {
    let (rest, _) = target.id.rsplit_once('/')?;
    matches!(target.kind, NAMESPACE_TOPIC | SUBSCRIPTION)
        .then(|| rest.rsplit_once('/'))?
        .map(|(id, _)| id)
}

impl Wanted {
    /// The resource's new state over `existing`, under `parent`.
    fn over(self, existing: Option<&Kind>, parent: Option<&Kind>) -> Result<Kind, Response> {
        Ok(match (self, existing) {
            (
                Self::Topic(tracked, schema, _),
                Some(Kind::Topic {
                    tracked: old,
                    schema: held,
                    keys,
                    accepted,
                }),
            ) => {
                stays("Topics_CreateOrUpdate", old, &tracked)?;
                if schema.is_some_and(|schema| schema != *held) {
                    return Err(not_implemented(
                        "Azure Double doesn't implement Topics_CreateOrUpdate that changes a topic's inputSchema.",
                    ));
                }
                Kind::Topic {
                    tracked,
                    schema: *held,
                    keys: Arc::clone(keys),
                    accepted: Arc::clone(accepted),
                }
            }
            (Self::Topic(tracked, schema, keys), _) => Kind::Topic {
                tracked,
                schema: schema.unwrap_or(Schema::EventGrid),
                keys,
                accepted: Arc::default(),
            },
            (Self::Namespace(tracked), existing) => {
                if let Some(Kind::Namespace(old)) = existing {
                    stays("Namespaces_CreateOrUpdate", old, &tracked)?;
                }
                Kind::Namespace(tracked)
            }
            (Self::NamespaceTopic(days), _) => Kind::NamespaceTopic { days },
            (Self::Subscription(delivery), existing) => {
                if let Some(Kind::NamespaceTopic { days }) = parent
                    && let Some((text, lifetime)) = &delivery.lifetime
                    && *lifetime > retention(*days)
                {
                    return Err(invalid_content(&format!(
                        "The eventTimeToLive {text} is longer than the topic's eventRetentionInDays, {days}."
                    )));
                }
                let queue = match existing {
                    Some(Kind::Subscription { queue, .. }) => Arc::clone(queue),
                    _ => Arc::default(),
                };
                Kind::Subscription { delivery, queue }
            }
        })
    }
}

/// Refuses to move a resource to another region, which Azure needs a new resource for.
fn stays(operation: &str, old: &Tracked, new: &Tracked) -> Result<(), Response> {
    let region = |location: &str| {
        location
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase()
    };
    if region(&old.location) == region(&new.location) {
        return Ok(());
    }
    Err(not_implemented(&format!(
        "Azure Double doesn't implement {operation} that moves a resource from {} to {}.",
        old.location, new.location
    )))
}

/// The time a topic that retains events for `days` keeps one.
pub(crate) fn retention(days: u64) -> Duration {
    Duration::from_secs(days * 24 * 60 * 60)
}

/// What a write publishes: the resource and whether it is new, or the refusal, and the version of
/// the stored entry.
type Publish = (Result<(Resource, bool), Response>, Option<Version>);

/// The service's resources, by their ID in lowercase.
pub(crate) struct Arm {
    store: Arc<Store<Resource>>,
    resources: Resources,
}

/// Tells Resource Manager which resources a scope holds.
struct Held(Weak<Store<Resource>>);

impl Holdings for Held {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0.upgrade().map_or_else(Vec::new, |store| {
            store
                .snapshot()
                .iter()
                .filter(|(_, entry)| is_under(&entry.value.id, scope))
                .map(|(_, entry)| entry.value.admission)
                .collect()
        })
    }
}

impl Arm {
    /// An empty service that reports its resources to `resources`.
    pub(crate) fn new(resources: Resources) -> Self {
        let store = Arc::new(Store::new());
        resources.register("event-grid", Arc::new(Held(Arc::downgrade(&store))));
        Self { store, resources }
    }

    /// Answers a Resource Manager request.
    pub(crate) fn handle(&self, call: &Call<'_>, route: ResourceRoute<'_>) -> Response {
        let body = call.request.body();
        match route {
            ResourceRoute::PutTopic {
                subscriptionId: subscription,
                resourceGroupName: group,
                topicName: name,
            } => {
                let target = Target::topic(subscription, group, name);
                let wanted = input::topic(&target, body)
                    .and_then(|(tracked, schema)| Ok(Wanted::Topic(tracked, schema, new_keys()?)));
                self.put(call, &target, wanted)
            }
            ResourceRoute::GetTopic {
                subscriptionId: subscription,
                resourceGroupName: group,
                topicName: name,
            } => {
                let target = Target::topic(subscription, group, name);
                self.find(&target).map_or_else(
                    || not_found(&target.id),
                    |topic| response::json(StatusCode::OK, &topic.document(call.origins)),
                )
            }
            ResourceRoute::ListKeys {
                subscriptionId: subscription,
                resourceGroupName: group,
                topicName: name,
            } => {
                let target = Target::topic(subscription, group, name);
                match self.find(&target).map(|topic| topic.kind) {
                    Some(Kind::Topic { keys, .. }) => {
                        response::json(StatusCode::OK, &json!({"key1": keys[0], "key2": keys[1]}))
                    }
                    _ => not_found(&target.id),
                }
            }
            ResourceRoute::PutNamespace {
                subscriptionId: subscription,
                resourceGroupName: group,
                namespaceName: name,
            } => {
                let target = Target::new(NAMESPACE, subscription, group, &[name]);
                let wanted = input::namespace(&target, body).map(Wanted::Namespace);
                self.put(call, &target, wanted)
            }
            ResourceRoute::PutNamespaceTopic {
                subscriptionId: subscription,
                resourceGroupName: group,
                namespaceName: namespace,
                topicName: name,
            } => {
                let target = Target::namespace_topic(subscription, group, namespace, name);
                let wanted = input::namespace_topic(&target, body).map(Wanted::NamespaceTopic);
                self.put(call, &target, wanted)
            }
            ResourceRoute::PutSubscription {
                subscriptionId: subscription,
                resourceGroupName: group,
                namespaceName: namespace,
                topicName: topic,
                eventSubscriptionName: name,
            } => {
                let target = Target::subscription(subscription, group, namespace, topic, name);
                let wanted = input::subscription(&target, body).map(Wanted::Subscription);
                self.put(call, &target, wanted)
            }
        }
    }

    /// The resource `target`, when it exists and its resource group still holds it.
    pub(crate) fn find(&self, target: &Target) -> Option<Resource> {
        self.find_id(&target.id)
    }

    /// The resource with the ID `id`, when it exists and its resource group still holds it.
    pub(crate) fn find_id(&self, id: &str) -> Option<Resource> {
        let entry = self.store.get(&key(id))?;
        self.resources
            .reachable(&entry.value.id, &entry.value.admission)
            .then(|| Resource::clone(&entry.value))
    }

    /// The delivery settings and the queue of each event subscription of the namespace topic `id`.
    pub(crate) fn subscriptions(&self, id: &str) -> Vec<(Delivery, Arc<Queue>)> {
        self.store
            .snapshot()
            .iter()
            .filter(|(_, entry)| is_under(&entry.value.id, id))
            .filter_map(|(_, entry)| {
                let Kind::Subscription { delivery, queue } = &entry.value.kind else {
                    return None;
                };
                self.resources
                    .reachable(&entry.value.id, &entry.value.admission)
                    .then(|| (delivery.clone(), Arc::clone(queue)))
            })
            .collect()
    }

    /// Writes `wanted` to `target`, and answers the resource.
    fn put(&self, call: &Call<'_>, target: &Target, wanted: Result<Wanted, Response>) -> Response {
        let wanted = match wanted {
            Ok(wanted) => wanted,
            Err(refused) => return refused,
        };
        match self.commit(target, &wanted) {
            Ok((resource, created)) => {
                // The specification gives Topics_CreateOrUpdate the status 201 alone.
                let status = if created || target.kind == TOPIC {
                    StatusCode::CREATED
                } else {
                    StatusCode::OK
                };
                response::json(status, &resource.document(call.origins))
            }
            Err(refused) => refused,
        }
    }

    fn commit(&self, target: &Target, wanted: &Wanted) -> Result<(Resource, bool), Response> {
        let key = key(&target.id);
        self.resources
            .commit(
                &target.id,
                |admission| loop {
                    if let Some(written) = self.write(target, wanted, admission) {
                        return written;
                    }
                },
                |(answer, version)| {
                    (
                        answer.clone(),
                        version.and_then(|version| self.seal(&key, version)),
                    )
                },
                |(_, version)| {
                    if let Some(version) = version {
                        let _ = self.store.delete(&key, Precondition::Matches(*version));
                    }
                },
            )?
            .0
    }

    /// Writes the resource over the entry it reads, or returns `None` when another write changed
    /// the entry first and the caller retries.
    fn write(
        &self,
        target: &Target,
        wanted: &Wanted,
        admission: Admission,
    ) -> Option<(Publish, Admission)> {
        let key = key(&target.id);
        let current = self.store.get(&key);
        let previous = current.as_ref().map(|entry| &entry.value.admission);
        let refuse = |refused| Some(((Err(refused), None), admission));
        if previous.is_some_and(|old| admission.predates(old)) {
            return refuse(response::error(
                StatusCode::NOT_FOUND,
                "ResourceGroupNotFound",
                &format!("Resource group '{}' could not be found.", target.group),
            ));
        }
        // An entry of a group that was deleted since is gone, though it's still in the store.
        let of_group =
            |resource: &&Resource| resource.admission.incarnation == admission.incarnation;
        let holder = parent(target).map(|id| (id, self.store.get(&self::key(id))));
        let holder = match &holder {
            None => None,
            Some((id, entry)) => {
                let found = entry.as_ref().map(|entry| &*entry.value).filter(of_group);
                if found.is_none() {
                    return refuse(not_found(id));
                }
                found
            }
        };
        let existing = current.as_ref().map(|entry| &*entry.value).filter(of_group);
        let kind = match wanted.clone().over(
            existing.map(|resource| &resource.kind),
            holder.map(|resource| &resource.kind),
        ) {
            Ok(kind) => kind,
            Err(refused) => return refuse(refused),
        };
        let resource = Resource {
            id: existing.map_or_else(|| target.id.clone(), |old| old.id.clone()),
            name: existing.map_or_else(|| target.name.clone(), |old| old.name.clone()),
            kind,
            admission: admission.replacing(previous),
        };
        let condition = current.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        let stored = resource.admission;
        let version = self.store.put(&key, resource.clone(), condition).ok()?;
        Some(((Ok((resource, existing.is_none())), Some(version)), stored))
    }

    /// Marks the entry `key` confirmed if it is still the one written at `version`, and returns
    /// the version of the mark.
    fn seal(&self, key: &str, version: Version) -> Option<Version> {
        let current = self
            .store
            .get(key)
            .filter(|entry| entry.version == version)?;
        let mut sealed = Resource::clone(&current.value);
        sealed.admission.confirmed = true;
        self.store
            .put(key, sealed, Precondition::Matches(version))
            .ok()
    }
}

/// The store key of the resource `id`: Resource Manager compares IDs without regard to case.
pub(crate) fn key(id: &str) -> String {
    id.to_ascii_lowercase()
}

/// Two access keys of 32 random bytes each, in base64, as Azure generates them.
fn new_keys() -> Result<Arc<[String; 2]>, Response> {
    let key = || {
        secret::bytes::<32>()
            .map(|bytes| STANDARD.encode(bytes))
            .map_err(|problem| {
                response::error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "InternalServerError",
                    &problem,
                )
            })
    };
    Ok(Arc::new([key()?, key()?]))
}

impl Resource {
    /// The resource as Resource Manager answers it, with the addresses that `origins` give.
    fn document(&self, origins: &Origins) -> Value {
        let origin = origins.get(crate::HOST).unwrap_or_default();
        let (kind, tracked, properties) = match &self.kind {
            Kind::Topic {
                tracked, schema, ..
            } => (
                TOPIC,
                Some(tracked),
                json!({
                    "provisioningState": "Succeeded",
                    "endpoint": format!("{origin}api/events?topic={}", self.id),
                    "inputSchema": schema.name(),
                    "publicNetworkAccess": "Enabled",
                }),
            ),
            Kind::Namespace(tracked) => (
                NAMESPACE,
                Some(tracked),
                json!({
                    "provisioningState": "Succeeded",
                    "topicsConfiguration": {"hostname": self.hostname(origin)},
                    "publicNetworkAccess": "Enabled",
                }),
            ),
            Kind::NamespaceTopic { days } => (
                NAMESPACE_TOPIC,
                None,
                json!({
                    "provisioningState": "Succeeded",
                    "publisherType": "Custom",
                    "inputSchema": Schema::CloudEvent.name(),
                    "eventRetentionInDays": days,
                }),
            ),
            Kind::Subscription { delivery, .. } => {
                let mut queue = json!({
                    "receiveLockDurationInSeconds": delivery.lock.as_secs(),
                    "maxDeliveryCount": delivery.most,
                });
                if let Some((text, _)) = &delivery.lifetime {
                    queue["eventTimeToLive"] = json!(text);
                }
                (
                    SUBSCRIPTION,
                    None,
                    json!({
                        "provisioningState": "Succeeded",
                        "deliveryConfiguration": {"deliveryMode": "Queue", "queue": queue},
                        "eventDeliverySchema": Schema::CloudEvent.name(),
                    }),
                )
            }
        };
        let mut document = Map::new();
        document.insert("id".to_owned(), json!(self.id));
        document.insert("name".to_owned(), json!(self.name));
        document.insert("type".to_owned(), json!(kind));
        if let Some(tracked) = tracked {
            document.insert("location".to_owned(), json!(tracked.location));
            if let Some(tags) = &tracked.tags {
                document.insert("tags".to_owned(), tags.clone());
            }
        }
        if kind == NAMESPACE {
            document.insert("sku".to_owned(), json!({"name": "Standard", "capacity": 1}));
        }
        document.insert("properties".to_owned(), properties);
        Value::Object(document)
    }

    /// The host name of a namespace on `origin`, with the path that tells it from the others.
    fn hostname(&self, origin: &str) -> String {
        let authority = origin
            .split_once("://")
            .map_or(origin, |(_, rest)| rest)
            .trim_end_matches('/');
        let parts: Vec<&str> = self.id.split('/').collect();
        format!(
            "{authority}/namespaces/{}/{}/{}",
            parts[2], parts[4], self.name
        )
    }
}
