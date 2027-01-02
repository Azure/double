//! The messaging namespaces that Service Bus and Event Hubs each keep.
//!
//! The module holds the resource, the rule and the keys it's created with, and the parts of its
//! Resource Manager operations that both services answer alike. Each service keeps
//! [`Namespaces`] of its own, described by a [`Service`], and declares its own routes, access, and
//! defaults. A namespace exists only after a request creates it, and creating it generates the
//! two keys of its [`ROOT_RULE`] from the operating system's random source.

use std::fmt;
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use azure_double_state::{Precondition, Store, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::http::StatusCode;
use crate::resources::{Admission, Holding, Holdings, Resources};
use crate::response::error;
use crate::{Call, Host, Origins, Response, secret};

/// The one authorization rule each namespace has, which Azure creates with every namespace.
pub const ROOT_RULE: &str = "RootManageSharedAccessKey";

/// The operation that creates or updates a namespace, in both specifications.
const OPERATION: &str = "Namespaces_CreateOrUpdate";
/// The SKUs of a namespace without premium features.
const SKUS: [&str; 2] = ["Basic", "Standard"];
/// The bytes in each generated key: 256 bits, which a 44-character base64 key holds.
const KEY_BYTES: usize = 32;
/// The namespace properties that the specification marks as read-only.
const READ_ONLY: [&str; 6] = [
    "createdAt",
    "metricId",
    "provisioningState",
    "serviceBusEndpoint",
    "status",
    "updatedAt",
];

/// The namespaces of one service, by name in lowercase. A name names one namespace across every
/// subscription.
pub type Namespaces = Store<Namespace>;

/// One namespace: its Resource Manager ID, the keys of its [`ROOT_RULE`], the service times at
/// which it was created and last written, and the incarnation of the resource group that admitted
/// it.
#[derive(Clone)]
pub struct Namespace {
    /// The Resource Manager ID, as the request that created the namespace spelled it.
    pub id: String,
    /// The name, as the request that created the namespace spelled it.
    pub name: String,
    /// The Azure region.
    pub location: String,
    /// The name of the SKU, which is also its tier.
    pub sku: String,
    /// The tags of the latest write, or null when it had none.
    pub tags: Value,
    /// The primary and the secondary key.
    pub keys: [String; 2],
    /// The ID of the operation that created the namespace, or an empty string when the service's
    /// first answer ends the operation.
    pub operation: String,
    /// When the namespace was created.
    pub created: SystemTime,
    /// When the namespace was last written.
    pub updated: SystemTime,
    /// The incarnation of the resource group that admitted the namespace.
    pub admission: Admission,
}

/// Leaves out the keys, so that no log or panic message holds them.
impl fmt::Debug for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Namespace")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// The namespaces and the resource provider, such as `Microsoft.ServiceBus`, that types them.
struct Held(Weak<Namespaces>, &'static str);

impl Holdings for Held {
    fn held(&self) -> Vec<Holding> {
        self.0.upgrade().map_or_else(Vec::new, |store| {
            store
                .snapshot()
                .iter()
                .map(|(_, entry)| Holding {
                    resource: identity(self.1, &entry.value),
                    admission: entry.value.admission,
                })
                .collect()
        })
    }
}

/// The fields that identify `namespace` of `provider` in Resource Manager: its `id`, `name`,
/// `type` and `location`, as [`Service::document`] answers them and the resource inventory lists
/// them.
fn identity(provider: &str, namespace: &Namespace) -> Value {
    json!({
        "id": namespace.id,
        "name": namespace.name,
        "type": format!("{provider}/Namespaces"),
        "location": namespace.location,
    })
}

/// No namespaces, registered with the instance's resource index under the name `service`, so
/// Resource Manager lists a namespace of `provider` and sees it in a resource group it's asked to
/// delete.
#[must_use]
pub fn register(service: &str, provider: &'static str, resources: &Resources) -> Arc<Namespaces> {
    let namespaces = Arc::new(Store::new());
    resources.register(
        service,
        Arc::new(Held(Arc::downgrade(&namespaces), provider)),
    );
    namespaces
}

/// The namespace `name`, when it exists and its resource group still holds it.
#[must_use]
pub fn find(namespaces: &Namespaces, resources: &Resources, name: &str) -> Option<Arc<Namespace>> {
    let entry = namespaces.get(&name.to_ascii_lowercase())?;
    resources
        .reachable(&entry.value.id, &entry.value.admission)
        .then_some(entry.value)
}

/// A property's value that asks for no behavior, the same as leaving the property out.
#[derive(Clone, Copy, Debug)]
pub enum Neutral {
    /// A JSON Boolean.
    Flag(bool),
    /// A JSON number.
    Number(u64),
    /// A JSON string, compared without regard to ASCII case.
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
#[must_use]
pub fn unserved(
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
    Some(not_implemented(&format!(
        "Azure Double doesn't implement {operation} with {name} set to {value}."
    )))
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
#[must_use]
pub fn is_properties(properties: &Value) -> bool {
    properties.is_null() || properties.is_object()
}

/// Refuses a namespace name that doesn't follow the naming rules.
///
/// # Errors
///
/// Returns `400` for a name that isn't 6 to 50 letters, digits and hyphens that start with a
/// letter and end with a letter or a digit.
pub fn check_name(name: &str) -> Result<(), Response> {
    if is_namespace_name(name) {
        return Ok(());
    }
    Err(error(
        StatusCode::BAD_REQUEST,
        "BadRequest",
        &format!(
            "The namespace name '{name}' isn't 6 to 50 letters, digits and hyphens that start with a letter and end with a letter or a digit."
        ),
    ))
}

/// The location and the SKU name in the request `body` to create a namespace.
///
/// # Errors
///
/// Returns `400` when either isn't a string.
pub fn location_and_sku(body: &Value) -> Result<(&str, &str), Response> {
    body["location"]
        .as_str()
        .zip(body["sku"]["name"].as_str())
        .ok_or_else(|| invalid_content("A namespace needs the strings location and sku.name."))
}

/// The served SKU that `sku` names, without regard to ASCII case.
///
/// # Errors
///
/// Returns `501` for a SKU other than Basic and Standard.
pub fn served_sku(sku: &str) -> Result<&'static str, Response> {
    SKUS.into_iter()
        .find(|served| served.eq_ignore_ascii_case(sku))
        .ok_or_else(|| {
            not_implemented(&format!(
                "Azure Double doesn't implement {OPERATION} with the SKU {sku}; use one of {}.",
                SKUS.join(", ")
            ))
        })
}

/// The `501` for a namespace `body` that asks for a capacity, a tier other than `sku`, or a
/// property that Azure Double has no behavior for and that `defaults` doesn't list with that
/// value.
#[must_use]
pub fn unserved_settings(
    body: &Value,
    sku: &'static str,
    defaults: &[(&str, Neutral)],
) -> Option<Response> {
    let tier = [("tier", Neutral::Text(sku))];
    unserved(OPERATION, &body["sku"], &tier, &["name"])
        .or_else(|| unserved(OPERATION, &body["properties"], defaults, &READ_ONLY))
}

/// A request to create a namespace or update its SKU and tags, once its service has checked it.
#[derive(Clone, Copy, Debug)]
pub struct Write<'a> {
    /// The Resource Manager ID.
    pub id: &'a str,
    /// The name, which [`check_name`] accepts.
    pub name: &'a str,
    /// The Azure region.
    pub location: &'a str,
    /// The served SKU.
    pub sku: &'static str,
    /// The tags, or null for none.
    pub tags: &'a Value,
    /// The ID of this operation, which a new namespace keeps as [`Namespace::operation`].
    pub operation: &'a str,
    /// The service time.
    pub now: SystemTime,
}

/// Creates the namespace that `write` describes, or updates its SKU and tags and keeps its keys.
/// Returns the namespace, and whether it existed.
///
/// # Errors
///
/// Returns the answer to a write that names another resource's name or another location, that a
/// deleted resource group admitted, that lost to another write, or that finds no random source.
pub fn publish(
    namespaces: &Namespaces,
    resources: &Resources,
    write: &Write<'_>,
) -> Result<(Namespace, bool), Response> {
    let keys = generate_keys()?;
    let key = write.name.to_ascii_lowercase();
    let published = resources.commit(
        write.id,
        |admission| store(namespaces, &key, write, &keys, admission),
        |written: &Written| match written {
            Ok((namespace, version, existed)) => {
                let mut sealed = namespace.clone();
                sealed.admission.confirmed = true;
                let version = namespaces
                    .put(&key, sealed.clone(), Precondition::Matches(*version))
                    .unwrap_or(*version);
                Ok((sealed, version, *existed))
            }
            Err(refused) => Err(refused.clone()),
        },
        |written: &Written| {
            if let Ok((_, version, _)) = written {
                let _ = namespaces.delete(&key, Precondition::Matches(*version));
            }
        },
    )?;
    match published {
        Ok((namespace, _, existed)) => Ok((namespace, existed)),
        Err((status, code, message)) => Err(error(status, code, &message)),
    }
}

/// Stores what `write` describes under `key`, with `keys` when the namespace is new, and returns
/// it with the admission it holds.
fn store(
    namespaces: &Namespaces,
    key: &str,
    write: &Write<'_>,
    keys: &[String; 2],
    admission: Admission,
) -> (Written, Admission) {
    let current = namespaces.get(key);
    if let Some(entry) = &current
        && let Some(refused) = blocked(&entry.value, write.id, write.location, &admission)
    {
        return (Err(refused), admission);
    }
    let current = current.as_ref();
    let stored = admission.replacing(current.map(|entry| &entry.value.admission));
    let namespace = Namespace {
        id: write.id.to_owned(),
        name: write.name.to_owned(),
        location: write.location.to_owned(),
        sku: write.sku.to_owned(),
        tags: write.tags.clone(),
        keys: current.map_or_else(|| keys.clone(), |entry| entry.value.keys.clone()),
        operation: current.map_or_else(
            || write.operation.to_owned(),
            |entry| entry.value.operation.clone(),
        ),
        created: current.map_or(write.now, |entry| entry.value.created),
        updated: write.now,
        admission: stored,
    };
    let precondition = current.map_or(Precondition::Absent, |entry| {
        Precondition::Matches(entry.version)
    });
    let Ok(version) = namespaces.put(key, namespace.clone(), precondition) else {
        let lost = format!(
            "Another request changed the namespace '{}'. Try again.",
            write.name
        );
        return (Err((StatusCode::CONFLICT, "Conflict", lost)), admission);
    };
    (Ok((namespace, version, current.is_some())), stored)
}

/// What tells the namespaces of one service from those of another.
#[derive(Clone, Copy, Debug)]
pub struct Service {
    /// The resource provider, such as `Microsoft.ServiceBus`.
    pub provider: &'static str,
    /// The segment before a rule's name in its Resource Manager ID, as the service spells it.
    pub rules: &'static str,
    /// The listener that clients of a namespace connect to.
    pub listener: Host,
    /// The host name that a namespace is a label under when that listener isn't running.
    pub default_host: &'static str,
}

impl Service {
    /// The Resource Manager ID of the namespace that the path of `call` names.
    #[must_use]
    pub fn id(&self, call: &Call<'_>) -> String {
        let param = |name| call.param(name).unwrap_or_default();
        format!(
            "/subscriptions/{}/resourceGroups/{}/providers/{}/namespaces/{}",
            param("subscriptionId"),
            param("resourceGroupName"),
            self.provider,
            param("namespaceName")
        )
    }

    /// The namespace as Resource Manager returns it. Its properties hold the read-only fields of
    /// `SBNamespaceProperties` and `EHNamespaceProperties` in the pinned specifications, in the
    /// forms that the recording of the namespace create in Azure.ResourceManager.ServiceBus 1.2.0
    /// and the example `EHNameSpaceCreate.json` show: the creation and update times as UTC
    /// date-times, `metricId` as the subscription ID and the namespace's name joined by a colon,
    /// and `serviceBusEndpoint` as the namespace's HTTPS address on port 443.
    #[must_use]
    pub fn document(&self, namespace: &Namespace, origins: &Origins) -> Value {
        let subscription = namespace.id.split('/').nth(2).unwrap_or_default();
        let host = self.host(namespace, origins);
        let mut document = identity(self.provider, namespace);
        document["sku"] = json!({"name": namespace.sku, "tier": namespace.sku});
        document["properties"] = json!({
            "provisioningState": "Succeeded",
            "status": "Active",
            "createdAt": date_time(namespace.created),
            "updatedAt": date_time(namespace.updated),
            "metricId": format!("{subscription}:{}", namespace.name.to_ascii_lowercase()),
            "serviceBusEndpoint": format!("https://{host}:443/"),
        });
        if !namespace.tags.is_null() {
            document["tags"] = namespace.tags.clone();
        }
        document
    }

    /// The host name of `namespace`: its name, in lowercase, as the first label under the service's
    /// listener. Under a wildcard origin such as
    /// `amqps://*.service-bus.azure-double.localhost:5671`, it takes the place of the `*`.
    fn host(&self, namespace: &Namespace, origins: &Origins) -> String {
        let host = origins
            .get(self.listener)
            .and_then(|origin| origin.split_once("://"))
            .and_then(|(_, rest)| rest.split([':', '/']).next())
            .map(|host| host.strip_prefix("*.").unwrap_or(host))
            .filter(|host| !host.is_empty())
            .unwrap_or(self.default_host);
        format!("{}.{host}", namespace.name.to_ascii_lowercase())
    }

    /// The [`ROOT_RULE`] of `namespace` as Resource Manager returns it.
    #[must_use]
    pub fn rule_document(&self, namespace: &Namespace) -> Value {
        json!({
            "id": format!("{}/{}/{ROOT_RULE}", namespace.id, self.rules),
            "name": ROOT_RULE,
            "type": format!("{}/Namespaces/AuthorizationRules", self.provider),
            "location": namespace.location,
            "properties": {"rights": ["Listen", "Manage", "Send"]},
        })
    }

    /// The rule's keys and the connection strings made with them, whose endpoint names the namespace
    /// as a host under the service's listener.
    #[must_use]
    pub fn keys_document(&self, namespace: &Namespace, origins: &Origins) -> Value {
        let host = self.host(namespace, origins);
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
}

/// `instant` as an RFC 3339 UTC date-time to the second, such as `2026-07-13T23:44:03Z`.
#[must_use]
pub fn date_time(instant: SystemTime) -> String {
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

/// The `404` for `resource`, a type and a name such as `Microsoft.ServiceBus/Namespaces/orders`.
#[must_use]
pub fn not_found(resource: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        "ResourceNotFound",
        &format!("The Resource '{resource}' was not found."),
    )
}

/// The `400` for a request body that the service can't read.
#[must_use]
pub fn invalid_content(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "InvalidRequestContent", message)
}

/// The `501` for a request that Azure Double has no behavior for.
#[must_use]
pub fn not_implemented(message: &str) -> Response {
    error(StatusCode::NOT_IMPLEMENTED, "NotImplemented", message)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::{Namespace, blocked, date_time, is_namespace_name};
    use crate::http::StatusCode;
    use crate::resources::Admission;
    use crate::serde_json::Value;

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
}
