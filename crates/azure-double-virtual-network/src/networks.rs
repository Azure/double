//! Virtual networks and their subnets, which Resource Manager creates, reads, lists, updates and
//! deletes, and the long-running operations that their creation reports.
//!
//! The operations and their shapes are those of
//! `specification/network/resource-manager/Microsoft.Network/Network/stable/2026-05-01/virtualNetwork.json`
//! at commit a2f2af70150be718eb73ddeb82e6ca181acd6722 of Azure/azure-rest-api-specs. A create or
//! update of a network or a subnet is long-running there, with `final-state-via:
//! azure-async-operation`: it answers `201` for a new resource and `200` for an existing one, with
//! the resource and an `Azure-AsyncOperation` header, and the status link answers
//! `{"status": "Succeeded"}`, as Azure's recorded answers to `Azure.ResourceManager.Network` 1.18.0
//! do (`net/sdk/network/Azure.ResourceManager.Network/tests/SessionRecords/VirtualNetworkTests/VirtualNetworkApiTest.json`
//! at commit a4336669bcda47e3866f017fb79e799fe2210881 of Azure/azure-sdk-assets). The resource is
//! complete when the request is answered, so the first poll succeeds. A delete answers `200` once it
//! has removed the resource, and `204` when there was nothing to remove, two of the statuses the
//! specification declares.
//!
//! The fields a network and a subnet always have, and the one `etag` that a network shares with
//! its subnets, are those of Azure's recorded answers to Azure PowerShell
//! (<https://github.com/Azure/azure-powershell/blob/3106774b82c859dc6445f7e1dc0f0f99ff6bd69f/src/Network/Network.Test/SessionRecords/Commands.Network.Test.ScenarioTests.NetworkCloudExceptionTests/TestIntersectAddressSpace.json>).
//!
//! A network keeps its subnets in its own entry, so one conditional write changes both, and a
//! subnet read through the network's `properties.subnets` always agrees with the subnet read alone.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use azure_double_ambient::Randomness;
use azure_double_provider::http::{HeaderValue, StatusCode, header::CONTENT_TYPE};
use azure_double_provider::resources::{self, Admission, Holdings, Resources, decode};
use azure_double_provider::serde_json::{Map, Value, json};
use azure_double_provider::{Bytes, Call, Host, Response, form, response, routes};
use azure_double_state::{Precondition, Store, Version};

use crate::input::{self, NetworkInput, unsupported};
use crate::prefixes::Range;

/// The one `Microsoft.Network` api-version the routes serve, the version that
/// `Azure.ResourceManager.Network` 1.18.0 sends.
pub(crate) const API_VERSION: &str = "2026-05-01";

const NETWORK_TYPE: &str = "Microsoft.Network/virtualNetworks";
const SUBNET_TYPE: &str = "Microsoft.Network/virtualNetworks/subnets";

