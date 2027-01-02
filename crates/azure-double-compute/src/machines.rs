//! Virtual machines from [ComputeRP](https://github.com/Azure/azure-rest-api-specs/blob/db74c4fba0b1a7e27369d63c70e1389328d12b40/specification/compute/resource-manager/Microsoft.Compute/Compute/stable/2026-04-01/ComputeRP.json).
//! A virtual machine is its saved model and a power state. No machine runs, and the power actions
//! change only the state that the instance view reports. The answers follow the
//! [recordings](https://github.com/Azure/azure-sdk-assets/tree/22efee8eb7d2e52641450ffd2f347b4e9d59d954/net/sdk/compute/Azure.ResourceManager.Compute/tests/SessionRecords)
//! of the `Azure.ResourceManager.Compute` tests against Azure at `api-version=2024-11-01`. The
//! `start` and `deallocate` answers follow the Azure CLI's
//! [recording](https://github.com/Azure/azure-cli/blob/5af7f6b7cc7c74fb9432db9b5f1718882d0b359f/src/azure-cli/azure/cli/command_modules/vm/tests/latest/recordings/test_vm_create_state_modifications.yaml)
//! of `az vm start` and `az vm deallocate`.

use azure_double_provider::http::{HeaderValue, StatusCode};
use azure_double_provider::resources::decode;
use azure_double_provider::serde_json::{self, Value, json};
use azure_double_provider::{Call, Response, response};
use azure_double_state::{Precondition, Versioned};

use super::sets::Saved;
use super::{Compute, Operation, empty, link, unsupported, valid_name};

pub(super) const TYPE: &str = "Microsoft.Compute/virtualMachines";

/// The power state of a virtual machine, as the `PowerState/*` status of its instance view
/// reports it. The [instance view states](https://learn.microsoft.com/en-us/azure/virtual-machines/states-billing#power-states-and-billing)
/// name each one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Power {
    Running,
    Stopped,
    Deallocated,
}

impl Power {
    const fn code(self) -> &'static str {
        match self {
            Self::Running => "PowerState/running",
            Self::Stopped => "PowerState/stopped",
            Self::Deallocated => "PowerState/deallocated",
        }
    }

    const fn display(self) -> &'static str {
        match self {
            Self::Running => "VM running",
            Self::Stopped => "VM stopped",
            Self::Deallocated => "VM deallocated",
        }
    }
}

/// `VirtualMachines_PowerOff`, `VirtualMachines_Start` and `VirtualMachines_Deallocate`, and the
/// power state each one leaves.
#[derive(Clone, Copy)]
pub(super) enum Action {
    PowerOff,
    Start,
    Deallocate,
}

impl Action {
    const fn target(self) -> Power {
        match self {
            Self::PowerOff => Power::Stopped,
            Self::Start => Power::Running,
            Self::Deallocate => Power::Deallocated,
        }
    }
}

/// The ID of the collection of virtual machines in a resource group.
pub(super) fn collection(subscription: &str, group: &str) -> String {
    format!(
        "/subscriptions/{}/resourceGroups/{}/providers/{TYPE}",
        decode(subscription),
        decode(group)
    )
}

/// The path of the link that reports the virtual machine operation `number`, which Azure issues
/// under the machine's location.
pub(super) fn status_path(subscription: &str, location: &str, number: &str) -> String {
    format!(
        "/subscriptions/{subscription}/providers/Microsoft.Compute/locations/{location}/operations/{number}"
    )
}

/// No recording shows Azure's answer to the instance view or a power action of a virtual machine
/// that doesn't exist, so Azure Double doesn't claim one.
const MISSING: &str = "Azure Double doesn't answer the instance view or a power action of a \
                       virtual machine that doesn't exist, because no recording shows Azure's \
                       answer.";

/// The power state in the record of a virtual machine.
fn power_of(saved: &Versioned<Saved>) -> Power {
    saved.value.power.unwrap_or(Power::Running)
}

/// Resource Manager's `404 ResourceNotFound` for a `GET` of a virtual machine that doesn't exist,
/// with the message of the `Exists` recording.
fn not_found(group: &str, name: &str) -> Response {
    response::error(
        StatusCode::NOT_FOUND,
        "ResourceNotFound",
        &format!(
            "The Resource '{TYPE}/{name}' under resource group '{}' was not found. For more \
             details please go to https://aka.ms/ARMResourceNotFoundFix",
            decode(group)
        ),
    )
}

/// The statuses of the instance view: the provisioning state and the power state.
fn instance_view(power: Power) -> Value {
    json!({"statuses":[
        {"code":"ProvisioningState/succeeded","level":"Info","displayStatus":"Provisioning succeeded"},
        {"code":power.code(),"level":"Info","displayStatus":power.display()}
    ]})
}

