# Operations

[Azure Virtual Network](README.md) / Operations

Each section lists the requests of one Azure Virtual Network interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of each interface.

## Resource Manager

Resource Manager serves virtual networks and subnets at `api-version=2026-05-01`. Nothing exists at startup, and a restart deletes every network. Subscription, group, network, and subnet names match without regard to case.

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Virtual network | New: `201`. Existing: `200`, with the address space and tags replaced.<br>Both send `Azure-AsyncOperation`, the URL of the operation. | Read: `200`.<br>List, by group or subscription: one page, ordered by ID.<br>Delete: `200`, or `204` when it doesn't exist. |
| Network tags | `PATCH` replaces the tags: `200`. | None |
| Subnet | New: `201`. Existing: `200`, with the address prefix replaced.<br>Both send `Azure-AsyncOperation`. | Read: `200`.<br>List: one page, in the network's order, with a new subnet last.<br>Delete: `200`, or `204` when it or its network doesn't exist. |
| Operation | A create or update records it. | Read: `200` with the status `Succeeded`. |
| Resource group | [Azure Resource Manager](../arm/README.md) creates it at `2024-11-01`. | Its delete succeeds only when it holds no network. |
| Sign-in | [Microsoft Entra ID](../entra/README.md) serves discovery, keys, and tokens. | None |

A write is complete when it's answered, so the first read of its operation shows `Succeeded`.

An update of a network that omits `subnets` [keeps the existing ones](https://techcommunity.microsoft.com/blog/azurenetworkingblog/azure-virtual-network-now-supports-updates-without-subnet-property/4067952). An update that sends `[]` or `null` deletes them, and one that lists subnets replaces them. An update that omits `tags` removes them.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Virtual network | `name` | Required | In the path, by [Azure's naming rules](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftnetwork)<br>A body can't name another network |
| Virtual network | `location` | Required | Letters, digits, and spaces<br>An update can't change it |
| Virtual network | `tags` | None | An object whose values are strings |
| Virtual network | `properties.addressSpace.addressPrefixes` | Required | IPv4 or IPv6 ranges that don't overlap<br>No [range that Azure reserves](https://learn.microsoft.com/en-us/azure/virtual-network/virtual-networks-faq#what-address-ranges-can-i-use-in-my-virtual-networks) |
| Virtual network | `properties.subnets` | None | Subnets with different names |
| Subnet | `name` | Required | In the path or in the list, by the same naming rules<br>A body can't name another subnet than the path |
| Subnet | `properties.addressPrefix` | Required | One range inside the address space<br>IPv4 from `/2` to `/29`, IPv6 `/64`<br>`addressPrefixes` with one range is the same |

A range is in CIDR notation, with no bit set after its length. A request can also send any other setting with the value it has by default, such as an empty list, as Azure PowerShell does.

### Read-only fields

A `PUT` ignores `id`, `type`, `etag`, `provisioningState`, and a network's `resourceGuid`. A `name` that differs from the path's gets `501`. So does any other field here with a value other than the one shown.

| Field | Value |
|---|---|
| `id`<br>`name`<br>`type` | Set by Azure Double on create |
| `etag` | New on each write to the network or one of its subnets<br>A subnet has its network's value |
| `properties.resourceGuid` | Set on create, and kept by updates |
| `properties.provisioningState` | `Succeeded` |
| `properties.virtualNetworkPeerings` | `[]` |
| `properties.enableDdosProtection` | `false` |
| Subnet `properties.delegations` | `[]` |
| Subnet `properties.privateEndpointNetworkPolicies` | `Disabled` |
| Subnet `properties.privateLinkServiceNetworkPolicies` | `Enabled` |

### Refused requests

A refused write saves nothing. Each `501` answer has the error code `NotImplemented` and names what Azure Double doesn't support.

| Request | Answer |
|---|---|
| An `api-version` other than `2026-05-01`, or none | `400 UnsupportedApiVersion` |
| Another query parameter, such as `$expand` | `501` naming the parameter |
| A body, or a field of it, of the wrong type | `400 InvalidRequestContent` |
| A subnet outside the network's address space | `400 NetcfgSubnetRangeOutsideVnet` |
| A subnet that overlaps another | `400 NetcfgSubnetRangesOverlap` |
| Any other setting, such as `networkSecurityGroup` | `501` naming the setting |
| A missing required setting, or a value outside the [Settings](#settings) | `501` naming the setting or the value |
| A create in a resource group that doesn't exist | `404 ResourceGroupNotFound` |
| A read, or a write of tags or a subnet, when the network doesn't exist | `404 ResourceNotFound` |
| A read of a subnet that doesn't exist | `404 NotFound` |
| A read of an operation that doesn't exist | `404 NotFound` |
