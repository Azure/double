# Azure Virtual Network

Test applications that create, update, list, and delete [Azure virtual networks](https://learn.microsoft.com/en-us/azure/virtual-network/virtual-networks-overview) and their subnets locally. Create a resource group and a network through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) with the released .NET management clients, then read the saved configuration back. Azure Double stores the configuration only: it carries no traffic.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Run the .NET sample, then point your clients at Resource Manager. |
| [Seed test data](seed.md) | Import a fictional tenant, create a group and a network, and read it back. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Create and read | `CreateOrUpdate` waits for the operation and returns the network.<br>`Get` returns the same address space, subnets, and tags. | [`test_create_network_with_two_subnets.cs`](../../../tests/acceptance/virtual-network/Program.cs#L216)<br>[`a_network_with_two_subnets_is_created_through_its_operation_and_read_back.rs`](../../../crates/azure-double/tests/virtual_network.rs#L205) | [⚠️](differences.md#provisioning-state) |
| Listing | A group's list shows only its own networks.<br>The subscription's list shows the networks of every group. | [`test_list_networks_in_resource_group_and_subscription.cs`](../../../tests/acceptance/virtual-network/Program.cs#L249)<br>[`networks_are_listed_by_resource_group_and_by_subscription.rs`](../../../crates/azure-double/tests/virtual_network.rs#L278) | |
| Updating tags | `Update` replaces the tags and changes nothing else. | [`test_update_network_tags.cs`](../../../tests/acceptance/virtual-network/Program.cs#L272)<br>[`updating_tags_changes_only_the_tags.rs`](../../../crates/azure-double/tests/virtual_network.rs#L339) | |
| Adding a subnet | A subnet created on its own appears in the subnet list and in the network. | [`test_add_read_and_list_subnet.cs`](../../../tests/acceptance/virtual-network/Program.cs#L297)<br>[`a_subnet_is_added_read_and_listed_with_the_network.rs`](../../../crates/azure-double/tests/virtual_network.rs#L389) | |
| Updating without subnets | An update that omits `subnets` keeps them.<br>An update that sends `[]` or `null` deletes them. | [`an_update_without_subnets_keeps_them_and_an_empty_or_null_list_deletes_them.rs`](../../../crates/azure-double/tests/virtual_network.rs#L603) | |
| Deleting | A deleted subnet or network reads `404`, and a second delete answers `204`. | [`test_delete_subnet_then_network_reads_404.cs`](../../../tests/acceptance/virtual-network/Program.cs#L328)<br>[`deleting_a_subnet_and_then_the_network_leaves_neither_readable.rs`](../../../crates/azure-double/tests/virtual_network.rs#L468) | [⚠️](differences.md#deleting) |
| Subnet outside the network | The client raises `400` `NetcfgSubnetRangeOutsideVnet`.<br>Nothing is saved. | [`test_subnet_prefix_outside_address_space.cs`](../../../tests/acceptance/virtual-network/Program.cs#L350)<br>[`a_subnet_outside_the_network_or_overlapping_another_is_refused.rs`](../../../crates/azure-double/tests/virtual_network.rs#L542) | |
| Overlapping subnets | The client raises `400` `NetcfgSubnetRangesOverlap`.<br>Nothing is saved. | [`test_subnet_prefix_overlaps_another_subnet.cs`](../../../tests/acceptance/virtual-network/Program.cs#L354)<br>[`a_subnet_outside_the_network_or_overlapping_another_is_refused.rs`](../../../crates/azure-double/tests/virtual_network.rs#L542) | |
| Unsupported settings | A setting such as `defaultOutboundAccess` gets `501` naming it.<br>Nothing is saved. | [`a_setting_or_query_the_service_does_not_honor_is_named_in_a_501.rs`](../../../crates/azure-double/tests/virtual_network.rs#L708) | [⚠️](differences.md#unsupported-settings) |
| Deleting the group | A group that holds a network refuses its delete with `501`.<br>After the last network is deleted, the group delete succeeds. | [`a_group_that_holds_a_network_keeps_it_until_the_network_is_deleted.rs`](../../../crates/azure-double/tests/virtual_network.rs#L783) | [⚠️](differences.md#deleting-a-group) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
