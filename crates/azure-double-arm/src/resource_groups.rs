//! Resource groups in a subscription: `ResourceGroups_CreateOrUpdate`, `ResourceGroups_Get`,
//! `ResourceGroups_CheckExistence`, `ResourceGroups_List` and `ResourceGroups_Delete` from
//! `Microsoft.Resources` at the api-versions that [`versions`] gives each one, whose specifications,
//! [2025-04-01](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2025-04-01/resources.json),
//! [2024-11-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2024-11-01/resources.json)
//! and
//! [2022-09-01](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2022-09-01/resources.json),
//! define the same requests, statuses and groups for these operations.
//!
//! Each request first passes [`admit`]: the api-version, the gateway's token check, the
//! instance's authorization point, and the subscription checks, in that order. A group lives
//! only in a subscription that the tenant of the principal the authorization point names holds.
//! The answers follow the
//! [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml)
//! of `az group create` and `az group show`: a new group is `201`, a repeated create is `200`,
//! and a read is `200` with the group. A read of a missing group is the gateway's
//! `404 ResourceGroupNotFound`, as in
//! [another Azure CLI recording](https://github.com/Azure/azure-cli/blob/9e47218a137ba85eea7f952cd5bd5daa05e61761/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_no_wait.yaml#L100-L149),
//! and the existence check of `az group exists` and `az group wait` in the same recording is
//! `204` for a group and `404` for a missing one, each without a body.
//!
//! A delete is `202` with a `Location` to poll, which answers `202` until the delete finishes and
//! then `200`, all without a body, as in the
//! [Azure CLI recording of `az group delete`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L1-L143).
//! The service clock alone decides when a delete finishes, [`DELETE_DELAY`] after it starts, and
//! once service time has reached that instant the delete stays finished, even if the clock is
//! later moved back before it, as
//! [ambient conditions](https://github.com/Azure/double/blob/main/docs/design/ambient-conditions.md#scheduled-evaluations)
//! requires. Until
//! then a read shows the group with `provisioningState` `Deleting`, as in the
//! [`az group delete --no-wait` recording](https://github.com/Azure/azure-cli/blob/9e47218a137ba85eea7f952cd5bd5daa05e61761/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_no_wait.yaml#L1-L99),
//! and a write to the group is `409 ResourceGroupBeingDeleted`, as in an
//! [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/878287f54c1316fd3640e69915c7bc7ccfd5b728/src/RedisCache/RedisCache.Test/SessionRecords/Microsoft.Azure.Commands.RedisCache.Test.ScenarioTests.RedisCacheTests/TestCreateMicrosoftEntraAuthCache.json#L65-L130).
//! So is a `PUT` of a resource in the group, for any provider, as for the Redis cache `PUT` in
//! [the same recording](https://github.com/Azure/azure-powershell/blob/878287f54c1316fd3640e69915c7bc7ccfd5b728/src/RedisCache/RedisCache.Test/SessionRecords/Microsoft.Azure.Commands.RedisCache.Test.ScenarioTests.RedisCacheTests/TestCreateMicrosoftEntraAuthCache.json#L253-L316):
//! the groups register as [`Scopes`] with the instance's [`Resources`], which every provider's
//! gate asks after its authorizer allows a Resource Manager `PUT`.
//!
//! The specification's delete removes the group's resources, which this provider can't ask
//! another to do, so a group that holds a resource any provider reports isn't deleted: the delete
//! is Azure Double's `501` when it starts, and its poll is the same `501` when a resource that a
//! write confirmed while it ran, by the rule below, is still there at its end.
//!
//! A delete finishes at its end on the service clock and waits for no other request. The group's
//! record is the one source of truth: the first request that reads the group at or after the end,
//! whether a poll, a read, or a write's check, settles the delete with one rule and one
//! compare-and-swap on the record, and the operation copies the outcome from it. The rule: the
//! delete keeps the group when a provider holds a resource of the group's incarnation under it
//! that a write confirmed, when the group heard so before the end, from that write or from a later
//! write that kept its admission, and deletes it otherwise. So the outcome is the same whichever
//! request sees the end first, and a write that confirms after the end never keeps the group.
//!
//! A provider publishes a resource in a group through [`Resources::commit`]. Before the publish,
//! a group whose delete has started refuses the write as the gate does, and a group a delete
//! deleted refuses it with the gateway's `404 ResourceGroupNotFound` that a Key Vault `PUT` into
//! a missing group gets in an
//! [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/7681758b0a36f14c54aea2d38cab813304b04923/src/KeyVault/KeyVault.Test/SessionRecords/Microsoft.Azure.Commands.KeyVault.Test.ScenarioTests.KeyVaultManagementTests/TestCreateNewVault.json#L2170-L2240);
//! a group that admits it names its incarnation, which the resource keeps. Each create of a
//! group that doesn't exist takes a new incarnation, never reused. After the publish the write
//! asks the group again, which notes the write on the group's record, marks the resource
//! confirmed, and asks once more, which removes the note. When the incarnation that admitted it
//! is gone by either question, the write is refused with the same `404` and the provider takes
//! back exactly what it wrote. [`Resources::reachable`] shows a resource only when its write
//! confirmed it, the group no longer notes the write, and its incarnation lives, so a resource a
//! write admitted under a group that has since been deleted is never readable, even if a group
//! with the same name exists now.
//!
//! A request that no published Azure response covers gets Azure Double's own `501
//! NotImplemented`, naming the operation and the case, instead of an imitation of an Azure error.

use azure_double_ambient::{Progress, Randomness, ServiceClock};
use azure_double_bearer::{self as bearer, Checked};
use azure_double_directory::{Collection, Directory};
use azure_double_provider::http::{self, StatusCode};
use azure_double_provider::resources::{Admission, Resources, Scopes, decode, group_of};
use azure_double_provider::{
    Bytes, Call, Host, Principal, Refusal, Response, Stage, Verdict, routes,
};
use azure_double_state::{Precondition, Store, Versioned};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

use crate::admission::{Asked, Checks};
use crate::{
    api_versions, challenge, field_name, fields, gateway, holder, json_response, wrong_tenant,
};

/// The api-versions the resource groups are served at, newest first: the ones these releases
/// send unless their caller sets another. azure-mgmt-resource 24.0.0 and 26.0.0 send 2025-04-01,
/// Azure CLI 2.94.1 sends 2024-11-01 (`MGMT_RESOURCE_RESOURCES` in its `profiles/_shared.py`), and
/// Azure.ResourceManager 1.14.0 and azure-mgmt-resource 23.1.1 send 2022-09-01. Each gets the same
/// answers: the
/// [Azure CLI 2.70.0 recording](https://github.com/Azure/azure-cli/blob/610453d14e73a7d6b2da5fefc5c3f1e5538e5853/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml)
/// at 2022-09-01 has the statuses and groups of the one at 2024-11-01, and the 2025-04-01
/// specification defines the same ones. A delete is served only at [`DELETE_VERSIONS`]. Another
/// version gets Azure Double's `501`, because Azure's refusal lists every version it supports and
/// no released-client run shows another version's behavior here.
const VERSIONS: [&str; 3] = ["2025-04-01", "2024-11-01", "2022-09-01"];

/// The api-versions of a delete and its poll: the ones at which a recording shows the `Location`
/// link of the delete. The 2025-04-01 specification declares a `Location` and doesn't say which
/// api-version the link carries. No published response shows that, so a delete at 2025-04-01 is
/// Azure Double's `501`, and so is a poll.
const DELETE_VERSIONS: [&str; 2] = ["2024-11-01", "2022-09-01"];

/// The locations a new group may name: the ones a published Azure response shows a group in.
/// `westus` is the location of the group in the Azure CLI recording, and `westindia` is the
/// location of the existing group in the Azure response quoted on
/// [Microsoft Q&A 1326643](https://learn.microsoft.com/en-us/answers/questions/1326643/f5-vm-launch-using-ansible-rm-deployment-error).
const LOCATIONS: [&str; 2] = ["westus", "westindia"];

const GROUP: &str = "/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}";
const GROUPS: &str = "/subscriptions/{subscriptionId}/resourcegroups";
const OPERATION: &str = "/subscriptions/{subscriptionId}/operationresults/{operationId}";

/// How long a delete runs on the instance's service clock before the group is gone. In the
/// [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L1-L143)
/// the delete still ran one second after it started and had finished sixteen seconds after.
/// Ten seconds is Azure Double's own value inside that window; a test that stops the service
/// clock decides when each delete finishes by setting the clock.
const DELETE_DELAY: Duration = Duration::from_secs(10);

routes! {
    /// A request that this module answers. The Resource Manager host matches literal segments in any
    /// case, so `resourcegroups` also matches `resourceGroups`. See
    /// [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes) for why. The
    /// routes name no operation: the `ResourceGroups` operations are in the `resources`
    /// specification, and the spec pin of Resource Manager holds the `subscriptions` specification.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum GroupRoute<'a> on ResourceManager {
        #[route(PUT, GROUP)]
        Create { subscriptionId, resourceGroupName } = "group-create",
        #[route(GET, GROUP)]
        Get { subscriptionId, resourceGroupName } = "group-get",
        #[route(HEAD, GROUP)]
        Check { subscriptionId, resourceGroupName } = "group-check",
        #[route(GET, GROUPS)]
        List { subscriptionId } = "group-list",
        #[route(DELETE, GROUP)]
        Delete { subscriptionId, resourceGroupName } = "group-delete",
        #[route(GET, OPERATION)]
        Poll { subscriptionId, operationId } = "group-operation",
    }
}

