# One control plane for resource providers

In this proposed design, providers expose resources through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) (ARM). A service implements its resource behavior once. A request from a deployment goes through the same ARM checks as a direct request from a client.

ARM is the control plane for Azure resource operations. Providers declare the resource types and operations they serve on the shared [Resource Manager listener](../providers.md#hosts). A test can also prepare its local environment directly, without making any ARM requests.

## Start a focused test

A fresh environment has a default tenant and subscription, separate synthetic administrator, contributor and reader identities with their role assignments, and a default resource group in a default region. Each enabled provider supplies a default resource in that group. A test can use a provider's data plane immediately. The default identities still need the permissions each operation requires.

For example, a test reads a synthetic secret from the default vault with an identity that has permission to read it. The test needs no import, resource group creation or vault deployment. A test of vault creation instead sends a `PUT` through ARM for a different vault.

## Save and restore an environment

The test harness exports the whole local environment as one consistent snapshot. It includes the tenant, identities, assignments, resource hierarchy, provider data, pending operations and [ambient overrides](ambient-conditions.md#defaults-and-overrides). Import validates the snapshot and its references before replacing the destination's [state](state-store.md#decision). A failed import leaves the destination unchanged.

Restore preserves local resource IDs, relationships and explicit empty collections. It neither adds missing defaults nor replays ARM requests. Both paths populate the same provider state. Subsequent application calls use the normal authorization checks. The [rules for importing Azure exports](values.md) still apply to data from outside the local environment.

## Register a type

The [provider contract](../../crates/azure-double-provider/src/lib.rs) defines HTTP routes and the Resource Manager host. The proposed extension lets a provider declare a namespace and type, supported scopes and API versions, and a handler for each supported operation. Each operation specifies its method, path, access action and response contract, including any polling behavior. At startup ARM rejects ambiguous registrations and identifies both providers. A type without a handler for an operation cannot report success for it.

For example, [Azure Key Vault](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update?view=rest-keyvault-keyvault-2024-11-01) declares `Microsoft.KeyVault/vaults` at resource group scope. A `PUT` targets `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}`. ARM derives the vault ID from the path.

## Follow a request

1. ARM matches the scope, resource type, method and API version. It distinguishes a collection list from an individual read. It passes the original resource name to the handler.
2. ARM authenticates the caller and checks [Azure role-based access control](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview) for the declared action at that scope, including inherited assignments. It evaluates applicable [Azure Policy deny rules in Resource Manager mode](https://learn.microsoft.com/en-us/azure/governance/policy/concepts/effect-deny) on creates and updates. Either denial returns `403` before the handler runs. A list exposes only resources the caller can read.
3. The provider validates service-specific fields and reads or changes its own state. The same state supplies create, read, update, delete and list results. For a paged list, ARM preserves the scope, filters and API version in each local `nextLink`. For a vault, the local vault URI reaches that vault's data plane. A different vault name cannot select its secrets. Data-plane permissions remain separate.
4. For a [long-running operation](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations), ARM tracks the operation separately from its resource. It returns the status, `Azure-AsyncOperation` or `Location` URL and retry interval the operation specifies. Polling uses the [local origin](../providers.md#hosts), checks access and reports progress or the terminal result without repeating the write. Acceptance alone never means success.

## How to check the boundary

Register a test type without editing the server or ARM code. With networking off, use a released management client to create, read, update, list and delete a resource. Follow the returned polling URL through completion and confirm the resource disappears. Repeat a write without the required role, then with the role but a denied location. In each case, check the distinct ARM error, zero provider calls and unchanged state. Send the same denied write through a deployment and check its operation result too.

Start each provider in a fresh environment. Use a released data-plane client to read its default resource without an import or an ARM call. Verify that a reader cannot update the resource through ARM.

Change a resource and its permissions, export the environment, and import it into a separate instance. Check that both clients see the same IDs, values and access decisions as before export. Verify that setup sends no ARM requests, that a deleted resource stays absent and that an invalid snapshot leaves the restored state intact.
