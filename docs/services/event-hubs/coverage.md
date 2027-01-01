# Coverage

[Azure Event Hubs](README.md) / Coverage

Every operation of each Azure Event Hubs interface, in the order of [Operations](operations.md). `cargo xtask coverage` generates the Resource Manager table from the specification that the `event-hubs` entry of the [service registry](../services.yaml) pins, and `cargo xtask pages` renders the AMQP table from `coverage.yaml`.

## Resource Manager
<!-- operations:start -->
Azure Double implements 10 of 68 operations of Microsoft.EventHub 2026-01-01, from [azure-rest-api-specs at 935d016](https://github.com/Azure/azure-rest-api-specs/tree/935d016fdc868bf6137c5c0935e11f88b9956f65). More APIs have no pinned specification and aren't counted: Event Hubs data plane, Schema Registry.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### In a Resource Group

10 of 63 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.EventHub
```

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/event_hubs.rs "a_namespace_has_a_root_rule_with_generated_keys") | [Namespaces_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L807)<br>`GET .../namespaces/{namespaceName}` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "a_namespace_has_a_root_rule_with_generated_keys") | [Namespaces_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L854)<br>`PUT .../namespaces/{namespaceName}` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "a_namespace_has_a_root_rule_with_generated_keys") | [Namespaces_GetAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1377)<br>`GET .../namespaces/{namespaceName}/authorizationRules/{authorizationRuleName}` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "a_namespace_has_a_root_rule_with_generated_keys") | [Namespaces_ListKeys](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1553)<br>`POST .../namespaces/{namespaceName}/authorizationRules/{authorizationRuleName}`<br>`/listKeys` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "event_hubs_and_consumer_groups_are_created_read_listed_and_deleted") | [EventHubs_ListByNamespace](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2274)<br>`GET .../namespaces/{namespaceName}/eventhubs` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "event_hubs_and_consumer_groups_are_created_read_listed_and_deleted") | [EventHubs_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2346)<br>`GET .../namespaces/{namespaceName}/eventhubs/{eventHubName}` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "event_hubs_and_consumer_groups_are_created_read_listed_and_deleted") | [EventHubs_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2402)<br>`PUT .../namespaces/{namespaceName}/eventhubs/{eventHubName}` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "event_hubs_and_consumer_groups_are_created_read_listed_and_deleted") | [EventHubs_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2476)<br>`DELETE .../namespaces/{namespaceName}/eventhubs/{eventHubName}` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "event_hubs_and_consumer_groups_are_created_read_listed_and_deleted") | [ConsumerGroups_ListByEventHub](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2939)<br>`GET .../namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups` |
| [✅](../../../crates/azure-double/tests/event_hubs.rs "event_hubs_and_consumer_groups_are_created_read_listed_and_deleted") | [ConsumerGroups_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3085)<br>`PUT .../namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups`<br>`/{consumerGroupName}` |
| ❌ | [Clusters_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L277)<br>`GET .../clusters` |
| ❌ | [Clusters_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L319)<br>`GET .../clusters/{clusterName}` |
| ❌ | [Clusters_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L365)<br>`PUT .../clusters/{clusterName}` |
| ❌ | [Clusters_Update](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L452)<br>`PATCH .../clusters/{clusterName}` |
| ❌ | [Clusters_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L539)<br>`DELETE .../clusters/{clusterName}` |
| ❌ | [Clusters_ListNamespaces](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L605)<br>`GET .../clusters/{clusterName}/namespaces` |
| ❌ | [Configuration_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L653)<br>`GET .../clusters/{clusterName}/quotaConfiguration/default` |
| ❌ | [Configuration_Patch](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L699)<br>`PATCH .../clusters/{clusterName}/quotaConfiguration/default` |
| ❌ | [Namespaces_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L765)<br>`GET .../namespaces` |
| ❌ | [Namespaces_Update](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L947)<br>`PATCH .../namespaces/{namespaceName}` |
| ❌ | [Namespaces_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1027)<br>`DELETE .../namespaces/{namespaceName}` |
| ❌ | [ApplicationGroup_ListByNamespace](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1094)<br>`GET .../namespaces/{namespaceName}/applicationGroups` |
| ❌ | [ApplicationGroup_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1146)<br>`GET .../namespaces/{namespaceName}/applicationGroups/{applicationGroupName}` |
| ❌ | [ApplicationGroup_CreateOrUpdateApplicationGroup](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1202)<br>`PUT .../namespaces/{namespaceName}/applicationGroups/{applicationGroupName}` |
| ❌ | [ApplicationGroup_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1267)<br>`DELETE .../namespaces/{namespaceName}/applicationGroups/{applicationGroupName}` |
| ❌ | [Namespaces_ListAuthorizationRules](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1325)<br>`GET .../namespaces/{namespaceName}/authorizationRules` |
| ❌ | [Namespaces_CreateOrUpdateAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1432)<br>`PUT .../namespaces/{namespaceName}/authorizationRules/{authorizationRuleName}` |
| ❌ | [Namespaces_DeleteAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1496)<br>`DELETE .../namespaces/{namespaceName}/authorizationRules/{authorizationRuleName}` |
| ❌ | [Namespaces_RegenerateKeys](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1610)<br>`POST .../namespaces/{namespaceName}/authorizationRules/{authorizationRuleName}`<br>`/regenerateKeys` |
| ❌ | [DisasterRecoveryConfigs_List](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1676)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs` |
| ❌ | [DisasterRecoveryConfigs_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1728)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}` |
| ❌ | [DisasterRecoveryConfigs_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1784)<br>`PUT .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}` |
| ❌ | [DisasterRecoveryConfigs_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1855)<br>`DELETE .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}` |
| ❌ | [DisasterRecoveryConfigs_ListAuthorizationRules](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1913)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/authorizationRules` |
| ❌ | [DisasterRecoveryConfigs_GetAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L1974)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [DisasterRecoveryConfigs_ListKeys](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2040)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}`<br>`/authorizationRules/{authorizationRuleName}/listKeys` |
| ❌ | [DisasterRecoveryConfigs_BreakPairing](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2106)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/breakPairing` |
| ❌ | [DisasterRecoveryConfigs_FailOver](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2161)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/failover` |
| ❌ | [DisasterRecoveryConfigs_CheckNameAvailability](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2216)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/checkNameAvailability` |
| ❌ | [EventHubs_ListAuthorizationRules](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2534)<br>`GET .../namespaces/{namespaceName}/eventhubs/{eventHubName}/authorizationRules` |
| ❌ | [EventHubs_GetAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2595)<br>`GET .../namespaces/{namespaceName}/eventhubs/{eventHubName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [EventHubs_CreateOrUpdateAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2659)<br>`PUT .../namespaces/{namespaceName}/eventhubs/{eventHubName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [EventHubs_DeleteAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2732)<br>`DELETE .../namespaces/{namespaceName}/eventhubs/{eventHubName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [EventHubs_ListKeys](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2798)<br>`POST .../namespaces/{namespaceName}/eventhubs/{eventHubName}/authorizationRules`<br>`/{authorizationRuleName}/listKeys` |
| ❌ | [EventHubs_RegenerateKeys](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L2864)<br>`POST .../namespaces/{namespaceName}/eventhubs/{eventHubName}/authorizationRules`<br>`/{authorizationRuleName}/regenerateKeys` |
| ❌ | [ConsumerGroups_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3020)<br>`GET .../namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups`<br>`/{consumerGroupName}` |
| ❌ | [ConsumerGroups_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3159)<br>`DELETE .../namespaces/{namespaceName}/eventhubs/{eventHubName}/consumergroups`<br>`/{consumerGroupName}` |
| ❌ | [Namespaces_Failover](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3226)<br>`POST .../namespaces/{namespaceName}/failover` |
| ❌ | [Namespaces_ListNetworkRuleSet](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3302)<br>`GET .../namespaces/{namespaceName}/networkRuleSets` |
| ❌ | [Namespaces_GetNetworkRuleSet](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3351)<br>`GET .../namespaces/{namespaceName}/networkRuleSets/default` |
| ❌ | [Namespaces_CreateOrUpdateNetworkRuleSet](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3398)<br>`PUT .../namespaces/{namespaceName}/networkRuleSets/default` |
| ❌ | [NetworkSecurityPerimeterConfiguration_List](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3456)<br>`GET .../namespaces/{namespaceName}/networkSecurityPerimeterConfigurations` |
| ❌ | [NetworkSecurityPerimeterConfigurations_GetResourceAssociationName](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3505)<br>`GET .../namespaces/{namespaceName}/networkSecurityPerimeterConfigurations`<br>`/{resourceAssociationName}` |
| ❌ | [NetworkSecurityPerimeterConfigurations_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3561)<br>`POST .../namespaces/{namespaceName}/networkSecurityPerimeterConfigurations`<br>`/{resourceAssociationName}/reconcile` |
| ❌ | [PrivateEndpointConnections_List](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3633)<br>`GET .../namespaces/{namespaceName}/privateEndpointConnections` |
| ❌ | [PrivateEndpointConnections_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3688)<br>`GET .../namespaces/{namespaceName}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [PrivateEndpointConnections_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3745)<br>`PUT .../namespaces/{namespaceName}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [PrivateEndpointConnections_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3823)<br>`DELETE .../namespaces/{namespaceName}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [PrivateLinkResources_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3900)<br>`GET .../namespaces/{namespaceName}/privateLinkResources` |
| ❌ | [SchemaRegistry_ListByNamespace](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L3952)<br>`GET .../namespaces/{namespaceName}/schemagroups` |
| ❌ | [SchemaRegistry_Get](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L4024)<br>`GET .../namespaces/{namespaceName}/schemagroups/{schemaGroupName}` |
| ❌ | [SchemaRegistry_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L4080)<br>`PUT .../namespaces/{namespaceName}/schemagroups/{schemaGroupName}` |
| ❌ | [SchemaRegistry_Delete](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L4145)<br>`DELETE .../namespaces/{namespaceName}/schemagroups/{schemaGroupName}` |

### In a Subscription

0 of 4 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/providers/Microsoft.EventHub
```

|  | Operation |
|---|---|
| ❌ | [Clusters_ListAvailableClusterRegion](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L124)<br>`GET .../availableClusterRegions` |
| ❌ | [Namespaces_CheckNameAvailability](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L157)<br>`POST .../checkNameAvailability` |
| ❌ | [Clusters_ListBySubscription](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L199)<br>`GET .../clusters` |
| ❌ | [Namespaces_List](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L238)<br>`GET .../namespaces` |

### Other Resource Manager Operations

0 of 1 implemented.

|  | Operation |
|---|---|
| ❌ | [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/935d016fdc868bf6137c5c0935e11f88b9956f65/specification/eventhub/resource-manager/Microsoft.EventHub/Eventhub/stable/2026-01-01/openapi.json#L88)<br>`GET /providers/Microsoft.EventHub/operations` |
<!-- operations:end -->

## AMQP messaging

The AMQP table lists the operations of AMQP 1.0 that an Event Hubs client sends, against the [AMQP 1.0 standard](http://docs.oasis-open.org/amqp/core/v1.0/os/amqp-core-transport-v1.0-os.html) and the [AMQP protocol guide](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide). The `$management` node answers `501` to any other operation.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| ✅ | Azure Double serves the operation. |
| ❌ | Azure Double refuses the operation. |
<!-- table:statuses:end -->

<!-- table:amqp:start -->
| Operation | Summary | Status | Details |
| --- | --- | --- | --- |
| SASL `MSSBCBS` or `ANONYMOUS` | Opens the connection before a signature is put on `$cbs`. | ✅ | [Details](coverage.yaml#L20) |
| SASL `PLAIN` | Signs in with a user name and password. Azure Double refuses it. | ❌ | [Details](coverage.yaml#L24) |
| `open` | Opens the connection. | ✅ | [Details](coverage.yaml#L28) |
| `begin` | Begins a session. | ✅ | [Details](coverage.yaml#L32) |
| `attach` | Attaches a sender or receiver link to an event hub, partition, or node. | ✅ | [Details](coverage.yaml#L36) |
| `flow` | Grants a receiver link credit for events or answers. | ✅ | [Details](coverage.yaml#L40) |
| `transfer` | Carries an event, a batch, or a request. | ✅ | [Details](coverage.yaml#L44) |
| `disposition` | Settles a delivery. | ✅ | [Details](coverage.yaml#L48) |
| `detach` | Detaches a link. | ✅ | [Details](coverage.yaml#L52) |
| `end` | Ends a session. | ✅ | [Details](coverage.yaml#L56) |
| `close` | Closes the connection. | ✅ | [Details](coverage.yaml#L60) |
| `put-token` on `$cbs` | Puts a shared access signature for the resources under its URI. | ✅ | [Details](coverage.yaml#L64) |
| `READ` of `com.microsoft:eventhub` on `$management` | Returns the event hub's name, creation time, and partition IDs. | ✅ | [Details](coverage.yaml#L68) |
| `READ` of `com.microsoft:partition` on `$management` | Returns a partition's sequence numbers, offset, and last enqueued time. | ✅ | [Details](coverage.yaml#L72) |
<!-- table:amqp:end -->
