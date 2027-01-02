//! Template deployments into a resource group: the `Deployments` and `DeploymentOperations`
//! operations of `Microsoft.Resources` at api-version 2025-04-01, in
//! [azure-rest-api-specs](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/deployments/stable/2025-04-01/deployments.json).
//! The statuses, headers and documents are the ones in the
//! [Azure CLI recordings](https://github.com/Azure/azure-cli/tree/5af7f6b7cc7c74fb9432db9b5f1718882d0b359f/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings)
//! at that version.
//!
//! Each route declares [`Access`], so Resource Manager's checks answer first: the api-version,
//! the caller, the authorization point, the subscription and the resource group.
//!
//! A create checks the whole template before it writes anything, so a template it refuses leaves
//! no deployment and no resource. An error in an expression that uses a `reference()` can come
//! later, and it ends the deployment as failed. The create then sends each resource to its
//! provider, as the caller, and records how the deployment ended before it answers. The answer is
//! still the one Azure gives when a deployment starts, `Accepted` with a link to poll, and the
//! first poll finds the end.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use azure_double_ambient::Randomness;
use azure_double_directory::Collection;
use azure_double_provider::http::{self, Method, StatusCode};
use azure_double_provider::resources::decode;
use azure_double_provider::{
    Access, Bytes, Call, Dispatch, Host, Principal, ResourceManager as Dispatcher, Response, routes,
};
use azure_double_state::{Precondition, Store};
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::relaxed;
use crate::resource_groups::{not_emulated, not_found};
use crate::template::{Plan, Refusal, Resource, Scope, Template, absent, named, plain};
use crate::{ResourceManager, describe, field_name, gateway, json_response};

/// The one api-version of the deployment routes, which Azure CLI 2.94.1 sends, and
/// `Azure.ResourceManager.Resources.Deployments` 1.1.0 when its version is set to this one.
const VERSION: &str = "2025-04-01";

/// How many resources a deployment sends to their providers at the same time.
const AT_ONCE: usize = 8;

routes! {
    /// The deployment routes. The specification lists deployments without a slash at the end of
    /// the path, and the Azure CLI sends one, so both work.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum DeploymentRoute<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Resources/deployments/{deploymentName}", operation = "Deployments_CreateOrUpdate")]
        Create { subscriptionId, resourceGroupName, deploymentName } = "deployment-create",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Resources/deployments/{deploymentName}", operation = "Deployments_Get")]
        Get { subscriptionId, resourceGroupName, deploymentName } = "deployment-get",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Resources/deployments/{deploymentName}", operation = "Deployments_Delete")]
        Delete { subscriptionId, resourceGroupName, deploymentName } = "deployment-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Resources/deployments", operation = "Deployments_ListByResourceGroup")]
        List { subscriptionId, resourceGroupName } = "deployment-list",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Resources/deployments/")]
        ListSlash { subscriptionId, resourceGroupName } = "deployment-list-slash",
        #[route(POST, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Resources/deployments/{deploymentName}/validate", operation = "Deployments_Validate")]
        Validate { subscriptionId, resourceGroupName, deploymentName } = "deployment-validate",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Resources/deployments/{deploymentName}/operationStatuses/{operationId}")]
        Status { subscriptionId, resourceGroupName, deploymentName, operationId } = "deployment-status",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/deployments/{deploymentName}/operations", operation = "DeploymentOperations_List")]
        Operations { subscriptionId, resourceGroupName, deploymentName } = "deployment-operations",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/deployments/{deploymentName}/operations/{operationId}", operation = "DeploymentOperations_Get")]
        Operation { subscriptionId, resourceGroupName, deploymentName, operationId } = "deployment-operation",
    }
}

/// The [`Access`] of a deployment route. The actions are the ones
/// [Azure permissions for management and governance](https://learn.microsoft.com/en-us/azure/role-based-access-control/permissions/management-and-governance)
/// lists for `Microsoft.Resources/deployments`.
pub(crate) fn access(route: DeploymentRoute<'_>) -> Access {
    let action = match route {
        DeploymentRoute::Create { .. } => "Microsoft.Resources/deployments/write",
        DeploymentRoute::Get { .. }
        | DeploymentRoute::List { .. }
        | DeploymentRoute::ListSlash { .. } => "Microsoft.Resources/deployments/read",
        DeploymentRoute::Delete { .. } => "Microsoft.Resources/deployments/delete",
        DeploymentRoute::Validate { .. } => "Microsoft.Resources/deployments/validate/action",
        DeploymentRoute::Status { .. } => "Microsoft.Resources/deployments/operationstatuses/read",
        DeploymentRoute::Operations { .. } | DeploymentRoute::Operation { .. } => {
            "Microsoft.Resources/deployments/operations/read"
        }
    };
    Access {
        action,
        api_versions: &[VERSION],
        unsupported_version,
    }
}

