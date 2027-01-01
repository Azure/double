# Azure Compute

Test applications that create, replace, update, list, and delete [Azure Virtual Machine Scale Sets](https://learn.microsoft.com/en-us/azure/virtual-machine-scale-sets/overview) with Uniform orchestration locally. Create a resource group and a scale set through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) with the released Python management clients, then read the saved configuration back.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Run the Python sample, then point your clients at Resource Manager. |
| [Seed test data](seed.md) | Import a fictional tenant, then create, read, update, and list a scale set. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Sign-in | The credential gets a Resource Manager token from the local authority.<br>The token verifies against the tenant's published signing keys. | [`test_local_arm_sign_in.py`](../../../tests/acceptance/compute/run.py#L119)<br>[`test_local_tenant_endpoints.py`](../../../tests/acceptance/compute/run.py#L123)<br>[`test_verify_local_arm_token.py`](../../../tests/acceptance/compute/run.py#L128) | [⚠️](differences.md#authority-validation) |
| Resource group first | The test creates its resource group in `westus` before the scale set.<br>Sign-in and every request stay on the machine. | [`test_offline_group_first.py`](../../../tests/acceptance/compute/run.py#L190) | |
| Create, read, and replace | `begin_create_or_update(...).result()` returns the saved set.<br>`get` returns the same model with the state `Succeeded`.<br>Sending the whole model again replaces it, so an omitted tag disappears. | [`test_uniform_create_read_replace.py`](../../../tests/acceptance/compute/run.py#L219)<br>[`scale_sets_share_group_scope_and_follow_local_operation_links.rs`](../../../crates/azure-double/tests/compute.rs#L71) | [⚠️](differences.md#running-instances) |
| Listing | `list` follows each `nextLink` and returns every set of the group.<br>A set of another group doesn't appear. | [`test_group_pages.py`](../../../tests/acceptance/compute/run.py#L240) | |
| Listing the subscription | `list_all` follows each `nextLink` and returns every set of the subscription,<br>across its resource groups. | [`test_subscription_pages.py`](../../../tests/acceptance/compute/run.py#L256)<br>[`the_subscription_list_pages_over_every_group_and_omits_deleted_sets.rs`](../../../crates/azure-double/tests/compute.rs#L140) | [⚠️](differences.md#list-pages) |
| Updating | `begin_update(...).result()` changes `tags`, `sku.name`, or `sku.capacity`.<br>The new tags replace the old ones, and an omitted SKU field keeps its value.<br>Any other field is refused, and nothing is saved. | [`test_update_tags_and_capacity.py`](../../../tests/acceptance/compute/run.py#L275)<br>[`a_patch_merges_the_sku_and_replaces_tags_and_refuses_the_rest.rs`](../../../crates/azure-double/tests/compute.rs#L206) | [⚠️](differences.md#updates) |
| Deleting | `begin_delete(...).result()` returns once `list` no longer shows the set.<br>A second delete of the same set answers `204`. | [`test_delete_and_confirm.py`](../../../tests/acceptance/compute/run.py#L306)<br>[`scale_sets_share_group_scope_and_follow_local_operation_links.rs`](../../../crates/azure-double/tests/compute.rs#L71) | [⚠️](differences.md#reading-a-deleted-set) |
| Flexible orchestration | A create with Flexible orchestration raises an error naming `Flexible`.<br>Nothing is saved. | [`test_flexible_local_boundary.py`](../../../tests/acceptance/compute/run.py#L323) | [⚠️](differences.md#flexible-orchestration) |
| VM extensions | A create with `extensionProfile` raises `501` `NotImplemented` naming the field.<br>Nothing is saved. | [`test_extension_local_boundary.py`](../../../tests/acceptance/compute/run.py#L330)<br>[`scale_sets_share_group_scope_and_follow_local_operation_links.rs`](../../../crates/azure-double/tests/compute.rs#L71) | [⚠️](differences.md#vm-extensions) |
| Deleting the group | A group that holds a scale set refuses its delete with `501`.<br>The group and the set stay.<br>After the last set is deleted, the group delete succeeds. | [`test_group_delete_after_sets.py`](../../../tests/acceptance/compute/run.py#L345)<br>[`scale_sets_share_group_scope_and_follow_local_operation_links.rs`](../../../crates/azure-double/tests/compute.rs#L71) | [⚠️](differences.md#deleting-a-group) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