routes! {
    /// The Resource Manager routes, each naming its operation in the pinned specification. The
    /// status link of a long-running operation has no operation there, so its route names none.
    pub(crate) enum Operation<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}", operation = "VirtualNetworks_CreateOrUpdate")]
        PutNetwork { subscriptionId, resourceGroupName, virtualNetworkName } = "virtual-network-create-or-update",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}", operation = "VirtualNetworks_Get")]
        GetNetwork { subscriptionId, resourceGroupName, virtualNetworkName } = "virtual-network-get",
        #[route(PATCH, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}", operation = "VirtualNetworks_UpdateTags")]
        UpdateTags { subscriptionId, resourceGroupName, virtualNetworkName } = "virtual-network-update-tags",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}", operation = "VirtualNetworks_Delete")]
        DeleteNetwork { subscriptionId, resourceGroupName, virtualNetworkName } = "virtual-network-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks", operation = "VirtualNetworks_List")]
        ListNetworks { subscriptionId, resourceGroupName } = "virtual-network-list",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.Network/virtualNetworks", operation = "VirtualNetworks_ListAll")]
        ListAllNetworks { subscriptionId } = "virtual-network-list-all",
        #[route(PUT, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}/subnets/{subnetName}", operation = "Subnets_CreateOrUpdate")]
        PutSubnet { subscriptionId, resourceGroupName, virtualNetworkName, subnetName } = "subnet-create-or-update",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}/subnets/{subnetName}", operation = "Subnets_Get")]
        GetSubnet { subscriptionId, resourceGroupName, virtualNetworkName, subnetName } = "subnet-get",
        #[route(DELETE, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}/subnets/{subnetName}", operation = "Subnets_Delete")]
        DeleteSubnet { subscriptionId, resourceGroupName, virtualNetworkName, subnetName } = "subnet-delete",
        #[route(GET, "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network/virtualNetworks/{virtualNetworkName}/subnets", operation = "Subnets_List")]
        ListSubnets { subscriptionId, resourceGroupName, virtualNetworkName } = "subnet-list",
        #[route(GET, "/subscriptions/{subscriptionId}/providers/Microsoft.Network/locations/{location}/operations/{operationId}")]
        Status { subscriptionId, location, operationId } = "network-operation-status",
    }
}

impl Operation<'_> {
    /// The Azure role-based access control action a caller needs for the operation.
    pub(crate) fn action(&self) -> &'static str {
        match self {
            Self::PutNetwork { .. } | Self::UpdateTags { .. } => {
                "Microsoft.Network/virtualNetworks/write"
            }
            Self::GetNetwork { .. } | Self::ListNetworks { .. } | Self::ListAllNetworks { .. } => {
                "Microsoft.Network/virtualNetworks/read"
            }
            Self::DeleteNetwork { .. } => "Microsoft.Network/virtualNetworks/delete",
            Self::PutSubnet { .. } => "Microsoft.Network/virtualNetworks/subnets/write",
            Self::GetSubnet { .. } | Self::ListSubnets { .. } => {
                "Microsoft.Network/virtualNetworks/subnets/read"
            }
            Self::DeleteSubnet { .. } => "Microsoft.Network/virtualNetworks/subnets/delete",
            Self::Status { .. } => "Microsoft.Network/locations/operations/read",
        }
    }
}

/// One virtual network, with its subnets, and the incarnation of the resource group that admitted
/// the write that published it.
#[derive(Clone, Debug)]
struct Network {
    id: String,
    name: String,
    location: String,
    tags: Option<Map<String, Value>>,
    space: Vec<Range>,
    subnets: Vec<Subnet>,
    resource_guid: String,
    etag: String,
    admission: Admission,
}

/// One subnet. It has no `etag` of its own: a read returns its network's.
#[derive(Clone, Debug)]
pub(crate) struct Subnet {
    pub(crate) name: String,
    pub(crate) range: Range,
}

impl Subnet {
    /// Whether `name` names the subnet, as Resource Manager compares names: without regard to case.
    pub(crate) fn is_named(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
}

/// One long-running operation: the subscription, in lowercase, whose request started it.
#[derive(Clone, Debug)]
struct Started {
    subscription: String,
}

/// The network a request's path names, each part decoded.
struct Target {
    subscription: String,
    group: String,
    name: String,
    id: String,
}

impl Target {
    fn new(subscription: &str, group: &str, name: &str) -> Self {
        let (subscription, group, name) = (decode(subscription), decode(group), decode(name));
        let id = format!(
            "/subscriptions/{subscription}/resourceGroups/{group}/providers/{NETWORK_TYPE}/{name}"
        );
        Self {
            subscription,
            group,
            name,
            id,
        }
    }
}

/// An answer that a write publishes, or its refusal.
type Written<T> = Result<T, Response>;

/// What a write hands [`Resources::commit`]: its answer, the version it wrote, if any, and the
/// admission it stored the network under.
type Publish<T> = ((Written<T>, Option<Version>), Admission);

/// The networks of one instance.
pub(crate) struct Networks {
    store: Arc<Store<Network>>,
    operations: Store<Started>,
    resources: Resources,
    seed: u64,
    drawn: AtomicU64,
}

struct Held(Weak<Store<Network>>);

impl Holdings for Held {
    fn under(&self, scope: &str) -> Vec<Admission> {
        self.0.upgrade().map_or_else(Vec::new, |store| {
            store
                .snapshot()
                .iter()
                .filter(|(_, entry)| resources::is_under(&entry.value.id, scope))
                .map(|(_, entry)| entry.value.admission)
                .collect()
        })
    }
}

impl Networks {
    /// No networks, registered with the instance's resource index, so Resource Manager sees a
    /// network in a resource group it's asked to delete.
    pub(crate) fn new(resources: Resources) -> Self {
        let store = Arc::new(Store::new());
        resources.register("virtual-network", Arc::new(Held(Arc::downgrade(&store))));
        Self {
            store,
            operations: Store::new(),
            resources,
            seed: Randomness::new().seed(),
            drawn: AtomicU64::new(0),
        }
    }

