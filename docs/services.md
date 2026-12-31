# Services

## Emulated Services

Each row names an emulated service, its status, the listener that receives its requests, and its operations. A service's page describes how it differs from Azure. [Default ports](start-azure-double.md#default-ports) gives the port and options of each listener except the [managed identity listener](start-azure-double.md#run-the-managed-identity-listener), which `--managed-identity-origin` turns on, and the Event Hubs and Service Bus listeners, whose rows name their options.

✅ Implemented. 🟡 Partially implemented. ❌ Not implemented.

|  | Service | Status | Listener | Operations |
|---|---|---|---|---|
| 🟡 | [Azure App Configuration](services/app-configuration/README.md) | Key-values with labels, locks and revisions | App Configuration, off unless selected | [Operations](services/app-configuration/README.md#operations) |
| 🟡 | [Azure Compute](services/compute/README.md) | Create, replace, read, list and delete Uniform virtual machine scale sets | Resource Manager | [Operation coverage](services/compute/README.md#coverage) |
| 🟡 | [Azure DevOps](services/azure-devops/README.md) | Local client compatibility only; not reference-validated | Azure DevOps, off unless selected | [Operation coverage](services/azure-devops/operations.md) |
| 🟡 | [Azure Event Hubs](services/event-hubs/README.md) | Publishing events and reading them by partition over AMQP 1.0, and the namespaces, event hubs and consumer groups that hold them | Resource Manager; Event Hubs, off unless `--event-hubs-port` or `--event-hubs-origin` selects it | [Coverage](services/event-hubs/README.md#coverage) |
| 🟡 | [Azure Key Vault](services/key-vault/README.md) | The secrets data plane, and [vaults created through Resource Manager](services/key-vault/vaults.md) | Key Vault; Resource Manager for the vaults | [Operation coverage](services/key-vault/README.md#operation-coverage) |
| 🟡 | [Azure Service Bus](services/service-bus/README.md) | Messages in queues and topics over AMQP 1.0, and the namespaces, queues, topics, subscriptions and rules that hold and route them | Resource Manager; Service Bus, off unless `--service-bus-port` or `--service-bus-origin` selects it | [Coverage](services/service-bus/README.md#coverage) |
| 🟡 | [Azure Storage](services/storage/README.md) | Queues and messages, containers and block blobs, tables and entities, and the [storage accounts](services/storage/README.md#storage-accounts) that hold them | Resource Manager; Blob Storage, Queue Storage and Table Storage, each off unless selected | [Operation coverage](services/storage/README.md#coverage), [Table operations](services/storage/README.md#use-table-storage-in-azure-double) |
| 🟡 | [Microsoft Entra ID authority](services/entra/README.md) | Sign-in, tokens, discovery and sign-out | Sign-in authority | [Local coverage](services/entra/README.md#local-coverage) |
| 🟡 | [Microsoft Graph](services/graph/README.md) | v1.0 directory reads and membership checks | Microsoft Graph | [Coverage](services/graph/README.md#coverage) |
| 🟡 | [Azure Resource Manager](services/arm/README.md) | Cloud discovery, subscriptions and their locations, tenants, resource groups, [scale sets](services/compute/README.md), [Key Vault vaults](services/key-vault/vaults.md), [storage accounts](services/storage/README.md#storage-accounts), and [Event Hubs](services/event-hubs/README.md) and [Service Bus](services/service-bus/README.md) namespaces. Other resource operations return `501` | Resource Manager | [Coverage](services/arm/README.md#coverage) |
| 🟡 | Azure Monitor Activity Log | Records served Resource Manager writes | `azure-double monitor activity-log list` and the management API | [Operation coverage](providers/monitor/README.md#operation-coverage) |
| ❌ | [Managed identities](services/managed-identity/README.md) | The listener checks request headers but issues no tokens | Managed identity, off unless `--managed-identity-origin` names its origin | None |

## API Coverage

The table counts the REST operations that Azure Double implements in each API it pins a specification for. Each row is one specification file, and its count covers that file alone. The specification version is the file's own version. It can differ from the API versions that the service accepts, which the service's page gives. An operation counts as implemented when a route answers it and an HTTP test sends it, as [cargo xtask coverage](xtask.md#cargo-xtask-coverage) describes. The count makes no claim about how closely the answer matches Azure or whether a released client was tested; the service's page covers both.

✅ Implemented. 🟡 Partially implemented. ❌ Not implemented.

<!-- coverage:start -->
|  | Service | API | Surface | Specification version | Implemented operations |
|---|---|---|---|---|---|
| ✅ | [Azure Key Vault](services/key-vault/README.md) | [Secrets](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json) | Data plane | 2026-04-01 | 12 of 12 |
| 🟡 | [Azure Storage](services/storage/README.md) | [Queue Storage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json) | Data plane | 2026-04-06 | 11 of 17 |
| 🟡 | [Azure Resource Manager](services/arm/README.md) | [Subscriptions](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json) | Resource Manager | 2022-12-01 | 4 of 7 |
| 🟡 | [Azure App Configuration](services/app-configuration/README.md) | [App Configuration](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json) | Data plane | 2026-04-01 | 7 of 21 |
| 🟡 | [Azure Service Bus](services/service-bus/README.md) | [Service Bus](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json) | Resource Manager | 2026-01-01 | 22 of 70 |
| 🟡 | [Azure Event Hubs](services/event-hubs/README.md) | [Eventhub](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json) | Resource Manager | 2026-01-01 | 10 of 68 |
| 🟡 | [Azure Storage](services/storage/README.md) | [Blob Storage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json) | Data plane | 2026-04-06 | 8 of 69 |
| 🟡 | [Azure Key Vault](services/key-vault/README.md) | [Key Vault](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json) | Resource Manager | 2026-05-15 | 3 of 48 |
| 🟡 | [Azure Compute](services/compute/README.md) | [Compute](https://github.com/Azure/azure-rest-api-specs/blob/3afe65f7239e0e1f26202c75d960266adddb1eeb/specification/compute/resource-manager/Microsoft.Compute/Compute/stable/2026-03-01/ComputeRP.json) | Resource Manager | 2026-03-01 | 4 of 195 |
<!-- coverage:end -->

A service without a pinned specification has no row, and an operation that Azure Double serves outside the pinned files isn't counted. Neither is one whose ID more than one of a service's pinned files define, because the ID doesn't say which file it belongs to.

## Not Emulated

These well-known Azure services have no emulator in Azure Double. The list isn't complete: Azure Double emulates only the services under [Emulated Services](#emulated-services).

<!-- not-emulated:start -->
| Area | Services |
|---|---|
| AI and machine learning | [Azure AI Search](https://learn.microsoft.com/en-us/azure/search/search-what-is-azure-search), [Azure Machine Learning](https://learn.microsoft.com/en-us/azure/machine-learning/overview-what-is-azure-machine-learning), [Microsoft Foundry](https://learn.microsoft.com/en-us/azure/foundry/what-is-foundry) |
| Analytics | [Azure Data Explorer](https://learn.microsoft.com/en-us/azure/data-explorer/data-explorer-overview), [Azure Data Factory](https://learn.microsoft.com/en-us/azure/data-factory/introduction), [Azure Databricks](https://learn.microsoft.com/en-us/azure/databricks/introduction/), [Azure Stream Analytics](https://learn.microsoft.com/en-us/azure/stream-analytics/stream-analytics-introduction), [Azure Synapse Analytics](https://learn.microsoft.com/en-us/azure/synapse-analytics/overview-what-is) |
| Compute and containers | [Azure App Service](https://learn.microsoft.com/en-us/azure/app-service/overview), [Azure Batch](https://learn.microsoft.com/en-us/azure/batch/batch-technical-overview), [Azure Container Apps](https://learn.microsoft.com/en-us/azure/container-apps/overview), [Azure Container Instances](https://learn.microsoft.com/en-us/azure/container-instances/container-instances-overview), [Azure Container Registry](https://learn.microsoft.com/en-us/azure/container-registry/container-registry-intro), [Azure Functions](https://learn.microsoft.com/en-us/azure/azure-functions/functions-overview), [Azure Kubernetes Service](https://learn.microsoft.com/en-us/azure/aks/what-is-aks), [Azure Static Web Apps](https://learn.microsoft.com/en-us/azure/static-web-apps/overview), [Azure Virtual Machines](https://learn.microsoft.com/en-us/azure/virtual-machines/overview) |
| Databases | [Azure Cosmos DB](https://learn.microsoft.com/en-us/azure/cosmos-db/overview), [Azure Database for MySQL](https://learn.microsoft.com/en-us/azure/mysql/flexible-server/overview), [Azure Database for PostgreSQL](https://learn.microsoft.com/en-us/azure/postgresql/overview), [Azure Managed Redis](https://learn.microsoft.com/en-us/azure/redis/overview), [Azure SQL Database](https://learn.microsoft.com/en-us/azure/azure-sql/database/sql-database-paas-overview) |
| Integration and messaging | [Azure API Management](https://learn.microsoft.com/en-us/azure/api-management/api-management-key-concepts), [Azure Communication Services](https://learn.microsoft.com/en-us/azure/communication-services/overview), [Azure Event Grid](https://learn.microsoft.com/en-us/azure/event-grid/overview), [Azure Logic Apps](https://learn.microsoft.com/en-us/azure/logic-apps/logic-apps-overview), [Azure Notification Hubs](https://learn.microsoft.com/en-us/azure/notification-hubs/notification-hubs-push-notification-overview), [Azure SignalR Service](https://learn.microsoft.com/en-us/azure/azure-signalr/signalr-overview), [Azure Web PubSub](https://learn.microsoft.com/en-us/azure/azure-web-pubsub/overview) |
| Internet of Things | [Azure IoT Hub](https://learn.microsoft.com/en-us/azure/iot-hub/iot-concepts-and-iot-hub) |
| Management | [Azure Backup](https://learn.microsoft.com/en-us/azure/backup/backup-overview), [Azure Policy](https://learn.microsoft.com/en-us/azure/governance/policy/overview), [Azure Resource Graph](https://learn.microsoft.com/en-us/azure/governance/resource-graph/overview) |
| Networking | [Azure Application Gateway](https://learn.microsoft.com/en-us/azure/application-gateway/overview), [Azure DNS](https://learn.microsoft.com/en-us/azure/dns/dns-overview), [Azure Front Door](https://learn.microsoft.com/en-us/azure/frontdoor/front-door-overview), [Azure Load Balancer](https://learn.microsoft.com/en-us/azure/load-balancer/load-balancer-overview), [Azure Private Link](https://learn.microsoft.com/en-us/azure/private-link/private-link-overview), [Azure Virtual Network](https://learn.microsoft.com/en-us/azure/virtual-network/virtual-networks-overview) |
| Storage | [Azure Data Lake Storage](https://learn.microsoft.com/en-us/azure/storage/blobs/data-lake-storage-introduction), [Azure Disk Storage](https://learn.microsoft.com/en-us/azure/virtual-machines/managed-disks-overview), [Azure Files](https://learn.microsoft.com/en-us/azure/storage/files/storage-files-introduction) |
<!-- not-emulated:end -->

## Limits Across Services

These Azure features don't work in any emulated service:

- **[Azure role-based access control (RBAC)](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview):** Azure Double doesn't check Azure role assignments, so you can't test that a caller without an Azure role is refused. Key Vault uses [access policies](services/key-vault/vaults.md) instead. A vault that uses Azure RBAC, which is the default for a new vault, refuses every secret request. An App Configuration store's `grants` give the two built-in data roles on that store alone.
- **Regions and availability zones:** you can [list Azure's public regions](services/arm/README.md#list-locations), but no service has regional endpoints or zonal resources.