/// The answer to a deployment request without [`VERSION`] sent once. A missing api-version is
/// the gateway's `400 MissingApiVersionParameter`, as for the resource group routes. No published
/// response shows Azure's answer to another or a repeated version here, so that is Azure Double's
/// `501`, naming the version it serves.
fn unsupported_version(sent: &[&str]) -> Response {
    if sent.is_empty() {
        return gateway(
            StatusCode::BAD_REQUEST,
            "MissingApiVersionParameter",
            "The api-version query parameter (?api-version=) is required for all requests.",
        );
    }
    refused(Refusal::Unsupported(format!(
        "Azure Double serves Microsoft.Resources/deployments at api-version={VERSION} only, sent \
         once; the request sent api-version={}.",
        sent.join(",")
    )))
}

/// The deployments of every resource group.
#[derive(Debug)]
pub(crate) struct Deployments {
    store: Store<Record>,
    seed: u64,
    /// The position of the next ID in the seed's sequence.
    next: AtomicU64,
}

impl Default for Deployments {
    fn default() -> Self {
        Self {
            store: Store::new(),
            seed: Randomness::new().seed(),
            next: AtomicU64::new(0),
        }
    }
}

/// A deployment that ended.
#[derive(Clone, Debug)]
struct Record {
    /// The deployment as a read answers it.
    document: Value,
    /// What a poll answers, by operation ID. A later deployment with the same name keeps the
    /// earlier ones, so a client that still polls one gets the end of its own deployment.
    statuses: BTreeMap<String, Value>,
    /// The deployment's operations, as the operations list answers them.
    operations: Vec<Value>,
}

/// The resource group of a request.
struct Group {
    /// The group's own document, which `resourceGroup()` returns.
    document: Map<String, Value>,
    subscription: String,
    name: String,
    /// What the key of every deployment in the group starts with. It names the group's
    /// incarnation, so a group that is deleted and created again has no deployments.
    prefix: String,
}

impl Group {
    fn key(&self, deployment: &str) -> String {
        format!("{}{}", self.prefix, deployment.to_ascii_lowercase())
    }

    fn deployment_id(&self, name: &str) -> String {
        format!(
            "/subscriptions/{}/resourceGroups/{}/providers/Microsoft.Resources/deployments/{name}",
            self.subscription, self.name
        )
    }
}

/// How the write of one resource ended.
struct Written {
    status: StatusCode,
    /// The provider's error, when it refused the write.
    error: Option<Value>,
}

/// When a deployment ran, and the ID that ties its records together.
struct Run {
    timestamp: String,
    duration: String,
    correlation: String,
}

/// Answers a deployment request that Resource Manager's checks admitted.
pub(crate) fn handle(
    manager: &ResourceManager,
    call: &Call<'_>,
    route: DeploymentRoute<'_>,
) -> Response {
    let subscription = call.param("subscriptionId").unwrap_or_default();
    let group_name = decode(call.param("resourceGroupName").unwrap_or_default());
    let Some((document, incarnation)) = manager.groups.document(
        subscription,
        &group_name,
        &manager.clock.progress(),
        &manager.resources,
    ) else {
        return not_found(&group_name);
    };
    let name = document
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&group_name)
        .to_owned();
    let group = Group {
        document,
        subscription: subscription.to_owned(),
        prefix: format!("{subscription}/{name}/{incarnation}/").to_ascii_lowercase(),
        name,
    };
    let deployments = &manager.deployments;
    match route {
        DeploymentRoute::Create { deploymentName, .. } => {
            create(manager, call, &group, &decode(deploymentName))
        }
        DeploymentRoute::Validate { deploymentName, .. } => {
            validate(manager, call, &group, &decode(deploymentName))
        }
        DeploymentRoute::Delete { deploymentName, .. } => {
            delete(manager, call, &group, &decode(deploymentName))
        }
        DeploymentRoute::List { .. } | DeploymentRoute::ListSlash { .. } => {
            deployments.list(call, &group)
        }
        DeploymentRoute::Get { deploymentName, .. } => {
            deployments.read(&group, &decode(deploymentName), |record| {
                json_response(StatusCode::OK, &record.document)
            })
        }
        DeploymentRoute::Operations { deploymentName, .. } => {
            deployments.read(&group, &decode(deploymentName), |record| {
                json_response(StatusCode::OK, &json!({"value": record.operations}))
            })
        }
        DeploymentRoute::Operation {
            deploymentName,
            operationId,
            ..
        } => deployments.read(&group, &decode(deploymentName), |record| {
            record
                .operations
                .iter()
                .find(|operation| {
                    operation["operationId"]
                        .as_str()
                        .is_some_and(|id| id.eq_ignore_ascii_case(operationId))
                })
                .map_or_else(
                    || not_emulated(call, "for an operation the deployment doesn't have"),
                    |operation| json_response(StatusCode::OK, operation),
                )
        }),
        DeploymentRoute::Status {
            deploymentName,
            operationId,
            ..
        } => deployments.read(&group, &decode(deploymentName), |record| {
            record
                .statuses
                .get(&operationId.to_ascii_lowercase())
                .map_or_else(
                    || not_emulated(call, "for an operation this deployment didn't start"),
                    |status| json_response(StatusCode::OK, status),
                )
        }),
    }
}

