# Services

## Emulated Services

Each row names an emulated service, its status, the listener that receives its requests, and its operations. A service's page describes how it differs from Azure. [Default ports](start-azure-double.md#default-ports) gives the port and options of each listener except the [managed identity listener](start-azure-double.md#run-the-managed-identity-listener), which `--managed-identity-origin` turns on.

| Service | Status | Listener | Operations |
|---|---|---|---|
| [Azure App Configuration](services/app-configuration/README.md) | Not implemented: the listener answers `501` | App Configuration, off unless selected | None |
| [Azure DevOps](services/azure-devops/README.md) | Local client compatibility only; not reference-validated | Azure DevOps, off unless selected | [Operation coverage](services/azure-devops/operations.md) |
| [Azure Key Vault](services/key-vault/README.md) | Partially implemented: the secrets data plane, and [vaults created through Resource Manager](services/key-vault/vaults.md) | Key Vault | [Operation coverage](services/key-vault/README.md#operation-coverage) |
| [Azure Storage](services/storage/README.md) | Partially implemented: queues and messages, containers and block blobs, and the [storage accounts](services/storage/README.md#storage-accounts) that hold them | Blob Storage and Queue Storage, each off unless selected | [Operation coverage](services/storage/README.md#coverage) |
| [Microsoft Entra ID authority](services/entra/README.md) | Partially implemented: sign-in, tokens, discovery and sign-out | Sign-in authority | [Local coverage](services/entra/README.md#local-coverage) |
| [Microsoft Graph](services/graph/README.md) | Partially implemented: v1.0 directory reads and membership checks | Microsoft Graph | [Coverage](services/graph/README.md#coverage) |
| [Managed identities](services/managed-identity/README.md) | Not implemented: the listener checks request headers but issues no tokens | Managed identity, off unless `--managed-identity-origin` names its origin | None |
| [Azure Resource Manager](services/arm/README.md) | Partially implemented: cloud discovery, subscriptions, tenants, resource groups, [Key Vault vaults](services/key-vault/vaults.md) and [storage accounts](services/storage/README.md#storage-accounts). Other resource operations return `501` | Resource Manager | [Coverage](services/arm/README.md#coverage) |
| Azure Monitor Activity Log | Partially implemented: records served Resource Manager writes | `azure-double monitor activity-log list` and the management API | [Operation coverage](providers/monitor/README.md#operation-coverage) |

## API Coverage

The table counts the REST operations that Azure Double implements in each API it pins a specification for. Each row is one specification file, and its count covers that file alone. The specification version is the file's own version. It can differ from the API versions that the service accepts, which the service's page gives. An operation counts as implemented when a route answers it and an HTTP test sends it, as [cargo xtask coverage](xtask.md#cargo-xtask-coverage) describes. The count makes no claim about how closely the answer matches Azure or whether a released client was tested; the service's page covers both.

<!-- coverage:start -->
| Service | API | Surface | Specification version | Implemented operations |
|---|---|---|---|---|
| [Azure Resource Manager](services/arm/README.md) | [Subscriptions](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json) | Resource Manager | 2022-12-01 | 3 of 7 |
| [Azure Key Vault](services/key-vault/README.md) | [Secrets](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) | Data plane | 2026-04-01 | 12 of 12 |
| [Azure Key Vault](services/key-vault/README.md) | [Key Vault](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) | Resource Manager | 2026-05-15 | 3 of 48 |
| [Azure Storage](services/storage/README.md) | [Queue Storage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json) | Data plane | 2026-04-06 | 11 of 17 |
| [Azure Storage](services/storage/README.md) | [Blob Storage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json) | Data plane | 2026-04-06 | 8 of 69 |
<!-- coverage:end -->

A service without a pinned specification has no row, and an operation that Azure Double serves outside the pinned files isn't counted. Neither is one whose ID more than one of a service's pinned files define, because the ID doesn't say which file it belongs to.

## Not emulated

- Azure RBAC: no provider emulates it. Azure Double has no role definitions, role assignments at any scope, scope inheritance or deny assignments. Key Vault's `grants` emulate its access-policy model.
- Regions: no provider has a region concept or a regional endpoint.
