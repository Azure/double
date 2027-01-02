# Services

## Emulated Services

Each emulator carries out its service's operations, so a test can create resources, change them, and read back the result. Open a service's page to check that your scenario fits and to connect a client. [Default ports](start-azure-double.md#default-ports) gives the port and options of each listener except the [managed identity listener](start-azure-double.md#run-the-managed-identity-listener) and the Event Hubs and Service Bus listeners, whose rows name their options. [API coverage](api-coverage.md) counts the operations each service implements.

✅ Implemented. 🚧 Implemented for an earlier API version. 🟡 Partially implemented. ❌ Not implemented.

|  | Service | What a test can do | Listener |
|---|---|---|---|
| 🟡 | [Azure App Configuration](services/app-configuration/README.md) | Read and write key-values with labels, locks, and revisions. | App Configuration, off unless selected |
| 🟡 | [Azure Communication Services](services/communication-services/README.md) | Send email with an access key or a token, and read each delivered message in the mailbox. | Communication Services email, off unless selected |
| 🟡 | [Azure Compute](services/compute/README.md) | Create, replace, update, read, list, and delete Uniform virtual machine scale sets. | Resource Manager |
| 🟡 | [Azure DevOps](services/azure-devops/README.md) | Use projects, Git repositories, pipelines, agents, and extensions with local clients. No run compares the answers with Azure DevOps. | Azure DevOps, off unless selected |
| 🟡 | [Azure Event Hubs](services/event-hubs/README.md) | Publish events and read them by partition over AMQP 1.0, in the namespaces, event hubs, and consumer groups that hold them. | Resource Manager; Event Hubs, off unless `--event-hubs-port` or `--event-hubs-origin` selects it |
| 🟡 | [Azure Key Vault](services/key-vault/README.md) | Use the secrets data plane, in [vaults created through Resource Manager](services/key-vault/operations.md#vaults-through-resource-manager). | Key Vault; Resource Manager for the vaults |
| 🟡 | [Azure Resource Manager](services/arm/README.md) | Discover the cloud, list subscriptions, their locations, and tenants, and manage resource groups and the resources of the services on this page. Other resource operations return `501`. | Resource Manager |
| 🟡 | [Azure Service Bus](services/service-bus/README.md) | Send and receive messages in queues and topics over AMQP 1.0, in the namespaces, queues, topics, subscriptions, and rules that hold and route them. | Resource Manager; Service Bus, off unless `--service-bus-port` or `--service-bus-origin` selects it |
| 🟡 | [Azure Storage](services/storage/README.md) | Use queues and messages, containers and block blobs, and tables and entities, in the [storage accounts](services/storage/operations.md#resource-manager) that hold them. | Resource Manager; Blob Storage, Queue Storage, and Table Storage, each off unless selected |
| 🟡 | [Microsoft Entra ID](services/entra/README.md) | Sign in, get tokens, read discovery documents, and sign out. | Sign-in authority |
| 🟡 | [Microsoft Graph](services/graph/README.md) | Read the directory at v1.0 and check group membership. | Microsoft Graph |
| 🟡 | [Azure Monitor Activity Log](providers/monitor/README.md) | List the Resource Manager writes that Azure Double served. | `azure-double monitor activity-log list` and the management API |

## Request Checks

These listeners check a request and answer it without carrying out the operation.

|  | Service | What a test can do | Listener |
|---|---|---|---|
| ❌ | [Managed identities for Azure resources](services/managed-identity/README.md) | Check that a client sends the headers a token request needs. No token is issued. | Managed identity, off unless `--managed-identity-origin` names its origin |

## Not Emulated

These well-known Azure services have no emulator in Azure Double. The list is a selection: Azure Double emulates only the services under [Emulated Services](#emulated-services) and checks requests only for those under [Request Checks](#request-checks).

<!-- not-emulated:start -->
| Area | Services |
|---|---|
| AI and machine learning | [Azure AI Search](https://learn.microsoft.com/en-us/azure/search/search-what-is-azure-search), [Azure Machine Learning](https://learn.microsoft.com/en-us/azure/machine-learning/overview-what-is-azure-machine-learning), [Microsoft Foundry](https://learn.microsoft.com/en-us/azure/foundry/what-is-foundry) |
| Analytics | [Azure Data Explorer](https://learn.microsoft.com/en-us/azure/data-explorer/data-explorer-overview), [Azure Data Factory](https://learn.microsoft.com/en-us/azure/data-factory/introduction), [Azure Databricks](https://learn.microsoft.com/en-us/azure/databricks/introduction/), [Azure Stream Analytics](https://learn.microsoft.com/en-us/azure/stream-analytics/stream-analytics-introduction), [Azure Synapse Analytics](https://learn.microsoft.com/en-us/azure/synapse-analytics/overview-what-is) |
| Compute and containers | [Azure App Service](https://learn.microsoft.com/en-us/azure/app-service/overview), [Azure Batch](https://learn.microsoft.com/en-us/azure/batch/batch-technical-overview), [Azure Container Apps](https://learn.microsoft.com/en-us/azure/container-apps/overview), [Azure Container Instances](https://learn.microsoft.com/en-us/azure/container-instances/container-instances-overview), [Azure Container Registry](https://learn.microsoft.com/en-us/azure/container-registry/container-registry-intro), [Azure Functions](https://learn.microsoft.com/en-us/azure/azure-functions/functions-overview), [Azure Kubernetes Service](https://learn.microsoft.com/en-us/azure/aks/what-is-aks), [Azure Static Web Apps](https://learn.microsoft.com/en-us/azure/static-web-apps/overview), [Azure Virtual Machines](https://learn.microsoft.com/en-us/azure/virtual-machines/overview) |
| Databases | [Azure Cosmos DB](https://learn.microsoft.com/en-us/azure/cosmos-db/overview), [Azure Database for MySQL](https://learn.microsoft.com/en-us/azure/mysql/flexible-server/overview), [Azure Database for PostgreSQL](https://learn.microsoft.com/en-us/azure/postgresql/overview), [Azure Managed Redis](https://learn.microsoft.com/en-us/azure/redis/overview), [Azure SQL Database](https://learn.microsoft.com/en-us/azure/azure-sql/database/sql-database-paas-overview) |
| Integration and messaging | [Azure API Management](https://learn.microsoft.com/en-us/azure/api-management/api-management-key-concepts), [Azure Event Grid](https://learn.microsoft.com/en-us/azure/event-grid/overview), [Azure Logic Apps](https://learn.microsoft.com/en-us/azure/logic-apps/logic-apps-overview), [Azure Notification Hubs](https://learn.microsoft.com/en-us/azure/notification-hubs/notification-hubs-push-notification-overview), [Azure SignalR Service](https://learn.microsoft.com/en-us/azure/azure-signalr/signalr-overview), [Azure Web PubSub](https://learn.microsoft.com/en-us/azure/azure-web-pubsub/overview) |
| Internet of Things | [Azure IoT Hub](https://learn.microsoft.com/en-us/azure/iot-hub/iot-concepts-and-iot-hub) |
| Management | [Azure Backup](https://learn.microsoft.com/en-us/azure/backup/backup-overview), [Azure Policy](https://learn.microsoft.com/en-us/azure/governance/policy/overview), [Azure Resource Graph](https://learn.microsoft.com/en-us/azure/governance/resource-graph/overview) |
| Networking | [Azure Application Gateway](https://learn.microsoft.com/en-us/azure/application-gateway/overview), [Azure DNS](https://learn.microsoft.com/en-us/azure/dns/dns-overview), [Azure Front Door](https://learn.microsoft.com/en-us/azure/frontdoor/front-door-overview), [Azure Load Balancer](https://learn.microsoft.com/en-us/azure/load-balancer/load-balancer-overview), [Azure Private Link](https://learn.microsoft.com/en-us/azure/private-link/private-link-overview), [Azure Virtual Network](https://learn.microsoft.com/en-us/azure/virtual-network/virtual-networks-overview) |
| Storage | [Azure Data Lake Storage](https://learn.microsoft.com/en-us/azure/storage/blobs/data-lake-storage-introduction), [Azure Disk Storage](https://learn.microsoft.com/en-us/azure/virtual-machines/managed-disks-overview), [Azure Files](https://learn.microsoft.com/en-us/azure/storage/files/storage-files-introduction) |
<!-- not-emulated:end -->

## Limits Across Services

These Azure features don't work in any emulated service:

- **[Azure role-based access control (RBAC)](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview):** Azure Double doesn't check Azure role assignments, so you can't test that a caller without an Azure role is refused. Key Vault uses [access policies](services/key-vault/operations.md#vaults-through-resource-manager) instead. A vault that uses Azure RBAC, which is the default for a new vault, refuses every secret request. An App Configuration store's `grants` give the two built-in data roles on that store alone. A Communication Services resource's grants let a principal send email on that resource alone.
- **Regions and availability zones:** you can [list Azure's public regions](services/arm/operations.md#list-locations), but no service has regional endpoints or zonal resources.