impl Deployments {
    /// The answer that `answer` makes of the deployment `name`, or `404 DeploymentNotFound`, with
    /// the message quoted on
    /// [Microsoft Q&A 2184053](https://learn.microsoft.com/en-us/answers/questions/2184053/deploymentnotfound).
    fn read(&self, group: &Group, name: &str, answer: impl Fn(&Record) -> Response) -> Response {
        self.store.get(&group.key(name)).map_or_else(
            || {
                json_response(
                    StatusCode::NOT_FOUND,
                    &json!({"error": {
                        "code": "DeploymentNotFound",
                        "message": format!("Deployment '{name}' could not be found.")
                    }}),
                )
            },
            |stored| answer(&stored.value),
        )
    }

    /// `Deployments_ListByResourceGroup`: the group's deployments, by name. `$filter` compares
    /// `provisioningState`, the one form in the specification's description of the parameter.
    fn list(&self, call: &Call<'_>, group: &Group) -> Response {
        let mut state = None;
        for field in call.request.uri().query().unwrap_or_default().split('&') {
            match decode(field_name(field)).as_str() {
                "" | "api-version" => {}
                "$filter" if state.is_none() => {
                    let sent = field.split_once('=').map_or("", |(_, value)| value);
                    state = equal_state(&decode(&sent.replace('+', " ")));
                    if state.is_none() {
                        return not_emulated(
                            call,
                            "with a $filter that doesn't compare provisioningState with one state by eq",
                        );
                    }
                }
                other => return not_emulated(call, &format!("with this query field '{other}'")),
            }
        }
        let snapshot = self.store.snapshot();
        let value: Vec<&Value> = snapshot
            .iter()
            .filter(|(key, _)| key.starts_with(&group.prefix))
            .map(|(_, stored)| &stored.value.document)
            .filter(|document| {
                state.as_ref().is_none_or(|state| {
                    document["properties"]["provisioningState"]
                        .as_str()
                        .is_some_and(|held| held.eq_ignore_ascii_case(state))
                })
            })
            .collect();
        json_response(StatusCode::OK, &json!({"value": value}))
    }

    /// A new ID.
    fn id(&self) -> String {
        let position = self.next.fetch_add(1, Ordering::Relaxed);
        Randomness::guid_at(self.seed, position).to_string()
    }

    /// A new operation ID, in the form of the recorded ones, such as `D8F5C1E47E410160`.
    fn operation_id(&self) -> String {
        self.id()
            .chars()
            .filter(char::is_ascii_hexdigit)
            .take(16)
            .collect::<String>()
            .to_ascii_uppercase()
    }

    /// Records how a deployment ended, and returns whether its name is new.
    fn record(&self, key: &str, operation: &str, status: &Value, record: &Record) -> bool {
        loop {
            let current = self.store.get(key);
            let mut next = record.clone();
            let precondition = current.as_ref().map_or(Precondition::Absent, |stored| {
                next.statuses.clone_from(&stored.value.statuses);
                Precondition::Matches(stored.version)
            });
            next.statuses
                .insert(operation.to_ascii_lowercase(), status.clone());
            // The write names the version it read, so a concurrent deployment makes it fail, and
            // the next pass keeps that deployment's status too.
            if self.store.put(key, next, precondition).is_ok() {
                return current.is_none();
            }
        }
    }
}

/// The state that a `$filter` compares `provisioningState` with.
fn equal_state(filter: &str) -> Option<String> {
    let mut words = filter.split_whitespace();
    let (name, operator, state) = (words.next()?, words.next()?, words.next()?);
    let state = state.strip_prefix('\'')?.strip_suffix('\'')?;
    (words.next().is_none()
        && name.eq_ignore_ascii_case("provisioningState")
        && operator.eq_ignore_ascii_case("eq")
        && !state.is_empty()
        && state.chars().all(|letter| letter.is_ascii_alphabetic()))
    .then(|| state.to_owned())
}