/// Why Azure Double refuses the virtual machine `model` named `name`, or `None` when it saves it.
fn refusal(model: &Value, name: &str) -> Option<String> {
    if !valid_name(name) {
        return Some(
            "Azure Double supports virtual machine names of 1 to 64 letters, digits, hyphens and \
             underscores that don't end with a hyphen."
                .to_owned(),
        );
    }
    let Some(fields) = model.as_object() else {
        return Some("Virtual machines require a JSON object.".to_owned());
    };
    if let Some(field) = fields
        .keys()
        .find(|key| !matches!(key.as_str(), "location" | "tags" | "zones" | "properties"))
    {
        return Some(format!(
            "Azure Double doesn't support the virtual machine field '{field}'."
        ));
    }
    if !model["location"].as_str().is_some_and(|location| {
        !location.is_empty() && location.bytes().all(|b| b.is_ascii_alphanumeric())
    }) {
        return Some(
            "Virtual machines require a location name of letters and digits, such as eastus."
                .to_owned(),
        );
    }
    if !(model.get("tags").is_none()
        || model["tags"]
            .as_object()
            .is_some_and(|tags| tags.values().all(Value::is_string)))
    {
        return Some("Virtual machine tags must be strings.".to_owned());
    }
    if !(model.get("zones").is_none()
        || model["zones"].as_array().is_some_and(|zones| {
            zones.iter().all(|zone| {
                zone.as_str().is_some_and(|zone| {
                    !zone.is_empty() && zone.bytes().all(|b| b.is_ascii_digit())
                })
            })
        }))
    {
        return Some("Virtual machine zones must be zone numbers, such as \"1\".".to_owned());
    }
    properties_refusal(&model["properties"])
}

/// Why Azure Double refuses the `properties` of a virtual machine, or `None` when it saves them.
/// The profiles are configuration: Azure Double keeps the image, disk and network interface
/// references without resolving them, and refuses the fields that make Azure create or install
/// something, or that Azure never returns.
fn properties_refusal(properties: &Value) -> Option<String> {
    let Some(fields) = properties.as_object() else {
        return Some("Virtual machines require properties.".to_owned());
    };
    if let Some(field) = fields.keys().find(|key| {
        !matches!(
            key.as_str(),
            "hardwareProfile" | "storageProfile" | "osProfile" | "networkProfile"
        )
    }) {
        return Some(format!(
            "Azure Double doesn't support properties.{field} on virtual machines."
        ));
    }
    let only = |profile: &str, allowed: &[&str]| -> Option<String> {
        let value = &properties[profile];
        if value.is_null() {
            return None;
        }
        let Some(fields) = value.as_object() else {
            return Some(format!("properties.{profile} must be an object."));
        };
        fields
            .keys()
            .find(|key| !allowed.contains(&key.as_str()))
            .map(|key| {
                format!(
                    "Azure Double doesn't support properties.{profile}.{key} on virtual machines."
                )
            })
    };
    if properties["hardwareProfile"]["vmSize"]
        .as_str()
        .is_none_or(str::is_empty)
    {
        return Some("Virtual machines require properties.hardwareProfile.vmSize.".to_owned());
    }
    only("hardwareProfile", &["vmSize"])
        .or_else(|| only("storageProfile", &["imageReference", "osDisk", "dataDisks"]))
        .or_else(|| {
            only(
                "osProfile",
                &[
                    "computerName",
                    "adminUsername",
                    "linuxConfiguration",
                    "windowsConfiguration",
                ],
            )
        })
        .or_else(|| only("networkProfile", &["networkInterfaces"]))
}

/// The location path segment of a saved virtual machine's operations.
fn location_of(document: &Value) -> &str {
    document["location"].as_str().unwrap_or_default()
}

