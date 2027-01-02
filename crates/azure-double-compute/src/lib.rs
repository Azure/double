//! Uniform scale sets from [ComputeRP](https://github.com/Azure/azure-rest-api-specs/blob/3afe65f7239e0e1f26202c75d960266adddb1eeb/specification/compute/resource-manager/Microsoft.Compute/Compute/stable/2026-03-01/ComputeRP.json).
//! Capacity and the VM profile are configuration. They never start a VM.

use std::collections::HashMap;
use std::sync::Arc;

use azure_double_provider::http::{HeaderValue, StatusCode};
use azure_double_provider::registry::{Built, Declaration};
use azure_double_provider::resources::{RESOURCES, Resources, decode};
use azure_double_provider::serde_json::{self, Value, json};
use azure_double_provider::{
    ADMISSION, Access, Call, Host, Provider, Response, Route, form, response, routes,
};
use azure_double_state::{Precondition, Store};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

#[cfg(test)]
mod route_tests;
mod sets;
use sets::{Power, Sets};

const NAME: &str = "compute";
const VERSION: &str = "2026-03-01";
const TYPE: &str = "Microsoft.Compute/virtualMachineScaleSets";

routes! {
    enum Operation<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}", operation = "VirtualMachineScaleSets_CreateOrUpdate")]
        Put { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-put",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}", operation = "VirtualMachineScaleSets_Get")]
        Get { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-get",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets", operation = "VirtualMachineScaleSets_List")]
        List { subscriptionId, resourceGroupName } = "scale-set-list",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}", operation = "VirtualMachineScaleSets_Delete")]
        Delete { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-delete",
        #[route(PATCH, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}", operation = "VirtualMachineScaleSets_Update")]
        Patch { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-patch",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.Compute/virtualMachineScaleSets", operation = "VirtualMachineScaleSets_ListAll")]
        ListAll { subscriptionId } = "scale-set-list-all",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}/start", operation = "VirtualMachineScaleSets_Start")]
        Start { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-start",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}/poweroff", operation = "VirtualMachineScaleSets_PowerOff")]
        PowerOff { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-power-off",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}/deallocate", operation = "VirtualMachineScaleSets_Deallocate")]
        Deallocate { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-deallocate",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}/restart", operation = "VirtualMachineScaleSets_Restart")]
        Restart { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-restart",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Compute/virtualMachineScaleSets/{vmScaleSetName}/instanceView", operation = "VirtualMachineScaleSets_GetInstanceView")]
        InstanceView { subscriptionId, resourceGroupName, vmScaleSetName } = "scale-set-instance-view",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.Compute/operationResults/{operationId}")]
        Result { subscriptionId, operationId } = "scale-set-result",
    }
}

/// Registers scale sets on the Resource Manager listener.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, "Azure Compute.", |handles| {
        let resources = handles.require(&RESOURCES)?;
        let sets = Arc::new(Sets::default());
        resources.register(NAME, Arc::<Sets>::clone(&sets));
        Ok(Built::new().provider(Box::new(Compute {
            resources,
            sets,
            operations: Store::new(),
        })))
    })
    .hosts(&[Host::ResourceManager])
    .needs(&RESOURCES)
    .needs(&ADMISSION)
}

struct Compute {
    resources: Resources,
    sets: Arc<Sets>,
    /// The result paths of accepted deletes and power actions, which have already completed.
    operations: Store<()>,
}