/// A request body that describes a deployment.
struct Sent {
    template: Map<String, Value>,
    parameters: Map<String, Value>,
    declarations: Vec<relaxed::Declaration>,
    tags: Option<Value>,
    validation_level: Option<Value>,
}

/// Reads the body of a create or a validate.
fn sent(name: &str, body: &[u8]) -> Result<Sent, Refusal> {
    let unsupported = |message: String| Err(Refusal::Unsupported(message));
    if !plain(name) || name.len() > 64 {
        return unsupported(
            "Azure Double doesn't emulate a deployment whose name isn't 1 to 64 ASCII letters, \
             digits, '-', '.', '_', '(' and ')'."
                .to_owned(),
        );
    }
    let read = relaxed::read(body).map_err(|problem| {
        Refusal::Unsupported(format!(
            "Azure Double can't read the deployment's JSON: {problem}."
        ))
    })?;
    if let Some(name) = &read.repeated {
        return unsupported(format!(
            "Azure Double doesn't emulate a deployment whose JSON has two properties '{name}' in \
             one object. Their case doesn't tell them apart."
        ));
    }
    let Some(members) = read.value.as_object() else {
        return unsupported("Azure Double reads a deployment only from a JSON object.".to_owned());
    };
    let mut tags = None;
    for (member, value) in members {
        match member.to_ascii_lowercase().as_str() {
            "properties" => {}
            _ if value.is_null() => {}
            "tags"
                if value
                    .as_object()
                    .is_some_and(|tags| tags.values().all(Value::is_string)) =>
            {
                tags = Some(value.clone()).filter(|tags| !absent(tags));
            }
            _ => {
                return unsupported(format!(
                    "Azure Double doesn't emulate a deployment with this '{member}'."
                ));
            }
        }
    }
    let empty = Map::new();
    let properties = named(members, "properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut validation_level = None;
    for (member, value) in properties {
        let text = value.as_str().unwrap_or_default();
        match member.to_ascii_lowercase().as_str() {
            "mode" if text.eq_ignore_ascii_case("Incremental") => {}
            "template" | "parameters" if value.is_object() => {}
            "validationlevel" if text.eq_ignore_ascii_case("Provider") => {
                validation_level = Some(Value::from("Provider"));
            }
            "templatelink" | "parameterslink" | "onerrordeployment" | "debugsetting"
                if absent(value) => {}
            _ if value.is_null() => {}
            _ => {
                return unsupported(format!(
                    "Azure Double doesn't emulate a deployment with this 'properties.{member}'."
                ));
            }
        }
    }
    if named(properties, "mode").is_none_or(Value::is_null) {
        return unsupported(
            "Azure Double doesn't emulate a deployment without 'properties.mode'.".to_owned(),
        );
    }
    let Some(template) = named(properties, "template").and_then(Value::as_object) else {
        return unsupported(
            "Azure Double doesn't emulate a deployment without 'properties.template'.".to_owned(),
        );
    };
    Ok(Sent {
        template: template.clone(),
        parameters: named(properties, "parameters")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
        declarations: read.declarations.clone(),
        tags,
        validation_level,
    })
}

/// Where a deployment in `group` goes, for the functions that describe it.
fn scope(manager: &ResourceManager, call: &Call<'_>, group: &Group) -> Scope {
    let tenant = call
        .admitted
        .as_ref()
        .and_then(|caller| caller.tenant_id.as_deref())
        .and_then(|tenant| manager.directory.tenant(tenant));
    let mut subscription = Map::new();
    subscription.insert(
        "id".to_owned(),
        Value::from(format!("/subscriptions/{}", group.subscription)),
    );
    subscription.insert(
        "subscriptionId".to_owned(),
        Value::from(group.subscription.as_str()),
    );
    let mut described = Value::Object(Map::new());
    if let Some(tenant) = tenant {
        if let Some(held) = tenant.resource(Collection::Subscriptions, &group.subscription) {
            for member in ["tenantId", "displayName"] {
                if let Some(value) = held.graph().get(member) {
                    subscription.insert(member.to_owned(), value.clone());
                }
            }
        }
        described = describe(&tenant, "2022-12-01");
        if let Some(members) = described.as_object_mut() {
            members.retain(|member, _| {
                ["countryCode", "displayName", "id", "tenantId"].contains(&member.as_str())
            });
        }
    }
    Scope {
        subscription: Value::Object(subscription),
        group: Value::Object(group.document.clone()),
        tenant: described,
        subscription_id: group.subscription.clone(),
        group_name: group.name.clone(),
    }
}

/// Reads the request's template, works out what it deploys, and gives both to `then`.
fn planned(
    manager: &ResourceManager,
    call: &Call<'_>,
    group: &Group,
    name: &str,
    then: impl FnOnce(&Plan<'_>, &Sent) -> Response,
) -> Response {
    let sent = match sent(name, call.request.body()) {
        Ok(sent) => sent,
        Err(refusal) => return refused(refusal),
    };
    let scope = scope(manager, call, group);
    let template = Template {
        source: &sent.template,
        supplied: &sent.parameters,
        declarations: &sent.declarations,
        scope: &scope,
    };
    let versions = |kind: &str| {
        kind.split_once('/')
            .map_or_else(Vec::new, |(namespace, kind)| {
                manager.manifests.api_versions(namespace, kind)
            })
    };
    match template.plan(&versions) {
        Ok(plan) => then(&plan, &sent),
        Err(refusal) => refused(refusal),
    }
}

/// `Deployments_Validate`: what the deployment would do, without doing it.
fn validate(manager: &ResourceManager, call: &Call<'_>, group: &Group, name: &str) -> Response {
    planned(manager, call, group, name, |plan, sent| {
        let run = Run::ended(
            manager.clock.now(),
            Duration::ZERO,
            manager.deployments.id(),
        );
        let mut document = document(group, name, plan, sent, &run, "Succeeded");
        document["properties"]["validatedResources"] = plan
            .resources
            .iter()
            .map(|one| json!({"id": one.id}))
            .collect();
        json_response(StatusCode::OK, &document)
    })
}

/// `Deployments_CreateOrUpdate`: `201` for a new deployment and `200` for one that replaces
/// another with its name, each with the link to poll.
fn create(manager: &ResourceManager, call: &Call<'_>, group: &Group, name: &str) -> Response {
    let deployments = &manager.deployments;
    planned(manager, call, group, name, |plan, sent| {
        let operation = deployments.id();
        let link = format!(
            "{}{}/operationStatuses/{operation}?api-version={VERSION}",
            origin(call),
            group.deployment_id(name)
        );
        let (Ok(link), Some(caller)) = (http::HeaderValue::from_str(&link), &call.admitted) else {
            return not_emulated(
                call,
                "without an admitted caller and an address that a header can hold",
            );
        };
        let began = manager.clock.now();
        let sender = Sender {
            plan,
            dispatcher: call.resource_manager.as_ref(),
            caller,
        };
        let written = sender.deploy();
        let failures = written.iter().flatten().any(|one| one.error.is_some());
        let outputs = if failures {
            Ok(None)
        } else {
            plan.outputs(&|id, version| sender.read(id, version))
        };
        let now = manager.clock.now();
        let took = now.duration_since(began).unwrap_or_default();
        let run = Run::ended(now, took, deployments.id());
        let record = ended(
            deployments,
            group,
            name,
            plan,
            sent,
            &run,
            &written,
            outputs,
        );
        let mut status = Map::new();
        for (member, held) in [("status", "provisioningState"), ("error", "error")] {
            if let Some(value) = record.document["properties"].get(held) {
                status.insert(member.to_owned(), value.clone());
            }
        }
        let new = deployments.record(
            &group.key(name),
            &operation,
            &Value::Object(status),
            &record,
        );
        let run = Run::ended(began, Duration::ZERO, run.correlation);
        let mut response = json_response(
            if new {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            &document(group, name, plan, sent, &run, "Accepted"),
        );
        response
            .headers_mut()
            .insert(http::HeaderName::from_static("azure-asyncoperation"), link);
        response
    })
}

/// `Deployments_Delete`: removes the deployment from the group's history and leaves what it
/// deployed. The answer is `202` with a `Location` to poll, as in the Azure CLI recordings, or the
/// specification's `204` when the group has no such deployment.
fn delete(manager: &ResourceManager, call: &Call<'_>, group: &Group, name: &str) -> Response {
    let mut response = http::Response::new(Bytes::new());
    *response.status_mut() = StatusCode::NO_CONTENT;
    let key = group.key(name);
    if manager.deployments.store.get(&key).is_none() {
        return response;
    }
    let Some(link) = manager.groups.finished(
        &group.subscription,
        origin(call),
        VERSION,
        &manager.clock.progress(),
    ) else {
        return not_emulated(call, "with an address that can't be a Location header");
    };
    let _ = manager.deployments.store.delete(&key, Precondition::None);
    *response.status_mut() = StatusCode::ACCEPTED;
    response.headers_mut().insert(http::header::LOCATION, link);
    response
}

/// Resource Manager's address, without a slash at its end.
fn origin<'a>(call: &Call<'a>) -> &'a str {
    call.origins
        .get(Host::ResourceManager)
        .unwrap_or_default()
        .trim_end_matches('/')
}

/// Sends a plan's resources to their providers, as the caller of the deployment.
struct Sender<'a> {
    plan: &'a Plan<'a>,
    dispatcher: &'a dyn Dispatcher,
    caller: &'a Principal,
}

