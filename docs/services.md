# Services

Each row names an emulated service, its status, the listener that receives its requests, and its operations matrix.

## Emulated Services

| Service | Status | Listener | Operations |
|---|---|---|---|
| Azure App Configuration (key-values data plane) | Not implemented: its provider serves no routes, so the listener answers `501`. Missing: key-values, Microsoft Entra bearer sign-in, HMAC access-key authentication, snapshots, feature flags, replicas and the Resource Manager resource type `Microsoft.AppConfiguration/configurationStores` | Opt-in App Configuration listener (`--app-configuration-port` or `--app-configuration-origin`) | [Default ports](start-azure-double.md#default-ports) |
| [Azure DevOps](services/azure-devops/README.md) | Local client compatibility only; not reference-validated | Opt-in DevOps listener (`--devops-port` or `--devops-origin`) | [Operation coverage](services/azure-devops/operations.md) |
| Azure Key Vault (vault data plane) | Partially implemented: the secrets data plane, at the listener's own address and at the [local endpoint of each vault created through Resource Manager](services/key-vault/vaults.md) | Key Vault listener, at the loopback vault address Azure Double reports (for example `http://localhost:7404/`, the default; the port is an example, not a fixed value), or `<vault>.vault.<suffix>` under [Azure Double's own cloud](start-azure-double.md#choose-the-addressing) | [Operation coverage](services/key-vault/README.md#operation-coverage) |
| Azure Storage (Blob Storage data plane) | Not implemented: its provider serves no routes, so the listener answers `501`. Missing: containers and blobs, Shared Key and shared access signature (SAS) authorization, Microsoft Entra bearer sign-in, the Resource Manager resource type `Microsoft.Storage/storageAccounts`, Queue Storage, Table Storage and Azure Files | Opt-in Blob Storage listener (`--blob-port` or `--blob-origin`) | [Default ports](start-azure-double.md#default-ports) |
| Microsoft Entra ID authority (sign-in, tokens, discovery and sign-out) | Partially implemented: the flows that the authority page describes | Authority listener, port 7402 | [Microsoft Entra ID authority](services/entra/README.md) |
| Microsoft Graph (v1.0 directory reads and membership checks) | Partially implemented: the directory reads that the Graph page describes | Microsoft Graph listener, port 7403 | [Microsoft Graph](services/graph/README.md) |
| Managed identity (IMDS and App Service token endpoints) | Not implemented: no provider serves its token routes, so the listener answers `501` to every path it doesn't check first | Managed identity listener, at the origin that `--managed-identity-origin` names | [Run the managed identity listener](start-azure-double.md#run-the-managed-identity-listener) |
| Azure Resource Manager | Partially implemented: cloud discovery; the subscription list, the subscription read by ID and the tenant list at api-versions `2022-12-01`, `2021-01-01` and `2016-06-01`, which check the token's tenant but not role assignments, with only the token's tenant in the tenant list; resource-group create, read, existence check and list with a tag filter at api-version `2024-11-01`; and three Key Vault vault operations, [Vaults - Create Or Update, Vaults - Get and Vaults - Delete](services/key-vault/vaults.md). Other resource operations return `501` | Resource Manager listener, port 7401 | [Register a local cloud](services/arm/README.md), [list subscriptions](services/arm/README.md#list-subscriptions), [read a subscription](services/arm/README.md#read-a-subscription), [list tenants](services/arm/README.md#list-tenants), [create and read resource groups](services/arm/README.md#create-and-read-resource-groups), [list resource groups](services/arm/README.md#list-resource-groups) and [create a vault](services/key-vault/vaults.md) |
| Azure Monitor Activity Log | Partially implemented: records served Resource Manager writes | `azure-double monitor activity-log list` and the management API | [Operation coverage](providers/monitor/README.md#operation-coverage) |

## Not emulated

- Azure RBAC: no provider emulates it. Azure Double has no role definitions, role assignments at any scope, scope inheritance or deny assignments. Key Vault's `grants` emulate its access-policy model.
- Regions: no provider has a region concept or a regional endpoint.