impl Provider for Compute {
    fn routes(&self) -> Vec<Route> {
        Operation::routes()
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        let action = match Operation::of(call)? {
            Operation::Put { .. } | Operation::Patch { .. } => {
                "Microsoft.Compute/virtualMachineScaleSets/write"
            }
            Operation::Get { .. } | Operation::List { .. } | Operation::ListAll { .. } => {
                "Microsoft.Compute/virtualMachineScaleSets/read"
            }
            Operation::Delete { .. } => "Microsoft.Compute/virtualMachineScaleSets/delete",
            Operation::Start { .. } => "Microsoft.Compute/virtualMachineScaleSets/start/action",
            Operation::PowerOff { .. } => {
                "Microsoft.Compute/virtualMachineScaleSets/powerOff/action"
            }
            Operation::Deallocate { .. } => {
                "Microsoft.Compute/virtualMachineScaleSets/deallocate/action"
            }
            Operation::Restart { .. } => "Microsoft.Compute/virtualMachineScaleSets/restart/action",
            Operation::InstanceView { .. } => {
                "Microsoft.Compute/virtualMachineScaleSets/instanceView/read"
            }
            Operation::Result { .. } => "Microsoft.Compute/operationResults/read",
        };
        Some(Access {
            action,
            api_versions: &[VERSION],
            unsupported_version: |_| unsupported("Scale sets require api-version=2026-03-01."),
        })
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(operation) = Operation::of(call) else {
            return unsupported("Unknown scale set operation.");
        };
        let query = form::fields(call.request.uri().query().unwrap_or_default());
        if let Some(refused) = refused_query(&operation, &query) {
            return refused;
        }
        match operation {
            Operation::Put {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            } => self.put(call, &collection(sub, group), &decode(name)),
            Operation::Get {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            } => {
                let id = format!("{}/{}", collection(sub, group), decode(name));
                self.read(&id, |set| response::json(StatusCode::OK, set))
            }
            Operation::List {
                subscriptionId: sub,
                resourceGroupName: group,
            } => {
                let prefix = format!("{}/", collection(sub, group));
                self.list(call, &prefix, query.get("continuation"))
            }
            Operation::ListAll {
                subscriptionId: sub,
            } => {
                let prefix = format!("/subscriptions/{}/resourceGroups/", decode(sub));
                self.list(call, &prefix, query.get("continuation"))
            }
            Operation::Patch {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            } => {
                let id = format!("{}/{}", collection(sub, group), decode(name));
                self.patch(call, &id)
            }
            Operation::Delete {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            } => {
                let id = format!("{}/{}", collection(sub, group), decode(name));
                self.delete(call, sub, &id)
            }
            Operation::Start {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            }
            | Operation::PowerOff {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            }
            | Operation::Deallocate {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            }
            | Operation::Restart {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            } => {
                let power = match operation {
                    Operation::Start { .. } => Some(Power::Running),
                    Operation::PowerOff { .. } => Some(Power::Stopped),
                    Operation::Deallocate { .. } => Some(Power::Deallocated),
                    // A restart keeps the recorded state.
                    _ => None,
                };
                let id = format!("{}/{}", collection(sub, group), decode(name));
                self.act(call, sub, &id, power)
            }
            Operation::InstanceView {
                subscriptionId: sub,
                resourceGroupName: group,
                vmScaleSetName: name,
            } => {
                let id = format!("{}/{}", collection(sub, group), decode(name));
                self.read(&id, |set| {
                    response::json(StatusCode::OK, &instance_view(set))
                })
            }
            Operation::Result {
                subscriptionId: sub,
                operationId: number,
            } => {
                if self.operations.get(&operation_path(sub, number)).is_some() {
                    empty(StatusCode::NO_CONTENT)
                } else {
                    unsupported("Unknown scale set long-running operation.")
                }
            }
        }
    }
}

/// Refuses a query parameter, or a value of one, that the operation doesn't take.
fn refused_query(operation: &Operation<'_>, query: &HashMap<String, String>) -> Option<Response> {
    let unknown = query.keys().find(|field| {
        !(field.eq_ignore_ascii_case("api-version")
            || matches!(
                (operation, field.as_str()),
                (
                    Operation::List { .. } | Operation::ListAll { .. },
                    "continuation"
                ) | (Operation::PowerOff { .. }, "skipShutdown")
                    | (Operation::Deallocate { .. }, "hibernate")
            ))
    });
    if let Some(field) = unknown {
        return Some(unsupported(&format!(
            "Scale sets don't support the query parameter '{field}'."
        )));
    }
    let is = |value: &str, name: &str| value.eq_ignore_ascii_case(name);
    // With no VM, a graceful shutdown and a forced one are the same.
    if query
        .get("skipShutdown")
        .is_some_and(|value| !is(value, "true") && !is(value, "false"))
    {
        return Some(unsupported(
            "Azure Double reads skipShutdown only as true or false.",
        ));
    }
    query
        .get("hibernate")
        .is_some_and(|value| !is(value, "false"))
        .then(|| unsupported("Azure Double doesn't support hibernate."))
}