impl Sender<'_> {
    /// Writes each resource after the ones it needs, and the ones that don't need each other at
    /// the same time. It doesn't write a resource that needs one that wasn't written, which
    /// stays `None`.
    fn deploy(&self) -> Vec<Option<Written>> {
        let resources = &self.plan.resources;
        let mut written: Vec<Option<Written>> = resources.iter().map(|_| None).collect();
        for wave in &self.plan.waves {
            let ready: Vec<usize> = wave
                .iter()
                .copied()
                .filter(|index| {
                    resources[*index].needs.iter().all(|need| {
                        written[*need]
                            .as_ref()
                            .is_some_and(|write| write.error.is_none())
                    })
                })
                .collect();
            for together in ready.chunks(AT_ONCE) {
                for (index, write) in together.iter().zip(self.write_all(together)) {
                    written[*index] = Some(write);
                }
            }
        }
        written
    }

    fn write_all(&self, together: &[usize]) -> Vec<Written> {
        let [first, rest @ ..] = together else {
            return Vec::new();
        };
        std::thread::scope(|threads| {
            let others: Vec<_> = rest
                .iter()
                .map(|index| threads.spawn(|| self.write(*index)))
                .collect();
            let mut written = vec![self.write(*first)];
            for other in others {
                written.push(
                    other
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                );
            }
            written
        })
    }

    fn write(&self, index: usize) -> Written {
        let resource = &self.plan.resources[index];
        let body = match self.plan.body(index, &|id, version| self.read(id, version)) {
            Ok(body) => body,
            Err(refusal) => return Written::refused(refusal),
        };
        let answer = self.send(
            Method::PUT,
            &resource.id,
            &resource.version,
            Bytes::from(body.to_string()),
        );
        let status = answer.status();
        let runs_on = status == StatusCode::ACCEPTED
            || answer.headers().contains_key("azure-asyncoperation")
            || answer.headers().contains_key(http::header::LOCATION);
        if !status.is_success() {
            return Written {
                status,
                error: Some(error_of(&answer)),
            };
        }
        if runs_on {
            return Written::refused(Refusal::Unsupported(format!(
                "Azure Double doesn't wait for a write of '{}' that goes on after its answer.",
                resource.id
            )));
        }
        Written {
            status,
            error: None,
        }
    }

    /// The properties of the resource `id`, for `reference()`.
    fn read(&self, id: &str, version: &str) -> Result<Value, Refusal> {
        let answer = self.send(Method::GET, id, version, Bytes::new());
        serde_json::from_slice::<Value>(answer.body())
            .ok()
            .filter(|_| answer.status() == StatusCode::OK)
            .and_then(|mut document| document.get_mut("properties").map(Value::take))
            .ok_or_else(|| {
                Refusal::Unsupported(format!(
                    "Azure Double doesn't emulate reference() to '{id}', whose read answered {}.",
                    answer.status().as_u16()
                ))
            })
    }

    fn send(&self, method: Method, id: &str, version: &str, body: Bytes) -> Response {
        self.dispatcher.dispatch(Dispatch {
            method,
            path_and_query: &format!("{id}?api-version={version}"),
            principal: self.caller.clone(),
            body,
            if_match: None,
        })
    }
}

