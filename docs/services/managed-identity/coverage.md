# Coverage

[Managed Identities for Azure Resources](README.md) / Coverage

Every operation of each Managed Identities for Azure Resources interface that the `managed-identity` entry of the [service registry](../services.yaml) pins, and whether Azure Double implements it. [Operations](operations.md) describes what the listener answers.

The tables leave out the App Service token endpoint and the other hosts' token endpoints, which have no pinned specification, and the instance metadata under `/instance`. They show no implemented operation, because the listener only checks headers.

<!-- operations:start -->
Azure Double implements 0 of 14 operations of Managed identities, from [azure-rest-api-specs at d3bcbfa](https://github.com/Azure/azure-rest-api-specs/tree/d3bcbfaa6d922b52f8e7a49268b234e3930c628b): 0 of 2 operations of `imds.json` at 2018-02-01 on the data plane and 0 of 12 operations of `ManagedIdentity.json` at 2024-11-30 through the Resource Manager. `imds.json` at the newer stable version 2023-07-01 isn't pinned. Only the operations of `imds.json` under `/identity` are counted. More APIs have no pinned specification and aren't counted: App Service token endpoint, Azure Machine Learning token endpoint, Service Fabric token endpoint, Cloud Shell token endpoint, Azure Arc token endpoint.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

0 of 2 implemented.

|  | Operation |
|---|---|
| ❌ | [Identity_GetToken](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L119)<br>`GET /identity/oauth2/token` |
| ❌ | [Identity_GetInfo](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L237)<br>`GET /identity/info` |

### In a Resource Group

0 of 9 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ManagedIdentity
```

|  | Operation |
|---|---|
| ❌ | [UserAssignedIdentities_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L174)<br>`GET .../userAssignedIdentities` |
| ❌ | [UserAssignedIdentities_Get](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L216)<br>`GET .../userAssignedIdentities/{resourceName}` |
| ❌ | [UserAssignedIdentities_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L260)<br>`PUT .../userAssignedIdentities/{resourceName}` |
| ❌ | [UserAssignedIdentities_Update](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L319)<br>`PATCH .../userAssignedIdentities/{resourceName}` |
| ❌ | [UserAssignedIdentities_Delete](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L372)<br>`DELETE .../userAssignedIdentities/{resourceName}` |
| ❌ | [FederatedIdentityCredentials_List](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L418)<br>`GET .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials` |
| ❌ | [FederatedIdentityCredentials_Get](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L483)<br>`GET .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |
| ❌ | [FederatedIdentityCredentials_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L535)<br>`PUT .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |
| ❌ | [FederatedIdentityCredentials_Delete](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L602)<br>`DELETE .../userAssignedIdentities/{resourceName}/federatedIdentityCredentials`<br>`/{federatedIdentityCredentialResourceName}` |

### Other Resource Manager Operations

0 of 3 implemented.

|  | Operation |
|---|---|
| ❌ | [SystemAssignedIdentities_GetByScope](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L58)<br>`GET /{scope}/providers/Microsoft.ManagedIdentity/identities/default` |
| ❌ | [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L99)<br>`GET /providers/Microsoft.ManagedIdentity/operations` |
| ❌ | [UserAssignedIdentities_ListBySubscription](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/msi/resource-manager/Microsoft.ManagedIdentity/ManagedIdentity/stable/2024-11-30/ManagedIdentity.json#L135)<br>`GET /subscriptions/{subscriptionId}/providers/Microsoft.ManagedIdentity`<br>`/userAssignedIdentities` |
<!-- operations:end -->
