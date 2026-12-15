# Resource groups

Azure Double emulates [resource groups](https://learn.microsoft.com/azure/azure-resource-manager/management/manage-resource-groups-python) in the Azure Resource Manager control plane at api-version 2022-09-01. A test creates, checks, lists, and deletes resource groups in a subscription that exists only in the emulator. The [overview](../overview.md) describes the rest of Azure Double.

## Operations

| Operation | Microsoft documentation |
|---|---|
| ResourceGroups_CreateOrUpdate | [Resource Groups - Create Or Update](https://learn.microsoft.com/rest/api/resources/resource-groups/create-or-update) |
| ResourceGroups_CheckExistence | [Resource Groups - Check Existence](https://learn.microsoft.com/rest/api/resources/resource-groups/check-existence) |
| ResourceGroups_List | [Resource Groups - List](https://learn.microsoft.com/rest/api/resources/resource-groups/list) |
| ResourceGroups_Delete | [Resource Groups - Delete](https://learn.microsoft.com/rest/api/resources/resource-groups/delete) |

## Point a client at the emulator

The released azure-mgmt-resource 23.1.1 package reaches the emulator through its [documented `base_url` argument](https://learn.microsoft.com/python/api/azure-mgmt-resource/azure.mgmt.resource.resourcemanagementclient). Pass the emulator's address as `base_url` when you create `ResourceManagementClient`; the client needs no other change.

## Coverage

The table lists each scenario the emulator supports, each it doesn't implement yet with the reason, and each experience it doesn't emulate with the sources that show the difference.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `rg-create-or-update` | Supported | Required. Acceptance: passed with azure-mgmt-resource 23.1.1. |
| `rg-created-vs-existing` | Not implemented | Open in the locked scenarios (investigation rg-put-status): https://github.com/Azure/azure-rest-api-specs/blob/2e5d83cb6120f521e833f7dfc56f6397592581dd/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json#L569-L623 describes 200 and 201 identically, and no recording shows which status Azure returns for an existing group. |
| `rg-check-existence-absent` | Supported | Required. Acceptance: passed with azure-mgmt-resource 23.1.1. |
| `rg-check-existence-present` | Supported | Required. Acceptance: passed with azure-mgmt-resource 23.1.1. |
| `rg-list-follows-next-link` | Supported | Required. Acceptance: passed with azure-mgmt-resource 23.1.1. |
| `rg-delete` | Supported | Required. Acceptance: passed with azure-mgmt-resource 23.1.1. |
| bearer-token-after-claims-challenge | Unsupported | This build never sends a claims challenge. Resource Manager sends one when continuous access evaluation revokes the caller's session, and the use case puts no session revocation in scope, so no scenario can make the double send the 401 that starts this form. Sources: https://github.com/Azure/azure-sdk-for-python/blob/fa77a41bf294c9d965ce25f31b46edfdd9398355/sdk/core/azure-mgmt-core/azure/mgmt/core/policies/_authentication.py#L49-L68 |
| Deleting a resource group that still holds resources deletes those resources too. | Unsupported | The use case deletes an empty group, and this build adds no resource type that a group could hold, so a cascade would be state with no scenario to check it (P8). The coverage matrix lists the cascade as not supported, so a test that relies on it fails visibly instead of passing on an empty group (P3). A later service whose resources live in resource groups adds the cascade with scenarios of its own. Sources: https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/delete?view=rest-resources-2021-04-01 (retrieved 2026-12-12): "When you delete a resource group, all of its resources are also deleted."; docs/design/principles.md#p3-support-only-proven-behavior |
<!-- coverage-matrix:end -->

## Seed and inspect resource groups

Open the **Resource groups** page in the Portal to see the subscription's groups. The screenshots show the page with two fictional groups.

![The Resource groups page in the light theme, listing two fictional resource groups](../images/services/resource-groups/resource-groups-light.png)

![The Resource groups page in the dark theme, listing two fictional resource groups](../images/services/resource-groups/resource-groups-dark.png)

With the emulator's address in `ENDPOINT`, this command seeds a group:

```console
$ curl -s -X PUT "$ENDPOINT/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups/contoso-test-rg?api-version=2022-09-01" -H "Content-Type: application/json" -d '{"location": "eastus"}'
{"id":"/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/contoso-test-rg","name":"contoso-test-rg","type":"Microsoft.Resources/resourceGroups","location":"eastus","properties":{"provisioningState":"Succeeded"}}
```

This command lists the subscription's groups:

```console
$ curl -s -X GET "$ENDPOINT/subscriptions/00000000-0000-0000-0000-000000000000/resourcegroups?api-version=2022-09-01"
{"value":[{"id":"/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/contoso-test-rg","name":"contoso-test-rg","type":"Microsoft.Resources/resourceGroups","location":"eastus","properties":{"provisioningState":"Succeeded"}}]}
```

## Differences from Azure

- Deleting a resource group that still holds resources deletes those resources too. The emulator has no resource types a group could hold, so it deletes only the group.
- `rg-created-vs-existing`: no source shows which status Azure returns when a test creates a group that already exists, so the emulator doesn't implement that case yet.
- `bearer-token-after-claims-challenge`: the emulator never sends a claims challenge, so a client that resends a request after one has no challenge to answer.