impl Written {
    fn refused(refusal: Refusal) -> Self {
        let (status, error) = explained(refusal);
        Self {
            status,
            error: Some(error),
        }
    }
}

/// The `error` of a provider's answer, or one that names its status when it has none.
fn error_of(answer: &Response) -> Value {
    serde_json::from_slice::<Value>(answer.body())
        .ok()
        .and_then(|mut body| body.get_mut("error").map(Value::take))
        .filter(Value::is_object)
        .unwrap_or_else(|| {
            let status = answer.status();
            json!({
                "code": reason(status),
                "message": format!("The provider answered {}.", status.as_u16())
            })
        })
}

/// A status as Azure names it in an operation's `statusCode`, such as `BadRequest`.
fn reason(status: StatusCode) -> String {
    status.canonical_reason().map_or_else(
        || status.as_str().to_owned(),
        |reason| reason.chars().filter(char::is_ascii_alphanumeric).collect(),
    )
}

impl Run {
    fn ended(at: SystemTime, took: Duration, correlation: String) -> Self {
        Self {
            timestamp: instant(at),
            duration: lasted(took),
            correlation,
        }
    }
}

/// A time as Azure writes it, in steps of 100 nanoseconds.
fn instant(at: SystemTime) -> String {
    let at = OffsetDateTime::from(at);
    at.replace_nanosecond(at.nanosecond() / 100 * 100)
        .unwrap_or(at)
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// A duration as Azure writes it, such as `PT0S` or `PT3.2509716S`.
fn lasted(took: Duration) -> String {
    let fraction = format!(".{:07}", took.subsec_nanos() / 100);
    let fraction = fraction.trim_end_matches('0').trim_end_matches('.');
    format!("PT{}{fraction}S", took.as_secs())
}

/// A deployment in the state `state`, as far as its plan decides it.
fn document(
    group: &Group,
    name: &str,
    plan: &Plan<'_>,
    sent: &Sent,
    run: &Run,
    state: &str,
) -> Value {
    let mut properties = json!({
        "parameters": plan.parameters,
        "mode": "Incremental",
        "provisioningState": state,
        "timestamp": run.timestamp,
        "duration": run.duration,
        "correlationId": run.correlation,
        "providers": providers(&plan.resources),
        "dependencies": dependencies(&plan.resources),
    });
    if let Some(level) = &sent.validation_level {
        properties["validationLevel"] = level.clone();
    }
    let mut document = json!({
        "id": group.deployment_id(name),
        "name": name,
        "type": "Microsoft.Resources/deployments",
        "properties": properties,
    });
    if let Some(tags) = &sent.tags {
        document["tags"] = tags.clone();
    }
    document
}

/// Lists by name, in the order of their first entry.
type Lists<'n, T> = Vec<(&'n str, Vec<T>)>;