fn collection(subscription: &str, group: &str) -> String {
    format!(
        "/subscriptions/{}/resourceGroups/{}/providers/{TYPE}",
        decode(subscription),
        decode(group)
    )
}

fn operation_path(subscription: &str, number: &str) -> String {
    format!("/subscriptions/{subscription}/providers/Microsoft.Compute/operationResults/{number}")
}

fn link(call: &Call<'_>, path: &str) -> String {
    let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
    format!(
        "{}{path}?api-version={VERSION}",
        origin.trim_end_matches('/')
    )
}

fn empty(status: StatusCode) -> Response {
    let mut answer = Response::default();
    *answer.status_mut() = status;
    answer
}

fn polling(mut answer: Response, location: HeaderValue) -> Response {
    answer.headers_mut().insert("location", location);
    answer
        .headers_mut()
        .insert("retry-after", HeaderValue::from_static("1"));
    answer
}

fn unsupported(message: &str) -> Response {
    response::json(
        StatusCode::NOT_IMPLEMENTED,
        &json!({
            "error":{"code":"NotImplemented","message":message}
        }),
    )
}

impl Compute {
    fn put(&self, call: &Call<'_>, collection: &str, name: &str) -> Response {
        let Ok(mut model) = serde_json::from_slice::<Value>(call.request.body()) else {
            return unsupported("Scale sets require a JSON model.");
        };
        if model["properties"]["orchestrationMode"] == "Flexible" {
            return unsupported("Azure Double doesn't support Flexible orchestrationMode.");
        }
        if let Some(field) =
            unsupported_profile_field(&model["properties"]["virtualMachineProfile"])
        {
            return unsupported(&format!(
                "Azure Double doesn't support virtualMachineProfile.{field}."
            ));
        }
        if !supported(&model, name) {
            return unsupported(
                "Azure Double supports Uniform scale sets in westus with a SKU, Manual upgrade policy and VM profile.",
            );
        }
        let Ok(location) = HeaderValue::from_str(&link(call, call.request.uri().path())) else {
            return unsupported("The scale set URL can't be a Location header.");
        };
        let id = format!("{collection}/{name}");
        model["id"] = json!(id);
        model["name"] = json!(name);
        model["type"] = json!(TYPE);
        model["properties"]["provisioningState"] = json!("Succeeded");
        match self
            .sets
            .write(&self.resources, &id, &model, None, Precondition::None)
        {
            Err(refused) => refused,
            Ok(Some(true)) => {
                // A Location poll returns the completed resource, not a status envelope.
                model["properties"]["provisioningState"] = json!("Creating");
                polling(response::json(StatusCode::CREATED, &model), location)
            }
            // A write without a precondition never returns `None`.
            Ok(_) => response::json(StatusCode::OK, &model),
        }
    }

    fn patch(&self, call: &Call<'_>, id: &str) -> Response {
        if let Some(header) = ["If-Match", "If-None-Match"]
            .into_iter()
            .find(|header| call.request.headers().contains_key(*header))
        {
            return unsupported(&format!(
                "Azure Double doesn't support the {header} header on a scale set update."
            ));
        }
        let Ok(changes) = serde_json::from_slice::<Value>(call.request.body()) else {
            return unsupported("Scale set updates require a JSON model.");
        };
        if let Some(field) = unsupported_change(&changes) {
            return unsupported(&format!(
                "Azure Double doesn't apply '{field}' from this scale set update."
            ));
        }
        while let Some(current) = self.sets.get(&self.resources, id) {
            let mut model = Value::clone(&current.value.document);
            apply_change(&mut model, &changes);
            let seen = Precondition::Matches(current.version);
            match self.sets.write(&self.resources, id, &model, None, seen) {
                Err(refused) => return refused,
                Ok(Some(_)) => return response::json(StatusCode::OK, &model),
                // Another write or delete came first, so read the set again.
                Ok(None) => {}
            }
        }
        unsupported("Azure Double only updates existing scale sets.")
    }