impl Compute {
    /// Answers a virtual machine operation. `expand` is the `$expand` query field.
    pub(super) fn handle_machine(
        &self,
        call: &Call<'_>,
        operation: &Operation<'_>,
        expand: Option<&String>,
    ) -> Response {
        match *operation {
            Operation::MachinePut {
                subscriptionId: sub,
                resourceGroupName: group,
                vmName: name,
            } => self.put_machine(call, sub, group, name),
            Operation::MachineGet {
                subscriptionId: sub,
                resourceGroupName: group,
                vmName: name,
            } => self.get_machine(sub, group, name, expand),
            Operation::MachineList {
                subscriptionId: sub,
                resourceGroupName: group,
            } => self.list_machines(sub, group),
            Operation::MachineDelete {
                subscriptionId: sub,
                resourceGroupName: group,
                vmName: name,
            } => self.delete_machine(call, sub, group, name),
            Operation::MachineView {
                subscriptionId: sub,
                resourceGroupName: group,
                vmName: name,
            } => self.instance_view(sub, group, name),
            Operation::MachinePowerOff {
                subscriptionId: sub,
                resourceGroupName: group,
                vmName: name,
            } => self.act(call, (sub, group, name), Action::PowerOff),
            Operation::MachineStart {
                subscriptionId: sub,
                resourceGroupName: group,
                vmName: name,
            } => self.act(call, (sub, group, name), Action::Start),
            Operation::MachineDeallocate {
                subscriptionId: sub,
                resourceGroupName: group,
                vmName: name,
            } => self.act(call, (sub, group, name), Action::Deallocate),
            _ => unsupported("Unknown virtual machine operation."),
        }
    }

    /// Records a finished operation and returns its `Azure-AsyncOperation` link, and the
    /// `Location` link with `monitor=true`, as the `PowerOff`, `Delete`, `start` and `deallocate`
    /// recordings show them.
    fn operation(
        &self,
        call: &Call<'_>,
        subscription: &str,
        location: &str,
    ) -> Result<(HeaderValue, HeaderValue), Response> {
        let number = self.next_operation();
        let path = status_path(subscription, location, &number);
        let _ = self
            .operations
            .put(&path.to_ascii_lowercase(), (), Precondition::None);
        let status = link(call, &path);
        let header = |url: String| {
            HeaderValue::from_str(&url).map_err(|error| {
                unsupported(&format!("The operation URL can't be a header: {error}."))
            })
        };
        Ok((
            header(status.clone())?,
            header(format!("{status}&monitor=true"))?,
        ))
    }

    pub(super) fn put_machine(
        &self,
        call: &Call<'_>,
        subscription: &str,
        group: &str,
        name: &str,
    ) -> Response {
        let name = decode(name);
        let Ok(mut model) = serde_json::from_slice::<Value>(call.request.body()) else {
            return unsupported("Virtual machines require a JSON model.");
        };
        if let Some(reason) = refusal(&model, &name) {
            return unsupported(&reason);
        }
        let id = format!("{}/{name}", collection(subscription, group));
        model["id"] = json!(id);
        model["name"] = json!(name);
        model["type"] = json!(TYPE);
        model["properties"]["provisioningState"] = json!("Succeeded");
        let location = location_of(&model).to_owned();
        // The check runs on the record the write replaces, so the replacement keeps that record's
        // power state and no delete or recreate can come between the check and the write.
        let replace = |saved: Option<&Saved>| match saved {
            None => Ok(Some(Power::Running)),
            Some(saved)
                if saved.document["location"] != model["location"]
                    || saved.document.get("zones") != model.get("zones") =>
            {
                Err(
                    "Azure Double doesn't change the location or zones of an existing virtual \
                     machine."
                        .to_owned(),
                )
            }
            Some(saved) => Ok(saved.power),
        };
        match self
            .sets
            .write(&self.resources, &id, &model, Precondition::None, &replace)
        {
            Err(refused) => refused,
            Ok(Some(true)) => {
                let (status, _) = match self.operation(call, subscription, &location) {
                    Ok(links) => links,
                    Err(refused) => return refused,
                };
                // The create recording answers with `Azure-AsyncOperation` alone, and the client
                // reads the machine when the operation succeeds.
                model["properties"]["provisioningState"] = json!("Creating");
                let mut answer = response::json(StatusCode::CREATED, &model);
                answer.headers_mut().insert("azure-asyncoperation", status);
                answer
            }
            // A write without a precondition never returns `None`.
            Ok(_) => response::json(StatusCode::OK, &model),
        }
    }

    pub(super) fn get_machine(
        &self,
        subscription: &str,
        group: &str,
        name: &str,
        expand: Option<&String>,
    ) -> Response {
        let expanded = match expand {
            None => false,
            Some(value) if value.eq_ignore_ascii_case("instanceView") => true,
            Some(_) => return unsupported("Virtual machines support only $expand=instanceView."),
        };
        let id = format!("{}/{}", collection(subscription, group), decode(name));
        let Some(saved) = self.sets.get(&self.resources, &id) else {
            return not_found(group, &decode(name));
        };
        let mut document = Value::clone(&saved.value.document);
        if expanded {
            document["properties"]["instanceView"] = instance_view(power_of(&saved));
        }
        response::json(StatusCode::OK, &document)
    }