/// The resource types that a deployment uses, by namespace, each with its locations. A resource
/// without a location gives `null`.
fn providers(resources: &[Resource]) -> Value {
    let mut namespaces: Lists<'_, (&str, Vec<Option<&str>>)> = Vec::new();
    for resource in resources {
        let (namespace, kind) = resource
            .kind
            .split_once('/')
            .unwrap_or((&resource.kind, ""));
        let kinds = entry(&mut namespaces, namespace);
        let locations = entry(kinds, kind);
        let location = resource.location.as_deref();
        if !locations.contains(&location) {
            locations.push(location);
        }
    }
    namespaces
        .into_iter()
        .map(|(namespace, kinds)| {
            let kinds: Value = kinds
                .into_iter()
                .map(|(kind, locations)| json!({"resourceType": kind, "locations": locations}))
                .collect();
            json!({"namespace": namespace, "resourceTypes": kinds})
        })
        .collect()
}

/// The list under `name`, in any case, which it adds at the end when there's none.
fn entry<'v, 'n, T>(lists: &'v mut Lists<'n, T>, name: &'n str) -> &'v mut Vec<T> {
    let position = lists
        .iter()
        .position(|(held, _)| held.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| {
            lists.push((name, Vec::new()));
            lists.len() - 1
        });
    &mut lists[position].1
}

/// Each resource that needs others, with the ones it needs.
fn dependencies(resources: &[Resource]) -> Value {
    resources
        .iter()
        .filter(|resource| !resource.needs.is_empty())
        .map(|resource| {
            let needs: Value = resource
                .needs
                .iter()
                .map(|need| named_resource(&resources[*need]))
                .collect();
            let mut dependency = named_resource(resource);
            dependency["dependsOn"] = needs;
            dependency
        })
        .collect()
}

fn named_resource(resource: &Resource) -> Value {
    json!({"id": resource.id, "resourceType": resource.kind, "resourceName": resource.name})
}

/// The record of a deployment that ran: `Succeeded` with its outputs, or `Failed` with every
/// error, in the form quoted on
/// [Microsoft Q&A 5457555](https://learn.microsoft.com/en-us/answers/questions/5457555/deploymentfailed-for-az-deployment-group-create-re).
#[expect(
    clippy::too_many_arguments,
    reason = "everything a deployment ended with"
)]
fn ended(
    deployments: &Deployments,
    group: &Group,
    name: &str,
    plan: &Plan<'_>,
    sent: &Sent,
    run: &Run,
    written: &[Option<Written>],
    outputs: Result<Option<Map<String, Value>>, Refusal>,
) -> Record {
    let id = group.deployment_id(name);
    let operation =
        |kind: &str, status: StatusCode, error: Option<&Value>, target: Option<Value>| {
            let operation = deployments.operation_id();
            let mut properties = json!({
                "provisioningOperation": kind,
                "provisioningState": if error.is_none() { "Succeeded" } else { "Failed" },
                "timestamp": run.timestamp,
                "duration": run.duration,
                "trackingId": deployments.id(),
                "statusCode": reason(status),
            });
            if let Some(error) = error {
                properties["statusMessage"] = json!({"error": error});
            }
            if let Some(target) = target {
                properties["targetResource"] = target;
            }
            json!({
                "id": format!("{id}/operations/{operation}"),
                "operationId": operation,
                "properties": properties,
            })
        };
    let mut operations = Vec::new();
    let mut errors = Vec::new();
    for (resource, write) in plan.resources.iter().zip(written) {
        let Some(write) = write else { continue };
        let target = Some(named_resource(resource));
        operations.push(operation(
            "Create",
            write.status,
            write.error.as_ref(),
            target,
        ));
        errors.extend(write.error.clone());
    }
    let mut document = document(group, name, plan, sent, run, "Succeeded");
    if errors.is_empty() {
        let evaluate = "EvaluateDeploymentOutput";
        match outputs {
            Ok(outputs) => {
                operations.push(operation(evaluate, StatusCode::OK, None, None));
                if let Some(outputs) = outputs {
                    document["properties"]["outputs"] = Value::Object(outputs);
                }
                document["properties"]["outputResources"] = plan
                    .resources
                    .iter()
                    .map(|one| json!({"id": one.id}))
                    .collect();
            }
            Err(refusal) => {
                let (status, error) = explained(refusal);
                operations.push(operation(evaluate, status, Some(&error), None));
                errors.push(error);
            }
        }
    }
    if !errors.is_empty() {
        document["properties"]["provisioningState"] = Value::from("Failed");
        document["properties"]["error"] = json!({
            "code": "DeploymentFailed",
            "target": id,
            "message": "At least one resource deployment operation failed. Please list deployment \
                        operations for details. Please see https://aka.ms/arm-deployment-operations \
                        for usage details.",
            "details": errors,
        });
    }
    Record {
        document,
        statuses: BTreeMap::new(),
        operations,
    }
}

