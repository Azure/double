# Azure Virtual Network

How the provider stores virtual networks and answers their Resource Manager requests. Users read [Azure Virtual Network](../../docs/services/virtual-network/README.md); this page is for changing the code.

## Requests and storage

- [lib.rs](src/lib.rs) declares eleven routes, ten operations of the specification and the status of an operation, and serves them on the Resource Manager host at `2026-05-01`.
- Each route declares its authorization action: `Microsoft.Network/virtualNetworks/read`, `write`, or `delete`, the same three under `virtualNetworks/subnets`, and `Microsoft.Network/locations/operations/read`.
- [input.rs](src/input.rs) reads a request body. It accepts the defaults that Azure's clients send, such as empty lists, and answers `501` to the first setting that asks for anything else.
- [prefixes.rs](src/prefixes.rs) parses address ranges, compares them, and holds the ranges that Azure reserves.
- [networks.rs](src/networks.rs) keeps each network, with its subnets, under its lowercase ID. It takes part in Resource Manager's group deletion checks, so a group refuses its delete while it holds a network.
- A write is complete when it's answered. It records an operation ID, and the first read of that operation answers `Succeeded`.
- Each write to a network or one of its subnets makes a new `etag`, which the subnets share with their network.

## Refusal messages

| Cause | Message |
|---|---|
| Another `api-version` | `Azure Double requires api-version=2026-05-01 exactly once for Microsoft.Network virtual networks.` |
| A subnet outside the address space | `Subnet '<subnet>' is not valid because its IP address range is outside the IP address range of virtual network '<network>'.` |
| A subnet that overlaps another | `Subnet '<subnet>' is not valid because its IP address range overlaps with that of an existing subnet in virtual network '<network>'.` |
| A missing network | `The Resource 'Microsoft.Network/virtualNetworks/<network>' under resource group '<group>' was not found.` and Azure's link |
| A missing subnet | `Resource <network ID>/subnets/<subnet> not found.` |
| A missing operation | `The operation '<id>' was not found.` |
| Anything Azure Double doesn't support | `Azure Double doesn't implement <operation> <case>.` |

[Operations](../../docs/services/virtual-network/operations.md#refused-requests) gives the status and the error code of each answer.

## Answers not checked against Azure

No run has compared these answers with Azure. [#1417](https://github.com/Azure/double/issues/1417) tracks checking them, and each is a candidate for a case in [pack.json](../../tests/acceptance/virtual-network/pack.json).

- `404 NotFound` for a missing subnet, and for a missing operation. Azure's recordings show it for a missing peering of a network.
- `404 ResourceNotFound`, naming the network, for a subnet of a network that doesn't exist.
- `404 ResourceGroupNotFound` for a create in a missing resource group. Azure's recordings show it for a key vault.
- `NetcfgSubnetRangeOutsideVnet` and `NetcfgSubnetRangesOverlap` for a create of one subnet, and for an update that keeps a subnet. Azure's recordings show them for a network that lists its subnets.
- No `defaultOutboundAccess` in a subnet's answer.
- `400 UnsupportedApiVersion` for another `api-version`.
- `501` for a reserved or overlapping address range, a subnet size that Azure doesn't support, and a range with a bit set after its length.
- `501` for a network or subnet name that breaks Azure's naming rules, for a location with a character other than a letter, digit, or space, and for a body whose `name` differs from the path's.
- `501` for a create without a location or an address space, for two subnets with one name, and for an update that changes the location.
