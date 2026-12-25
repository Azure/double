# Services

## Emulated Services

Each row names an emulated service, its status, the listener that receives its requests, and its operations. A service's page describes how it differs from Azure. [Default ports](start-azure-double.md#default-ports) gives the port and options of each listener except the [managed identity listener](start-azure-double.md#run-the-managed-identity-listener), which `--managed-identity-origin` turns on, and the Event Hubs and Service Bus listeners, whose rows name their options.

| Service | Status | Listener | Operations |
|---|---|---|---|
| [Azure App Configuration](services/app-configuration/README.md) | Not implemented: the listener answers `501` | App Configuration, off unless selected | None |
| [Azure Compute](services/compute/README.md) | Partially implemented: create, replace, read, list and delete Uniform virtual machine scale sets | Resource Manager | [Operation coverage](services/compute/README.md#coverage) |
| [Azure DevOps](services/azure-devops/README.md) | Local client compatibility only; not reference-validated | Azure DevOps, off unless selected | [Operation coverage](services/azure-devops/operations.md) |
| [Azure Event Hubs](services/event-hubs/README.md) | Partially implemented: publishing events and reading them by partition over AMQP 1.0, and the namespaces, event hubs and consumer groups that hold them | Resource Manager; Event Hubs, off unless `--event-hubs-port` or `--event-hubs-origin` selects it | [Coverage](services/event-hubs/README.md#coverage) |
| [Azure Key Vault](services/key-vault/README.md) | Partially implemented: the secrets data plane, and [vaults created through Resource Manager](services/key-vault/vaults.md) | Key Vault; Resource Manager for the vaults | [Operation coverage](services/key-vault/README.md#operation-coverage) |
| [Azure Service Bus](services/service-bus/README.md) | Partially implemented: messages in queues and topics over AMQP 1.0, and the namespaces, queues, topics, subscriptions and rules that hold and route them | Resource Manager; Service Bus, off unless `--service-bus-port` or `--service-bus-origin` selects it | [Coverage](services/service-bus/README.md#coverage) |
| [Azure Storage](services/storage/README.md) | Partially implemented: queues and messages, containers and block blobs, tables and entities, and the [storage accounts](services/storage/README.md#storage-accounts) that hold them | Resource Manager; Blob Storage, Queue Storage and Table Storage, each off unless selected | [Operation coverage](services/storage/README.md#coverage), [Table operations](services/storage/README.md#use-table-storage-in-azure-double) |
| [Microsoft Entra ID authority](services/entra/README.md) | Partially implemented: sign-in, tokens, discovery and sign-out | Sign-in authority | [Local coverage](services/entra/README.md#local-coverage) |
| [Microsoft Graph](services/graph/README.md) | Partially implemented: v1.0 directory reads and membership checks | Microsoft Graph | [Coverage](services/graph/README.md#coverage) |
| [Managed identities](services/managed-identity/README.md) | Not implemented: the listener checks request headers but issues no tokens | Managed identity, off unless `--managed-identity-origin` names its origin | None |
| [Azure Resource Manager](services/arm/README.md) | Partially implemented: cloud discovery, subscriptions and their locations, tenants, resource groups, [scale sets](services/compute/README.md), [Key Vault vaults](services/key-vault/vaults.md), [storage accounts](services/storage/README.md#storage-accounts), and [Event Hubs](services/event-hubs/README.md) and [Service Bus](services/service-bus/README.md) namespaces. Other resource operations return `501` | Resource Manager | [Coverage](services/arm/README.md#coverage) |
| Azure Monitor Activity Log | Partially implemented: records served Resource Manager writes | `azure-double monitor activity-log list` and the management API | [Operation coverage](providers/monitor/README.md#operation-coverage) |

## API Coverage

The table counts the REST operations that Azure Double implements in each API it pins a specification for. Each row is one specification file, and its count covers that file alone. The specification version is the file's own version. It can differ from the API versions that the service accepts, which the service's page gives. An operation counts as implemented when a route answers it and an HTTP test sends it, as [cargo xtask coverage](xtask.md#cargo-xtask-coverage) describes. The count makes no claim about how closely the answer matches Azure or whether a released client was tested; the service's page covers both.

<!-- coverage:start -->
| Service | API | Surface | Specification version | Implemented operations |
|---|---|---|---|---|
| [Azure Resource Manager](services/arm/README.md) | [Subscriptions](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json) | Resource Manager | 2022-12-01 | 4 of 7 |
| [Azure Key Vault](services/key-vault/README.md) | [Secrets](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) | Data plane | 2026-04-01 | 12 of 12 |
| [Azure Key Vault](services/key-vault/README.md) | [Key Vault](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) | Resource Manager | 2026-05-15 | 3 of 48 |
| [Azure Storage](services/storage/README.md) | [Queue Storage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json) | Data plane | 2026-04-06 | 11 of 17 |
| [Azure Storage](services/storage/README.md) | [Blob Storage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json) | Data plane | 2026-04-06 | 8 of 69 |
| [Azure Service Bus](services/service-bus/README.md) | [Service Bus](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json) | Resource Manager | 2026-01-01 | 22 of 70 |
| [Azure Event Hubs](services/event-hubs/README.md) | [Eventhub](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json) | Resource Manager | 2026-01-01 | 10 of 68 |
| [Azure Compute](services/compute/README.md) | [Compute](https://github.com/Azure/azure-rest-api-specs/blob/3afe65f7239e0e1f26202c75d960266adddb1eeb/specification/compute/resource-manager/Microsoft.Compute/Compute/stable/2026-03-01/ComputeRP.json) | Resource Manager | 2026-03-01 | 4 of 195 |
<!-- coverage:end -->

A service without a pinned specification has no row, and an operation that Azure Double serves outside the pinned files isn't counted. Neither is one whose ID more than one of a service's pinned files define, because the ID doesn't say which file it belongs to.

## Not emulated

- Azure RBAC: no provider emulates it. Azure Double has no role definitions, role assignments at any scope, scope inheritance or deny assignments. Key Vault's `grants` emulate its access-policy model.
- Regions: Resource Manager lists the public regions, but no provider has a regional endpoint or a zonal resource.