/// The answer to a deployment that a refusal stops before it starts.
fn refused(refusal: Refusal) -> Response {
    let (status, error) = explained(refusal);
    let mut response = json_response(status, &json!({"error": error}));
    if status == StatusCode::BAD_REQUEST {
        response.headers_mut().insert(
            "x-ms-failure-cause",
            http::HeaderValue::from_static("gateway"),
        );
    }
    response
}

/// The status and the error of a refusal. A missing parameter has the message of the Azure CLI
/// recording `test_resource_group_deployment.yaml`, and a circular dependency the one quoted on
/// [Microsoft Q&A 715152](https://learn.microsoft.com/en-us/answers/questions/715152/deployment-template-validation-failed-circular-dep).
fn explained(refusal: Refusal) -> (StatusCode, Value) {
    let invalid = |problem: String| {
        json!({
            "code": "InvalidTemplate",
            "message": format!("Deployment template validation failed: '{problem}'.")
        })
    };
    let violation = |mut error: Value, line: usize, column: usize, path: String| {
        error["additionalInfo"] = json!([{
            "type": "TemplateViolation",
            "info": {"lineNumber": line, "linePosition": column, "path": path}
        }]);
        error
    };
    let error = match refusal {
        Refusal::Unsupported(message) => {
            return (
                StatusCode::NOT_IMPLEMENTED,
                json!({"code": "NotImplemented", "message": message}),
            );
        }
        Refusal::Syntax {
            place,
            expression,
            problem,
        } => invalid(format!(
            "The template language expression '{expression}' at '{place}' is not valid: {problem}."
        )),
        Refusal::Missing(declaration) => {
            let relaxed::Declaration { name, line, column } = declaration;
            violation(
                invalid(format!(
                    "The value for the template parameter '{name}' at line '{line}' and column \
                     '{column}' is not provided. Please see \
                     https://aka.ms/arm-create-parameter-file for usage details."
                )),
                line,
                column,
                format!("properties.template.parameters.{name}"),
            )
        }
        Refusal::Circular(id) => violation(
            invalid(format!(
                "Circular dependency detected on resource: '{id}'. Please see \
                 https://aka.ms/arm-template/#resources for usage details."
            )),
            0,
            0,
            String::new(),
        ),
    };
    (StatusCode::BAD_REQUEST, error)
}
