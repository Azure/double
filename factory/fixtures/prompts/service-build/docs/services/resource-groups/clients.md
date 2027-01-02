# Tested clients

[Resource groups](README.md) / Tested clients

This page gives the evidence for each behavior of the resource groups emulator.

## Cases by client

The table lists each scenario the emulator supports, each it doesn't implement yet with the reason, and each experience it doesn't emulate with the sources that show the difference.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `rg-create-or-update` | Supported | Required. Acceptance: passed. |
| `rg-created-vs-existing` | Not implemented | Open in the locked scenarios (investigation rg-put-status): https://github.com/Azure/azure-rest-api-specs/blob/2e5d83cb6120f521e833f7dfc56f6397592581dd/specification/resources/resource-manager/Microsoft.Resources/stable/2022-09-01/resources.json#L569-L623 describes 200 and 201 identically, and no recording shows which status Azure returns for an existing group. |
| `rg-check-existence-absent` | Supported | Required. Acceptance: passed. |
| `rg-check-existence-present` | Supported | Required. Acceptance: passed. |
| `rg-list-follows-next-link` | Supported | Required. Acceptance: passed. |
| `rg-delete` | Supported | Required. Acceptance: passed. |
| bearer-token-after-claims-challenge | Unsupported | This build never sends a claims challenge. Resource Manager sends one when continuous access evaluation revokes the caller's session, and the use case puts no session revocation in scope, so no scenario can make the double send the 401 that starts this form. Sources: https://github.com/Azure/azure-sdk-for-python/blob/fa77a41bf294c9d965ce25f31b46edfdd9398355/sdk/core/azure-mgmt-core/azure/mgmt/core/policies/_authentication.py#L49-L68 |
| Deleting a resource group that still holds resources deletes those resources too. | Unsupported | The use case deletes an empty group, and this build adds no resource type that a group could hold, so a cascade would be state with no scenario to check it (P8). The coverage matrix lists the cascade as not supported, so a test that relies on it fails visibly instead of passing on an empty group (P3). A later service whose resources live in resource groups adds the cascade with scenarios of its own. Sources: https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/delete?view=rest-resources-2021-04-01 (retrieved 2026-12-12): "When you delete a resource group, all of its resources are also deleted."; docs/design/principles.md#p3-support-only-proven-behavior |
<!-- coverage-matrix:end -->
