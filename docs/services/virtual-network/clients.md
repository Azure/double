# Tested clients

[Azure Virtual Network](README.md) / Tested clients

The released client tests of Azure Virtual Network, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.ResourceManager.Network` 1.18.0<br>`Azure.ResourceManager` 1.14.0<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/virtual-network/suite.toml)<br>[pack.json](../../../tests/acceptance/virtual-network/pack.json)<br>[VirtualNetworkAcceptance.csproj](../../../tests/acceptance/virtual-network/VirtualNetworkAcceptance.csproj) | `cargo xtask acceptance-suite virtual-network` |

`suite.toml` lists the required cases, and the project file pins the three clients. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs the client on Linux with rootless Podman, offline, against the Resource Manager listener. Rust request tests in [virtual_network.rs](../../../crates/azure-double/tests/virtual_network.rs) also cover updates without subnets, the error bodies, and the refused settings.

- The client first creates a tenant through the [management API](../../management.md), with one subscription and one application, and signs in as that application. The identifiers and the secret are new for each run.
- Each case first deletes every virtual network in that subscription, so each case starts with none.
- The client creates the resource groups `rg-vnet` and `rg-other` at `2024-11-01`, and sends every network request at `2026-05-01`.
- The credential's authority validation is off in the test's own code, because the suite runs offline and `Azure.Identity` can't validate the local authority.

`VNET_RESOURCE_MANAGER`, `VNET_AUTHORITY`, and `VNET_PORTAL` name another loopback address for Resource Manager, the authority, and the portal.

## Runs against Azure

No run has compared these cases with Azure, so the suite has no recording such as `azure-exchanges.json`, and [Run suites against Azure](../../run-suites-against-azure.md) doesn't list it. [#1417](https://github.com/Azure/double/issues/1417) tracks checking its answers, and [Differences from Azure](differences.md) cites Microsoft's documentation and published recordings instead.

## Cases by client

The matrix lists each scenario the acceptance suite runs with the released client, what the emulator leaves out, and the operations the Microsoft Entra emulation serves.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `create-network-with-two-subnets` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Network 1.18.0 on runner dotnet-virtual-network. [Details](#coverage-details) |
| `list-networks-in-resource-group-and-subscription` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Network 1.18.0 on runner dotnet-virtual-network. [Details](#coverage-details) |
| `update-network-tags` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Network 1.18.0 on runner dotnet-virtual-network. [Details](#coverage-details) |
| `add-read-and-list-subnet` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Network 1.18.0 on runner dotnet-virtual-network. [Details](#coverage-details) |
| `delete-subnet-then-network-reads-404` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Network 1.18.0 on runner dotnet-virtual-network. [Details](#coverage-details) |
| `subnet-prefix-outside-address-space` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Network 1.18.0 on runner dotnet-virtual-network. [Details](#coverage-details) |
| `subnet-prefix-overlaps-another-subnet` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Network 1.18.0 on runner dotnet-virtual-network. [Details](#coverage-details) |
| `read-after-delete-not-found-error-code` | Unsupported | No source gives the error code for a missing subnet of a network that exists, so no scenario asserts it. Azure Double answers 404 NotFound. Sources: https://github.com/Azure/azure-powershell/blob/3106774b82c859dc6445f7e1dc0f0f99ff6bd69f/src/Network/Network.Test/SessionRecords/Commands.Network.Test.ScenarioTests.NetworkCloudExceptionTests/TestIntersectAddressSpace.json; https://github.com/Azure/double/issues/1417 |
| `create-network-in-missing-resource-group` | Unsupported | No source gives the answer to a network's create in a missing resource group, so no scenario asserts it. Azure Double answers 404 ResourceGroupNotFound. Sources: https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-not-found; https://github.com/Azure/double/issues/1417 |
| Network security groups, route tables, service endpoints, delegations, and NAT gateways on a subnet. | Unsupported | A request that sets one gets 501 naming the setting. Sources: https://learn.microsoft.com/en-us/azure/virtual-network/virtual-network-manage-subnet; docs/design/principles.md |
| Peerings, DNS servers, DDoS protection, and encryption. | Unsupported | A request that sets one gets 501 naming the setting, and no route serves peerings. Sources: https://github.com/Azure/azure-rest-api-specs/blob/a2f2af70150be718eb73ddeb82e6ca181acd6722/specification/network/resource-manager/Microsoft.Network/Network/stable/2026-05-01/virtualNetwork.json; docs/design/principles.md |
| Checking whether an IP address is free, and reading a network's usage. | Unsupported | The service assigns no addresses, so no route serves them. Sources: https://github.com/Azure/azure-rest-api-specs/blob/a2f2af70150be718eb73ddeb82e6ca181acd6722/specification/network/resource-manager/Microsoft.Network/Network/stable/2026-05-01/virtualNetwork.json; docs/design/principles.md |
| Traffic between resources in a network. | Unsupported | The service saves the configuration and carries no traffic. Sources: https://learn.microsoft.com/en-us/azure/virtual-network/virtual-networks-overview; docs/design/principles.md |
| `token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `instance discovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

| Behavior | Operations | Sign-in |
|---|---|---|
| `create-network-with-two-subnets` | VirtualNetworks_CreateOrUpdate<br>VirtualNetworks_Get | Application with a client secret |
| `list-networks-in-resource-group-and-subscription` | VirtualNetworks_List<br>VirtualNetworks_ListAll | Application with a client secret |
| `update-network-tags` | VirtualNetworks_UpdateTags<br>VirtualNetworks_Get | Application with a client secret |
| `add-read-and-list-subnet` | Subnets_CreateOrUpdate<br>Subnets_Get<br>Subnets_List | Application with a client secret |
| `delete-subnet-then-network-reads-404` | Subnets_Delete<br>VirtualNetworks_Delete<br>Subnets_Get<br>VirtualNetworks_Get | Application with a client secret |
| `subnet-prefix-outside-address-space` | VirtualNetworks_CreateOrUpdate | Application with a client secret |
| `subnet-prefix-overlaps-another-subnet` | VirtualNetworks_CreateOrUpdate | Application with a client secret |