/// The Azure role-based access control action for `route`, as
/// [Azure permissions for management and governance](https://learn.microsoft.com/en-us/azure/role-based-access-control/permissions/management-and-governance)
/// lists it. Each operation passes its action to the authorization point.
fn action(route: GroupRoute<'_>) -> &'static str {
    match route {
        GroupRoute::Create { .. } => "Microsoft.Resources/subscriptions/resourceGroups/write",
        GroupRoute::Get { .. } | GroupRoute::Check { .. } | GroupRoute::List { .. } => {
            "Microsoft.Resources/subscriptions/resourceGroups/read"
        }
        GroupRoute::Delete { .. } => "Microsoft.Resources/subscriptions/resourceGroups/delete",
        GroupRoute::Poll { .. } => "Microsoft.Resources/subscriptions/operationresults/read",
    }
}

/// The scope at which `route` asks the authorization point. A list reads the subscription's
/// groups and a poll its operations, so each asks at the subscription's scope.
fn scope(route: GroupRoute<'_>) -> String {
    match route {
        GroupRoute::List { subscriptionId } | GroupRoute::Poll { subscriptionId, .. } => {
            format!("/subscriptions/{subscriptionId}")
        }
        GroupRoute::Create {
            subscriptionId,
            resourceGroupName,
        }
        | GroupRoute::Get {
            subscriptionId,
            resourceGroupName,
        }
        | GroupRoute::Check {
            subscriptionId,
            resourceGroupName,
        }
        | GroupRoute::Delete {
            subscriptionId,
            resourceGroupName,
        } => {
            let name = decode(resourceGroupName);
            format!("/subscriptions/{subscriptionId}/resourceGroups/{name}")
        }
    }
}

/// The api-versions at which `route` is served.
fn versions(route: GroupRoute<'_>) -> &'static [&'static str] {
    match route {
        GroupRoute::Delete { .. } | GroupRoute::Poll { .. } => &DELETE_VERSIONS,
        GroupRoute::Create { .. }
        | GroupRoute::Get { .. }
        | GroupRoute::Check { .. }
        | GroupRoute::List { .. } => &VERSIONS,
    }
}

/// Whether `route` changes a group, which a subscription's state may forbid.
fn writes(route: GroupRoute<'_>) -> bool {
    match route {
        GroupRoute::Create { .. } | GroupRoute::Delete { .. } => true,
        GroupRoute::Get { .. }
        | GroupRoute::Check { .. }
        | GroupRoute::List { .. }
        | GroupRoute::Poll { .. } => false,
    }
}

/// The resource groups of every subscription, each stored under its subscription and its name
/// in lowercase, because Resource Manager compares names without regard to case, and the delete
/// operations. Both live as long as the instance: nothing persists them, and a restart starts
/// with no groups and no operations. A group whose delete has finished stays in the store, gone
/// to every request, until a create of the same name replaces it.
#[derive(Debug)]
pub(crate) struct Groups {
    store: Arc<Store<Group>>,
    /// Each delete operation, under its subscription and operation ID.
    operations: Arc<Store<Operation>>,
    /// The seed of the operation IDs, which [`Randomness::guid_at`] generates.
    seed: u64,
    /// The position of the next operation ID in the seed's sequence.
    started: AtomicU64,
    /// The next incarnation of a group: each create of a group that doesn't exist, or is gone,
    /// takes one, so a group deleted and created again with the same name is another incarnation.
    incarnations: AtomicU64,
}

impl Default for Groups {
    fn default() -> Self {
        Self::with_seed(Randomness::new().seed())
    }
}

/// A stored group and where its delete stands. This record is the one source of truth for the
/// delete: one compare-and-swap moves it from [`Deletion::Pending`] to its end, and the
/// operation's outcome is copied from it afterwards.
#[derive(Clone, Debug)]
struct Group {
    /// The group as the provider answers it.
    document: Map<String, Value>,
    deletion: Deletion,
    /// Which incarnation of the group this is. A write ties the resource it publishes to the
    /// incarnation that admitted it, and the resource is readable only while that incarnation
    /// lives.
    incarnation: u64,
    /// How the last delete finished, with the key of its operation record, until a later write
    /// to the group replaces the record. Every request that reads the group copies it into the
    /// operation first, so the operation never lacks an outcome the group has.
    finished: Option<(String, Outcome)>,
    /// The writes, by [`Admission::write`], that have published a resource in the group and not
    /// yet told it that they confirmed it. A delete that ends while a write is here doesn't
    /// count its resource, even if the write has marked it confirmed, and nobody reads the
    /// resource until the write is gone from here. A later write that keeps the resource's
    /// confirmed admission tells the group for it, and removes it from here.
    writing: BTreeSet<u64>,
}

/// Where a group's delete stands.
#[derive(Clone, Debug)]
enum Deletion {
    /// No delete is in progress: none started, or the last one finished without deleting the
    /// group because it held a resource.
    None,
    /// A delete started, and finishes when service time reaches `due`. `operation` is the key of
    /// its operation record.
    Pending { due: Due, operation: String },
    /// A delete finished and deleted the group, which is gone.
    Done,
}

/// How a delete finished, recorded once in its operation when service time first reaches its
/// end, so moving the clock back or a later change to the group's resources doesn't change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// The group held no resource, and is gone.
    Deleted,
    /// The group held a resource of some provider, and stays as it was before the delete.
    Kept,
}

/// When a delete finishes: the instant on the service clock, and the clock's version when the
/// delete started. The delete has finished once service time has reached the instant at any point
/// since that version, so moving the clock back afterwards doesn't undo it.
#[derive(Clone, Copy, Debug)]
struct Due {
    instant: SystemTime,
    since: u64,
}

impl Due {
    /// The instant [`DELETE_DELAY`] after `at`, counted from `at`'s version.
    fn after_delay(at: &Progress) -> Self {
        Self {
            instant: at.now() + DELETE_DELAY,
            since: at.version(),
        }
    }

    /// Whether service time has reached the instant since the delete started, as `at` reads it.
    fn reached(self, at: &Progress) -> bool {
        at.reached(self.instant, self.since)
    }
}

impl Group {
    /// Whether a delete deleted the group, so that it is gone. [`Ledger::settled`] records a
    /// delete that service time has finished before a request reads this.
    fn gone(&self) -> bool {
        matches!(self.deletion, Deletion::Done)
    }

    /// Whether the group's delete has started and not finished.
    fn being_deleted(&self) -> bool {
        matches!(self.deletion, Deletion::Pending { .. })
    }

    /// Whether a write under `admission` belongs to this group, which isn't gone: the write was
    /// admitted under this incarnation, or under no incarnation.
    fn admits(&self, admission: &Admission) -> bool {
        !self.gone()
            && admission
                .incarnation
                .is_none_or(|incarnation| incarnation == self.incarnation)
    }

    /// Whether the resource published under `admission` counts as held: it belongs to this group,
    /// a write confirmed it, and the group isn't still waiting to hear so, from that write or
    /// from a later write that kept its admission.
    fn counts(&self, admission: &Admission) -> bool {
        self.admits(admission) && admission.confirmed && !self.writing.contains(&admission.write)
    }
}

/// One delete operation: its `Location` link, when the delete finishes, the key of its group,
/// and how it finished, once its group records that.
#[derive(Clone, Debug)]
struct Operation {
    location: http::HeaderValue,
    due: Due,
    group: String,
    outcome: Option<Outcome>,
}

/// The case named in Azure Double's `501` for a delete of a group that holds a resource.
const HOLDS: &str = "for a group that holds resources; Azure Double doesn't yet delete a \
                     group's resources, so delete them first";

/// The group and operation stores, read together to record how each delete finished.
struct Ledger<'a> {
    store: &'a Store<Group>,
    operations: &'a Store<Operation>,
}

impl Ledger<'_> {
    /// The group stored under `key`, after settling its delete if service time has reached the
    /// delete's end, as `at` reads it. Every request that reads a group applies this one rule,
    /// a poll of the delete or a write's check alike, so whichever sees the end first decides
    /// the same way: the delete keeps the group when a provider holds a resource under it that
    /// [`Group::counts`], and deletes it otherwise. A resource counts only once the group heard
    /// that a write confirmed it, from that write or from a later write that kept its admission,
    /// and a write can tell the group that only before the end, so a confirmation that comes
    /// after the end never keeps the group. One compare-and-swap on the group's record records
    /// the end, and the operation's outcome is copied from it.
    fn settled(&self, key: &str, at: &Progress, resources: &Resources) -> Option<Versioned<Group>> {
        loop {
            let current = self.store.get(key)?;
            self.record(&current.value);
            let Deletion::Pending { due, operation } = &current.value.deletion else {
                return Some(current);
            };
            if !due.reached(at) {
                return Some(current);
            }
            let outcome = if held(&current.value, resources, true) {
                Outcome::Kept
            } else {
                Outcome::Deleted
            };
            let next = Group {
                document: Map::clone(&current.value.document),
                deletion: match outcome {
                    Outcome::Deleted => Deletion::Done,
                    Outcome::Kept => Deletion::None,
                },
                incarnation: current.value.incarnation,
                finished: Some((operation.clone(), outcome)),
                writing: current.value.writing.clone(),
            };
            // The write names the version it read, so a concurrent request that recorded the
            // end first makes it fail, and the next pass reads and copies that record.
            let _ = self
                .store
                .put(key, next, Precondition::Matches(current.version));
        }
    }

    /// Copies the outcome `group` records for its last delete into that delete's operation, if
    /// the operation has none.
    fn record(&self, group: &Group) {
        let Some((key, outcome)) = &group.finished else {
            return;
        };
        while let Some(current) = self.operations.get(key) {
            if current.value.outcome.is_some() {
                return;
            }
            let mut next = Operation::clone(&current.value);
            next.outcome = Some(*outcome);
            if self
                .operations
                .put(key, next, Precondition::Matches(current.version))
                .is_ok()
            {
                return;
            }
        }
    }
}

/// Whether a provider holds a resource under `group` that belongs to it: one a write admitted
/// under this incarnation, or under no incarnation. With `confirmed`, only a resource that
/// [`Group::counts`] counts, as at a delete's end; without, a resource that a write has published
/// and not confirmed counts too, as when a delete starts.
fn held(group: &Group, resources: &Resources, confirmed: bool) -> bool {
    let scope = group
        .document
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    resources.under(scope).iter().any(|admission| {
        if confirmed {
            group.counts(admission)
        } else {
            group.admits(admission)
        }
    })
}

/// The groups' answer about a write to a resource in a group: to the gate, before the write
/// publishes and after it, and about reading the resource. A group whose delete is in progress
/// refuses a write before it publishes, and an incarnation that is gone refuses it before or
/// after. It holds the stores weakly, so the index it registers with doesn't keep them alive.
struct Deleting {
    store: Weak<Store<Group>>,
    operations: Weak<Store<Operation>>,
    clock: ServiceClock,
}

impl Scopes for Deleting {
    /// A `PUT` to a resource under a group whose delete is in progress is `409
    /// ResourceGroupBeingDeleted`, with the status, code, message and `x-ms-failure-cause` header
    /// of the Azure PowerShell recording of a Redis cache `PUT` into such a group that the module
    /// cites. A path that isn't a resource under a resource group, or a group without a delete in
    /// progress, refuses nothing here.
    fn refuse_write(&self, path: &str, resources: &Resources) -> Option<Response> {
        let (subscription, name) = group_of(path)?;
        let stored = self.settled(&subscription, &name, resources)?;
        stored.value.being_deleted().then(|| being_deleted(&name))
    }

    /// Asks the group of the resource at `path` before a write publishes it:
    ///
    /// - A group whose delete is in progress refuses the write with the gate's `409
    ///   ResourceGroupBeingDeleted`, so a write the gate admitted before the delete started
    ///   doesn't publish into it.
    /// - A group a delete deleted refuses it with the gateway's `404 ResourceGroupNotFound`, with
    ///   the status, code, message and `x-ms-failure-cause` header of a vault `PUT` into a missing
    ///   group in an
    ///   [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/7681758b0a36f14c54aea2d38cab813304b04923/src/KeyVault/KeyVault.Test/SessionRecords/Microsoft.Azure.Commands.KeyVault.Test.ScenarioTests.KeyVaultManagementTests/TestCreateNewVault.json#L2170-L2240).
    ///
    /// A path that isn't a resource under a resource group, or a group Resource Manager never
    /// created, refuses nothing.
    ///
    /// A group that admits the write returns its incarnation, which the write's resource keeps.
    fn enter(&self, path: &str, resources: &Resources) -> Result<Option<u64>, Response> {
        let Some((subscription, name)) = group_of(path) else {
            return Ok(None);
        };
        match self.settled(&subscription, &name, resources) {
            Some(stored) if stored.value.gone() => Err(not_found(&name)),
            Some(stored) if stored.value.being_deleted() => Err(being_deleted(&name)),
            Some(stored) => Ok(Some(stored.value.incarnation)),
            None => Ok(None),
        }
    }

    /// Asks the group of the resource at `path` after a write published it under `admission`,
    /// and again after the write confirmed it. The read settles the group's delete first, with
    /// the rule every request applies, if service time has reached its end. The write is refused
    /// with the same `404` as [`Deleting::enter`], and takes the resource back, when the
    /// incarnation that admitted it is gone: its delete finished, or the group was created again
    /// since. An admission under no incarnation is refused only when the group is gone.
    ///
    /// Otherwise the group keeps the write and records what the write told it, with a
    /// compare-and-swap on the group's record: the first question notes the write in
    /// [`Group::writing`], and the second removes it, so the resource counts from then on. A
    /// delete whose end comes between the two questions finds the write still noted and deletes
    /// the group without its resource, as a poll at that moment would, even if the write marked
    /// the resource confirmed before the end. The second question then refuses the write.
    ///
    /// A write that keeps the confirmed admission of the resource it updates asks with it
    /// confirmed both times, so its first question removes the number of the write that
    /// confirmed the resource, if the group still notes it: the resource counts from then on,
    /// even while that write waits to tell the group.
    fn confirm(
        &self,
        path: &str,
        admission: &Admission,
        resources: &Resources,
    ) -> Result<(), Response> {
        let Some((subscription, name)) = group_of(path) else {
            return Ok(());
        };
        let key = key(&subscription, &name);
        loop {
            let Some(stored) = self.settled(&subscription, &name, resources) else {
                return if admission.incarnation.is_none() {
                    Ok(())
                } else {
                    Err(not_found(&name))
                };
            };
            if !stored.value.admits(admission) {
                return Err(not_found(&name));
            }
            let mut next = Group::clone(&stored.value);
            let changed = if admission.confirmed {
                next.writing.remove(&admission.write)
            } else {
                next.writing.insert(admission.write)
            };
            // The write names the version it read, so a request that settled the delete or
            // changed the group meanwhile makes it fail, and the next pass reads the result.
            if !changed
                || self.store.upgrade().is_some_and(|store| {
                    store
                        .put(&key, next, Precondition::Matches(stored.version))
                        .is_ok()
                })
            {
                return Ok(());
            }
        }
    }

    /// Whether the resource with ID `id`, published under `admission`, may be read: a write
    /// confirmed it and the group heard so, and the incarnation of its group that admitted it
    /// lives, after settling the group's delete if service time has reached its end. So a
    /// resource is readable exactly when a delete that ended now would count it. A resource
    /// outside a group Resource Manager keeps only needs its write to have confirmed it.
    fn reachable(&self, id: &str, admission: &Admission, resources: &Resources) -> bool {
        admission.confirmed
            && group_of(id).is_none_or(|(subscription, name)| {
                self.settled(&subscription, &name, resources)
                    .map_or(admission.incarnation.is_none(), |stored| {
                        stored.value.counts(admission)
                    })
            })
    }

    /// Whether the group of the resource with ID `id` still is the one that admitted it under
    /// `admission`, after settling the group's delete as [`Deleting::reachable`] does. A resource
    /// outside a group Resource Manager keeps is always admitted.
    fn admits(&self, id: &str, admission: &Admission, resources: &Resources) -> bool {
        group_of(id).is_none_or(|(subscription, name)| {
            self.settled(&subscription, &name, resources)
                .map_or(admission.incarnation.is_none(), |stored| {
                    stored.value.admits(admission)
                })
        })
    }
}