    /// Answers a request that passed the checks the route's access declares: the caller's token,
    /// the subscription, and the resource group in the path.
    pub(crate) fn handle(&self, call: &Call<'_>) -> Response {
        let Some(operation) = Operation::of(call) else {
            return unsupported("the operation", "of an unknown route");
        };
        let query = form::fields(call.request.uri().query().unwrap_or_default());
        if let Some(field) = query
            .keys()
            .find(|field| !field.eq_ignore_ascii_case("api-version"))
        {
            return unsupported(
                "virtual network requests",
                &format!("with the query parameter {field}"),
            );
        }
        let body = call.request.body();
        match operation {
            Operation::PutNetwork {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
            } => self.put_network(call, &Target::new(subscription, group, name), body),
            Operation::GetNetwork {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
            } => {
                let target = Target::new(subscription, group, name);
                self.find(&target.id).map_or_else(
                    || network_not_found(&target),
                    |network| reply(StatusCode::OK, &network_json(&network)),
                )
            }
            Operation::UpdateTags {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
            } => self.update_tags(&Target::new(subscription, group, name), body),
            Operation::DeleteNetwork {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
            } => self.delete_network(&Target::new(subscription, group, name).id),
            Operation::ListNetworks {
                subscriptionId: subscription,
                resourceGroupName: group,
            } => self.list(&Target::new(subscription, group, "").id),
            Operation::ListAllNetworks {
                subscriptionId: subscription,
            } => self.list(&format!("/subscriptions/{}/", decode(subscription))),
            Operation::PutSubnet {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
                subnetName: subnet,
            } => self.put_subnet(
                call,
                &Target::new(subscription, group, name),
                &decode(subnet),
                body,
            ),
            Operation::GetSubnet {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
                subnetName: subnet,
            } => self.get_subnet(&Target::new(subscription, group, name), &decode(subnet)),
            Operation::DeleteSubnet {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
                subnetName: subnet,
            } => self.delete_subnet(&Target::new(subscription, group, name).id, &decode(subnet)),
            Operation::ListSubnets {
                subscriptionId: subscription,
                resourceGroupName: group,
                virtualNetworkName: name,
            } => self.list_subnets(&Target::new(subscription, group, name)),
            Operation::Status {
                subscriptionId: subscription,
                operationId: operation,
                ..
            } => self.operation(&decode(subscription), &decode(operation)),
        }
    }

    /// The next identifier from the instance's seed.
    fn guid(&self) -> String {
        Randomness::guid_at(self.seed, self.drawn.fetch_add(1, Ordering::Relaxed)).to_string()
    }

    /// A new `etag`, in the weak form the specification's examples give, such as
    /// `W/"00000000-0000-0000-0000-000000000000"` in `examples/VirtualNetworkGet.json`.
    fn etag(&self) -> String {
        format!("W/\"{}\"", self.guid())
    }

