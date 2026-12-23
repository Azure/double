# Role-based access

This intended design describes how Azure Double emulates [Azure role-based access control (Azure RBAC)](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview) for every service. Azure Resource Manager (ARM) serves role definitions, role assignments, deny assignments and management groups. The [authorization point](../providers.md#ask-the-authorization-point) checks them on each control-plane and data-plane request that Azure RBAC governs. The page also covers conditions, effective access, the portal, the command line, the Activity Log, and the layers that build it.

The design builds on these parts of main:

- The authorization point: `Authorizer`, `Gate`, `Standard` and `Principal` in [authorization.rs](../../crates/azure-double-provider/src/authorization.rs). `Standard` passes the provider's verdict through and is documented as the base that a role-checking wrapper builds on.
- The [directory](../management.md#tenants), which holds each tenant's users, groups, service principals and subscriptions with per-resource versions. `Tenant::transitive_groups` in [tenant.rs](../../crates/azure-double-directory/src/tenant.rs) finds every group that holds a principal, directly or through nested groups.
- The [Activity Log projection](../../crates/azure-double-monitor/src/activity_log.rs), which turns a role assignment write at subscription or resource group scope into an event ([Activity Log coverage](../providers/monitor/README.md)).
- [Feature flags](feature-flags.md).

On main, any caller with a valid token may run any operation that Azure RBAC would govern, and Key Vault's `grants` emulate its access-policy model ([Azure services](../services.md#not-emulated)). The [control plane design](arm-control-plane.md#follow-a-request) asks ARM to check Azure RBAC, including inherited assignments, and the [provider dispatch design](arm-provider-dispatch.md#check-access-once-at-arm) runs that check once at ARM. This page defines what the check reads and how it decides.

## Evidence

Each behavior on this page carries one of these labels, as [Support only proven behavior](principles.md#p3-support-only-proven-behavior) and [Evidence decides](principles.md#p13-evidence-decides) require.

| Label | Meaning |
|---|---|
| Recorded | A released client's recorded session shows the request and the answer. The recordings are the Azure CLI role tests at [azure-cli@4e50574c](https://github.com/Azure/azure-cli/tree/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings), the 2.94.1 release. |
| Specified | The REST API specification at [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/tree/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization) defines it. |
| Published | A Microsoft Learn page states it. Learn pages aren't version-pinned. |
| Inferred | It follows from the sources above, and the row gives the reasoning. |
| Unknown | No inspected public source shows it. |

An Unknown answer is Azure Double's `501 NotImplemented`. Its message gives the case and, where Learn publishes one, the error code Azure uses. The answer stays `501` until a recording shows Azure's status and body, as the dispatch design does for token outcomes without a published answer. When a recording and the specification differ, the recording decides.

## What released clients send

The tests use the Azure CLI 2.94.1 image that the [client endpoint probes](../client-endpoints.md#azure-cli) run. Its [requirements file](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/requirements.py3.Linux.txt#L25) installs `azure-mgmt-authorization` 5.0.0b2, and [line 53](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/requirements.py3.Linux.txt#L53) installs `azure-mgmt-managementgroups` 1.0.0. The stable `azure-mgmt-authorization` 4.0.0 sends its default version, `2022-04-01`, for the four `Microsoft.Authorization` types below, because its [profile](https://github.com/Azure/azure-sdk-for-python/blob/6f79e8e724499cb49d2d727765ff80e3078c823b/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/_authorization_management_client.py#L56-L104) maps none of them to another version.

| Resource type | Azure CLI 2.94.1 | `azure-mgmt-authorization` 4.0.0 | Specification at azure-rest-api-specs@fa06e2af |
|---|---|---|---|
| `Microsoft.Authorization/roleAssignments` | `2022-04-01` ([L1783](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L1783)) | `2022-04-01` | [stable 2022-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json) |
| `Microsoft.Authorization/roleDefinitions` | `2022-05-01-preview` ([L2152](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L2152)) | `2022-04-01` | [preview 2022-05-01-preview](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2022-05-01-preview/authorization-RoleDefinitionsCalls.json), [stable 2022-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json) |
| `Microsoft.Authorization/permissions` | `2022-05-01-preview` ([L3397](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L3397)) | `2022-04-01` | The two role definitions files |
| `Microsoft.Authorization/denyAssignments` | `2024-07-01-preview` ([L1528](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L1528)) | `2022-04-01` | [preview 2024-07-01-preview](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2024-07-01-preview/authorization-DenyAssignmentCalls.json), [stable 2022-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-DenyAssignmentCalls.json) |
| `Microsoft.Management/managementGroups` | `2021-04-01` (`azure-mgmt-managementgroups` 1.0.0, [L45](https://github.com/Azure/azure-sdk-for-python/blob/ea11f0a8bf1d54376f535610a875cfde66d2e5b2/sdk/managementgroups/azure-mgmt-managementgroups/azure/mgmt/managementgroups/_configuration.py#L45)) | Not applicable | [stable 2021-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json) |

The CLI column comes from `azure-mgmt-authorization` 5.0.0b2 at [azure-sdk-for-python@2537ddc6](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py). The specification's readme tag [`package-2022-04-01`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/readme.md#L329-L350) holds the stable 2022-04-01 role assignments, role definitions and deny assignments files. The newer combined tags, such as [`package-2026-06-01-preview`](

Azure Double serves each type at the versions in its row. ARM answers any other version with the route's unsupported-version answer before the handler runs, as the [dispatch design](arm-provider-dispatch.md#check-access-once-at-arm) defines. The status and code Azure sends for an unserved `Microsoft.Authorization` or `Microsoft.Management` version are Unknown, so that answer is `501`.

## Scopes and IDs

A role assignment applies at its scope and at every scope below it ([Published: scope](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#scope)). Azure has four scope levels ([Published: scope levels](https://learn.microsoft.com/en-us/azure/role-based-access-control/scope-overview#scope-levels)), and recorded lists show a fifth above them, the root `/`.

| Scope | Format | Evidence |
|---|---|---|
| Root | `/` | Recorded: an `atScope()` list at a resource group returns an assignment at `/` ([test_role_assignment_scenario.yaml#L770-L786](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L770-L786)) |
| Management group | `/providers/Microsoft.Management/managementGroups/{groupId}` | Published ([scope format](https://learn.microsoft.com/en-us/azure/role-based-access-control/scope-overview#scope-format)); Recorded in the same list |
| Subscription | `/subscriptions/{subscriptionId}` | Published, Recorded |
| Resource group | `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}` | Published, Recorded |
| Resource | `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/{providerName}/{resourceType}/{resourceName}` | Published; Recorded for a network security group ([L10175](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L10175)) |
| Data item below a resource | The resource ID followed by the item's path, such as `{vaultId}/secrets/{secretName}` | Published: Key Vault roles can be assigned on individual keys, secrets and certificates ([Key Vault RBAC guide](https://learn.microsoft.com/en-us/azure/key-vault/general/rbac-guide)). The path form is Inferred from the resource ID form. |

The [management groups overview](https://learn.microsoft.com/en-us/azure/governance/management-groups/overview) publishes the hierarchy rules: each tenant has one root management group whose ID is the tenant ID and whose display name is `Tenant root group`, a new subscription sits under the root group, a hierarchy holds up to six levels below the root, and a directory holds up to 10,000 groups.

This diagram shows the chain the authorization point walks for a request to read a Key Vault secret:

```mermaid
flowchart TD
    root["Root: /"] --> tenantRoot["Tenant root group: /providers/Microsoft.Management/managementGroups/{tenantId}"]
    tenantRoot --> group["Management group, up to six levels"]
    group --> subscription["Subscription"]
    subscription --> resourceGroup["Resource group"]
    resourceGroup --> vault["Vault: .../providers/Microsoft.KeyVault/vaults/{vaultName}"]
    vault --> secret["Secret: {vaultId}/secrets/{secretName}"]
```

A role assignment's ID is `{scope}/providers/Microsoft.Authorization/roleAssignments/{roleAssignmentName}`. Its name ["can be any valid GUID"](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json#L339) (Specified), and it's unique in the tenant: ["You can't create two role assignments with the same name, even in different Azure subscriptions"](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---arm-template-role-assignment-returns-badrequest-status) (Published).

A role definition's ID has a subscription form, `/subscriptions/{subscriptionId}/providers/Microsoft.Authorization/roleDefinitions/{roleDefinitionId}`, and a tenant form, `/providers/Microsoft.Authorization/roleDefinitions/{roleDefinitionId}` ([Specified: `RoleDefinitions_GetById`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json#L354-L368)). A read or list at a subscription scope, or below it, returns the subscription form ([Recorded: Reader by ID](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_built_in_role_definition_scenario.yaml#L18)). The form a list at management group scope returns is Unknown.

## Where the data lives

Role assignments, custom role definitions, deny assignments and management groups live in the [directory](../management.md#tenants), each tenant's in its own collection, beside the users, groups and subscriptions they refer to. A [tenant document](../management.md#tenants) gains four keys, each holding resources in the shape ARM returns:

| Key | Holds |
|---|---|
| `managementGroups` | Management groups under the root group. Each gives its parent in `properties.details.parent.id` and its subscriptions as `properties.children` entries of type `/subscriptions` ([Specified: `ManagementGroupChildType`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L1353-L1367)). A subscription that no group lists sits under the root group. |
| `roleDefinitions` | Custom roles. Built-in roles come from the built-in list and aren't part of a document. |
| `roleAssignments` | Role assignments at any scope, including `/`. |
| `denyAssignments` | Deny assignments. |

The existing `azure-double tenant resource list`, `show`, `set` and `delete` commands ([management reference](../management-reference.md)) and the portal's [Directory](../portal.md#directory) page manage each new collection by its GUID or group ID, with no new command. Each write keeps the directory's per-resource versions, and each request reads one consistent `Arc<Tenant>`, so an evaluation never sees half a change ([No locks](principles.md#p9-no-locks)). ARM's routes and the management commands change the same collections through one validation, so a duplicate assignment, a role that doesn't exist or a custom role that breaks a limit fails on both paths, each in its own error format ([Don't repeat yourself](principles.md#p14-dont-repeat-yourself-dry)).

## Role assignments

ARM serves these operations at `2022-04-01`. Line numbers point into the [stable 2022-04-01 role assignments file](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json).

| Operation | Request | Answer | Evidence |
|---|---|---|---|
| `RoleAssignments_Create` | `PUT {scope}/providers/Microsoft.Authorization/roleAssignments/{roleAssignmentName}` | `201` with the assignment | Specified (L319, L361); Recorded ([test_role_assignment_create_update.yaml#L132-L137](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_create_update.yaml#L132-L137)) |
| `RoleAssignments_Get` | `GET` the same path | `200` with the assignment | Specified (L265) |
| `RoleAssignments_Delete` | `DELETE` the same path | `200` with the deleted assignment | Recorded ([test_role_assignment_scenario.yaml#L9480-L9514](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L9480-L9514)) |
| `RoleAssignments_Delete` of a name that holds no assignment | `DELETE` the same path | `204` | Inferred: the specification lists `204` (L427) beside `200`, and a recorded delete of an existing assignment answers `200` |
| `RoleAssignments_GetById`, `CreateById`, `DeleteById` | The same methods on `/{roleAssignmentId}` | As above | Specified (L49, L95, L149) |
| `RoleAssignments_ListForScope`, `ListForSubscription`, `ListForResourceGroup`, `ListForResource` | `GET {scope}/providers/Microsoft.Authorization/roleAssignments` | `200` with one page and no `nextLink` | Specified (L198, L444, L585, L497); Recorded: a list of 284 assignments in one page (L770-L786) |

The body holds `roleDefinitionId`, `principalId`, `principalType`, `scope`, `condition`, `conditionVersion`, `description` and `delegatedManagedIdentityResourceId`, and the read-only `createdOn`, `updatedOn`, `createdBy` and `updatedBy`. The `201` of a create carries `createdBy: null` and the caller's object ID in `updatedBy`, and a later answer carries the caller in both (Recorded at the lines above and in the delete body at [L9484](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L9484)). `principalType` is `User`, `Group`, `ServicePrincipal`, `ForeignGroup` or `Device` (Specified, L711).

The list filters work as follows. The specification's [`$filter` description](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json#L220) and Learn's [list role assignments using the REST API](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-assignments-list-rest) define them.

| `$filter` | Returns | Evidence |
|---|---|---|
| `atScope()` | Assignments at the scope and above it, including each management group above and `/`, and none below | Specified, Published; Recorded at a resource group ([L786](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L786)) and at a subscription, without the group's assignments ([L11238](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L11238)) |
| `assignedTo('{objectId}')` | Assignments to a user or service principal and to every group that holds it, directly or through nested groups, at, above or below the scope | Published; Recorded: a group's assignment at a resource group, listed at the subscription ([L7260](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L7260)) |
| `atScope() and assignedTo('{objectId}')` | Both conditions | Published |
| `principalId eq '{objectId}'` | Assignments to that principal alone, at, above or below the scope | Specified, Published; Recorded ([L12674](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L12674)) |
| None | Assignments at, above and below the scope | Inferred: `atScope()` narrows the list to the scope and above, and `principalId eq` reaches below it, so the unfiltered list covers all three. `az role assignment list` without `--scope` or `--assignee` sends it ([custom.py#L692](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L692)), and no inspected recording shows its answer. Layer 2 confirms it with a recording or answers `501`. |
| `assignedTo()` with a group's ID, `atScope()` with `principalId eq`, or any other filter | `501` | Unknown. Learn says `assignedTo()` takes only a user or service principal, and the CLI's [`_search_role_assignments`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L675-L712) notes that `atScope()` and `principalId eq` can't be combined. |

ARM refuses these writes:

| Case | Answer | Evidence |
|---|---|---|
| A `PUT` under a new name for a principal, role and scope that an assignment already holds | `409 RoleAssignmentExists`, "The role assignment already exists." The CLI treats it as success and returns the existing assignment ([custom.py#L327](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L327)). | Recorded ([L735-L768](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L735-L768)) |
| A `PUT` to an existing name with another principal, role, tenant or scope | `400 RoleAssignmentUpdateNotPermitted`, "Tenant ID, application ID, principal ID, and scope are not allowed to be updated." | Published ([troubleshooting](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---arm-template-role-assignment-returns-badrequest-status)) |
| A `PUT` without `principalType` for a principal the directory doesn't hold | `PrincipalNotFound` with the published message; its status is Unknown, so `501` | Published ([troubleshooting](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---assigning-a-role-to-a-new-principal-sometimes-fails)) |
| A `PUT` with `principalType` for a principal the directory doesn't hold | Accepted. The assignment applies once a principal with that object ID exists. | Inferred: Learn tells callers to set `principalType` to avoid `PrincipalNotFound` for a principal that hasn't replicated |
| A `PUT` whose `roleDefinitionId` no role holds, or whose name isn't a GUID | `501` | Unknown |
| A `PUT` of a custom role with data actions at management group scope | `501` | Published as a limit ([custom role limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#custom-role-limits)); the answer is Unknown |
| A subscription's 5,001st assignment | `RoleAssignmentLimitExceeded`; its status is Unknown, so `501` | Published ([limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshoot-limits#symptom---no-more-role-assignments-can-be-created)) |
| A caller without `Microsoft.Authorization/roleAssignments/write` at the scope, with enforcement on | `403 AuthorizationFailed` | Published ([troubleshooting](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---authorization-failed)), as the dispatch design cites |

`az role assignment create` without `--assignee-principal-type` looks the principal up through Microsoft Graph's `directoryObjects/getByIds` ([custom.py#L1893-L1902](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L1893-L1902)). Azure Double's [Microsoft Graph routes](../services/graph/routes.md) don't serve it, and layer 3 adds it.

## Role definitions

A role definition holds `roleName`, `description`, `type` (`BuiltInRole` or `CustomRole`), `assignableScopes`, and `permissions`: `actions`, `notActions`, `dataActions` and `notDataActions` ([Published: role definitions](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions)). At `2022-05-01-preview`, a permission also holds `condition` and `conditionVersion` ([Specified, L454-L459](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2022-05-01-preview/authorization-RoleDefinitionsCalls.json#L454-L459)).

ARM serves `RoleDefinitions_Get`, `GetById`, `List`, `CreateOrUpdate` and `Delete` at both versions. `CreateOrUpdate` answers `201` ([Specified, L184](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2022-05-01-preview/authorization-RoleDefinitionsCalls.json#L184); [Recorded](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_custom_role_definition_scenario.yaml#L29-L61)). The list takes `roleName eq '{name}'`, matched without regard to letter case ([Recorded: `'reader'` finds Reader](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_create_update.yaml#L75)). An unfiltered list returns every built-in role and each custom role assignable at the scope, in one page ([Recorded: 639 roles](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_built_in_role_definition_scenario.yaml#L159)). The specification also describes `atScopeAndBelow()`, which searches ["below the given scope as well"](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json#L321), and the CLI sends only `roleName eq` ([custom.py#L275-L279](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L275-L279)). Which custom roles count as below a scope is Unknown, so `atScopeAndBelow()` and any other filter get `501`.

### Built-in roles

Azure Double serves every built-in role from one record for every service. The record comes from the recorded `az role definition list` answer above, which holds every built-in role with its fixed GUID and permissions under the MIT license of the Azure CLI repository. A generator keeps only the `BuiltInRole` entries, writes them to one data file with the recording's commit, and a test fails when the file and the pinned recording disagree. The GUIDs match Learn's [Azure built-in roles](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles), for example:

| Role | ID | Service |
|---|---|---|
| Owner | `8e3af657-a8ff-443c-a75c-2fe8c4bcb635` | Resource Manager |
| Contributor | `b24988ac-6180-42a0-ab88-20f7382dd24c` | Resource Manager |
| Reader | `acdd72a7-3385-48ef-bd42-f606fba81ae7` | Resource Manager |
| User Access Administrator | `18d7d88d-d35e-4fb5-a5c3-7773c20a72d9` | Resource Manager |
| Role Based Access Control Administrator | `f58310d9-a9f6-439a-9e8d-f62e7b41a168` | Resource Manager |
| Key Vault Administrator | `00482a5a-887f-4fb3-b363-3b7fe8e74483` | Azure Key Vault |
| Key Vault Secrets Officer | `b86a8fe4-44ce-4948-aee5-eccb2c155cd7` | Azure Key Vault |
| Key Vault Secrets User | `4633458b-17de-408a-b874-0445c86b69e6` | Azure Key Vault |
| Key Vault Reader | `21090545-7ca7-4776-b22c-e363652d74d2` | Azure Key Vault |
| App Configuration Data Owner | `5ae67dd6-50cb-40e7-96ff-dc2bfa4b606b` | Azure App Configuration |
| App Configuration Data Reader | `516239f1-63e1-4d78-a4de-a74fb236a071` | Azure App Configuration |
| Storage Blob Data Owner | `b7e6dc6d-f1e8-4753-8033-0f276bb0955b` | Azure Storage |
| Storage Blob Data Contributor | `ba92f5b4-2d11-453d-a403-e96b0029c9fe` | Azure Storage |
| Storage Blob Data Reader | `2a2b9908-6ea1-4ae2-8e65-a410df84e7d1` | Azure Storage |

A service registers its roles by the actions it asks, with no copy of its own. Its routes declare the namespaces they serve, such as `Microsoft.KeyVault` ([type table](arm-provider-dispatch.md#learn-which-provider-owns-a-type)), and its roles are the built-in roles whose actions or data actions start with one of those namespaces. Owner, Contributor, Reader, User Access Administrator and Role Based Access Control Administrator belong to Resource Manager. A test fails when a provider asks for an action or data action that no built-in role grants, so a new route can't ship without a role that reaches it.

The full list also serves templates and scripts that assign a built-in role for a service Azure Double doesn't emulate, such as AcrPull for a managed identity: the assignment is stored and listed, and nothing checks its actions. Each emulated service's catalog entry shows its built-in roles from the same file ([service catalog](portal-service-catalog.md#what-a-person-sees)).

A built-in role is read-only. A write to a built-in role's ID gets `501`, since its answer is Unknown.

### Custom roles

A custom role follows the [published limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#custom-role-limits):

- `assignableScopes` holds no `/` and no wildcard, and at most one management group. ARM doesn't check that the management group exists.
- A custom role with `dataActions` can't be assigned at management group scope, though it can be assigned at a subscription in that group.
- An action string holds at most one wildcard.
- A tenant holds up to 5,000 custom roles. The next one gets `RoleDefinitionLimitExceeded` ([limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshoot-limits#symptom---no-more-role-definitions-can-be-created)). Its status is Unknown, so Azure Double answers `501`.

A custom role is available for assignment at each of its `assignableScopes` and every scope below them ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions#assignablescopes)). Deleting a custom role that an assignment still uses fails with `RoleDefinitionHasAssignments` and the message `There are existing role assignments referencing role` ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---unable-to-delete-a-custom-role)). Its status is Unknown, so Azure Double answers `501` with that code. Another refusal whose message Learn doesn't publish, such as an assignable scope that breaks a limit, also gets `501`.

## Deny assignments

A deny assignment blocks actions for its principals at its scope, and it wins over every role assignment ([Published: evaluation](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#how-azure-rbac-determines-if-a-user-has-access-to-a-resource)). It holds `permissions` with the same four lists as a role, `principals`, `excludePrincipals`, `doNotApplyToChildScopes` and `isSystemProtected` ([Published: properties](https://learn.microsoft.com/en-us/azure/role-based-access-control/deny-assignments#deny-assignment-properties)). The principal `00000000-0000-0000-0000-000000000000` of type `SystemDefined` stands for every principal ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/deny-assignments#the-all-principals-principal)).

ARM serves the deny assignment reads at `2022-04-01` and `2024-07-01-preview`: `DenyAssignments_Get`, `GetById`, `List`, `ListForResourceGroup`, `ListForResource` and `ListForScope`, with the filters `atScope()`, `denyAssignmentName eq`, `principalId eq` and `gdprExportPrincipalId eq` ([Specified, L529-L535](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-DenyAssignmentCalls.json#L529-L535)).

Deny assignments come only from a tenant document or the `tenant resource` commands. Learn says that for generally available scenarios ["Azure creates and manages deny assignments"](https://learn.microsoft.com/en-us/azure/role-based-access-control/deny-assignments#how-deny-assignments-are-created). The `2024-07-01-preview` file adds `DenyAssignments_CreateOrUpdate` and `Delete`, but no inspected recording shows their answers, so ARM answers them with `501`.

## Management groups

ARM serves these reads at `2021-04-01`: `ManagementGroups_List` ([L56](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L56)), `ManagementGroups_Get` with `$expand=children` and `$recurse` ([L98](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L98)), `ManagementGroupSubscriptions_GetSubscription` ([L437](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L437)) and `ManagementGroupSubscriptions_GetSubscriptionsUnderManagementGroup` ([L479](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L479)) (Specified). Every tenant has its root group, with no document entry needed. The other `$expand` values and `$filter` get `501` until a recording shows their answers. `ManagementGroups_CreateOrUpdate` and `Delete` are long-running ([L207](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L207), [L301](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L301)), and layer 8 serves them once a recording of the CLI's management group commands shows their polling answers.

A management group's scope is above every subscription it holds, so an assignment there reaches each subscription, resource group, resource and data item below it.

## How the authorization point decides

Learn publishes the order of the evaluation ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#how-azure-rbac-determines-if-a-user-has-access-to-a-resource)): deny assignments first, then the caller's role assignments, then `Actions` minus `NotActions`, or `DataActions` minus `NotDataActions`, then conditions. Azure RBAC is additive, so the caller's access is the union of its assignments ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#multiple-role-assignments)).

A role-based authorizer wraps `Standard` and runs when the provider's verdict accepts the request. A refusal from the provider's checks stays the provider's answer. The authorizer reads the tenant that issued the caller's token, which the dispatch design's checks make the subscription's home tenant.

This flowchart shows the decision for one request:

```mermaid
flowchart TD
    verdict{"Provider verdict"} -->|Refused| refusal["Provider's refusal, unless accept-all overrides it"]
    verdict -->|Accepted| governed{"Does Azure RBAC govern this request?"}
    governed -->|No| allowService["Allow: the service's own model decided"]
    governed -->|Yes| identities["Caller's object ID plus every group that holds it"]
    identities --> deny{"A deny assignment on the chain matches a principal and the action?"}
    deny -->|Yes| denied["Deny with the service's 403"]
    deny -->|No| grant{"An assignment on the chain grants the action, and its condition holds or it has none?"}
    grant -->|Yes| allow["Allow"]
    grant -->|No| denied
```

The steps in words:

1. **Governed or not.** The provider says whether Azure RBAC governs the request. It does for every route that declares `access` at ARM, and for a data action whose service uses Azure RBAC. It doesn't for Microsoft Graph and the sign-in authority, whose access Microsoft Entra roles and app permissions decide ([Published: Azure roles and Microsoft Entra roles](https://learn.microsoft.com/en-us/azure/role-based-access-control/rbac-and-directory-admin-roles#differences-between-azure-roles-and-microsoft-entra-roles)). It doesn't for a Key Vault vault with `enableRbacAuthorization` set to `false`, whose access policies decide its data plane, as Key Vault's `grants` do on main.
2. **Identities.** The caller's object ID and its groups, from `Tenant::transitive_groups`, the same walk Microsoft Graph's `transitiveMemberOf` uses ([Don't repeat yourself](principles.md#p14-dont-repeat-yourself-dry)). Azure reads the groups from the token, which ["includes the user's group memberships (including transitive group memberships)"](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#how-azure-rbac-determines-if-a-user-has-access-to-a-resource). The two agree until membership changes after the token is issued.
3. **Chain.** The scope and every scope above it: the data item, the resource and any parent resource, the resource group, the subscription, each management group up to the root group, and `/`.
4. **Deny assignments.** A deny assignment applies when it sits on the chain, its `doNotApplyToChildScopes` doesn't stop it below its own scope, one of its principals is an identity from step 2 or the all-principals ID, and no identity from step 2 is in `excludePrincipals`. If one applies and its permissions match the action, the request is denied.
5. **Role assignments.** An assignment applies when it sits on the chain and its principal is an identity from step 2. Its role grants a control-plane action through `actions` minus `notActions`, and a data action through `dataActions` minus `notDataActions`. A control-plane grant never reaches a data action ([Published: control and data actions](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions#control-and-data-actions)), and `notActions` only narrows its own role, so another assignment can still grant the action ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions#differences-between-notactions-and-deny-assignments)).
6. **Conditions.** A granting assignment with a condition grants only when its condition holds, as [Conditions](#conditions) describes.

Matching ignores letter case, since ["Permission strings are case-insensitive"](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#custom-role-properties) (Published). A `*` ["extends a permission to everything that matches the action string"](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#wildcard-permissions) (Published), and it matches any run of characters, including `/`. That last part is Inferred: Reader's `*/read` grants actions such as `Microsoft.KeyVault/vaults/read`, whose part before `/read` holds slashes.

The provider gives the action in Azure's vocabulary: ARM's `access` action, such as `Microsoft.Resources/subscriptions/resourceGroups/write`, or a data action, such as `Microsoft.KeyVault/vaults/secrets/getSecret/action` ([Published: Key Vault data actions](https://learn.microsoft.com/en-us/azure/role-based-access-control/permissions/security)). `Ask::action` documents that the role-based authorizer defines this vocabulary, and this design does. `Ask` gains one member, the role check: `None` where Azure RBAC doesn't govern the request, or the service's answer for a role denial and the attributes a condition may read. A denial at ARM is `403 AuthorizationFailed`, built in one place for every ARM route. A data-plane service gives its own body, and Key Vault's is Unknown until layer 6 records it.

## Conditions

Azure supports conditions on ["role assignments that have blob storage or queue storage data actions"](https://learn.microsoft.com/en-us/azure/role-based-access-control/conditions-overview#where-can-conditions-be-added), and on role assignment writes and deletes, which constrain who a delegated administrator may assign ([Published: delegation conditions](https://learn.microsoft.com/en-us/azure/role-based-access-control/delegate-role-assignments-overview#ways-to-constrain-role-assignments)). A condition uses the version 2.0 language: `ActionMatches`, `SubOperationMatches`, attributes such as `@Resource[...]` and `@Request[...]`, the function operators, and the cross-product operators ([Published: condition format](https://learn.microsoft.com/en-us/azure/role-based-access-control/conditions-format#condition-format)).

- ARM stores a condition and its `conditionVersion` as sent when the condition parses. A recorded `PUT` stores a Storage container condition on a Reader assignment, a role without Storage data actions ([Recorded, L106-L137](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_create_update.yaml#L106-L137)). A condition that doesn't parse gets `501`, since Azure's refusal is Unknown.
- The authorization point evaluates a condition [as Learn describes](https://learn.microsoft.com/en-us/azure/role-based-access-control/conditions-format#how-a-condition-is-evaluated) for the delegation actions `Microsoft.Authorization/roleAssignments/write` and `/delete`, and for blob and queue data actions once Storage serves those routes. The provider supplies the `@Resource` and `@Request` attributes it serves, and `UtcNow` comes from the [service clock](../providers.md#read-the-service-time), an input the test controls ([Tests control every input](principles.md#p7-tests-control-every-input)).
- Anywhere else, and for an attribute the provider doesn't supply, such as a principal's custom security attributes, the assignment grants nothing for that request. Azure's answer there is Unknown, and granting access through an unevaluated condition would be a success Azure might refuse ([Support only proven behavior](principles.md#p3-support-only-proven-behavior)). The effective access answer shows the assignment as "condition not evaluated".

## Enforcement and compatibility

Enforcement ships behind the feature flag `role-based-access`, off by default, while the layers below land. With the flag off, ARM still serves every `Microsoft.Authorization` and management group route, so scripts and templates that write role assignments succeed, and the authorizer is `Standard`. With the flag on, the role-based authorizer decides. The last layer turns the flag on by default, and the [lifetime rule](feature-flags.md#the-lifetime-rule) removes it within two minor versions, after which enforcement is always on.

The reasons, against the principles:

- **On by default in the end.** A double that allows what Azure refuses hides the bug a test exists to find ([Support only proven behavior](principles.md#p3-support-only-proven-behavior)), and a person who knows Azure expects a caller without a role to get `403` ([Least astonishment](principles.md#p15-least-astonishment)).
- **A flag first.** The flag lets layers land and be tested one at a time, and the on-by-default release gives users two minor versions to add assignments to their tenant documents while the flag can still be turned off ([Feature flags](../management.md#feature-flags)).
- **No implicit grant.** A tenant document without `roleAssignments` gives no one a role. An implicit Owner for each principal would let a test pass that fails in Azure, where a new principal has no access until someone assigns it a role. `azure-double directory check`, `tenant import` and `start --seed` report each subscription that no assignment reaches, with the command that adds one ([Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people)).

Existing clients keep working this way:

- **Repository tenants.** The change that turns the flag on by default adds Owner on its subscription for the service principal in each tenant document in the repository, including the README's Usage tenant and the samples, and updates the tests that rely on unrestricted callers.
- **Default identities.** The [default environment](arm-control-plane.md#start-a-focused-test), which isn't built, gives its administrator, contributor and reader identities Owner, Contributor and Reader on the default subscription. Each provider's default resource adds the data roles those identities need, such as Key Vault Secrets Officer on the default vault. These assignments are data in the environment's seed, so a test reads and changes them like any other.
- **The portal.** The portal has no signed-in user. It reads and writes through the management API, the operator channel on the loopback address ([Who can call it](../management.md#who-can-call-it)), which Azure RBAC doesn't govern, so it keeps working with enforcement on and needs no assignment.
- **Accept-all.** `azure-double start --accept-all` turns on an authorizer that wraps the role-based one and allows every request. It allows a token refusal whose `Refusal::accept_all` gives a principal, running as that principal, and a role denial, running as the caller. Each decision carries `Reason::AcceptAll` with the stage it overrode, and the request log marks each overridden request with the stage and the denial it replaced. The start banner and `--output json` state that accept-all is on, and the portal shows a banner on every page while it is. Accept-all is opt-in and never the default. Each allowed operation runs as the service runs it, and the banner and the log state where Azure would refuse ([Least astonishment](principles.md#p15-least-astonishment)). It needs no client change ([Work with the clients customers ship](principles.md#p4-work-with-the-clients-customers-ship)).

Azure Double applies a role or membership change to the next request. Azure can take up to 10 minutes to apply a change ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---role-assignment-changes-are-not-being-detected)), and a test controls no such delay ([Tests control every input](principles.md#p7-tests-control-every-input)).

## Effective access and where it comes from

One management operation answers "what can this identity do here, and why":

```console
azure-double access check --tenant <tenantId> --principal <objectId> --scope <scope> [--action <action>]
```

It runs the same evaluation as the authorization point and lists each assignment that applies:

| Field | Meaning |
|---|---|
| `assignment` | The role assignment's ID. |
| `role` | The role's name and ID. |
| `scope` | Where the assignment is, with `This resource` when it's the scope asked about and `Inherited` otherwise, the labels the Azure portal uses ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-assignments-list-portal#list-role-assignments-at-a-scope)). |
| `through` | `Direct`, or the chain of groups from the principal to the group the assignment is for. |
| `condition` | `None`, `Met`, `Not met` or `Not evaluated`, the last when the request has no action or the condition can't be evaluated. |

The answer also lists each deny assignment that applies. With `--action`, it gives `Allowed` or `Denied` and the reason: the granting assignment, the deny assignment, an exclusion by `notActions` or `notDataActions`, a condition, or no role that grants the action. It states whether enforcement is on, from the flag and accept-all, so a person can tell what the answer would change. The operation reads assignments at the scope and above it, as the portal's Check access does ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/check-access#step-3-check-access-for-a-user)). `azure-double access check` without `--scope` lists every assignment for the principal, direct or through a group, at any scope.

ARM's `permissions` list gives the caller's own effective permissions at a resource group or resource ([Specified, L37 and L79](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json#L37)). How Azure groups its entries is Unknown, so ARM answers it with `501` until a recording shows it.

## Portal, command line and Activity Log

The portal follows the [portal extensions design](portal-extensions.md#what-a-provider-adds) and [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface):

- **Access control (IAM).** A tab for every resource, and the same view on each subscription, resource group and management group, with the Azure portal's four parts: Check access, Role assignments, Roles and Deny assignments. Role assignments shows `This resource` or `Inherited` for each row, and Add role assignment picks a role, members and, for a role with blob or queue data actions, a condition.
- **Roles.** A page listing built-in and custom roles, filtered by service and type, with each role's permissions and assignments. Custom roles can be created, cloned, edited and deleted there.
- **Management groups.** A page with the hierarchy as a tree, and the subscriptions under each group.
- **Service catalog.** Each service lists its built-in roles, from the same file ARM serves.

Each part uses the management operations above, so the portal, the command line and automation see the same state ([Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people)).

The Azure CLI and the SDKs use ARM: `az role assignment create`, `list` and `delete`, `az role definition list`, `create`, `update` and `delete`, and `az account management-group list` and `show`.

A role assignment `PUT` or `DELETE` through ARM at subscription, resource group or resource scope becomes a `Microsoft.Authorization/roleAssignments/write` or `/delete` event through the existing projection, as the [Activity Log coverage](../providers/monitor/README.md) records. A write at management group scope or at `/` makes no event, because the projection reads subscription paths only. A write through the management API makes no event either, since it isn't an ARM request. In Azure, a portal write appears in the Activity Log, so the coverage matrix lists that difference. Layer 5 records the allowed caller in the request log and fills the event's `caller` and `authorization` fields, which the [Activity Log event schema](https://learn.microsoft.com/en-us/azure/azure-monitor/platform/activity-log-schema) defines.

## Layers

Each layer has one purpose and lands on its own. Its behavior tests come first and send real HTTP from the released clients this page lists: the Azure CLI 2.94.1 image, `azure-mgmt-authorization` 5.0.0b2 and 4.0.0, and `azure-mgmt-managementgroups` 1.0.0.

1. **Built-in roles and role definition reads.** Generate the built-in data file from the pinned recording, with its check, and serve `RoleDefinitions_Get`, `GetById` and `List` with `roleName eq` at both versions. Tests: `az role definition list`, `az role definition list --name reader` and `az role definition list --name Reader --scope <resource group>`, and `role_definitions.get` through `azure-mgmt-authorization` 4.0.0.
2. **Role assignments.** Add the `roleAssignments` collection and tenant document key, and serve create, get, delete, the by-ID forms and the lists with each filter and refusal in the tables above, without enforcement. Tests: `az role assignment create` with `--assignee-object-id` and `--assignee-principal-type` at subscription, resource group and resource scope, the same assignment again under a new name, `az role assignment list` with `--scope`, `--assignee`, `--include-inherited` and `--include-groups`, `az role assignment delete`, and `role_assignments.create` through `azure-mgmt-authorization` 5.0.0b2, which raises `ResourceExistsError` for the `409`. Each write appears in `azure-double monitor activity-log list`.
3. **Principal lookup.** Serve Microsoft Graph's `directoryObjects/getByIds`. Tests: `az role assignment create --assignee <userPrincipalName>` without a principal type, and `az role assignment list`, which shows each principal's display name.
4. **Enforcement at ARM.** Add the `role-based-access` flag, the role-based authorizer, the role check on `Ask`, `403 AuthorizationFailed`, `--accept-all` with its banners and request log marker, and `azure-double access check`. Enforce on the resource group routes and the routes that declare `access`. Tests, with the flag on: a service principal with Reader on a resource group reads it and gets `403` updating it; Contributor on the subscription updates it; an assignment to a group that holds the principal through another group applies; a Contributor's `az role assignment create` gets `403`; and the same requests succeed with `--accept-all`, marked in the request log.
5. **Caller in the Activity Log.** Record the allowed principal and any override in the request log, and fill `caller` and `authorization` in Activity Log events. Tests: an `az role assignment create` event carries the caller in `caller` and the action and scope in `authorization`.
6. **Key Vault data actions.** Key Vault asks with its data actions for a vault with `enableRbacAuthorization` set to `true`, and keeps `grants` for a vault in the access-policy model. Record the RBAC denial body from a public recorded session first. Tests: `az keyvault secret set` and `show` with Key Vault Secrets Officer and Key Vault Secrets User at the vault and at one secret, the `403` without a role, and `SecretClient` from `azure-keyvault-secrets`.
7. **Custom roles.** Serve `RoleDefinitions_CreateOrUpdate` and `Delete` with the published limits. Tests: `az role definition create`, `update` and `delete`, and an assignment of the custom role that grants and excludes the actions its lists say.
8. **Management groups.** Add the `managementGroups` collection and key, the root group, the reads, and inheritance from management groups and `/`. Tests: `az account management-group list` and `show`, `az role assignment create --scope /providers/Microsoft.Management/managementGroups/<groupId>`, an `atScope()` list at a resource group that returns the group's and the root's assignments, and access inherited from the group.
9. **Deny assignments.** Add the `denyAssignments` collection and key, the reads at both versions, and deny evaluation. Tests: `deny_assignments.list_for_scope` through `azure-mgmt-authorization` 5.0.0b2, and a seeded deny assignment that refuses an Owner, with its exclusions and `doNotApplyToChildScopes`.
10. **Conditions.** Add the version 2.0 parser and evaluator and the delegation conditions. Tests: `az role assignment create --condition <condition> --condition-version 2.0`, which stores the condition as sent; a Role Based Access Control Administrator whose condition allows only Reader gets `403` assigning Owner; and `access check` shows `Not evaluated` elsewhere. Blob and queue conditions land with Storage's data routes.
11. **Portal.** Add the Access control (IAM) tab, the Roles and Management groups pages, and the catalog's role lists, with browser tests for each part, keyboard use and the accessibility checks the portal runs.
12. **On by default.** Turn `role-based-access` on by default and add assignments to every repository tenant document. Move Azure RBAC in [Azure services](../services.md) from not emulated to its coverage page, and update the Key Vault and Resource Manager coverage rows. Tests: the README's Usage block and the samples workflow pass with enforcement on.

## Open questions

Each answer below is Unknown, and Azure Double answers it with `501` until a public recording shows it:

- The status of `PrincipalNotFound`, `RoleDefinitionHasAssignments`, `RoleAssignmentLimitExceeded` and `RoleDefinitionLimitExceeded`, and the answer for an unknown role definition, a name that isn't a GUID, a condition that doesn't parse, and an unserved `api-version`.
- The role definition ID form a list at management group scope returns.
- The unfiltered role assignment list, which layer 2 confirms or answers with `501`.
- How the `permissions` list groups its entries.
- The deny assignment `PUT` and `DELETE` at `2024-07-01-preview`, and the management group writes' polling answers.
- Key Vault's data-plane body for a role denial.

Two behaviors stay out of scope. Azure filters the subscription list by the caller's role assignments ([Resource Manager coverage](../services/arm/README.md#coverage)), and the control plane design asks a list to return only resources the caller can read. The exact rule for each is Unknown, so both lists stay unfiltered, and their coverage rows say so.