impl Deleting {
    /// The group `name` in `subscription`, after recording how its delete finished if service
    /// time has reached its end.
    fn settled(
        &self,
        subscription: &str,
        name: &str,
        resources: &Resources,
    ) -> Option<Versioned<Group>> {
        let (store, operations) = (self.store.upgrade()?, self.operations.upgrade()?);
        let ledger = Ledger {
            store: &store,
            operations: &operations,
        };
        ledger.settled(&key(subscription, name), &self.clock.progress(), resources)
    }
}

impl Groups {
    /// Groups whose delete operation IDs are the sequence `seed` names.
    fn with_seed(seed: u64) -> Self {
        Self {
            store: Arc::default(),
            operations: Arc::default(),
            seed,
            started: AtomicU64::new(0),
            incarnations: AtomicU64::new(1),
        }
    }

    /// Groups whose group store calls `yield_point` wherever two writes can interleave, for the
    /// concurrency tests.
    #[cfg(test)]
    fn with_yield_point(yield_point: fn()) -> Self {
        Self {
            store: Arc::new(Store::with_yield_point(yield_point)),
            ..Self::with_seed(7)
        }
    }

    /// The groups' answer to the gate about writes to resources in them, reading service time
    /// from `clock`.
    pub(crate) fn scopes(&self, clock: ServiceClock) -> Arc<dyn Scopes> {
        Arc::new(Deleting {
            store: Arc::downgrade(&self.store),
            operations: Arc::downgrade(&self.operations),
            clock,
        })
    }

    /// Whether the group `name` exists in `subscription`, compared without regard to case, as a
    /// read of the group at `at` finds it: a group a delete deleted is gone, and a group whose
    /// delete is in progress still exists.
    pub(crate) fn exists(
        &self,
        subscription: &str,
        name: &str,
        at: &Progress,
        resources: &Resources,
    ) -> bool {
        self.ledger()
            .settled(&key(subscription, name), at, resources)
            .is_some_and(|stored| !stored.value.gone())
    }

    fn ledger(&self) -> Ledger<'_> {
        Ledger {
            store: &self.store,
            operations: &self.operations,
        }
    }

    pub(crate) fn handle(
        &self,
        call: &Call<'_>,
        directory: &Directory,
        clock: &ServiceClock,
        resources: &Resources,
    ) -> Response {
        let Some(route) = GroupRoute::of(call) else {
            return not_emulated(call, "as a resource-group request");
        };
        if let Err(refused) = admit(call, route, directory, clock) {
            return if matches!(route, GroupRoute::Check { .. }) {
                bodiless(refused)
            } else {
                refused
            };
        }
        let at = clock.progress();
        match route {
            GroupRoute::Create {
                subscriptionId,
                resourceGroupName,
            } => {
                let name = decode(resourceGroupName);
                self.create(call, subscriptionId, &name, &at, resources)
            }
            GroupRoute::Get {
                subscriptionId,
                resourceGroupName,
            } => self.get(subscriptionId, &decode(resourceGroupName), &at, resources),
            GroupRoute::Check {
                subscriptionId,
                resourceGroupName,
            } => {
                let name = decode(resourceGroupName);
                bodiless(self.check(call, subscriptionId, &name, &at, resources))
            }
            GroupRoute::List { subscriptionId } => self.list(call, subscriptionId, &at, resources),
            GroupRoute::Delete {
                subscriptionId,
                resourceGroupName,
            } => {
                let name = decode(resourceGroupName);
                self.delete(call, subscriptionId, &name, &at, resources)
            }
            GroupRoute::Poll {
                subscriptionId,
                operationId,
            } => self.poll(call, subscriptionId, operationId, &at, resources),
        }
    }

    /// `ResourceGroups_CreateOrUpdate`: `201` with the new group, or `200` with the updated
    /// one, whose sent `tags` and `managedBy` replace the stored ones. Another location than the
    /// existing group's is `409 InvalidResourceGroupLocation`, with the status, code and message
    /// of the Azure response quoted on Microsoft Q&A 1326643.
    ///
    /// No published response shows Azure's answer to a name outside the supported subset of the
    /// naming rule, to a body that isn't a group, to a location no Azure response shows a group
    /// in, to an update that omits a stored `tags` or `managedBy`, or to a name or location in
    /// other letter case than the stored group's, so those get Azure Double's `501`.
    ///
    /// A write to a group whose delete has started is `409 ResourceGroupBeingDeleted`, with the
    /// status, code and message of the Azure PowerShell recording the module cites, which is at
    /// api-version 2016-09-01. A group whose delete has finished is created again: `201`.
    fn create(
        &self,
        call: &Call<'_>,
        subscription: &str,
        name: &str,
        at: &Progress,
        resources: &Resources,
    ) -> Response {
        if !valid_name(name) {
            return not_emulated(
                call,
                "with a name outside 1 to 90 ASCII letters, digits, '_', '-', '.', '(' and ')' \
                 that doesn't end in '.'",
            );
        }
        let Some(sent) = content(call.request.body()) else {
            return not_emulated(
                call,
                "with a body other than a JSON object with a string location, string tag \
                 values and a string managedBy",
            );
        };
        let location = sent
            .get("location")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !LOCATIONS.contains(&location) {
            return not_emulated(
                call,
                &format!(
                    "in location '{location}'; the supported locations are {}",
                    LOCATIONS.join(", ")
                ),
            );
        }
        let key = key(subscription, name);
        loop {
            let current = self.ledger().settled(&key, at, resources);
            // The write below names the version it read, so a delete that marks the group after
            // this read makes it fail, and the next pass refuses.
            let existing = current.as_ref().filter(|stored| !stored.value.gone());
            if existing.is_some_and(|stored| stored.value.being_deleted()) {
                return being_deleted(name);
            }
            let (mut group, status) = match existing {
                Some(stored) => (Map::clone(&stored.value.document), StatusCode::OK),
                None => (entity(subscription, name, location), StatusCode::CREATED),
            };
            let precondition = current.as_ref().map_or(Precondition::Absent, |stored| {
                Precondition::Matches(stored.version)
            });
            if group.get("name").and_then(Value::as_str) != Some(name) {
                return not_emulated(
                    call,
                    "with a name in other letter case than the existing group's",
                );
            }
            let stored = group
                .get("location")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if stored != location {
                if stored.eq_ignore_ascii_case(location) {
                    return not_emulated(
                        call,
                        "with the existing group's location in other letter case",
                    );
                }
                return json_response(
                    StatusCode::CONFLICT,
                    &json!({"error": {"code": "InvalidResourceGroupLocation", "message": format!(
                        "Invalid resource group location '{location}'. The Resource group \
                         already exists in location '{stored}'.")}}),
                );
            }
            for field in ["managedBy", "tags"] {
                match sent.get(field) {
                    Some(value) => {
                        group.insert(field.to_owned(), value.clone());
                    }
                    None if group.contains_key(field) => {
                        return not_emulated(
                            call,
                            "that omits the existing group's tags or managedBy",
                        );
                    }
                    None => {}
                }
            }
            // The write names the version it read, so a concurrent create or update makes it
            // fail and the next pass reads the result.
            let entry = Group {
                document: group.clone(),
                deletion: Deletion::None,
                incarnation: existing.map_or_else(
                    || self.incarnations.fetch_add(1, Ordering::Relaxed),
                    |stored| stored.value.incarnation,
                ),
                finished: None,
                writing: existing.map_or_else(BTreeSet::new, |stored| stored.value.writing.clone()),
            };
            if self.store.put(&key, entry, precondition).is_ok() {
                return json_response(status, &Value::Object(group));
            }
        }
    }

    /// `ResourceGroups_CheckExistence`: `204` for a group and the gateway's `404` for a missing
    /// one, each without a body or a content type, as the
    /// [Azure CLI recording](https://github.com/Azure/azure-cli/blob/9e47218a137ba85eea7f952cd5bd5daa05e61761/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_no_wait.yaml#L150-L294)
    /// of `az group exists` and `az group wait` shows. A group whose delete has finished is
    /// missing, as in the Azure CLI recording of `az group delete` the module cites. No published
    /// response shows the check of a group whose delete has started, so that gets Azure Double's
    /// `501`, without its body.
    fn check(
        &self,
        call: &Call<'_>,
        subscription: &str,
        name: &str,
        at: &Progress,
        resources: &Resources,
    ) -> Response {
        let status = match self
            .ledger()
            .settled(&key(subscription, name), at, resources)
        {
            Some(stored) if stored.value.being_deleted() => {
                return not_emulated(call, "for a group whose delete has started");
            }
            Some(stored) if !stored.value.gone() => StatusCode::NO_CONTENT,
            _ => StatusCode::NOT_FOUND,
        };
        let mut response = empty(status);
        if status == StatusCode::NOT_FOUND {
            response.headers_mut().insert(
                "x-ms-failure-cause",
                http::HeaderValue::from_static("gateway"),
            );
        }
        response
    }

    /// `ResourceGroups_List`: `200` with `value`, the subscription's groups sorted by name. The
    /// order is Azure Double's own: the specification defines none. `$top`, one integer from 1 to
    /// 2147483647, sets the page size, as the specification's `$top` parameter describes and the
    /// [azure-sdk-for-python recording](https://github.com/Azure/azure-sdk-for-python/blob/fd43b8ff67354faf9173ea31576d249e9a40403a/sdk/resources/azure-mgmt-resource/tests/recordings/test_mgmt_resource.test_resource_groups.yaml#L224-L227)
    /// shows, and a page with more groups after it has a `nextLink`, which the specification's
    /// `x-ms-pageable` names. The link keeps the request's query and adds Azure Double's own
    /// `continuation` cursor, the last group returned, so the version, filter and page size carry
    /// to the next page, and the next page starts after that group in name order: a group
    /// created between pages before the cursor doesn't repeat one already returned.
    /// `az group list --tag` sends one of two `$filter` forms, as the
    /// [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml#L337-L430)
    /// shows, and [`tag_filter`] reads them. The tag name matches in any case and the value
    /// exactly, as the
    /// [tag documentation](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/tag-resources#limitations)
    /// describes tags.
    ///
    /// The pinned specification defines `$top` as `int32`, so a page size is one integer from 1
    /// to 2147483647 on every build. A `continuation` is honored whoever made it, if it is one
    /// lowercase hexadecimal spelling of a valid group name in UTF-8; the page starts after that
    /// name. No published response shows Azure's answer to another `$filter`, an empty or
    /// repeated one, a percent-encoded field name, another `$top`, Azure's `$skiptoken`, or
    /// another or repeated `continuation`, so those get Azure Double's `501`. No published response
    /// shows a list while a group in the subscription has a delete in progress, so that gets it
    /// too.
    fn list(
        &self,
        call: &Call<'_>,
        subscription: &str,
        at: &Progress,
        resources: &Resources,
    ) -> Response {
        let query = call.request.uri().query().unwrap_or_default();
        let known = ["$filter", "$top", "$skiptoken", CURSOR];
        if query
            .split('&')
            .map(field_name)
            .any(|name| name != decode(name) && known.contains(&decode(name).as_str()))
        {
            return not_emulated(call, "with a percent-encoded query field name");
        }
        if !fields(query, "$skiptoken").is_empty() {
            return not_emulated(call, "with $skiptoken");
        }
        let top = match fields(query, "$top").as_slice() {
            [] => usize::MAX,
            [top] => match top
                .parse::<i32>()
                .ok()
                .and_then(|top| usize::try_from(top).ok())
            {
                Some(top) if top > 0 => top,
                _ => {
                    return not_emulated(
                        call,
                        "with a $top that isn't one integer from 1 to 2147483647",
                    );
                }
            },
            _ => return not_emulated(call, "with more than one $top"),
        };
        let after = match fields(query, CURSOR).as_slice() {
            [] => None,
            [cursor] => match unhex(cursor) {
                Some(name) if valid_name(&name) => Some(key(subscription, &name)),
                _ => {
                    return not_emulated(
                        call,
                        "with a continuation that isn't lowercase hexadecimal spelling a valid \
                         group name",
                    );
                }
            },
            _ => return not_emulated(call, "with more than one continuation"),
        };
        let tag = match fields(query, "$filter").as_slice() {
            [] => None,
            [filter] => match tag_filter(&decode(filter)) {
                Some(tag) => Some(tag),
                None => {
                    return not_emulated(
                        call,
                        "with a $filter other than tagName eq '<name>', optionally followed by \
                         and tagValue eq '<value>', with no quote in either literal",
                    );
                }
            },
            _ => return not_emulated(call, "with more than one $filter"),
        };
        let prefix = key(subscription, "");
        // Each delete in the subscription that service time has finished is recorded first, so
        // the snapshot shows how it finished.
        for (key, _) in self
            .store
            .snapshot()
            .iter()
            .filter(|(key, stored)| key.starts_with(&prefix) && stored.value.being_deleted())
        {
            let _ = self.ledger().settled(key, at, resources);
        }
        let snapshot = self.store.snapshot();
        if snapshot
            .iter()
            .any(|(key, stored)| key.starts_with(&prefix) && stored.value.being_deleted())
        {
            return not_emulated(
                call,
                "while a group in the subscription has a delete in progress",
            );
        }
        let mut groups = snapshot
            .iter()
            .filter(|(key, stored)| key.starts_with(&prefix) && !stored.value.gone())
            .filter(|(key, _)| after.as_deref().is_none_or(|after| *key > after))
            .filter(|(_, stored)| {
                tag.as_ref()
                    .is_none_or(|tag| tag.selects(&stored.value.document))
            })
            .peekable();
        let mut page = Vec::new();
        let mut last = "";
        while page.len() < top {
            let Some((key, stored)) = groups.next() else {
                break;
            };
            last = key.get(prefix.len()..).unwrap_or_default();
            page.push(Value::Object(Map::clone(&stored.value.document)));
        }
        let mut body = json!({"value": page});
        if groups.peek().is_some() {
            body["nextLink"] = next_link(call, query, last).into();
        }
        json_response(StatusCode::OK, &body)
    }

    /// `ResourceGroups_Get`: `200` with the group, or `404 ResourceGroupNotFound`. While a
    /// delete is in progress, the group shows `provisioningState` `Deleting`.
    fn get(
        &self,
        subscription: &str,
        name: &str,
        at: &Progress,
        resources: &Resources,
    ) -> Response {
        match self
            .ledger()
            .settled(&key(subscription, name), at, resources)
        {
            Some(stored) if !stored.value.gone() => {
                let mut group = Map::clone(&stored.value.document);
                if stored.value.being_deleted() {
                    group.insert(
                        "properties".to_owned(),
                        json!({"provisioningState": "Deleting"}),
                    );
                }
                json_response(StatusCode::OK, &Value::Object(group))
            }
            _ => not_found(name),
        }
    }

    /// `ResourceGroups_Delete`: `202` with an empty body and a `Location` that names the delete.
    /// The `Location` is built once, from the validated api-version, before the delete marks the
    /// group's own entry with the instant it finishes, and every poll that answers `202` returns
    /// the same link. The operation ID is the next one in the sequence of [`Randomness`].
    ///
    /// No published response shows Azure's answer to a delete of a missing group or of a group
    /// whose delete has started, so those get Azure Double's `501`.
    ///
    /// The pinned contract deletes the group's resources with it, and Resource Manager here can't
    /// yet ask another provider to delete one. So a group that holds a resource of any provider,
    /// as the instance's [`Resources`] index reports, gets Azure Double's `501` before the group
    /// changes, and stays as it was with its resources; a group with none deletes as above. The specification's optional
    /// `forceDeletionTypes` parameter asks for a forced delete of the group's resources, which no
    /// recording here shows, so a delete that sends it, in any letter case or encoding, gets
    /// Azure Double's `501` before it uses an operation ID.
    fn delete(
        &self,
        call: &Call<'_>,
        subscription: &str,
        name: &str,
        at: &Progress,
        resources: &Resources,
    ) -> Response {
        if call
            .request
            .uri()
            .query()
            .unwrap_or_default()
            .split('&')
            .any(|field| decode(field_name(field)).eq_ignore_ascii_case("forceDeletionTypes"))
        {
            return not_emulated(call, "with forceDeletionTypes");
        }
        // A resource of any provider under the group's incarnation, in any letter case,
        // published or confirmed, blocks the delete before it uses an operation ID or marks the
        // group.
        let group = key(subscription, name);
        if self
            .ledger()
            .settled(&group, at, resources)
            .is_some_and(|stored| !stored.value.gone() && held(&stored.value, resources, false))
        {
            return not_emulated(call, HOLDS);
        }
        let position = self.started.fetch_add(1, Ordering::Relaxed);
        let operation = Randomness::guid_at(self.seed, position).to_string();
        let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
        // The link carries the version of the delete, the one version `admit` let through, as in
        // the recordings at 2022-09-01 and 2024-11-01.
        let version = api_versions(call.request.uri().query().unwrap_or_default()).concat();
        let link = format!(
            "{}/subscriptions/{subscription}/operationresults/{operation}?api-version={version}",
            origin.trim_end_matches('/')
        );
        let Ok(location) = http::HeaderValue::from_str(&link) else {
            return not_emulated(call, "with an address that can't be a Location header");
        };
        let due = Due::after_delay(at);
        let record = key(subscription, &operation);
        // The operation's record comes before the group's mark, so any request that reads the
        // marked group after its end finds the record to write the outcome in. No client knows
        // the operation ID before this answer, so no poll reads the record before then, and a
        // refused delete removes it.
        let entry = Operation {
            location: location.clone(),
            due,
            group: group.clone(),
            outcome: None,
        };
        let _ = self.operations.put(&record, entry, Precondition::Absent);
        let refuse = |case: &str| {
            let _ = self.operations.delete(&record, Precondition::None);
            not_emulated(call, case)
        };
        loop {
            let Some(current) = self
                .ledger()
                .settled(&group, at, resources)
                .filter(|stored| !stored.value.gone())
            else {
                return refuse("for a group that doesn't exist");
            };
            if current.value.being_deleted() {
                return refuse("for a group whose delete has started");
            }
            let marked = Group {
                document: Map::clone(&current.value.document),
                deletion: Deletion::Pending {
                    due,
                    operation: record.clone(),
                },
                incarnation: current.value.incarnation,
                finished: None,
                writing: current.value.writing.clone(),
            };
            // The mark names the version it read, so a concurrent write makes it fail and the
            // next pass reads the result.
            if self
                .store
                .put(&group, marked, Precondition::Matches(current.version))
                .is_ok()
            {
                break;
            }
        }
        let mut response = empty(StatusCode::ACCEPTED);
        response
            .headers_mut()
            .insert(http::header::LOCATION, location);
        response
    }

    /// The poll of a delete's `Location`: `202` with a `Location` to the same operation path
    /// until the delete finishes on the service clock, then `200`, each with an empty body and no
    /// `Retry-After`, as in the Azure CLI recording of `az group delete` the module cites. Azure
    /// signs the link's query again on each poll; Azure Double returns its link unchanged. The poll only reads,
    /// so two polls at one instant get the same answer.
    ///
    /// No published response shows Azure's answer to a poll of an operation the subscription
    /// didn't start, so that gets Azure Double's `501`.
    fn poll(
        &self,
        call: &Call<'_>,
        subscription: &str,
        operation: &str,
        at: &Progress,
        resources: &Resources,
    ) -> Response {
        let record = key(subscription, operation);
        let Some(stored) = self.operations.get(&record) else {
            return not_emulated(call, "for an operation this subscription didn't start");
        };
        let outcome = match stored.value.outcome {
            Some(outcome) => Some(outcome),
            None if stored.value.due.reached(at) => {
                // The group's read settles the delete with the rule every request applies, in
                // the group's record and then in the operation, so the group changes before the
                // poll answers. The delete waits for no write in the group: a write that
                // publishes later asks the group again and takes its resource back.
                let _ = self.ledger().settled(&stored.value.group, at, resources);
                Some(
                    self.operations
                        .get(&record)
                        .and_then(|read| read.value.outcome)
                        .unwrap_or(Outcome::Deleted),
                )
            }
            None => None,
        };
        if let Some(outcome) = outcome {
            return match outcome {
                Outcome::Deleted => empty(StatusCode::OK),
                Outcome::Kept => not_emulated(call, HOLDS),
            };
        }
        let mut response = empty(StatusCode::ACCEPTED);
        response
            .headers_mut()
            .insert(http::header::LOCATION, stored.value.location.clone());
        response
    }
}