    /// The network at resource ID `id`, unless its write hasn't confirmed it or the resource group
    /// incarnation that admitted it is gone.
    fn find(&self, id: &str) -> Option<Network> {
        self.store
            .get(&key(id))
            .filter(|entry| {
                self.resources
                    .reachable(&entry.value.id, &entry.value.admission)
            })
            .map(|entry| Network::clone(&entry.value))
    }

    /// `VirtualNetworks_List` and `VirtualNetworks_ListAll`: every reachable network whose ID
    /// starts with `scope`, in one page with no `nextLink`, in the order of their IDs.
    fn list(&self, scope: &str) -> Response {
        let scope = scope.to_ascii_lowercase();
        let value: Vec<Value> = self
            .store
            .snapshot()
            .iter()
            .filter(|(key, entry)| {
                key.starts_with(&scope)
                    && self
                        .resources
                        .reachable(&entry.value.id, &entry.value.admission)
            })
            .map(|(_, entry)| network_json(&entry.value))
            .collect();
        reply(StatusCode::OK, &json!({ "value": value }))
    }

    /// The status link of a long-running operation that a request in `subscription` started.
    fn operation(&self, subscription: &str, operation: &str) -> Response {
        match self
            .operations
            .get(&operation.to_ascii_lowercase())
            .filter(|entry| entry.value.subscription.eq_ignore_ascii_case(subscription))
        {
            Some(_) => reply(StatusCode::OK, &json!({"status": "Succeeded"})),
            None => response::error(
                StatusCode::NOT_FOUND,
                "NotFound",
                &format!("The operation '{operation}' was not found."),
            ),
        }
    }

    /// The answer `body` to a create or update with `status`, with the `Azure-AsyncOperation`
    /// link of a new operation in `location`, which has already succeeded.
    fn accepted(
        &self,
        call: &Call<'_>,
        status: StatusCode,
        body: &Value,
        location: &str,
        subscription: &str,
    ) -> Response {
        let operation = self.guid().to_ascii_lowercase();
        let _ = self.operations.put(
            &operation,
            Started {
                subscription: subscription.to_ascii_lowercase(),
            },
            Precondition::Absent,
        );
        let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
        let link = format!(
            "{}/subscriptions/{subscription}/providers/Microsoft.Network/locations/{location}/operations/{operation}?api-version={API_VERSION}",
            origin.trim_end_matches('/')
        );
        let mut answer = reply(status, body);
        if let Ok(value) = HeaderValue::from_str(&link) {
            answer.headers_mut().insert("azure-asyncoperation", value);
        }
        answer
    }

