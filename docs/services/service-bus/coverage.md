# Coverage

[Azure Service Bus](README.md) / Coverage

Every operation of each Azure Service Bus interface, in the order of [Operations](operations.md). `cargo xtask coverage` generates the Resource Manager table from the specification that the `service-bus` entry of the [service registry](../services.yaml) pins, and `cargo xtask pages` renders the AMQP table from `coverage.yaml`.

## Resource Manager

<!-- operations:start -->
Azure Double implements 22 of 70 operations of Azure Service Bus 2026-01-01, from [azure-rest-api-specs at 699b1ce](https://github.com/Azure/azure-rest-api-specs/tree/699b1cecd72ba8c3fb61586603b1225b0abfcb20). More APIs have no pinned specification and aren't counted: Service Bus data plane.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### In a Resource Group

22 of 67 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.ServiceBus
```

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "a_namespace_is_listed_and_deleted_by_a_long_running_operation") | [Namespaces_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L202)<br>`GET .../namespaces` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "a_namespace_is_created_by_a_long_running_operation") | [Namespaces_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L247)<br>`GET .../namespaces/{namespaceName}` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "a_namespace_is_created_by_a_long_running_operation") | [Namespaces_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L296)<br>`PUT .../namespaces/{namespaceName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "a_namespace_is_listed_and_deleted_by_a_long_running_operation") | [Namespaces_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L447)<br>`DELETE .../namespaces/{namespaceName}` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "the_root_rule_lists_generated_keys_and_connection_strings") | [Namespaces_GetAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L565)<br>`GET .../namespaces/{namespaceName}/AuthorizationRules/{authorizationRuleName}` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "the_root_rule_lists_generated_keys_and_connection_strings") | [Namespaces_ListKeys](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L750)<br>`POST .../namespaces/{namespaceName}/AuthorizationRules/{authorizationRuleName}`<br>`/listKeys` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "queues_are_created_read_listed_and_deleted") | [Queues_ListByNamespace](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2600)<br>`GET .../namespaces/{namespaceName}/queues` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "queues_are_created_read_listed_and_deleted") | [Queues_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2673)<br>`GET .../namespaces/{namespaceName}/queues/{queueName}` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "queues_are_created_read_listed_and_deleted") | [Queues_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2730)<br>`PUT .../namespaces/{namespaceName}/queues/{queueName}` |
| [✅](../../../crates/azure-double/tests/service_bus.rs "queues_are_created_read_listed_and_deleted") | [Queues_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2796)<br>`DELETE .../namespaces/{namespaceName}/queues/{queueName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "topics_are_created_read_listed_and_deleted_with_azure_defaults") | [Topics_ListByNamespace](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3268)<br>`GET .../namespaces/{namespaceName}/topics` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "topics_are_created_read_listed_and_deleted_with_azure_defaults") | [Topics_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3341)<br>`GET .../namespaces/{namespaceName}/topics/{topicName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "a_name_is_a_queues_or_a_topics_and_a_recreated_topic_is_empty") | [Topics_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3398)<br>`PUT .../namespaces/{namespaceName}/topics/{topicName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "a_name_is_a_queues_or_a_topics_and_a_recreated_topic_is_empty") | [Topics_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3464)<br>`DELETE .../namespaces/{namespaceName}/topics/{topicName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "subscriptions_are_created_read_listed_and_deleted_with_azure_defaults") | [Subscriptions_ListByTopic](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3939)<br>`GET .../namespaces/{namespaceName}/topics/{topicName}/subscriptions` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "subscriptions_are_created_read_listed_and_deleted_with_azure_defaults") | [Subscriptions_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L4020)<br>`GET .../namespaces/{namespaceName}/topics/{topicName}/subscriptions`<br>`/{subscriptionName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "a_subscription_setting_azure_refuses_is_refused_with_its_message") | [Subscriptions_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L4086)<br>`PUT .../namespaces/{namespaceName}/topics/{topicName}/subscriptions`<br>`/{subscriptionName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "subscriptions_are_created_read_listed_and_deleted_with_azure_defaults") | [Subscriptions_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L4161)<br>`DELETE .../namespaces/{namespaceName}/topics/{topicName}/subscriptions`<br>`/{subscriptionName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "rules_replace_the_default_rule_and_are_read_listed_and_deleted") | [Rules_ListBySubscriptions](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L4229)<br>`GET .../namespaces/{namespaceName}/topics/{topicName}/subscriptions`<br>`/{subscriptionName}/rules` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "rules_replace_the_default_rule_and_are_read_listed_and_deleted") | [Rules_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L4316)<br>`GET .../namespaces/{namespaceName}/topics/{topicName}/subscriptions`<br>`/{subscriptionName}/rules/{ruleName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "rules_replace_the_default_rule_and_are_read_listed_and_deleted") | [Rules_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L4388)<br>`PUT .../namespaces/{namespaceName}/topics/{topicName}/subscriptions`<br>`/{subscriptionName}/rules/{ruleName}` |
| [✅](../../../crates/azure-double/tests/service_bus/topics.rs "rules_replace_the_default_rule_and_are_read_listed_and_deleted") | [Rules_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L4475)<br>`DELETE .../namespaces/{namespaceName}/topics/{topicName}/subscriptions`<br>`/{subscriptionName}/rules/{ruleName}` |
| ❌ | [Namespaces_Update](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L383)<br>`PATCH .../namespaces/{namespaceName}` |
| ❌ | [Namespaces_ListAuthorizationRules](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L511)<br>`GET .../namespaces/{namespaceName}/AuthorizationRules` |
| ❌ | [Namespaces_CreateOrUpdateAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L623)<br>`PUT .../namespaces/{namespaceName}/AuthorizationRules/{authorizationRuleName}` |
| ❌ | [Namespaces_DeleteAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L690)<br>`DELETE .../namespaces/{namespaceName}/AuthorizationRules/{authorizationRuleName}` |
| ❌ | [Namespaces_RegenerateKeys](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L810)<br>`POST .../namespaces/{namespaceName}/AuthorizationRules/{authorizationRuleName}`<br>`/regenerateKeys` |
| ❌ | [DisasterRecoveryConfigs_List](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L879)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs` |
| ❌ | [DisasterRecoveryConfigs_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L930)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}` |
| ❌ | [DisasterRecoveryConfigs_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L985)<br>`PUT .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}` |
| ❌ | [DisasterRecoveryConfigs_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1055)<br>`DELETE .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}` |
| ❌ | [DisasterRecoveryConfigs_ListAuthorizationRules](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1112)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/authorizationRules` |
| ❌ | [DisasterRecoveryConfigs_GetAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1175)<br>`GET .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [DisasterRecoveryConfigs_ListKeys](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1244)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}`<br>`/authorizationRules/{authorizationRuleName}/listKeys` |
| ❌ | [DisasterRecoveryConfigs_BreakPairing](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1313)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/breakPairing` |
| ❌ | [DisasterRecoveryConfigs_FailOver](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1367)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/{alias}/failover` |
| ❌ | [DisasterRecoveryConfigs_CheckNameAvailability](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1430)<br>`POST .../namespaces/{namespaceName}/disasterRecoveryConfigs/CheckNameAvailability` |
| ❌ | [Namespaces_Failover](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1487)<br>`POST .../namespaces/{namespaceName}/failover` |
| ❌ | [MigrationConfigs_List](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1562)<br>`GET .../namespaces/{namespaceName}/migrationConfigurations` |
| ❌ | [MigrationConfigs_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1613)<br>`GET .../namespaces/{namespaceName}/migrationConfigurations/{configName}` |
| ❌ | [MigrationConfigs_CreateAndStartMigration](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1679)<br>`PUT .../namespaces/{namespaceName}/migrationConfigurations/{configName}` |
| ❌ | [MigrationConfigs_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1776)<br>`DELETE .../namespaces/{namespaceName}/migrationConfigurations/{configName}` |
| ❌ | [MigrationConfigs_Revert](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1844)<br>`POST .../namespaces/{namespaceName}/migrationConfigurations/{configName}/revert` |
| ❌ | [MigrationConfigs_CompleteMigration](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1909)<br>`POST .../namespaces/{namespaceName}/migrationConfigurations/{configName}/upgrade` |
| ❌ | [Namespaces_ListNetworkRuleSets](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L1974)<br>`GET .../namespaces/{namespaceName}/networkRuleSets` |
| ❌ | [Namespaces_GetNetworkRuleSet](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2025)<br>`GET .../namespaces/{namespaceName}/networkRuleSets/default` |
| ❌ | [Namespaces_CreateOrUpdateNetworkRuleSet](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2071)<br>`PUT .../namespaces/{namespaceName}/networkRuleSets/default` |
| ❌ | [NetworkSecurityPerimeterConfiguration_List](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2128)<br>`GET .../namespaces/{namespaceName}/networkSecurityPerimeterConfigurations` |
| ❌ | [NetworkSecurityPerimeterConfigurations_GetResourceAssociationName](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2179)<br>`GET .../namespaces/{namespaceName}/networkSecurityPerimeterConfigurations`<br>`/{resourceAssociationName}` |
| ❌ | [NetworkSecurityPerimeterConfigurations_Reconcile](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2234)<br>`POST .../namespaces/{namespaceName}/networkSecurityPerimeterConfigurations`<br>`/{resourceAssociationName}/reconcile` |
| ❌ | [PrivateEndpointConnections_List](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2286)<br>`GET .../namespaces/{namespaceName}/privateEndpointConnections` |
| ❌ | [PrivateEndpointConnections_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2340)<br>`GET .../namespaces/{namespaceName}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [PrivateEndpointConnections_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2396)<br>`PUT .../namespaces/{namespaceName}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [PrivateEndpointConnections_Delete](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2473)<br>`DELETE .../namespaces/{namespaceName}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [PrivateLinkResources_Get](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2549)<br>`GET .../namespaces/{namespaceName}/privateLinkResources` |
| ❌ | [Queues_ListAuthorizationRules](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2855)<br>`GET .../namespaces/{namespaceName}/queues/{queueName}/authorizationRules` |
| ❌ | [Queues_GetAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2917)<br>`GET .../namespaces/{namespaceName}/queues/{queueName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [Queues_CreateOrUpdateAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L2983)<br>`PUT .../namespaces/{namespaceName}/queues/{queueName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [Queues_DeleteAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3055)<br>`DELETE .../namespaces/{namespaceName}/queues/{queueName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [Queues_ListKeys](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3123)<br>`POST .../namespaces/{namespaceName}/queues/{queueName}/authorizationRules`<br>`/{authorizationRuleName}/listKeys` |
| ❌ | [Queues_RegenerateKeys](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3191)<br>`POST .../namespaces/{namespaceName}/queues/{queueName}/authorizationRules`<br>`/{authorizationRuleName}/regenerateKeys` |
| ❌ | [Topics_ListAuthorizationRules](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3523)<br>`GET .../namespaces/{namespaceName}/topics/{topicName}/authorizationRules` |
| ❌ | [Topics_GetAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3585)<br>`GET .../namespaces/{namespaceName}/topics/{topicName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [Topics_CreateOrUpdateAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3651)<br>`PUT .../namespaces/{namespaceName}/topics/{topicName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [Topics_DeleteAuthorizationRule](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3726)<br>`DELETE .../namespaces/{namespaceName}/topics/{topicName}/authorizationRules`<br>`/{authorizationRuleName}` |
| ❌ | [Topics_ListKeys](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3794)<br>`POST .../namespaces/{namespaceName}/topics/{topicName}/authorizationRules`<br>`/{authorizationRuleName}/listKeys` |
| ❌ | [Topics_RegenerateKeys](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L3862)<br>`POST .../namespaces/{namespaceName}/topics/{topicName}/authorizationRules`<br>`/{authorizationRuleName}/regenerateKeys` |

### In a Subscription

0 of 2 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/providers/Microsoft.ServiceBus
```

|  | Operation |
|---|---|
| ❌ | [Namespaces_CheckNameAvailability](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L118)<br>`POST .../checkNameAvailability` |
| ❌ | [Namespaces_List](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L160)<br>`GET .../namespaces` |

### Other Resource Manager Operations

0 of 1 implemented.

|  | Operation |
|---|---|
| ❌ | [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L82)<br>`GET /providers/Microsoft.ServiceBus/operations` |
<!-- operations:end -->

## AMQP messaging

The AMQP table lists the operations of AMQP 1.0 that a Service Bus client sends, against the AMQP 1.0 standard and the [AMQP protocol guide](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide). The `$management` node answers `501` to any other operation.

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
| SASL `PLAIN` | Signs in with a key name and key. Azure Double refuses it. | ❌ | [Details](coverage.yaml#L24) |
| `open` | Opens the connection. | ✅ | [Details](coverage.yaml#L28) |
| `begin` | Begins a session. | ✅ | [Details](coverage.yaml#L32) |
| `put-token` | Puts a shared access signature on `$cbs`. | ✅ | [Details](coverage.yaml#L36) |
| `attach` | Attaches a link to a queue, topic, subscription, dead-letter queue, or node. | ✅ | [Details](coverage.yaml#L40) |
| `attach` to a transaction coordinator | Begins a transaction. The listener closes the connection. | ❌ | [Details](coverage.yaml#L44) |
| `flow` | Gives a receiver link credit. | ✅ | [Details](coverage.yaml#L48) |
| `transfer` | Sends a message or a batch, or delivers one to a receiver. | ✅ | [Details](coverage.yaml#L52) |
| `disposition` | Completes, abandons, releases, defers, or dead-letters a message. | ✅ | [Details](coverage.yaml#L56) |
| `detach`, `end`, and `close` | End a link, a session, and the connection. | ✅ | [Details](coverage.yaml#L60) |
| `com.microsoft:renew-lock` | Renews message locks. | ✅ | [Details](coverage.yaml#L64) |
| `com.microsoft:peek-message` | Peeks messages without locking them. | ✅ | [Details](coverage.yaml#L68) |
| `com.microsoft:schedule-message` | Schedules messages on a queue or topic. | ✅ | [Details](coverage.yaml#L72) |
| `com.microsoft:cancel-scheduled-message` | Cancels scheduled messages. | ✅ | [Details](coverage.yaml#L76) |
| `com.microsoft:receive-by-sequence-number` | Receives deferred messages. | ✅ | [Details](coverage.yaml#L80) |
| `com.microsoft:update-disposition` | Settles messages by lock token. | ✅ | [Details](coverage.yaml#L84) |
| `com.microsoft:add-rule` | Adds a rule to a subscription. | ✅ | [Details](coverage.yaml#L88) |
| `com.microsoft:remove-rule` | Removes a rule from a subscription. | ✅ | [Details](coverage.yaml#L92) |
| `com.microsoft:enumerate-rules` | Lists a subscription's rules. | ✅ | [Details](coverage.yaml#L96) |
| `com.microsoft:renew-session-lock` | Renews a session lock. Sessions aren't emulated. | ❌ | [Details](coverage.yaml#L100) |
| `com.microsoft:set-session-state` | Sets a session's state. Sessions aren't emulated. | ❌ | [Details](coverage.yaml#L104) |
| `com.microsoft:get-session-state` | Reads a session's state. Sessions aren't emulated. | ❌ | [Details](coverage.yaml#L108) |
| `com.microsoft:get-message-sessions` | Lists sessions. Sessions aren't emulated. | ❌ | [Details](coverage.yaml#L112) |
<!-- table:amqp:end -->
