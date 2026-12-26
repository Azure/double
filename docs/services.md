# Services

## Emulated Services

Each row names an emulated service, its status, the listener that receives its requests, and its operations matrix.

| Service | Status | Listener | Operations |
|---|---|---|---|
| Azure App Configuration (key-values data plane) | Not implemented: its provider serves no routes, so the listener answers `501`. Missing: key-values, Microsoft Entra bearer sign-in, HMAC access-key authentication, snapshots, feature flags, replicas and the Resource Manager resource type `Microsoft.AppConfiguration/configurationStores` | Opt-in App Configuration listener (`--app-configuration-port` or `--app-configuration-origin`) | [Default ports](start-azure-double.md#default-ports) |
| [Azure DevOps](services/azure-devops/README.md) | Local client compatibility only; not reference-validated | Opt-in DevOps listener (`--devops-port` or `--devops-origin`) | [Operation coverage](services/azure-devops/operations.md) |
| Azure Key Vault (vault data plane) | Partially implemented: the secrets data plane, at the listener's own address and at the [local endpoint of each vault created through Resource Manager](services/key-vault/vaults.md) | Key Vault listener, at the loopback vault address Azure Double reports (for example `http://localhost:7404/`, the default; the port is an example, not a fixed value), or `<vault>.vault.<suffix>` under [Azure Double's own cloud](start-azure-double.md#choose-the-addressing) | [Operation coverage](services/key-vault/README.md#operation-coverage) |
| [Azure Storage (Blob Storage and Queue Storage data planes)](services/storage/README.md) | Partially implemented: Queue Storage queues and messages, and Blob Storage containers and block blobs, with Shared Key authorization, for [storage accounts created through Resource Manager](services/storage/README.md#use-queue-storage-in-azure-double). Missing: shared access signature (SAS) authorization, staged block uploads, page and append blobs, Microsoft Entra bearer sign-in, reading, listing and deleting storage accounts, Table Storage and Azure Files | Opt-in Blob Storage listener (`--blob-port` or `--blob-origin`) and Queue Storage listener (`--queue-port` or `--queue-origin`) | [Operation coverage](services/storage/README.md#coverage) |
| Microsoft Entra ID authority (sign-in, tokens, discovery and sign-out) | Partially implemented: the flows that the authority page describes | Authority listener, port 7402 | [Microsoft Entra ID authority](services/entra/README.md) |
| Microsoft Graph (v1.0 directory reads and membership checks) | Partially implemented: the directory reads that the Graph page describes | Microsoft Graph listener, port 7403 | [Microsoft Graph](services/graph/README.md) |
| Managed identity (IMDS and App Service token endpoints) | Not implemented: no provider serves its token routes, so the listener answers `501` to every path it doesn't check first | Managed identity listener, at the origin that `--managed-identity-origin` names | [Run the managed identity listener](start-azure-double.md#run-the-managed-identity-listener) |
| Azure Resource Manager | Partially implemented: cloud discovery; the subscription list, the subscription read by ID and the tenant list at api-versions `2022-12-01`, `2021-01-01` and `2016-06-01`, which check the token's tenant but not role assignments, with only the token's tenant in the tenant list; resource-group create, read, existence check, list with a tag filter and pages, and delete of a group that holds no resources, with its polled operation, at api-version `2024-11-01`; and three Key Vault vault operations, [Vaults - Create Or Update, Vaults - Get and Vaults - Delete](services/key-vault/vaults.md). Other resource operations return `501` | Resource Manager listener, port 7401 | [Register a local cloud](services/arm/README.md), [list subscriptions](services/arm/README.md#list-subscriptions), [read a subscription](services/arm/README.md#read-a-subscription), [list tenants](services/arm/README.md#list-tenants), [create and read resource groups](services/arm/README.md#create-and-read-resource-groups), [list resource groups](services/arm/README.md#list-resource-groups), [delete resource groups](services/arm/README.md#delete-resource-groups) and [create a vault](services/key-vault/vaults.md) |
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