    /// `VirtualNetworks_CreateOrUpdate`: creates the network, or replaces its tags and address
    /// space, and its subnets when the body has any. The write publishes through the instance's
    /// resource index, so the group that holds the network agrees with it.
    fn put_network(&self, call: &Call<'_>, target: &Target, body: &[u8]) -> Response {
        let input = match input::network(&target.name, body) {
            Ok(input) => input,
            Err(refused) => return refused,
        };
        let key = key(&target.id);
        let published = self.resources.commit(
            &target.id,
            |admission| loop {
                if let Some(written) = self.write_network(target, &input, admission) {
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
        );
        match published {
            Ok((Ok((status, network)), _)) => self.accepted(
                call,
                status,
                &network_json(&network),
                &network.location,
                &target.subscription,
            ),
            Ok((Err(refused), _)) | Err(refused) => refused,
        }
    }

    /// Writes the network over the entry it reads, and returns what [`Resources::commit`]
    /// publishes, or `None` when another write changed the entry first and the caller retries.
    fn write_network(
        &self,
        target: &Target,
        input: &NetworkInput,
        admission: Admission,
    ) -> Option<Publish<(StatusCode, Network)>> {
        let key = key(&target.id);
        let current = self.store.get(&key);
        let previous = current.as_ref().map(|entry| &entry.value.admission);
        if previous.is_some_and(|old| admission.predates(old)) {
            return Some(((Err(group_not_found(target)), None), admission));
        }
        // An entry of a group that was deleted since is gone, though it's still in the store.
        let existing = current
            .as_ref()
            .map(|entry| &*entry.value)
            .filter(|network| network.admission.incarnation == admission.incarnation);
        let network = match self.updated(target, input, existing) {
            Ok(network) => Network {
                admission: admission.replacing(previous),
                ..network
            },
            Err(refused) => return Some(((Err(refused), None), admission)),
        };
        let status = if existing.is_some() {
            StatusCode::OK
        } else {
            StatusCode::CREATED
        };
        let condition = current.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        let stored = network.admission;
        let version = self.store.put(&key, network.clone(), condition).ok()?;
        Some(((Ok((status, network)), Some(version)), stored))
    }

    /// The network that `input` makes of `existing`, or of nothing, or the refusal of a network
    /// that Azure refuses or that the service can't move.
    fn updated(
        &self,
        target: &Target,
        input: &NetworkInput,
        existing: Option<&Network>,
    ) -> Written<Network> {
        if let Some(existing) = existing.filter(|existing| existing.location != input.location) {
            return Err(unsupported(
                "VirtualNetworks_CreateOrUpdate",
                &format!(
                    "that moves virtual network '{}' from {} to {}",
                    target.name, existing.location, input.location
                ),
            ));
        }
        let network = Network {
            id: existing.map_or_else(|| target.id.clone(), |network| network.id.clone()),
            name: existing.map_or_else(|| target.name.clone(), |network| network.name.clone()),
            location: input.location.clone(),
            tags: input.tags.clone(),
            space: input.space.clone(),
            subnets: input.subnets.clone().unwrap_or_else(|| {
                existing.map_or_else(Vec::new, |network| network.subnets.clone())
            }),
            resource_guid: existing
                .map_or_else(|| self.guid(), |network| network.resource_guid.clone()),
            etag: self.etag(),
            admission: Admission::default(),
        };
        for (position, subnet) in network.subnets.iter().enumerate() {
            place(&network, subnet, &network.subnets[..position])?;
        }
        Ok(network)
    }

    /// Marks the network entry `key` confirmed if it is still the one written at `version`, and
    /// returns the version of the mark.
    fn seal(&self, key: &str, version: Version) -> Option<Version> {
        let current = self
            .store
            .get(key)
            .filter(|entry| entry.version == version)?;
        let mut sealed = Network::clone(&current.value);
        sealed.admission.confirmed = true;
        self.store
            .put(key, sealed, Precondition::Matches(version))
            .ok()
    }

    /// `VirtualNetworks_UpdateTags`: replaces the tags of the network `target` with the body's
    /// `tags`, and answers the network.
    fn update_tags(&self, target: &Target, body: &[u8]) -> Response {
        let tags = match input::updated_tags(body) {
            Ok(tags) => tags,
            Err(refused) => return refused,
        };
        loop {
            let Some(entry) = self.store.get(&key(&target.id)).filter(|entry| {
                self.resources
                    .reachable(&entry.value.id, &entry.value.admission)
            }) else {
                return network_not_found(target);
            };
            let mut network = Network::clone(&entry.value);
            network.tags = Some(tags.clone());
            network.etag = self.etag();
            if self
                .store
                .put(
                    &key(&target.id),
                    network.clone(),
                    Precondition::Matches(entry.version),
                )
                .is_ok()
            {
                return reply(StatusCode::OK, &network_json(&network));
            }
        }
    }

    /// `VirtualNetworks_Delete`: removes the network at resource ID `id` with its subnets.
    fn delete_network(&self, id: &str) -> Response {
        loop {
            let Some(entry) = self.store.get(&key(id)).filter(|entry| {
                self.resources
                    .reachable(&entry.value.id, &entry.value.admission)
            }) else {
                return empty(StatusCode::NO_CONTENT);
            };
            if matches!(
                self.store
                    .delete(&key(id), Precondition::Matches(entry.version)),
                Ok(true)
            ) {
                return empty(StatusCode::OK);
            }
        }
    }

    /// `Subnets_CreateOrUpdate`: adds subnet `subnet` to the network `target`, or
    /// replaces its address prefix. The network's entry is written through the instance's resource
    /// index, as an update of the network.
    fn put_subnet(&self, call: &Call<'_>, target: &Target, subnet: &str, body: &[u8]) -> Response {
        let subnet = match input::subnet(subnet, body) {
            Ok(subnet) => subnet,
            Err(refused) => return refused,
        };
        let key = key(&target.id);
        let published = self.resources.commit(
            &target.id,
            |admission| loop {
                if let Some(written) = self.write_subnet(target, &subnet, admission) {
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
        );
        match published {
            Ok((Ok((status, network, position)), _)) => self.accepted(
                call,
                status,
                &subnet_json(&network, &network.subnets[position]),
                &network.location,
                &target.subscription,
            ),
            Ok((Err(refused), _)) | Err(refused) => refused,
        }
    }

    /// Writes subnet `subnet` into the network entry it reads, and returns what
    /// [`Resources::commit`] publishes: the status, the network and the subnet's position in it.
    fn write_subnet(
        &self,
        target: &Target,
        subnet: &Subnet,
        admission: Admission,
    ) -> Option<Publish<(StatusCode, Network, usize)>> {
        let refused = |refused| Some(((Err(refused), None), admission));
        let Some(entry) = self.store.get(&key(&target.id)).filter(|entry| {
            self.resources
                .reachable(&entry.value.id, &entry.value.admission)
        }) else {
            return refused(network_not_found(target));
        };
        if admission.predates(&entry.value.admission) {
            return refused(group_not_found(target));
        }
        let mut network = Network::clone(&entry.value);
        let others: Vec<Subnet> = network
            .subnets
            .iter()
            .filter(|other| !other.is_named(&subnet.name))
            .cloned()
            .collect();
        if let Err(answer) = place(&network, subnet, &others) {
            return refused(answer);
        }
        let existing = network
            .subnets
            .iter()
            .position(|existing| existing.is_named(&subnet.name));
        let (status, position) = if let Some(position) = existing {
            network.subnets[position].range = subnet.range.clone();
            (StatusCode::OK, position)
        } else {
            network.subnets.push(subnet.clone());
            (StatusCode::CREATED, network.subnets.len() - 1)
        };
        network.etag = self.etag();
        network.admission = admission.replacing(Some(&entry.value.admission));
        let stored = network.admission;
        let version = self
            .store
            .put(
                &key(&target.id),
                network.clone(),
                Precondition::Matches(entry.version),
            )
            .ok()?;
        Some(((Ok((status, network, position)), Some(version)), stored))
    }

    /// `Subnets_List`: every subnet of the network, in the network's order, in one page
    /// with no `nextLink`.
    fn list_subnets(&self, target: &Target) -> Response {
        let Some(network) = self.find(&target.id) else {
            return network_not_found(target);
        };
        let value: Vec<Value> = network
            .subnets
            .iter()
            .map(|subnet| subnet_json(&network, subnet))
            .collect();
        reply(StatusCode::OK, &json!({ "value": value }))
    }

    /// `Subnets_Get`: subnet `subnet` of the network `target`. The answer to a missing one is the one
    /// Azure gives for another child of a network, a peering, in
    /// <https://github.com/Azure/azure-powershell/blob/3106774b82c859dc6445f7e1dc0f0f99ff6bd69f/src/Network/Network.Test/SessionRecords/Commands.Network.Test.ScenarioTests.VirtualNetworkTests/TestVirtualNetworkPeeringCRUD.json>.
    fn get_subnet(&self, target: &Target, subnet: &str) -> Response {
        let Some(network) = self.find(&target.id) else {
            return network_not_found(target);
        };
        match network
            .subnets
            .iter()
            .find(|existing| existing.is_named(subnet))
        {
            Some(found) => reply(StatusCode::OK, &subnet_json(&network, found)),
            None => response::error(
                StatusCode::NOT_FOUND,
                "NotFound",
                &format!("Resource {}/subnets/{subnet} not found.", network.id),
            ),
        }
    }

    /// `Subnets_Delete`: removes subnet `subnet` from the network at resource ID `id`.
    fn delete_subnet(&self, id: &str, subnet: &str) -> Response {
        loop {
            let Some(entry) = self.store.get(&key(id)).filter(|entry| {
                self.resources
                    .reachable(&entry.value.id, &entry.value.admission)
            }) else {
                return empty(StatusCode::NO_CONTENT);
            };
            let mut network = Network::clone(&entry.value);
            let before = network.subnets.len();
            network
                .subnets
                .retain(|existing| !existing.is_named(subnet));
            if network.subnets.len() == before {
                return empty(StatusCode::NO_CONTENT);
            }
            network.etag = self.etag();
            if self
                .store
                .put(&key(id), network, Precondition::Matches(entry.version))
                .is_ok()
            {
                return empty(StatusCode::OK);
            }
        }
    }
}

/// The store key of the resource ID `id`: Resource Manager compares names without regard to case.
fn key(id: &str) -> String {
    id.to_ascii_lowercase()
}

fn network_json(network: &Network) -> Value {
    let subnets: Vec<Value> = network
        .subnets
        .iter()
        .map(|subnet| subnet_json(network, subnet))
        .collect();
    let space: Vec<&str> = network.space.iter().map(|range| &*range.text).collect();
    let mut resource = json!({
        "name": network.name,
        "id": network.id,
        "etag": network.etag,
        "type": NETWORK_TYPE,
        "location": network.location,
        "properties": {
            "provisioningState": "Succeeded",
            "resourceGuid": network.resource_guid,
            "addressSpace": {"addressPrefixes": space},
            "subnets": subnets,
            "virtualNetworkPeerings": [],
            "enableDdosProtection": false,
        },
    });
    if let Some(tags) = &network.tags {
        resource["tags"] = Value::Object(tags.clone());
    }
    resource
}

fn subnet_json(network: &Network, subnet: &Subnet) -> Value {
    json!({
        "name": subnet.name,
        "id": format!("{}/subnets/{}", network.id, subnet.name),
        "etag": network.etag,
        "type": SUBNET_TYPE,
        "properties": {
            "provisioningState": "Succeeded",
            "addressPrefix": subnet.range.text,
            "delegations": [],
            "privateEndpointNetworkPolicies": "Disabled",
            "privateLinkServiceNetworkPolicies": "Enabled",
        },
    })
}

/// Refuses `subnet` of `network` when its range is outside the address space or overlaps the range
/// of one of `others`, with Azure's recorded answers:
/// [outside](https://github.com/Azure/azclips/blob/6a9400d7a08c1770916c2f7f9421efc6144981ce/tests/Scenario.Tests/Compute/Records/VMNetworkScenarioTests/SubnetOutsideAddressPrefixes_IsRejectedByArm.json)
/// and
/// [overlapping](https://github.com/Azure/azure-powershell/blob/3106774b82c859dc6445f7e1dc0f0f99ff6bd69f/src/Network/Network.Test/SessionRecords/Commands.Network.Test.ScenarioTests.NetworkCloudExceptionTests/TestIntersectAddressSpace.json).
fn place(network: &Network, subnet: &Subnet, others: &[Subnet]) -> Result<(), Response> {
    let prefix = subnet.range.prefix;
    let (code, reason) = if !network
        .space
        .iter()
        .any(|range| range.prefix.contains(prefix))
    {
        (
            "NetcfgSubnetRangeOutsideVnet",
            "is outside the IP address range of",
        )
    } else if others
        .iter()
        .any(|other| other.range.prefix.overlaps(prefix))
    {
        (
            "NetcfgSubnetRangesOverlap",
            "overlaps with that of an existing subnet in",
        )
    } else {
        return Ok(());
    };
    let message = format!(
        "Subnet '{}' is not valid because its IP address range {reason} virtual network '{}'.",
        subnet.name, network.name
    );
    Err(reply(
        StatusCode::BAD_REQUEST,
        &json!({"error": {"code": code, "message": message, "details": []}}),
    ))
}

/// Azure's recorded answer about a missing network, in `TestIntersectAddressSpace.json`.
fn network_not_found(target: &Target) -> Response {
    response::error(
        StatusCode::NOT_FOUND,
        "ResourceNotFound",
        &format!(
            "The Resource '{NETWORK_TYPE}/{}' under resource group '{}' was not found. For more details please go to https://aka.ms/ARMResourceNotFoundFix",
            target.name, target.group
        ),
    )
}

/// The refusal of a write that a newer incarnation of its resource group has overtaken. The group
/// refuses such a write itself when [`Resources::commit`] asks it to confirm, so a caller sees the
/// group's answer.
fn group_not_found(target: &Target) -> Response {
    response::error(
        StatusCode::NOT_FOUND,
        "ResourceGroupNotFound",
        &format!("Resource group '{}' could not be found.", target.group),
    )
}

/// A JSON answer with Resource Manager's content type.
fn reply(status: StatusCode, body: &Value) -> Response {
    let mut answer = response::json(status, body);
    answer.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    answer
}

fn empty(status: StatusCode) -> Response {
    let mut answer = Response::new(Bytes::new());
    *answer.status_mut() = status;
    answer
}

#[cfg(test)]
mod tests {
    use super::{Admission, Network, Networks, Resources, StatusCode, Target, input};

    const WITH_SUBNET: &str = r#"{"location": "westus", "properties": {
        "addressSpace": {"addressPrefixes": ["10.0.0.0/16"]},
        "subnets": [{"name": "old", "properties": {"addressPrefix": "10.0.0.0/24"}}]}}"#;
    const WITHOUT_SUBNETS: &str = r#"{"location": "eastus", "properties": {
        "addressSpace": {"addressPrefixes": ["10.1.0.0/16"]}}}"#;

