# Resource Manager

How the Resource Manager listener checks requests, derives zone mappings, and settles resource group deletes. Users read [Azure Resource Manager](../../docs/services/arm/README.md); this page is for changing the code.

## Cloud metadata

The cloud profile lives in [`azure-double-cloud`](../azure-double-cloud/src/lib.rs). The metadata response, the `az cloud register` command that `azure-double start` prints, and the audiences Resource Manager accepts all read it, so they can't disagree. The public audiences serve only as token identifiers.

## Subscriptions, tenants, and locations

[lib.rs](src/lib.rs) serves the subscription read, the subscription and tenant lists, and the location list. Each verifies the token through the [shared bearer check](../azure-double-bearer/src/lib.rs) and looks up subscriptions only in the token's tenant.

[locations.rs](src/locations.rs) holds the six zone orders and picks one by the subscription ID read as a 128-bit number, modulo six. [public-locations.json](src/public-locations.json) holds the public regions of an answer recorded from Azure, without logical regions such as `global` and staging and early-access regions such as `eastus2euap`.

## Resource group checks

- [resource_groups.rs](src/resource_groups.rs) checks each request in the [check order](../../docs/services/arm/operations.md#check-order). The `api-version` check comes first, and a refused token never reaches the authorization point.
- [admission.rs](src/admission.rs) runs the gateway checks that follow: the token, the authorization point, a missing `api-version`, and the subscription. It runs them in one place for the resource group routes and for any other service's route that declares access.
- [lib.rs](src/lib.rs) also serves the cloud metadata.
- A `HEAD` answer never has a body. A `GET` of the same group shows the group's state and doesn't reproduce the `HEAD` error.
- The delete's operation ID comes from the shared randomness source, with a seed the provider draws when it starts. No command sets that seed.
- The list cursor `continuation` is the last group's name as lowercase hexadecimal UTF-8, unsigned. Azure's `$skiptoken` is opaque, so the cursor is Azure Double's own.

## Settling a delete

The first request at or after the delete's end settles it: a poll, or a request that reaches the group or a resource in it. Every request applies the same rule: the holdings at the end decide.

- A resource counts as a holding when a write has published it and confirmed it, and the group heard so before the end.
- The outcome is recorded with one compare-and-swap on the group's entry. The operation link copies it from there.
- A finished delete stays finished when the clock moves back, as [scheduled evaluations](../../docs/design/ambient-conditions.md#scheduled-evaluations) require.
- A delete waits for no other request: a write into the group in progress doesn't hold it back.

### Publishing into a group

A provider publishes a resource in a group through the instance's resource index. The index asks the group three times:

| Question | When | A group being deleted | A deleted group |
|---|---|---|---|
| 1 | Before the publish | `409 ResourceGroupBeingDeleted`; nothing is published | `404 ResourceGroupNotFound`; nothing is published |
| 2 | After the publish | The group notes the write on its entry | `404`; the write takes back its version |
| 3 | After the write marks the resource confirmed | The group removes the note; the resource is a holding | `404`; the write takes back its version |

- A group that admits the write ties the resource to its incarnation. Each create of a missing group is a new incarnation, never reused, even under the same name.
- A write admitted under a deleted incarnation gets `404`, and its resource is never readable, even if a group with the same name exists now.
- When a write in the group created again has already published the same resource, the earlier write is refused before it writes anything.
- A delete whose end comes while the group still notes a write doesn't count that write's resource, even if it is marked confirmed. The outcome is the same whether a poll or the write's own question sees the end first.

### Overlapping writes

- A write that replaces a confirmed resource of the same incarnation keeps that write's admission and asks the group as confirmed. Its first question removes the earlier write's note, so the resource is a holding from then on.
- The replacing write chooses from the resource it replaces alone, which its compare-and-swap checks, and never from the group's notes.
- A write that replaces an unconfirmed resource asks under its own number. The resource is a holding only if that write's last question comes before the end, even though the replaced write still returns success.
- A refused write takes back only the version it wrote, so a newer write of the same resource stays.
- A resource is readable only once a write confirmed it and the group heard so, while its incarnation lives. No resource reads `200` and later `404` because of a delete that succeeded.

The `PUT` refusal is decided at the [gate](../../docs/providers.md#ask-the-authorization-point) that every provider's call goes through, after the authorization point allows the request. A resource ID's `resourceGroups` segment is decoded and compared without regard to ASCII case in every check. A `PATCH` or `DELETE` of a resource isn't refused, because neither can make a new resource.

## Template deployments

- [deployments.rs](src/deployments.rs) serves the routes, runs a deployment, and keeps its record. A deployment runs inside its `PUT`, with no background worker. It sends up to eight independent resources at a time through [`dispatch`](../../docs/providers.md#call-a-resource-manager-route), as the caller of the `PUT`.
- [template.rs](src/template.rs) reads a template into a plan before anything is sent. It parses and evaluates expressions, and orders the resources by `dependsOn` and `reference()`. Its limits bound the memory and the depth that one template can use.
- [relaxed.rs](src/relaxed.rs) reads the JSON that the Azure CLI sends, with comments, unquoted names, and line breaks in strings. It also finds the line and column of a parameter for an error.
- [unique.rs](src/unique.rs) computes `uniqueString`.

## Tests

The acceptance scripts run released clients in a container with only the loopback interface and `azure-double` on `PATH`.

- The [registration test](../../tests/acceptance/arm/cloud_registration.py) covers `cloud-registration-offline` with Azure CLI 2.94.1 in an Azure Linux 4 container. Run `python3 tests/acceptance/arm/cloud_registration.py https`, or `http` for plain HTTP. It checks the request, the local addresses, and the selected cloud, then restores the cloud list and settings. It reads the list at `2019-05-01` and selects `AzureStack`. It doesn't sign in.
- Under `--addressing named`, the [client registration test](../azure-double/tests/cloud_register.rs) registers the cloud through discovery from Resource Manager's address alone. It checks that discovery connects only to Resource Manager, and that the cloud has the authority, audience, Microsoft Graph address, and Key Vault suffix of the printed command. It then signs in and lists the tenant's users.
- The [delete test](../../tests/acceptance/arm/resource_group_delete.py) runs Azure CLI 2.94.1 through `azure-double client run azure-cli`. It creates, checks, and deletes a group with `az group delete --yes --debug`, and compares each poll with the request log. Without a `Retry-After`, the CLI polls at once and again 30 seconds later. A second delete with `--no-wait` sends no poll.
- The [versions test](../../tests/acceptance/arm/resource_group_versions.py) runs `azure-mgmt-resource` 23.1.1, 24.0.0, or 26.0.0 without setting an API version. It manages groups, checks that a delete at `2025-04-01` gets `501`, and checks the request log and the Activity Log. The Azure CLI 2.94.1 image bundles 24.0.0, and the [client probes' image](../../tests/acceptance/client-endpoints/python/Containerfile) installs 26.0.0.
- The [SDK location tests](../../tests/acceptance/arm/list_locations_sdk.py) and [CLI location tests](../../tests/acceptance/arm/list_locations_cli.py) each start their own instance. Give the name of a test to run only that one. The SDK tests need [requirements.txt](../../tests/acceptance/arm/requirements.txt). They cover the 18 location scenarios with settled expectations, and 3 stay open.
- The [subscription tests](../azure-double/tests/arm_subscriptions.rs), [audience tests](../azure-double/tests/arm_subscription_audience.rs), [tenant tests](../azure-double/tests/arm_tenants.rs), and [HTTP tests](../azure-double/tests/request.rs) check the exact answers and refusals without a client.
- The [deployment suite](../../tests/acceptance/arm/deployments/Program.cs) runs the .NET deployment client against its 20 cases, with `cargo xtask acceptance-suite arm/deployments`. The [deployment tests](../azure-double/tests/arm_deployments.rs) check the exact answers and refusals without a client.

Registration covers 1 of the 33 required Resource Manager scenarios, and 25 more have fixed expectations. Seven required scenarios and one optional scenario have unresolved expectations. No Resource Manager scenario counts the subscription read or list, the tenant list, or the location list as covered.

## Sources for the answers

[operations.yaml](../../docs/services/arm/operations.yaml) cites the sources of each answer row. These sources back the page's other choices.

| Choice | Source |
|---|---|
| Subscription read refusals | [Azure CLI extension recording](https://github.com/Azure/azure-cli-extensions/blob/af1f88c2a4bb20c6c9bab422967a15d7805259a5/src/quantum/azext_quantum/tests/latest/recordings/test_submit.yaml#L1256-L1294)<br>[Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/e7d919d784bb972e72a18540151882fe266cc47a/src/RedisCache/RedisCache.Test/SessionRecords/Microsoft.Azure.Commands.RedisCache.Test.ScenarioTests.RedisCacheTests/TestSetNonExistingRedisCacheTest.json#L3-L71)<br>[Azure.ResourceManager recording](https://github.com/Azure/azure-sdk-assets/blob/dd685d29e8f61af94e434e37f5d604521e073f15/net/sdk/resourcemanager/Azure.ResourceManager/tests/SessionRecords/SubscriptionCollectionTests/Exists.json#L3-L36)<br>[Azure SDK for Go recording](https://github.com/Azure/azure-sdk-for-go/blob/afe50fd72562cd72673e00aa90a9d191e67e3ab1/sdk/internal/recording/testdata/recordings/TestRecordingSanitizer/TestUriSubscriptionIdSanitizer.json)<br>[Microsoft Q&A response](https://learn.microsoft.com/en-us/answers/questions/1055230/logic-app-run-issues) |
| Locally defined answers | The `common` challenge for an unknown subscription, the message for a repeated `api-version`, the supported-version list, and `InvalidAuthenticationToken` |
| Lists without `nextLink` | [Subscriptions specification](https://github.com/Azure/azure-rest-api-specs/blob/da3bbe59ba9d7c03f07679671bbdf2112a86abf0/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L127-L160)<br>[Azure REST API reference](https://learn.microsoft.com/en-us/rest/api/azure/) |
| Subscription list scoped to the token's tenant | [Azure CLI comment](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/_profile.py#L29) |
| Tenant list versions | Az.Accounts 5.5.4 [tries `2021-01-01`](https://github.com/Azure/azure-powershell/blob/6d6a4463a56dab0a0774a8c9b3508fa179977468/src/Accounts/Accounts/Models/SubscriptionClientProxy.cs#L66-L67) and [falls back to `2016-06-01`](https://github.com/Azure/azure-powershell/blob/6d6a4463a56dab0a0774a8c9b3508fa179977468/src/Accounts/Accounts/Models/SubscriptionClientProxy.cs#L127)<br>Azure CLI 2.94.1 [sends `2022-12-01`](https://github.com/Azure/azure-cli/blob/azure-cli-2.94.1/src/azure-cli-core/azure/cli/core/profiles/_shared.py#L179) |
| Location fields | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/subscriptions/stable/2022-12-01/subscriptions.json#L201-L245)<br>[Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/appservice/tests/latest/recordings/test_functionapp_cors.yaml) |
| Cloud list at `2019-05-01` | [Azure CLI air-gapped cloud guide](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/doc/use_cli_in_airgapped_clouds.md#L58-L67)<br>[`AzureCLI@2` cloud selection](https://github.com/microsoft/azure-pipelines-tasks/blob/75ccefade2d3312d2abd84538a9c867dbdd7d204/Tasks/AzureCLIV2/azureclitask.ts#L448-L451) |
| Resource group answers | [Azure CLI recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group.yaml)<br>[azure-sdk-for-python recording](https://github.com/Azure/azure-sdk-for-python/blob/fd43b8ff67354faf9173ea31576d249e9a40403a/sdk/resources/azure-mgmt-resource/tests/recordings/test_mgmt_resource.test_resource_groups.yaml#L224-L227) for `$top` and `nextLink` |
| Write into a missing group | [Azure PowerShell recording](https://github.com/Azure/azure-powershell/blob/7681758b0a36f14c54aea2d38cab813304b04923/src/KeyVault/KeyVault.Test/SessionRecords/Microsoft.Azure.Commands.KeyVault.Test.ScenarioTests.KeyVaultManagementTests/TestCreateNewVault.json#L2170-L2240) |
| Group delete or poll at `2025-04-01` refused | No published response shows which `api-version` its `Location` link carries |
| Deployment answers | [Azure CLI recording of `az deployment group`](https://github.com/Azure/azure-cli/blob/5af7f6b7cc7c74fb9432db9b5f1718882d0b359f/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_group_deployment.yaml)<br>[Azure CLI recording with `InvalidTemplate`](https://github.com/Azure/azure-cli/blob/5af7f6b7cc7c74fb9432db9b5f1718882d0b359f/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_resource_group_deployment.yaml)<br>[Specification](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/deployments/stable/2025-04-01/deployments.json) |
| `DeploymentNotFound` | [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/2184053/deploymentnotfound) |
| `DeploymentFailed` | [Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/5457555/deploymentfailed-for-az-deployment-group-create-re) |
| `uniqueString` | [String functions](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/template-functions-string#uniquestring)<br>Values from [Bicep CLI 0.50.24](https://github.com/Azure/bicep/releases/tag/v0.50.24)<br>[MurmurHash3](https://github.com/aappleby/smhasher/blob/master/src/MurmurHash3.cpp) |

## Answers not checked against Azure

No released-client run or recording confirms these answers. Each is a candidate for a case in [pack.json](../../tests/acceptance/arm/pack.json).

- The `401` answers on resource group paths follow the subscription read's; no recording shows a `401` on a group path.
- Resource group answers at `2025-04-01` rest on the specification only.
- The resource group list's name order and `continuation` cursor are Azure Double's own.
- The 10-second delete delay is Azure Double's own; the recording shows a delete still running 1 second in and finished 16 seconds in.
- The tenant list's `Home` category for every tenant.
- The `401` answers on deployment paths follow the subscription read's, as on group paths.
- The text of a template syntax error is Azure Double's own.
- The first word of the `DeploymentNotFound` message is inferred, because the published text leaves it out.
- A validate that succeeds for a resource its service would refuse is Azure Double's own choice.
- A deployment with an existing name answers `200` and replaces the record.
- A deployment list in name order, in one page, is Azure Double's own.
- Each `501` of a template is Azure Double's own. [Not supported in a template](../../docs/services/arm/operations.md#not-supported-in-a-template) lists them.