/// Makes the checks that Resource Manager's gateway makes before a request under
/// `/subscriptions/{subscriptionId}` reaches a resource provider, and asks the instance's
/// authorization point for the route's [`action`] on its [`scope`]. The first check that fails
/// answers the request instead. In order:
///
/// 1. The request sends at most one `api-version`, and a sent one is in the route's [`versions`]. A
///    repeated, bare or other version is Azure Double's `501`, before any other check.
/// 2. The caller's bearer token passes the [shared check](azure_double_bearer) for one of
///    Resource Manager's audiences. A missing or expired token is refused with the gateway's
///    published `401` and a challenge at the tenant that holds the subscription, the answers the
///    subscription read gives. A token from another tenant than the one that holds the
///    subscription is `InvalidAuthenticationTokenTenant`. A refusal with no published answer for
///    this path (a subscription no tenant holds, or a token that fails for another reason) is
///    Azure Double's `501`, and doesn't reach the authorization point.
/// 3. When the token is refused and the `api-version` is missing, no published response shows
///    which error comes first, so the request gets Azure Double's `501`.
/// 4. The authorization point decides, with what the check found as the provider's verdict. The
///    standard authorizer keeps that verdict and checks no Azure role assignments. A refusal it
///    overrides runs as the synthetic principal of the subscription's tenant.
/// 5. A missing api-version is the gateway's `MissingApiVersionParameter`, as on the
///    subscription-scoped path in
///    [azure-sdk-for-python#34456](https://github.com/Azure/azure-sdk-for-python/issues/34456).
/// 6. The principal's tenant holds the subscription, or the answer is the gateway's
///    `404 SubscriptionNotFound`, as for a resource under a resource group in an
///    [azure-sdk-for-python recording](https://github.com/Azure/azure-sdk-for-python/blob/600c8e7eb68d9e87973d0903beb1459274579b54/azure-mgmt-batchai/tests/recordings/test_mgmt_batchai_experiments.test_workspaces_isolation.yaml#L1-L29).
/// 7. The subscription's state allows the operation, as [`in_state`] decides.
///
/// Steps 2 to 7 are [`Checks::admit`], which a route of another service can run too.
fn admit(
    call: &Call<'_>,
    route: GroupRoute<'_>,
    directory: &Directory,
    clock: &ServiceClock,
) -> Result<(), Response> {
    let missing = match api_versions(call.request.uri().query().unwrap_or_default()).as_slice() {
        [] => true,
        [version] if versions(route).contains(version) => false,
        [version] => return Err(not_emulated(call, &format!("at api-version '{version}'"))),
        _ => return Err(not_emulated(call, "with more than one api-version")),
    };
    Checks { directory, clock }
        .admit(
            call,
            Asked {
                action: action(route),
                scope: &scope(route),
                writes: writes(route),
                dispatched: None,
                missing_version: missing.then(|| {
                    gateway(
                        StatusCode::BAD_REQUEST,
                        "MissingApiVersionParameter",
                        "The api-version query parameter (?api-version=) is required for all requests.",
                    )
                }),
            },
        )
        .map(drop)
}