    /// Writes `body` as a request that the resource group's incarnation `incarnation` admitted.
    fn write(
        networks: &Networks,
        body: &str,
        incarnation: u64,
    ) -> Result<(StatusCode, Network), StatusCode> {
        let input = input::network("vnet-1", body.as_bytes()).expect("a create body");
        let admission = Admission {
            incarnation: Some(incarnation),
            ..Admission::default()
        };
        let ((answer, _), _) = networks
            .write_network(&Target::new("s", "g", "n"), &input, admission)
            .expect("no other writer");
        answer.map_err(|refused| refused.status())
    }

    #[test]
    fn a_network_of_a_deleted_group_gives_nothing_to_the_network_that_replaces_it() {
        let networks = Networks::new(Resources::default());
        let (status, old) = write(&networks, WITH_SUBNET, 1).expect("a network");
        assert_eq!(status, StatusCode::CREATED);
        let (status, new) = write(&networks, WITHOUT_SUBNETS, 2).expect("a network");
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(new.location, "eastus");
        assert_eq!(new.subnets.len(), 0);
        assert_ne!(new.resource_guid, old.resource_guid);
    }

    #[test]
    fn a_write_of_a_deleted_group_leaves_the_network_of_the_next_group_alone() {
        let networks = Networks::new(Resources::default());
        write(&networks, WITHOUT_SUBNETS, 2).expect("a network");
        let refused = write(&networks, WITH_SUBNET, 1).expect_err("a refusal");
        assert_eq!(refused, StatusCode::NOT_FOUND);
        let (status, kept) = write(&networks, WITHOUT_SUBNETS, 2).expect("a network");
        assert_eq!((status, &*kept.location), (StatusCode::OK, "eastus"));
    }
}