    fn read(&self, id: &str, respond: impl FnOnce(&Value) -> Response) -> Response {
        self.sets.get(&self.resources, id).map_or_else(
            || unsupported("Azure Double only reads existing scale sets."),
            |entry| respond(&entry.value.document),
        )
    }

    /// Records a power action on the whole set. No VM starts or stops, so the action completes
    /// at once.
    fn act(&self, call: &Call<'_>, subscription: &str, id: &str, power: Option<Power>) -> Response {
        if let Some(field) = unknown_field(call.request.body()) {
            return unsupported(&format!(
                "Scale set actions don't support the field '{field}'."
            ));
        }
        if !whole_set(call.request.body()) {
            return unsupported(
                "Azure Double has no VM instances. Omit instanceIds or send [\"*\"] to act on the whole set.",
            );
        }
        while let Some(current) = self.sets.get(&self.resources, id) {
            let path = operation_path(subscription, &current.version.to_string());
            let Ok(location) = HeaderValue::from_str(&link(call, &path)) else {
                return unsupported("The action URL can't be a Location header.");
            };
            let seen = Precondition::Matches(current.version);
            let model = &current.value.document;
            match self.sets.write(&self.resources, id, model, power, seen) {
                Err(refused) => return refused,
                Ok(Some(_)) => {
                    let _ = self.operations.put(&path, (), Precondition::None);
                    return polling(empty(StatusCode::ACCEPTED), location);
                }
                // Another write or delete came first, so read the set again.
                Ok(None) => {}
            }
        }
        unsupported("Azure Double only starts, stops and restarts existing scale sets.")
    }

    /// One set per page, from the sets whose lowercase ID starts with `prefix`. The cursor is the
    /// rest of the last ID, so it places a page within a group or across a subscription's groups.
    fn list(&self, call: &Call<'_>, prefix: &str, cursor: Option<&String>) -> Response {
        let prefix = prefix.to_ascii_lowercase();
        let snapshot = self.sets.0.snapshot();
        let mut matches = snapshot.iter().filter_map(|(key, entry)| {
            let rest = key.strip_prefix(&prefix)?;
            (cursor.is_none_or(|last| rest > last.as_str())
                && self.resources.reachable(key, &entry.value.admission))
            .then_some((rest, entry.value.document.as_ref()))
        });
        let mut page = json!({"value":[]});
        if let Some((rest, first)) = matches.next() {
            page["value"] = json!([first]);
            if matches.next().is_some() {
                let url = link(call, call.request.uri().path());
                let next = utf8_percent_encode(rest, NON_ALPHANUMERIC);
                page["nextLink"] = json!(format!("{url}&continuation={next}"));
            }
        }
        response::json(StatusCode::OK, &page)
    }

    fn delete(&self, call: &Call<'_>, subscription: &str, id: &str) -> Response {
        while let Some(current) = self.sets.get(&self.resources, id) {
            let path = operation_path(subscription, &current.version.to_string());
            let Ok(location) = HeaderValue::from_str(&link(call, &path)) else {
                return unsupported("The delete URL can't be a Location header.");
            };
            if self
                .sets
                .0
                .delete(
                    &id.to_ascii_lowercase(),
                    Precondition::Matches(current.version),
                )
                .is_err()
            {
                continue;
            }
            let _ = self.operations.put(&path, (), Precondition::None);
            return polling(empty(StatusCode::ACCEPTED), location);
        }
        empty(StatusCode::NO_CONTENT)
    }
}

/// A body field other than `instanceIds`, even one that holds nothing.
fn unknown_field(body: &[u8]) -> Option<String> {
    let Ok(Value::Object(fields)) = serde_json::from_slice(body) else {
        return None;
    };
    fields
        .into_iter()
        .map(|(name, _)| name)
        .find(|name| name != "instanceIds")
}

/// No body, `{}` or `instanceIds` of `["*"]`, which the Azure CLI sends for every instance.
fn whole_set(body: &[u8]) -> bool {
    body.is_empty()
        || serde_json::from_slice::<Value>(body)
            .is_ok_and(|ids| ids == json!({}) || ids == json!({"instanceIds":["*"]}))
}

