# One control plane for resource providers

In this proposed design, providers expose resources through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) (ARM). A service implements its resource behavior once. A request from a deployment goes through the same ARM checks as a direct request from a client.

**Decision for review:** Should each provider declare the resource types and operations it serves, with ARM as the only entry point for those control-plane operations? Adding a type to the shared [Resource Manager listener](../providers.md#hosts) does not require another listener or a service-specific branch in the server.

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