/// What the token check of step 2 of [`admit`] concludes about the request's caller in the
/// subscription the route names, as the verdict the authorization point receives, or Azure
/// Double's `501` for a token outcome that no published Azure answer covers.
pub(crate) fn verdict(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
) -> Result<Verdict, Response> {
    let subscription = call.param("subscriptionId").unwrap_or_default();
    let owner = holder(directory, subscription);
    let owner = owner.as_deref();
    Ok(match judge(call, directory, clock, owner) {
        Found::Unsupported(case) => return Err(not_emulated(call, case)),
        Found::Refused(response) => refused(response, owner),
        Found::Verified(verified) => match owner {
            // A subscription that only another tenant holds is that tenant's to authorize.
            Some(owner)
                if owner != verified.tenant.id()
                    && verified
                        .tenant
                        .resource(Collection::Subscriptions, subscription)
                        .is_none() =>
            {
                refused(wrong_tenant(call, &verified, owner), Some(owner))
            }
            _ => Verdict::Accepted(Principal::verified(
                verified.claims["oid"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                Some(verified.tenant.id().to_owned()),
            )),
        },
    })
}

/// The state of `subscription` in the tenant of `principal`, as step 6 of [`admit`] reads it, or
/// the gateway's `404 SubscriptionNotFound` when that tenant doesn't hold it.
pub(crate) fn subscription_state(
    directory: &Directory,
    principal: &Principal,
    subscription: &str,
) -> Result<String, Response> {
    principal
        .tenant_id
        .as_deref()
        .and_then(|tenant| directory.tenant(tenant))
        .and_then(|tenant| {
            tenant
                .resource(Collection::Subscriptions, subscription)
                .map(|held| {
                    held.graph()
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or("Enabled")
                        .to_owned()
                })
        })
        .ok_or_else(|| {
            gateway(
                StatusCode::NOT_FOUND,
                "SubscriptionNotFound",
                &format!("The subscription '{subscription}' could not be found."),
            )
        })
}

/// Whether an operation may run in a subscription in `state`, where `writes` says whether it
/// changes a resource, as
/// [Azure subscription states](https://learn.microsoft.com/en-us/azure/cost-management-billing/manage/subscription-states)
/// describes them: every operation runs in an `Enabled` or `PastDue` subscription, and a read
/// also runs in a `Disabled` or `Warned` one. A write to a `Disabled` subscription is
/// `409 ReadOnlyDisabledSubscription`, with the status, code and message of the Azure response
/// in [microsoft/foundry-dev-tools#475](https://github.com/microsoft/foundry-dev-tools/issues/475),
/// which the gateway gives every write in such a subscription. No published response shows the
/// refusal of a write to a `Warned` subscription or of any operation in a `Deleted` one, so those
/// get Azure Double's `501`.
pub(crate) fn in_state(
    call: &Call<'_>,
    subscription: &str,
    state: &str,
    writes: bool,
) -> Result<(), Response> {
    match (state, writes) {
        ("Enabled" | "PastDue", _) | ("Disabled" | "Warned", false) => Ok(()),
        ("Disabled", true) => Err(json_response(
            StatusCode::CONFLICT,
            &json!({"error": {"code": "ReadOnlyDisabledSubscription", "message": format!(
                "The subscription '{subscription}' is disabled and therefore marked as read \
                 only. You cannot perform any write actions on this subscription until it is \
                 re-enabled.")}}),
        )),
        (state, _) => Err(not_emulated(
            call,
            &format!("in a subscription in the {state} state"),
        )),
    }
}

/// What the token check found, before the authorization point decides.
enum Found {
    /// The token verified for a Resource Manager audience.
    Verified(bearer::Verified),
    /// A refusal that a published Azure response defines, as the gateway's `401`.
    Refused(Response),
    /// A token outcome that no published Azure response defines, as the case to name.
    Unsupported(&'static str),
}

/// Checks the token of a request under a subscription that the tenant `owner` holds, or no
/// tenant when `owner` is `None`.
fn judge(
    call: &Call<'_>,
    directory: &Directory,
    clock: &ServiceClock,
    owner: Option<&str>,
) -> Found {
    if !call
        .request
        .headers()
        .contains_key(http::header::AUTHORIZATION)
    {
        return match owner {
            Some(owner) => Found::Refused(challenge(
                call,
                owner,
                "AuthenticationFailed",
                "Authentication failed. The 'Authorization' header is missing.",
                "The authentication failed because of missing 'Authorization' header.",
            )),
            None => Found::Unsupported("without a token for a subscription that no tenant holds"),
        };
    }
    let authority = || call.origins.get(Host::Authority).map(str::to_owned);
    match bearer::check(
        call,
        directory,
        clock,
        authority,
        &crate::audiences(call.origins),
        "Resource Manager",
    ) {
        Some(Checked::Current(verified)) => Found::Verified(verified),
        Some(Checked::Expired { exp, now }) => match owner {
            Some(owner) => Found::Refused(challenge(
                call,
                owner,
                "ExpiredAuthenticationToken",
                &format!(
                    "The access token expiry UTC time '{}' is earlier than current UTC time '{}'.",
                    crate::invariant(exp),
                    crate::invariant(now)
                ),
                "The access token has expired.",
            )),
            None => {
                Found::Unsupported("with an expired token for a subscription that no tenant holds")
            }
        },
        None => Found::Unsupported("with a token that fails the check other than by expiring"),
    }
}

/// A refusal of the token that the authorization point may override. The request then runs as
/// the synthetic principal of `owner`, the tenant that holds the subscription, if one does.
fn refused(response: Response, owner: Option<&str>) -> Verdict {
    Verdict::Refused(Refusal {
        response,
        stage: Stage::Authentication,
        accept_all: owner.map(|owner| Principal::accept_all(Some(owner.to_owned()))),
    })
}

/// A response with `status` and no body or headers.
fn empty(status: StatusCode) -> Response {
    let mut response = http::Response::new(Bytes::new());
    *response.status_mut() = status;
    response
}

/// The answer to a write to the group `name` while its delete runs.
fn being_deleted(name: &str) -> Response {
    gateway(
        StatusCode::CONFLICT,
        "ResourceGroupBeingDeleted",
        &format!(
            "The resource group '{name}' is in deprovisioning state and cannot perform this \
             operation."
        ),
    )
}

/// The query field of the cursor in a list's `nextLink`: Azure Double's own, because a client
/// follows the link as it is and Azure's `$skiptoken` value is opaque.
const CURSOR: &str = "continuation";

/// The link to the page after the group `last`: the request's path and query, without its
/// cursor, and a cursor for `last`. It drops exactly the cursor fields that [`fields`] reads, so
/// no earlier cursor survives.
fn next_link(call: &Call<'_>, query: &str, last: &str) -> String {
    let kept: Vec<&str> = query
        .split('&')
        .filter(|field| field_name(field) != CURSOR)
        .collect();
    let origin = call.origins.get(Host::ResourceManager).unwrap_or_default();
    format!(
        "{}{}?{}&{CURSOR}={}",
        origin.trim_end_matches('/'),
        call.request.uri().path(),
        kept.join("&"),
        hex(last)
    )
}

/// `text` as lowercase hexadecimal bytes, so a group name travels in a query unescaped.
fn hex(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// The text that [`hex`] encoded, or `None` if `hex` isn't such an encoding: an even number of
/// lowercase hexadecimal digits that spell UTF-8.
fn unhex(hex: &str) -> Option<String> {
    if !hex.len().is_multiple_of(2)
        || !hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

/// The groups a list's `$filter` selects: those with a tag named `name`, in any case, and, if
/// `value` is given, exactly that value.
#[derive(Debug, PartialEq, Eq)]
struct Tag {
    name: String,
    value: Option<String>,
}

impl Tag {
    fn selects(&self, group: &Map<String, Value>) -> bool {
        group
            .get("tags")
            .and_then(Value::as_object)
            .is_some_and(|tags| {
                tags.iter().any(|(name, value)| {
                    name.eq_ignore_ascii_case(&self.name)
                        && self
                            .value
                            .as_deref()
                            .is_none_or(|expected| value.as_str() == Some(expected))
                })
            })
    }
}

/// The tag a decoded `$filter` selects, if it's one of the two forms the Azure CLI sends:
/// `tagname eq '<name>'`, or that followed by ` and tagvalue eq '<value>'`, with single spaces, the
/// property names in lowercase or as the REST reference spells them (`tagName`, `tagValue`), a
/// nonempty name, a nonempty value if one is given, and no quote in either literal. No recording
/// shows what Azure answers for an empty value, so it gets Azure Double's `501`. Each literal is read to its closing quote
/// before the rest of the filter, so a value may contain ` and `.
fn tag_filter(filter: &str) -> Option<Tag> {
    let (name, rest) = literal(filter, ["tagname", "tagName"])?;
    if name.is_empty() {
        return None;
    }
    if rest.is_empty() {
        return Some(Tag {
            name: name.to_owned(),
            value: None,
        });
    }
    let (value, rest) = literal(rest.strip_prefix(" and ")?, ["tagvalue", "tagValue"])?;
    (rest.is_empty() && !value.is_empty()).then(|| Tag {
        name: name.to_owned(),
        value: Some(value.to_owned()),
    })
}

/// Reads `<property> eq '<literal>'` from the start of `text`, where `<property>` is one of
/// `spellings`, and returns the literal and the text after its closing quote. A literal with a
/// quote in it, such as a doubled `''`, isn't read.
fn literal<'a>(text: &'a str, spellings: [&str; 2]) -> Option<(&'a str, &'a str)> {
    let rest = spellings
        .iter()
        .find_map(|property| text.strip_prefix(property))?
        .strip_prefix(" eq '")?;
    let (value, rest) = rest.split_once('\'')?;
    (!rest.starts_with('\'')).then_some((value, rest))
}

/// The stored form of a new group in `subscription`, before the request's other fields are
/// added: the fields the Azure CLI recording's create returns.
fn entity(subscription: &str, name: &str, location: &str) -> Map<String, Value> {
    Map::from_iter([
        (
            "id".to_owned(),
            format!("/subscriptions/{subscription}/resourceGroups/{name}").into(),
        ),
        ("name".to_owned(), name.into()),
        ("location".to_owned(), location.into()),
        (
            "type".to_owned(),
            "Microsoft.Resources/resourceGroups".into(),
        ),
        (
            "properties".to_owned(),
            json!({"provisioningState": "Succeeded"}),
        ),
    ])
}

/// Whether `name` is in the supported part of the naming rule for resource groups: 1 to 90
/// characters, each an ASCII letter, an ASCII digit, `_`, `-`, `.`, `(` or `)`, and no final
/// period. The
/// [published rule](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftresources)
/// also allows the other characters that
/// [`Char.IsLetterOrDigit`](https://learn.microsoft.com/en-us/dotnet/api/system.char.isletterordigit)
/// accepts; no released-client run here covers them, so they get Azure Double's `501`.
fn valid_name(name: &str) -> bool {
    (1..=90).contains(&name.len())
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '(' | ')'))
}

/// The request's JSON object, if it's a resource group: `location` is a string, `tags` an object
/// of string values and `managedBy` a string.
fn content(body: &[u8]) -> Option<Map<String, Value>> {
    let Ok(Value::Object(sent)) = serde_json::from_slice::<Value>(body) else {
        return None;
    };
    let location = sent.get("location").is_some_and(Value::is_string);
    let tags = sent.get("tags").is_none_or(|tags| {
        tags.as_object()
            .is_some_and(|tags| tags.values().all(Value::is_string))
    });
    let managed_by = sent.get("managedBy").is_none_or(Value::is_string);
    (location && tags && managed_by).then_some(sent)
}

fn key(subscription: &str, name: &str) -> String {
    format!(
        "{}/{}",
        subscription.to_ascii_lowercase(),
        name.to_ascii_lowercase()
    )
}

/// The gateway's answer for a group that doesn't exist.
pub(crate) fn not_found(name: &str) -> Response {
    gateway(
        StatusCode::NOT_FOUND,
        "ResourceGroupNotFound",
        &format!("Resource group '{name}' could not be found."),
    )
}

/// `response` without its body, for an existence check: the status and every header, including
/// the content type of a refusal the authorization point wrote, stay as they are.
fn bodiless(response: Response) -> Response {
    let (parts, _) = response.into_parts();
    Response::from_parts(parts, Bytes::new())
}

/// Azure Double's own answer to a resource-group request it doesn't emulate: `501
/// NotImplemented`, naming the method, the path and the `case`.
pub(crate) fn not_emulated(call: &Call<'_>, case: &str) -> Response {
    json_response(
        StatusCode::NOT_IMPLEMENTED,
        &json!({"error": {"code": "NotImplemented", "message": format!(
            "Azure Double doesn't emulate {} {} {case}.",
            call.request.method(),
            call.request.uri().path()
        )}}),
    )
}

#[cfg(test)]
mod tests {
    //! The authorization point decides every resource-group request, after the token check and
    //! before any group is read or written.

    use super::Groups;
    use azure_double_ambient::{Randomness, ServiceClock};
    use azure_double_directory::Directory;
    use azure_double_provider::http::header::LOCATION;
    use azure_double_provider::http::{Method, StatusCode};
    use azure_double_provider::resources::{self, Admission, Holdings, Resources};
    use azure_double_provider::{
        Ask, Authorizer, Call, Decision, Gate, Host, Origins, Plane, Principal, Reason, Refusal,
        Request, Response, Standard, Verdict,
    };
    use serde_json::{Value, json};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::{Arc, mpsc};

    const TENANT: &str = "11111111-1111-4111-8111-111111111111";
    const SUB: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const VERSION: &str = "api-version=2024-11-01";

    fn directory(state: &str) -> Directory {
        let document = json!({
            "organization": {"id": TENANT, "displayName": "Contoso",
                "verifiedDomains": [{"name": "contoso.example"}]},
            "subscriptions": [{"subscriptionId": SUB, "displayName": "First", "state": state}]
        });
        let directory = Directory::new();
        directory
            .import(document.as_object().expect("an object"), None)
            .expect("the tenant imports");
        directory
    }

    fn origins() -> Origins {
        Origins::new(vec![
            (Host::Authority, "https://localhost:7400/".to_owned()),
            (Host::ResourceManager, "https://localhost:7401/".to_owned()),
        ])
    }

    /// Sends `method` for the group `name`, without a token, through `gate`, to a subscription
    /// in `state`.
    fn send_in(
        groups: &Groups,
        gate: &Gate,
        state: &str,
        method: &Method,
        name: &str,
        body: &Value,
    ) -> Response {
        let route = match *method {
            Method::PUT => "group-create",
            Method::HEAD => "group-check",
            Method::DELETE => "group-delete",
            _ => "group-get",
        };
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("resourceGroupName", name.to_owned()),
        ];
        let body = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let request: Request = azure_double_provider::http::Request::builder()
            .method(method.clone())
            .uri(format!(
                "/subscriptions/{SUB}/resourcegroups/{name}?{VERSION}"
            ))
            .body(body.into())
            .expect("a valid request");
        let origins = origins();
        let call = Call::new(route, &params, &request, &origins, gate);
        groups.handle(
            &call,
            &directory(state),
            &ServiceClock::new(),
            &Resources::default(),
        )
    }

    fn send(groups: &Groups, gate: &Gate, method: &Method, name: &str, body: &Value) -> Response {
        send_in(groups, gate, "Enabled", method, name, body)
    }

    fn body(response: &Response) -> Value {
        serde_json::from_slice(response.body()).expect("a JSON body")
    }

    fn westus() -> Value {
        json!({"location": "westus"})
    }

    /// Lets each refusal that offers an identity through, as that identity.
    #[derive(Debug)]
    struct LetsRefusalsThrough;

    impl Authorizer for LetsRefusalsThrough {
        fn decide(&self, ask: Ask<'_>) -> Decision {
            match ask.verdict {
                Verdict::Refused(Refusal {
                    stage,
                    accept_all: Some(principal),
                    ..
                }) => Decision::Allow {
                    principal,
                    reason: Reason::AcceptAll { overridden: stage },
                },
                verdict => Standard.decide(Ask { verdict, ..ask }),
            }
        }
    }

    /// Refuses every request with an answer of its own.
    #[derive(Debug)]
    struct RefusesEverything;

    impl Authorizer for RefusesEverything {
        fn decide(&self, _ask: Ask<'_>) -> Decision {
            Decision::Deny {
                response: azure_double_provider::http::Response::builder()
                    .status(StatusCode::IM_A_TEAPOT)
                    .header("content-type", "text/plain")
                    .body("the core's answer".into())
                    .expect("a valid response"),
                reason: Reason::Provider,
            }
        }
    }

    /// Sends each question's action and scope down a channel, then lets refusals through.
    #[derive(Debug)]
    struct Records(mpsc::Sender<(String, String)>);

    impl Authorizer for Records {
        fn decide(&self, ask: Ask<'_>) -> Decision {
            self.0
                .send((ask.action.to_owned(), ask.scope.to_owned()))
                .expect("a waiting receiver");
            LetsRefusalsThrough.decide(ask)
        }
    }

    /// With the gate an instance starts with, a request without a token gets the gateway's `401`
    /// with a challenge at the tenant that holds the subscription.
    #[test]
    fn the_standard_gate_keeps_the_gateways_refusal() {
        let groups = Groups::default();
        let gate = Gate::standard();
        let refused = send(&groups, &gate, &Method::PUT, "g", &westus());
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body(&refused)["error"]["code"], "AuthenticationFailed");
        let challenge = refused.headers()["www-authenticate"]
            .to_str()
            .expect("a text header");
        assert!(challenge.contains(&format!("/{TENANT}\"")), "{challenge}");
        assert!(!gate.overridden());
    }

    /// When the authorization point refuses, each operation sends its answer, headers and body,
    /// and writes nothing. The existence check sends the answer's status and headers, including
    /// its content type, without the body.
    #[test]
    fn each_operation_answers_as_a_refusing_gate_decides() {
        let groups = Groups::default();
        let refusing = Gate::new(Arc::new(RefusesEverything));
        let checked = send(&groups, &refusing, &Method::HEAD, "g", &Value::Null);
        assert_eq!(checked.status(), StatusCode::IM_A_TEAPOT);
        assert_eq!(checked.headers()["content-type"], "text/plain");
        assert!(checked.body().is_empty());
        for method in [Method::PUT, Method::GET] {
            let answer = send(&groups, &refusing, &method, "g", &westus());
            assert_eq!(answer.status(), StatusCode::IM_A_TEAPOT, "{method}");
            assert_eq!(answer.headers()["content-type"], "text/plain", "{method}");
            assert_eq!(&**answer.body(), b"the core's answer", "{method}");
        }
        let through = Gate::new(Arc::new(LetsRefusalsThrough));
        let absent = send(&groups, &through, &Method::GET, "g", &Value::Null);
        assert_eq!(absent.status(), StatusCode::NOT_FOUND);
    }

    /// When the authorization point lets a refused request through, the request runs as the
    /// synthetic principal of the tenant that holds the subscription.
    #[test]
    fn an_overridden_refusal_runs_in_the_subscriptions_tenant() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        let created = send(&groups, &gate, &Method::PUT, "g", &westus());
        assert_eq!(created.status(), StatusCode::CREATED);
        assert!(gate.overridden());
        let read = send(&groups, &gate, &Method::GET, "g", &Value::Null);
        assert_eq!(read.status(), StatusCode::OK);
        assert_eq!(body(&read)["location"], "westus");
    }

    /// Each operation asks for its role-based access control action on the group's scope and
    /// answers for the group, whose name the path gives percent-encoded.
    #[test]
    fn each_operation_asks_for_its_action_on_the_group() {
        let groups = Groups::default();
        let (sender, asked) = mpsc::channel();
        let gate = Gate::new(Arc::new(Records(sender)));
        for (method, status) in [
            (Method::PUT, StatusCode::CREATED),
            (Method::GET, StatusCode::OK),
            (Method::HEAD, StatusCode::NO_CONTENT),
            (Method::DELETE, StatusCode::ACCEPTED),
        ] {
            let answer = send(&groups, &gate, &method, "My%28Group%29", &westus());
            assert_eq!(answer.status(), status, "{method}");
        }
        let scope = format!("/subscriptions/{SUB}/resourceGroups/My(Group)");
        let asked: Vec<_> = asked.try_iter().collect();
        assert_eq!(
            asked,
            [
                "Microsoft.Resources/subscriptions/resourceGroups/write",
                "Microsoft.Resources/subscriptions/resourceGroups/read",
                "Microsoft.Resources/subscriptions/resourceGroups/read",
                "Microsoft.Resources/subscriptions/resourceGroups/delete",
            ]
            .map(|action| (action.to_owned(), scope.clone()))
        );
    }

    /// A write to a `Disabled` subscription is Azure's `409 ReadOnlyDisabledSubscription` and
    /// leaves no group; a read still runs. A write to a `Warned` subscription and any request in
    /// a `Deleted` one are Azure Double's `501`; a `PastDue` subscription takes writes.
    #[test]
    fn the_subscription_state_decides_which_operations_run() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        let refused = send_in(&groups, &gate, "Disabled", &Method::PUT, "g", &westus());
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        assert_eq!(
            body(&refused),
            json!({"error": {"code": "ReadOnlyDisabledSubscription", "message": format!(
                "The subscription '{SUB}' is disabled and therefore marked as read only. You \
                 cannot perform any write actions on this subscription until it is re-enabled.")}})
        );
        let read = send_in(&groups, &gate, "Disabled", &Method::GET, "g", &Value::Null);
        assert_eq!(
            read.status(),
            StatusCode::NOT_FOUND,
            "the refused write left no group"
        );
        let kept = send_in(
            &groups,
            &gate,
            "Disabled",
            &Method::DELETE,
            "g",
            &Value::Null,
        );
        assert_eq!(kept.status(), StatusCode::CONFLICT);

        let warned = send_in(&groups, &gate, "Warned", &Method::PUT, "g", &westus());
        assert_eq!(warned.status(), StatusCode::NOT_IMPLEMENTED);
        let deleted = send_in(&groups, &gate, "Deleted", &Method::GET, "g", &Value::Null);
        assert_eq!(deleted.status(), StatusCode::NOT_IMPLEMENTED);

        let created = send_in(&groups, &gate, "PastDue", &Method::PUT, "g", &westus());
        assert_eq!(created.status(), StatusCode::CREATED);
    }

    /// The authorization point answers before the subscription's state is read: a refusing
    /// point's answer comes for a write to a `Disabled` subscription and for a read in a
    /// `Deleted` one, where a point that lets refusals through gets `409` and `501`.
    #[test]
    fn the_authorization_point_answers_before_the_subscription_state() {
        let groups = Groups::default();
        let refusing = Gate::new(Arc::new(RefusesEverything));
        for (state, method) in [("Disabled", Method::PUT), ("Deleted", Method::GET)] {
            let answer = send_in(&groups, &refusing, state, &method, "g", &westus());
            assert_eq!(answer.status(), StatusCode::IM_A_TEAPOT, "{state} {method}");
            assert_eq!(&**answer.body(), b"the core's answer", "{state} {method}");
        }
    }

    /// The supported names are ASCII letters, digits and five marks. `½`, which Rust counts as
    /// numeric but `Char.IsLetterOrDigit` doesn't, and a letter outside ASCII, which the
    /// published rule allows, both get Azure Double's `501`.
    #[test]
    fn names_outside_the_supported_subset_are_not_emulated() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        for name in ["a%C2%BD", "%C3%A9t%C3%A9", "trailing.", ""] {
            let answer = send(&groups, &gate, &Method::PUT, name, &westus());
            assert_eq!(answer.status(), StatusCode::NOT_IMPLEMENTED, "{name}");
        }
        let longest = "a".repeat(90);
        assert_eq!(
            send(&groups, &gate, &Method::PUT, &longest, &westus()).status(),
            StatusCode::CREATED
        );
        let longer = "a".repeat(91);
        assert_eq!(
            send(&groups, &gate, &Method::PUT, &longer, &westus()).status(),
            StatusCode::NOT_IMPLEMENTED
        );
        assert_eq!(
            send(&groups, &gate, &Method::PUT, "a-b_c.d(e)9", &westus()).status(),
            StatusCode::CREATED
        );
    }

    /// The existence check is `204` for a group and the gateway's `404` for a missing one, each
    /// without a body or a content type, and the check writes nothing.
    #[test]
    fn the_existence_check_answers_without_a_body() {
        let groups = Groups::default();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        let absent = send(&groups, &gate, &Method::HEAD, "g", &Value::Null);
        assert_eq!(absent.status(), StatusCode::NOT_FOUND);
        assert_eq!(absent.headers()["x-ms-failure-cause"], "gateway");
        assert!(absent.headers().get("content-type").is_none());
        assert!(absent.body().is_empty());
        assert_eq!(
            send(&groups, &gate, &Method::GET, "g", &Value::Null).status(),
            StatusCode::NOT_FOUND
        );

        let _ = send(&groups, &gate, &Method::PUT, "g", &westus());
        let present = send(&groups, &gate, &Method::HEAD, "G", &Value::Null);
        assert_eq!(present.status(), StatusCode::NO_CONTENT);
        assert!(present.headers().get("x-ms-failure-cause").is_none());
        assert!(present.headers().get("content-type").is_none());
        assert!(present.body().is_empty());
    }

    /// Lists the groups of the subscription with `query` after the version, through `gate`.
    fn list(groups: &Groups, gate: &Gate, query: &str) -> Response {
        let params = [("subscriptionId", SUB.to_owned())];
        let request: Request = azure_double_provider::http::Request::builder()
            .uri(format!(
                "/subscriptions/{SUB}/resourcegroups?{VERSION}{query}"
            ))
            .body(Vec::new().into())
            .expect("a valid request");
        let origins = origins();
        let call = Call::new("group-list", &params, &request, &origins, gate);
        groups.handle(
            &call,
            &directory("Enabled"),
            &ServiceClock::new(),
            &Resources::default(),
        )
    }

    /// A list asks to read groups at the subscription's scope, not at a group's, and a refusing
    /// authorization point's answer is the list's answer.
    #[test]
    fn a_list_asks_to_read_groups_on_the_subscription() {
        let groups = Groups::default();
        let (sender, asked) = mpsc::channel();
        let listed = list(&groups, &Gate::new(Arc::new(Records(sender))), "");
        assert_eq!(listed.status(), StatusCode::OK);
        assert_eq!(body(&listed), json!({"value": []}));
        assert_eq!(
            asked.try_iter().collect::<Vec<_>>(),
            [(
                "Microsoft.Resources/subscriptions/resourceGroups/read".to_owned(),
                format!("/subscriptions/{SUB}")
            )]
        );
        let refused = list(&groups, &Gate::new(Arc::new(RefusesEverything)), "");
        assert_eq!(refused.status(), StatusCode::IM_A_TEAPOT);
        assert_eq!(&**refused.body(), b"the core's answer");
    }

    /// The filter reads each quoted literal to its closing quote before the rest, so a value may
    /// contain ` and `; any form the Azure CLI doesn't send is unread.
    #[test]
    fn a_filter_is_read_literal_by_literal() {
        let tag = |name: &str, value: Option<&str>| {
            Some(super::Tag {
                name: name.to_owned(),
                value: value.map(str::to_owned),
            })
        };
        for (filter, expected) in [
            ("tagname eq 'a'", tag("a", None)),
            ("tagName eq 'a'", tag("a", None)),
            ("tagname eq 'a' and tagvalue eq 'b'", tag("a", Some("b"))),
            ("tagName eq 'a' and tagValue eq 'b'", tag("a", Some("b"))),
            (
                "tagname eq 'team' and tagvalue eq 'research and development'",
                tag("team", Some("research and development")),
            ),
            (
                "tagname eq 'x and tagvalue eq y'",
                tag("x and tagvalue eq y", None),
            ),
            ("tagname eq ''", None),
            ("TAGNAME eq 'a'", None),
            ("tagname  eq 'a'", None),
            ("tagname eq a", None),
            ("tagname eq 'it''s'", None),
            ("tagname eq 'a' or tagvalue eq 'b'", None),
            (
                "tagname eq 'a' and tagvalue eq 'b' and tagvalue eq 'c'",
                None,
            ),
            ("tagvalue eq 'b'", None),
            ("", None),
        ] {
            assert_eq!(super::tag_filter(filter), expected, "{filter:?}");
        }
    }

    /// Sends `method` on `route` to `path` with `params` and `body`, through a gate that lets
    /// refusals through, at the instant `clock` reads, with no provider holding a resource.
    fn at(
        groups: &Groups,
        clock: &ServiceClock,
        route: &'static str,
        method: Method,
        path: &str,
        params: &[(&'static str, String)],
        body: &Value,
    ) -> Response {
        let none = Resources::default();
        at_holding(groups, clock, &none, (route, method, path, params), body)
    }

    /// Sends the request `(route, method, path, params)` with `body`, as [`at`] does, with the
    /// providers' resources that `resources` reports.
    fn at_holding(
        groups: &Groups,
        clock: &ServiceClock,
        resources: &Resources,
        (route, method, path, params): (&'static str, Method, &str, &[(&'static str, String)]),
        body: &Value,
    ) -> Response {
        let body = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let request: Request = azure_double_provider::http::Request::builder()
            .method(method)
            .uri(format!("{path}?{VERSION}"))
            .body(body.into())
            .expect("a valid request");
        let origins = origins();
        let gate = Gate::new(Arc::new(LetsRefusalsThrough));
        let call = Call::new(route, params, &request, &origins, &gate);
        groups.handle(&call, &directory("Enabled"), clock, resources)
    }

    /// Sends `method` for the group `g` at the instant `clock` reads.
    fn group_at(groups: &Groups, clock: &ServiceClock, method: Method, body: &Value) -> Response {
        let route = match method {
            Method::PUT => "group-create",
            Method::HEAD => "group-check",
            Method::DELETE => "group-delete",
            _ => "group-get",
        };
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("resourceGroupName", "g".to_owned()),
        ];
        let path = format!("/subscriptions/{SUB}/resourcegroups/g");
        at(groups, clock, route, method, &path, &params, body)
    }

    /// Polls `location`, the link a delete returned, at the instant `clock` reads.
    fn poll_at(groups: &Groups, clock: &ServiceClock, location: &str) -> Response {
        poll_holding(groups, clock, &Resources::default(), location)
    }

    /// Polls `location` as [`poll_at`] does, with the providers' resources that `resources`
    /// reports.
    fn poll_holding(
        groups: &Groups,
        clock: &ServiceClock,
        resources: &Resources,
        location: &str,
    ) -> Response {
        let operation = location
            .split("/operationresults/")
            .nth(1)
            .and_then(|rest| rest.split('?').next())
            .expect("an operation link");
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("operationId", operation.to_owned()),
        ];
        let path = format!("/subscriptions/{SUB}/operationresults/{operation}");
        at_holding(
            groups,
            clock,
            resources,
            ("group-operation", Method::GET, &path, &params),
            &Value::Null,
        )
    }

    /// Sends `method` for the group `g` as [`group_at`] does, with the providers' resources that
    /// `resources` reports.
    fn group_holding(
        groups: &Groups,
        clock: &ServiceClock,
        resources: &Resources,
        method: Method,
    ) -> Response {
        let route = match method {
            Method::HEAD => "group-check",
            Method::DELETE => "group-delete",
            _ => "group-get",
        };
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("resourceGroupName", "g".to_owned()),
        ];
        let path = format!("/subscriptions/{SUB}/resourcegroups/g");
        at_holding(
            groups,
            clock,
            resources,
            (route, method, &path, &params),
            &Value::Null,
        )
    }

    /// A resource another provider keeps in the group `g`.
    const THING: &str = "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/g/providers/Test.Provider/things/t";

    /// The instance's resource index, with `groups` registered as scopes over `clock`.
    fn governed(groups: &Groups, clock: &ServiceClock) -> Resources {
        let resources = Resources::default();
        resources.govern("resourceGroups", groups.scopes(clock.clone()));
        resources
    }

    /// Asks `gate`, as another provider does, whether an accepted `method` on the Resource
    /// Manager to `path` on `plane` goes on, and returns the refusal if it doesn't.
    fn provider_asks(gate: &Gate, plane: Plane, method: Method, path: &str) -> Option<Response> {
        let request: Request = azure_double_provider::http::Request::builder()
            .method(method)
            .uri(format!("{path}?api-version=2023-07-01"))
            .body(Vec::new().into())
            .expect("a valid request");
        match gate.decide(Ask {
            plane,
            host: Host::ResourceManager,
            request: &request,
            action: "Test.Provider/things/write",
            scope: path,
            verdict: Verdict::Accepted(Principal::verified(
                "o".to_owned(),
                Some(TENANT.to_owned()),
            )),
        }) {
            Decision::Allow { .. } => None,
            Decision::Deny { response, reason } => {
                if response.status() == StatusCode::CONFLICT {
                    assert!(matches!(reason, Reason::Scope), "{reason:?}");
                }
                Some(response)
            }
        }
    }

    /// A service clock stopped at its current instant, and that instant.
    fn stopped() -> (ServiceClock, std::time::SystemTime) {
        let clock = ServiceClock::new();
        let start = clock.stop(None).expect("a new clock stops").reading.instant;
        (clock, start)
    }

    /// The `Location` of a delete answer.
    fn location(answer: &Response) -> String {
        answer.headers()[LOCATION]
            .to_str()
            .expect("a text header")
            .to_owned()
    }

    /// A delete is `202` with a `Location` built from the seeded operation ID. Until the service
    /// clock reaches the delete's end, the group reads as `Deleting`, a write is `409`, a check
    /// and a second delete are `501`, and each poll is `202` with the same `Location` and no
    /// `Retry-After`. From that instant each poll is `200` and the group is gone; a create makes
    /// it again.
    #[test]
    fn a_delete_finishes_on_the_service_clock_alone() {
        let groups = Groups::with_seed(7);
        let (clock, start) = stopped();
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
        let deleted = group_at(&groups, &clock, Method::DELETE, &Value::Null);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        assert!(deleted.body().is_empty());
        let link = location(&deleted);
        assert_eq!(
            link,
            format!(
                "https://localhost:7401/subscriptions/{SUB}/operationresults/{}?{VERSION}",
                Randomness::guid_at(7, 0)
            )
        );

        let read = group_at(&groups, &clock, Method::GET, &Value::Null);
        assert_eq!(body(&read)["properties"]["provisioningState"], "Deleting");
        let write = group_at(&groups, &clock, Method::PUT, &westus());
        assert_eq!(write.status(), StatusCode::CONFLICT);
        assert_eq!(
            body(&write),
            json!({"error": {"code": "ResourceGroupBeingDeleted", "message":
                "The resource group 'g' is in deprovisioning state and cannot perform this \
                 operation."}})
        );
        let checked = group_at(&groups, &clock, Method::HEAD, &Value::Null);
        assert_eq!(checked.status(), StatusCode::NOT_IMPLEMENTED);
        assert!(checked.body().is_empty());
        let again = group_at(&groups, &clock, Method::DELETE, &Value::Null);
        assert_eq!(again.status(), StatusCode::NOT_IMPLEMENTED);
        for _ in 0..2 {
            let running = poll_at(&groups, &clock, &link);
            assert_eq!(running.status(), StatusCode::ACCEPTED);
            assert_eq!(location(&running), link);
            assert!(running.headers().get("retry-after").is_none());
            assert!(running.body().is_empty());
        }

        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        for _ in 0..2 {
            let done = poll_at(&groups, &clock, &link);
            assert_eq!(done.status(), StatusCode::OK);
            assert!(done.headers().get(LOCATION).is_none());
            assert!(done.body().is_empty());
        }
        assert_eq!(
            group_at(&groups, &clock, Method::GET, &Value::Null).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            group_at(&groups, &clock, Method::HEAD, &Value::Null).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            group_at(&groups, &clock, Method::DELETE, &Value::Null).status(),
            StatusCode::NOT_IMPLEMENTED
        );
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
    }

    /// A delete that service time has finished stays finished when the clock moves back before
    /// its end, as the clock contract keeps completed effects, even when no request read the
    /// group while the clock was past the end: the group stays gone, its poll stays `200`, and a
    /// create makes the group again. A delete started after the move back waits for its own end.
    #[test]
    fn a_finished_delete_stays_finished_when_the_clock_moves_back() {
        let groups = Groups::with_seed(7);
        let (clock, start) = stopped();
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
        let link = location(&group_at(&groups, &clock, Method::DELETE, &Value::Null));
        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        clock.set(start, None).expect("the clock is set back");

        assert_eq!(poll_at(&groups, &clock, &link).status(), StatusCode::OK);
        assert_eq!(
            group_at(&groups, &clock, Method::GET, &Value::Null).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            group_at(&groups, &clock, Method::HEAD, &Value::Null).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );

        let again = location(&group_at(&groups, &clock, Method::DELETE, &Value::Null));
        assert_eq!(
            poll_at(&groups, &clock, &again).status(),
            StatusCode::ACCEPTED
        );
        let read = group_at(&groups, &clock, Method::GET, &Value::Null);
        assert_eq!(body(&read)["properties"]["provisioningState"], "Deleting");
        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        assert_eq!(poll_at(&groups, &clock, &again).status(), StatusCode::OK);
    }

    /// One resource ID a test provider holds.
    struct Holding(&'static str);

    impl Holdings for Holding {
        fn under(&self, scope: &str) -> Vec<Admission> {
            resources::is_under(self.0, scope)
                .then_some(Admission {
                    confirmed: true,
                    ..Admission::default()
                })
                .into_iter()
                .collect()
        }
    }

    /// A group that holds a resource of any provider, named in any letter case, isn't deleted:
    /// the delete is Azure Double's `501`, which says why, before it marks the group or uses an
    /// operation ID. Once the resource is gone the group deletes, with the first operation ID.
    #[test]
    fn a_group_that_holds_a_resource_is_not_deleted() {
        let groups = Groups::with_seed(7);
        let (clock, _) = stopped();
        let resources = Resources::default();
        resources.register(
            "test",
            Arc::new(Holding(
                "/SUBSCRIPTIONS/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/G/providers/Test.Provider/things/t",
            )),
        );
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("resourceGroupName", "g".to_owned()),
        ];
        let path = format!("/subscriptions/{SUB}/resourcegroups/g");
        let request = ("group-delete", Method::DELETE, path.as_str(), &params[..]);
        let refused = at_holding(&groups, &clock, &resources, request.clone(), &Value::Null);
        assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
        let message = body(&refused)["error"]["message"]
            .as_str()
            .expect("a message")
            .to_owned();
        assert!(
            message.contains("doesn't yet delete a group's resources, so delete them first"),
            "{message}"
        );
        let read = group_at(&groups, &clock, Method::GET, &Value::Null);
        assert_eq!(read.status(), StatusCode::OK);
        assert_eq!(body(&read)["properties"]["provisioningState"], "Succeeded");

        resources.register("test", Arc::new(Holding("/subscriptions/other")));
        let deleted = at_holding(&groups, &clock, &resources, request, &Value::Null);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        assert!(
            location(&deleted).contains(&Randomness::guid_at(7, 0).to_string()),
            "the refused delete used no operation ID"
        );
    }

    /// A call to a route outside [`GroupRoute`](super::GroupRoute) gets Azure Double's `501`, also
    /// when its path gives an existing group.
    #[test]
    fn a_call_to_an_undeclared_route_is_not_emulated() {
        let groups = Groups::default();
        let clock = ServiceClock::new();
        let created = group_at(&groups, &clock, Method::PUT, &westus());
        assert_eq!(created.status(), StatusCode::CREATED);
        let path = format!("/subscriptions/{SUB}/resourcegroups/g");
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("resourceGroupName", "g".to_owned()),
        ];
        let answer = at(
            &groups,
            &clock,
            "undeclared",
            Method::GET,
            &path,
            &params,
            &Value::Null,
        );
        assert_eq!(answer.status(), StatusCode::NOT_IMPLEMENTED);
        assert_eq!(body(&answer)["error"]["code"], "NotImplemented");
    }

    /// A delete asks for the delete action on the group's scope, and a poll for the operation
    /// read action on the subscription's scope. A poll of an operation the subscription didn't
    /// start is `501`.
    #[test]
    fn a_delete_and_its_poll_ask_for_their_actions() {
        let groups = Groups::with_seed(7);
        let (clock, _) = stopped();
        let _ = group_at(&groups, &clock, Method::PUT, &westus());
        let (sender, asked) = mpsc::channel();
        let gate = Gate::new(Arc::new(Records(sender)));
        let deleted = send(&groups, &gate, &Method::DELETE, "g", &Value::Null);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        let _ = poll_at(&groups, &clock, &location(&deleted));
        let unknown = format!("x/operationresults/{}?", Randomness::guid_at(8, 0));
        assert_eq!(
            poll_at(&groups, &clock, &unknown).status(),
            StatusCode::NOT_IMPLEMENTED
        );
        let first: Vec<_> = asked.try_iter().collect();
        assert_eq!(
            first,
            [(
                "Microsoft.Resources/subscriptions/resourceGroups/delete".to_owned(),
                format!("/subscriptions/{SUB}/resourceGroups/g")
            )]
        );
        let (sender, asked) = mpsc::channel();
        let gate = Gate::new(Arc::new(Records(sender)));
        let params = [
            ("subscriptionId", SUB.to_owned()),
            ("operationId", "x".to_owned()),
        ];
        let request: Request = azure_double_provider::http::Request::builder()
            .uri(format!("/subscriptions/{SUB}/operationresults/x?{VERSION}"))
            .body(Vec::new().into())
            .expect("a valid request");
        let origins = origins();
        let call = Call::new("group-operation", &params, &request, &origins, &gate);
        let _ = groups.handle(&call, &directory("Enabled"), &clock, &Resources::default());
        assert_eq!(
            asked.try_iter().collect::<Vec<_>>(),
            [(
                "Microsoft.Resources/subscriptions/operationresults/read".to_owned(),
                format!("/subscriptions/{SUB}")
            )]
        );
    }

    /// While a group's delete is in progress, the gate turns the authorizer's approval of a
    /// Resource Manager `PUT` to a resource in it, named in any letter case or encoding, into
    /// `409 ResourceGroupBeingDeleted` with the gateway's failure cause, before any provider
    /// writes. A write before the delete, after its end, to the group itself, on the data plane,
    /// or by another method isn't the scope's to refuse, and an authorizer's refusal stands.
    #[test]
    fn a_write_into_a_group_being_deleted_is_refused_at_the_gate() {
        let groups = Groups::with_seed(7);
        let (clock, start) = stopped();
        let resources = governed(&groups, &clock);
        let gate = Gate::new(Arc::new(Standard)).with_resources(resources.clone());
        let put = |path: &str| provider_asks(&gate, Plane::Control, Method::PUT, path);
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
        assert!(
            put(THING).is_none(),
            "a group without a delete refuses nothing"
        );
        let deleted = group_holding(&groups, &clock, &resources, Method::DELETE);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);

        for path in [
            THING.to_owned(),
            THING.replace("/g/", "/G/"),
            THING.replace("/g/", "/%67/"),
            THING.replace("resourceGroups", "RESOURCEGROUPS"),
            format!("{THING}/children/c"),
        ] {
            let refused = put(&path).unwrap_or_else(|| panic!("{path} is refused"));
            assert_eq!(refused.status(), StatusCode::CONFLICT, "{path}");
            assert_eq!(refused.headers()["x-ms-failure-cause"], "gateway");
            let name = if path.contains("/G/") { "G" } else { "g" };
            assert_eq!(
                body(&refused),
                json!({"error": {"code": "ResourceGroupBeingDeleted", "message": format!(
                    "The resource group '{name}' is in deprovisioning state and cannot perform \
                     this operation.")}})
            );
        }
        let group = format!("/subscriptions/{SUB}/resourceGroups/g");
        assert!(
            put(&group).is_none(),
            "the group's own write is Resource Manager's"
        );
        assert!(put(&format!("{group}/providers/Test.Provider")).is_none());
        assert!(provider_asks(&gate, Plane::Data, Method::PUT, THING).is_none());
        assert!(provider_asks(&gate, Plane::Control, Method::GET, THING).is_none());
        let refusing = Gate::new(Arc::new(RefusesEverything)).with_resources(resources);
        let own = provider_asks(&refusing, Plane::Control, Method::PUT, THING)
            .expect("the authorizer refuses");
        assert_eq!(own.status(), StatusCode::IM_A_TEAPOT);

        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        assert!(put(THING).is_none(), "a finished delete refuses nothing");
        assert_eq!(
            group_at(&groups, &clock, Method::GET, &Value::Null).status(),
            StatusCode::NOT_FOUND
        );
    }

    /// A create that its gate admitted before a delete started commits while the delete runs.
    /// When service time reaches the delete's end, the group still holds the resource, so the
    /// delete doesn't succeed: its poll is the `501` of a group that holds resources, and the
    /// group stays as it was, readable, checkable and listed. The outcome is recorded once: it
    /// stays when the clock moves back and after the resource goes, and a new delete then
    /// deletes the group.
    #[test]
    fn a_delete_that_a_committed_create_overlaps_keeps_the_group() {
        let groups = Groups::with_seed(7);
        let (clock, start) = stopped();
        let resources = governed(&groups, &clock);
        let gate = Gate::new(Arc::new(Standard)).with_resources(resources.clone());
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
        assert!(
            provider_asks(&gate, Plane::Control, Method::PUT, THING).is_none(),
            "the create is admitted before the delete"
        );
        let deleted = group_holding(&groups, &clock, &resources, Method::DELETE);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        let link = location(&deleted);
        // The admitted create commits while the delete runs.
        resources.register("test", Arc::new(Holding(THING)));
        assert_eq!(
            poll_holding(&groups, &clock, &resources, &link).status(),
            StatusCode::ACCEPTED
        );

        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        let kept = || {
            for _ in 0..2 {
                let refused = poll_holding(&groups, &clock, &resources, &link);
                assert_eq!(refused.status(), StatusCode::NOT_IMPLEMENTED);
                let message = body(&refused)["error"]["message"]
                    .as_str()
                    .expect("a message")
                    .to_owned();
                assert!(message.contains(super::HOLDS), "{message}");
            }
            let read = group_holding(&groups, &clock, &resources, Method::GET);
            assert_eq!(read.status(), StatusCode::OK);
            assert_eq!(body(&read)["properties"]["provisioningState"], "Succeeded");
            assert_eq!(
                group_holding(&groups, &clock, &resources, Method::HEAD).status(),
                StatusCode::NO_CONTENT
            );
        };
        kept();
        assert_eq!(
            body(&list(
                &groups,
                &Gate::new(Arc::new(LetsRefusalsThrough)),
                ""
            ))["value"][0]["name"],
            "g"
        );
        clock.set(start, None).expect("the clock is set back");
        kept();

        resources.register("test", Arc::new(Holding("/subscriptions/other")));
        let refused = poll_holding(&groups, &clock, &resources, &link);
        assert_eq!(
            refused.status(),
            StatusCode::NOT_IMPLEMENTED,
            "the outcome stays"
        );
        let again = location(&group_holding(&groups, &clock, &resources, Method::DELETE));
        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        assert_eq!(
            poll_holding(&groups, &clock, &resources, &again).status(),
            StatusCode::OK
        );
        assert_eq!(
            group_holding(&groups, &clock, &resources, Method::GET).status(),
            StatusCode::NOT_FOUND
        );
    }

    /// A write's resource is admitted from its publish on, and readable once the write confirmed it.
    /// A deleted group's resource is neither, even in a group created again with the same name.
    #[test]
    fn a_resource_is_admitted_before_it_is_readable_and_not_after_its_group_goes() {
        let groups = Groups::with_seed(7);
        let (clock, start) = stopped();
        let resources = governed(&groups, &clock);
        group_at(&groups, &clock, Method::PUT, &westus());
        let read = |admission: &Admission| {
            (
                resources.admits(THING, admission),
                resources.reachable(THING, admission),
            )
        };
        let confirmed = |admission: Admission| Admission {
            confirmed: true,
            ..admission
        };
        let kept = resources
            .commit(
                THING,
                |admission| {
                    assert_eq!(read(&admission), (true, false), "published");
                    (admission, admission)
                },
                |admission| {
                    let sealed = confirmed(*admission);
                    assert_eq!(read(&sealed), (true, false), "the group isn't told yet");
                    sealed
                },
                |_| panic!("a write the group admits isn't taken back"),
            )
            .expect("committed");
        assert_eq!(read(&kept), (true, true), "committed");

        let deleted = group_holding(&groups, &clock, &resources, Method::DELETE);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        assert_eq!(read(&kept), (false, false), "the group is gone");
        group_at(&groups, &clock, Method::PUT, &westus());
        assert_eq!(read(&kept), (false, false), "the group is another one");
    }

    /// A delete that a store refuses leaves no operation behind: a poll of the ID it used is the
    /// `501` of an operation the subscription didn't start.
    #[test]
    fn a_refused_delete_leaves_no_operation() {
        let groups = Groups::with_seed(7);
        let (clock, _) = stopped();
        assert_eq!(
            group_at(&groups, &clock, Method::DELETE, &Value::Null).status(),
            StatusCode::NOT_IMPLEMENTED
        );
        let unused = format!("x/operationresults/{}?", Randomness::guid_at(7, 0));
        let polled = poll_at(&groups, &clock, &unused);
        assert_eq!(polled.status(), StatusCode::NOT_IMPLEMENTED);
        let message = body(&polled)["error"]["message"]
            .as_str()
            .expect("a message")
            .to_owned();
        assert!(message.contains("didn't start"), "{message}");
    }

    type Hook = Box<dyn FnOnce()>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// The group store's yield point: runs the armed request once, at the first point reached.
    fn interleave() {
        if let Some(then) = HOOK.with(|hook| hook.borrow_mut().take()) {
            then();
        }
    }

    /// Runs `then` at the next yield point of the group store.
    fn arm(then: impl FnOnce() + 'static) {
        HOOK.with(|hook| *hook.borrow_mut() = Some(Box::new(then)));
    }

    /// A delete marks the group between a create's read and its write. The write fails on the
    /// version it read, and the create's next pass is `409`. The delete's operation is `202`
    /// until its end on the service clock, then `200`.
    #[test]
    fn a_create_that_a_delete_overtakes_is_refused() {
        let groups = Rc::new(Groups::with_yield_point(interleave));
        let (clock, start) = stopped();
        let clock = Rc::new(clock);
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
        let delete = Rc::new(RefCell::new(None));
        let (during, at_clock, started) =
            (Rc::clone(&groups), Rc::clone(&clock), Rc::clone(&delete));
        arm(move || {
            *started.borrow_mut() =
                Some(group_at(&during, &at_clock, Method::DELETE, &Value::Null));
        });
        let update = group_at(&groups, &clock, Method::PUT, &westus());
        assert_eq!(update.status(), StatusCode::CONFLICT);
        assert_eq!(body(&update)["error"]["code"], "ResourceGroupBeingDeleted");
        let deleted = delete
            .borrow_mut()
            .take()
            .expect("the delete ran during the create");
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        let link = location(&deleted);
        assert_eq!(
            poll_at(&groups, &clock, &link).status(),
            StatusCode::ACCEPTED
        );
        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        assert_eq!(poll_at(&groups, &clock, &link).status(), StatusCode::OK);
    }

    /// An update lands between a delete's read and its mark. The mark fails on the version it
    /// read, the delete's next pass marks the updated group, and its operation is `202`, then
    /// `200` at its end, when the group is gone.
    #[test]
    fn a_delete_that_an_update_overtakes_marks_the_updated_group() {
        let groups = Rc::new(Groups::with_yield_point(interleave));
        let (clock, start) = stopped();
        let clock = Rc::new(clock);
        assert_eq!(
            group_at(&groups, &clock, Method::PUT, &westus()).status(),
            StatusCode::CREATED
        );
        let update = Rc::new(RefCell::new(None));
        let (during, at_clock, updated) =
            (Rc::clone(&groups), Rc::clone(&clock), Rc::clone(&update));
        arm(move || {
            let tagged = json!({"location": "westus", "tags": {"a": "b"}});
            *updated.borrow_mut() = Some(group_at(&during, &at_clock, Method::PUT, &tagged));
        });
        let deleted = group_at(&groups, &clock, Method::DELETE, &Value::Null);
        assert_eq!(deleted.status(), StatusCode::ACCEPTED);
        let updated = update
            .borrow_mut()
            .take()
            .expect("the update ran during the delete");
        assert_eq!(updated.status(), StatusCode::OK);
        let read = group_at(&groups, &clock, Method::GET, &Value::Null);
        assert_eq!(body(&read)["tags"], json!({"a": "b"}));
        assert_eq!(body(&read)["properties"]["provisioningState"], "Deleting");
        let link = location(&deleted);
        assert_eq!(
            poll_at(&groups, &clock, &link).status(),
            StatusCode::ACCEPTED
        );
        clock
            .set(start + super::DELETE_DELAY, None)
            .expect("the clock is set");
        assert_eq!(poll_at(&groups, &clock, &link).status(), StatusCode::OK);
        assert_eq!(
            group_at(&groups, &clock, Method::GET, &Value::Null).status(),
            StatusCode::NOT_FOUND
        );
    }
}