/// The set's own status and a count of its capacity by provisioning state. Azure reports power
/// states in each VM's instance view, not here.
fn instance_view(model: &Value) -> Value {
    let succeeded = "ProvisioningState/succeeded";
    json!({
        "virtualMachine":{"statusesSummary":[
            {"code":succeeded,"count":model["sku"]["capacity"]}
        ]},
        "statuses":[
            {"code":succeeded,"level":"Info","displayStatus":"Provisioning succeeded"}
        ]
    })
}

fn supported(model: &Value, name: &str) -> bool {
    let properties = &model["properties"];
    (1..=64).contains(&name.len())
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && model.as_object().is_some_and(|fields| {
            fields
                .keys()
                .all(|key| matches!(key.as_str(), "location" | "tags" | "sku" | "properties"))
        })
        && properties.as_object().is_some_and(|fields| {
            fields.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "orchestrationMode" | "upgradePolicy" | "virtualMachineProfile"
                )
            })
        })
        && model["location"] == "westus"
        && model["sku"]["name"].as_str().is_some_and(|s| !s.is_empty())
        && model["sku"]["capacity"].is_u64()
        && model["tags"]
            .as_object()
            .is_some_and(|tags| tags.values().all(Value::is_string))
        && properties["orchestrationMode"] == "Uniform"
        && properties["upgradePolicy"]["mode"] == "Manual"
        && supported_profile(&properties["virtualMachineProfile"])
}

/// The first field of an update that Azure Double can't apply. An update replaces `tags` and
/// merges `sku.name` and `sku.capacity`.
fn unsupported_change(changes: &Value) -> Option<String> {
    let Some(fields) = changes.as_object() else {
        return Some("a body that isn't an object".into());
    };
    fields.iter().find_map(|(field, value)| match value {
        Value::Object(tags) if field == "tags" && tags.values().all(Value::is_string) => None,
        Value::Object(sku) if field == "sku" => sku
            .iter()
            .find(|(name, value)| match name.as_str() {
                "name" => value.as_str().is_none_or(str::is_empty),
                // The API's capacity is an int64.
                "capacity" => value.as_i64().is_none_or(|capacity| capacity < 0),
                _ => true,
            })
            .map(|(name, _)| format!("sku.{name}")),
        Value::Object(properties) if field == "properties" && !properties.is_empty() => properties
            .keys()
            .next()
            .map(|name| format!("properties.{name}")),
        _ => Some(field.clone()),
    })
}

fn apply_change(model: &mut Value, changes: &Value) {
    if let Some(tags) = changes.get("tags") {
        model["tags"] = tags.clone();
    }
    if let Some(sku) = changes["sku"].as_object() {
        for (name, value) in sku {
            model["sku"][name] = value.clone();
        }
    }
}

/// The first `virtualMachineProfile` field other than the storage, OS and network profiles, such
/// as `extensionProfile`, whose extensions Azure would install on each VM.
fn unsupported_profile_field(profile: &Value) -> Option<&str> {
    profile
        .as_object()?
        .keys()
        .map(String::as_str)
        .find(|key| !matches!(*key, "storageProfile" | "osProfile" | "networkProfile"))
}

fn supported_profile(profile: &Value) -> bool {
    profile["storageProfile"]["imageReference"].is_object()
        && profile["osProfile"]["adminUsername"].is_string()
        && profile["osProfile"].get("adminPassword").is_none()
        && profile["osProfile"]["linuxConfiguration"]["ssh"]["publicKeys"]
            .as_array()
            .is_some_and(|keys| {
                !keys.is_empty()
                    && keys
                        .iter()
                        .all(|key| key["keyData"].is_string() && key["path"].is_string())
            })
        && profile["networkProfile"]["networkInterfaceConfigurations"]
            .as_array()
            .is_some_and(|interfaces| interfaces.iter().any(primary_with_subnet))
}

fn primary_with_subnet(interface: &Value) -> bool {
    let properties = &interface["properties"];
    properties["primary"] == true
        && properties["ipConfigurations"]
            .as_array()
            .is_some_and(|ips| {
                ips.iter()
                    .any(|ip| ip["properties"]["subnet"]["id"].is_string())
            })
}
