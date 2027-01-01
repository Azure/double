# Operations

[Azure Compute](README.md) / Operations

Each section lists the requests of one Azure Compute interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of each interface.

## Resource Manager

Resource Manager serves scale sets at `api-version=2026-03-01`. Nothing exists at startup. Subscription, group, and scale set names match without regard to case.

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Scale set | New set: `201`, state `Creating`, `Location` of the set's URL, `Retry-After: 1`.<br>Existing set: `200`, with the whole model replaced.<br>`PATCH`: `200`, with the [updated fields](#updates) merged and the state `Succeeded`. | Read: `200`, state `Succeeded`.<br>List, by group or by subscription: one set per page,<br>with a `nextLink` while more follow.<br>Delete: `202`, `Location` of a result that answers `204`. |
| Resource group | [Azure Resource Manager](../arm/README.md) creates it at `2024-11-01`. | Its delete succeeds only when it holds no scale set. |
| Sign-in | [Microsoft Entra ID](../entra/README.md) serves discovery, keys, and tokens. | None |

A poll of the create's `Location` returns the saved set with the state `Succeeded`.

### Updates

A `PATCH` changes a set without the complete model, and applies only these fields:

| Field | Effect | Accepted |
|---|---|---|
| `tags` | Replaces the whole map | An object whose values are strings |
| `sku.name` | Replaces the name; an omitted name stays | Any nonempty string |
| `sku.capacity` | Replaces the capacity; an omitted capacity stays | A whole number from 0 to 9223372036854775807, the [specification's `int64`](https://github.com/Azure/azure-rest-api-specs/blob/3afe65f7239e0e1f26202c75d960266adddb1eeb/specification/compute/resource-manager/Microsoft.Compute/Compute/stable/2026-03-01/ComputeRP.json#L18715-L18719) |

The new `tags` map replaces the old one: [`RemoveTagAsync`](https://github.com/Azure/azure-sdk-for-net/blob/8fe6832fecccc6095261095c89c58eefd1713766/sdk/compute/Azure.ResourceManager.Compute/src/Generated/VirtualMachineScaleSetResource.cs#L2528) in Azure.ResourceManager.Compute 1.10.0 can remove a tag by sending the remaining tags in a `PATCH`.

A `sku` field that you omit keeps its value: [`Update-AzVmss`](https://github.com/Azure/azure-powershell/blob/058a5df8dc836c8ebfacda5d685e6dba402d0def/src/Compute/Compute/Generated/VirtualMachineScaleSet/VirtualMachineScaleSetUpdateMethod.cs#L1133) in Azure PowerShell 14.0.0 sends `sku.capacity` alone with `-SkuCapacity`.

The capacity is configuration, so no virtual machine starts or stops. The refusals below are Azure Double's own choices, not a claim about what Azure accepts.

### Settings

Each setting is required on a create or replace. A create with any other top-level field, or any other field of `properties`, is refused.

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Scale set | Name | None | 1 to 64 letters, digits, `-`, and `_`<br>Doesn't end with `-` |
| Scale set | `location` | None | `westus` |
| Scale set | `tags` | None | An object whose values are strings |
| Scale set | `sku.name` | None | Any nonempty string, such as `Standard_DS1_v2` |
| Scale set | `sku.capacity` | None | A whole number, 0 or more |
| Scale set | `properties.orchestrationMode` | None | `Uniform` |
| Scale set | `properties.upgradePolicy.mode` | None | `Manual` |
| VM profile | `storageProfile` | None | An `imageReference` object |
| VM profile | `osProfile` | None | An `adminUsername` and no `adminPassword`<br>At least one SSH public key with `path` and `keyData` |
| VM profile | `networkProfile` | None | A primary interface whose IP configuration has a subnet ID |

The VM profile is `properties.virtualMachineProfile`. Other fields inside these three profiles, such as `osDisk`, are saved as sent.

### Read-only fields

| Field | Value |
|---|---|
| `id`<br>`name`<br>`type` | Set by Azure Double on create and replace |
| `properties.provisioningState` | `Creating` in the create's answer<br>`Succeeded` on every read |

### Refused requests

Each `501` answer has the error code `NotImplemented`.

| Request | Answer |
|---|---|
| An `api-version` other than `2026-03-01` | `501` |
| A query parameter other than `api-version`, or `continuation` on a list | `501` |
| Flexible orchestration | `501` naming `Flexible`; nothing is saved |
| A VM profile field other than the three above, such as `extensionProfile` | `501` naming the field; nothing is saved |
| A body that isn't JSON, or any other model outside the [Settings](#settings) | `501`; nothing is saved |
| A `PATCH` with any other field or value, such as `properties.upgradePolicy` or `zones` | `501` naming the field; nothing is saved |
| A `PATCH` with an `If-Match` or `If-None-Match` header | `501` naming the header; nothing is saved |
| A read or `PATCH` of a scale set that doesn't exist | `501` |
| A resource group delete while the group holds a scale set | `501`; the group and the set stay |
| A delete of a scale set that doesn't exist | `204` |
