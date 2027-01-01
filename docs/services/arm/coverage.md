# Coverage

[Azure Resource Manager](README.md) / Coverage

Every REST operation in the pinned specifications, and whether Azure Double implements it. [Operations](operations.md) describes what each implemented request does.

The tables list each operation of the REST specification that the [service registry](../services.yaml) pins for this service. [cargo xtask coverage](../../xtask.md#cargo-xtask-coverage) writes them from the routes that name each operation and the HTTP tests that cover it. An operation has a ✅ when a route names it and an HTTP test marked `// covers:` sends it, without evidence from released clients.

<!-- operations:start -->
Azure Double implements 4 of 7 operations of Microsoft.Resources subscriptions 2022-12-01, from [azure-rest-api-specs at fa06e2a](https://github.com/Azure/azure-rest-api-specs/tree/fa06e2af4f58983b56fcafb486e902eb36601b8d). More APIs have no pinned specification and aren't counted: Resources, Deployments, Deployment Stacks, Deployment Scripts, Template Specs, Authorization, Features, Managed Applications, other Microsoft.Resources APIs.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Resource Manager

4 of 7 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/arm_subscriptions.rs "a_token_lists_the_subscriptions_of_its_tenant") | [Subscriptions_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L129)<br>`GET /subscriptions` |
| [✅](../../../crates/azure-double/tests/arm_subscriptions.rs "a_token_reads_each_subscription_of_its_tenant") | [Subscriptions_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L165)<br>`GET /subscriptions/{subscriptionId}` |
| [✅](../../../crates/azure-double/tests/arm_subscriptions.rs "a_token_lists_the_locations_of_a_subscription") | [Subscriptions_ListLocations](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L201)<br>`GET /subscriptions/{subscriptionId}/locations` |
| [✅](../../../crates/azure-double/tests/arm_tenants.rs "a_token_lists_its_own_tenant") | [Tenants_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L296)<br>`GET /tenants` |
| ❌ | [checkResourceName](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L55)<br>`POST /providers/Microsoft.Resources/checkResourceName` |
| ❌ | [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L98)<br>`GET /providers/Microsoft.Resources/operations` |
| ❌ | [Subscriptions_CheckZonePeers](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L251)<br>`POST /subscriptions/{subscriptionId}/providers/Microsoft.Resources/checkZonePeers/` |
<!-- operations:end -->