    pub(super) fn list_machines(&self, subscription: &str, group: &str) -> Response {
        let prefix = format!("{}/", collection(subscription, group).to_ascii_lowercase());
        let snapshot = self.sets.0.snapshot();
        let value: Vec<Value> = snapshot
            .iter()
            .filter(|(key, entry)| {
                key.strip_prefix(&prefix)
                    .is_some_and(|rest| !rest.contains('/'))
                    && self.resources.reachable(key, &entry.value.admission)
            })
            .map(|(_, entry)| Value::clone(&entry.value.document))
            .collect();
        response::json(StatusCode::OK, &json!({"value": value}))
    }

    pub(super) fn instance_view(&self, subscription: &str, group: &str, name: &str) -> Response {
        let id = format!("{}/{}", collection(subscription, group), decode(name));
        self.sets.get(&self.resources, &id).map_or_else(
            || unsupported(MISSING),
            |saved| response::json(StatusCode::OK, &instance_view(power_of(&saved))),
        )
    }

    pub(super) fn act(
        &self,
        call: &Call<'_>,
        (subscription, group, name): (&str, &str, &str),
        action: Action,
    ) -> Response {
        let id = format!("{}/{}", collection(subscription, group), decode(name));
        loop {
            let Some(current) = self.sets.get(&self.resources, &id) else {
                return unsupported(MISSING);
            };
            match self.transition(&id, &current, action) {
                Err(refused) => return refused,
                Ok(false) => {}
                Ok(true) => {
                    let location = location_of(&current.value.document);
                    return match self.operation(call, subscription, location) {
                        Ok((status, result)) => {
                            accepted(empty(StatusCode::ACCEPTED), status, result)
                        }
                        Err(refused) => refused,
                    };
                }
            }
        }
    }

    /// Moves `current`, the record of the virtual machine `id`, to the power state `action`
    /// leaves. It returns `false` and changes nothing when a write has replaced or deleted that
    /// record since it was read, so an action never changes a machine created after it read one.
    pub(super) fn transition(
        &self,
        id: &str,
        current: &Versioned<Saved>,
        action: Action,
    ) -> Result<bool, Response> {
        if matches!(action, Action::PowerOff) && power_of(current) == Power::Deallocated {
            return Err(unsupported(
                "Azure Double doesn't power off a deallocated virtual machine.",
            ));
        }
        let mut next = Saved::clone(&current.value);
        next.power = Some(action.target());
        Ok(self
            .sets
            .0
            .put(
                &id.to_ascii_lowercase(),
                next,
                Precondition::Matches(current.version),
            )
            .is_ok())
    }

    pub(super) fn delete_machine(
        &self,
        call: &Call<'_>,
        subscription: &str,
        group: &str,
        name: &str,
    ) -> Response {
        let id = format!("{}/{}", collection(subscription, group), decode(name));
        let key = id.to_ascii_lowercase();
        while let Some(current) = self.sets.get(&self.resources, &id) {
            if self
                .sets
                .0
                .delete(&key, Precondition::Matches(current.version))
                .is_err()
            {
                continue;
            }
            return match self.operation(call, subscription, location_of(&current.value.document)) {
                Ok((status, result)) => accepted(empty(StatusCode::ACCEPTED), status, result),
                Err(refused) => refused,
            };
        }
        empty(StatusCode::NO_CONTENT)
    }

    /// `GET .../locations/{location}/operations/{operationId}`. Every recorded operation has
    /// finished, so the `Azure-AsyncOperation` link answers its name and `Succeeded`, and the
    /// `Location` link, which has `monitor=true`, answers `200` with no body, as the `PowerOff`
    /// recording shows. `path` is the poll's path: only a link that a virtual machine operation
    /// issued, at the machine's location, resolves.
    pub(super) fn operation_status(&self, path: &str, number: &str, monitor: bool) -> Response {
        if self.operations.get(&path.to_ascii_lowercase()).is_none() {
            return unsupported("Unknown compute operation.");
        }
        if monitor {
            empty(StatusCode::OK)
        } else {
            response::json(
                StatusCode::OK,
                &json!({"name": number, "status": "Succeeded"}),
            )
        }
    }
}

/// `answer` with the operation links. Use the same one-second polling interval as scale sets.
/// Azure's recorded delete uses ten seconds, and its recorded power off, start and deallocate send
/// no `Retry-After`.
fn accepted(mut answer: Response, status: HeaderValue, result: HeaderValue) -> Response {
    let headers = answer.headers_mut();
    headers.insert("azure-asyncoperation", status);
    headers.insert("location", result);
    headers.insert("retry-after", HeaderValue::from_static("1"));
    answer
}
