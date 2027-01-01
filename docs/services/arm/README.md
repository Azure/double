# Azure Resource Manager

Test applications that read subscriptions, tenants, and locations and manage resource groups through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) locally. Register Azure Double as a cloud with the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/manage-clouds-azure-cli), or point a Resource Manager client at the local address, then sign in with a token from the local authority.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Run a Python or Azure CLI sample.<br>Point your own client at the local Resource Manager. |
| [Seed test data](seed.md) | Import a tenant with subscriptions and read their locations.<br>Create, check, and delete a resource group. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Cloud registration | The Azure CLI registers the local cloud through discovery.<br>It gets the local Resource Manager, authority, and Microsoft Graph addresses. | [`register.py`](../../../tests/acceptance/arm/cloud_registration.py#L16)<br>[`list_clouds.py`](../../../tests/acceptance/arm/cloud_registration.py#L90)<br>[`cloud_discovery_reports_the_running_listeners_and_records_the_request.rs`](../../../crates/azure-double/tests/request.rs#L135) | [⚠️](differences.md#cloud-list) |
| Sign-in and subscriptions | A service principal signs in and lists the subscriptions of its tenant.<br>A tenant without subscriptions lists none. | [`a_token_lists_the_subscriptions_of_its_tenant.rs`](../../../crates/azure-double/tests/arm_subscriptions.rs#L246)<br>[`a_tenant_without_subscriptions_lists_none.rs`](../../../crates/azure-double/tests/arm_subscriptions.rs#L291) | [⚠️](differences.md#subscription-list) |
| Reading a subscription | A read returns the stored subscription and its tenant.<br>The answer has the shape of the API version the client sends. | [`a_token_reads_each_subscription_of_its_tenant.rs`](../../../crates/azure-double/tests/arm_subscriptions.rs#L472)<br>[`each_supported_version_answers_in_its_own_shape.rs`](../../../crates/azure-double/tests/arm_subscriptions.rs#L384) |  |
| Refused requests | A missing, invalid, or expired token gets Azure's error code.<br>So do another tenant's subscription and a bad API version. | [`sdk_missing_token_matches_get.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L304)<br>[`sdk_expired_token_matches_get.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L328)<br>[`sdk_unsupported_api_version_matches_get.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L364) | [⚠️](differences.md#claims-challenge) |
| Tenants | The tenant list holds the token's tenant.<br>Its properties come from the stored organization. | [`a_token_lists_its_own_tenant.rs`](../../../crates/azure-double/tests/arm_tenants.rs#L146)<br>[`the_oldest_version_gives_only_the_ids.rs`](../../../crates/azure-double/tests/arm_tenants.rs#L199) | [⚠️](differences.md#tenant-list) |
| Locations | Every subscription lists the same public regions.<br>Each has its names, metadata, and paired regions. | [`cli_lists_locations.py`](../../../tests/acceptance/arm/list_locations_cli.py#L64)<br>[`sdk_lists_every_public_region.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L174)<br>[`sdk_location_data_is_shared.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L257) | [⚠️](differences.md#preview-regions) |
| Availability zones | Each logical zone of a region maps to one physical zone.<br>The subscription ID sets the order.<br>A region without zones has no mappings. | [`sdk_reads_the_zone_mapping_of_a_region.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L156)<br>[`sdk_two_fixed_subscriptions_differ.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L233)<br>[`sdk_omits_mappings_for_a_region_without_zones.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L210) | [⚠️](differences.md#zone-mapping) |
| Extended locations | A request for extended locations gets the same regions as one without. | [`cli_extended_locations_flag_keeps_regions.py`](../../../tests/acceptance/arm/list_locations_cli.py#L89)<br>[`sdk_extended_locations_flag_keeps_regions.py`](../../../tests/acceptance/arm/list_locations_sdk.py#L275) | [⚠️](differences.md#extended-locations) |
| Creating and reading resource groups | A create returns the group, and a second create updates its tags.<br>An existence check answers yes or no.<br>A create in another location is refused. | [`manage.py`](../../../tests/acceptance/arm/resource_group_versions.py#L56)<br>[`a_group_is_created_read_and_updated.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L225)<br>[`the_existence_check_answers_with_a_status_only.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L693) | [⚠️](differences.md#resource-group-locations) |
| Client API versions | Each client release gets the same resource group answers.<br>It uses the API version it sends by default. | [`manage.py`](../../../tests/acceptance/arm/resource_group_versions.py#L56)<br>[`each_default_client_version_gets_the_same_answers.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L559) | [⚠️](differences.md#delete-at-2025-04-01) |
| Listing resource groups | A list returns the groups in name order, filtered by tag and in pages. | [`a_list_selects_groups_by_tag.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L766)<br>[`a_list_pages_through_next_links.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L883) | [⚠️](differences.md#list-order) |
| Deleting resource groups | A delete starts a long-running operation that the client polls.<br>The group reads as `Deleting`, then is gone 10 seconds later. | [`delete.py`](../../../tests/acceptance/arm/resource_group_delete.py#L52)<br>[`a_group_delete_finishes_after_its_delay.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L1064)<br>[`a_finished_delete_stays_finished_when_the_clock_moves_back.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L1189) | [⚠️](differences.md#delete-timing) |
| Resources in a group | A group that holds a resource isn't deleted.<br>A resource created in a group being deleted is refused. | [`a_group_that_holds_a_vault_is_not_deleted.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L1234)<br>[`a_vault_put_into_a_group_being_deleted_is_refused.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L1269) | [⚠️](differences.md#delete-with-resources) |
| Activity Log | Each resource group write appears in the Activity Log. | [`a_group_write_is_in_the_activity_log.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L1013) |  |
| Key Vault vaults | Resource Manager checks a vault request before Key Vault reads it.<br>It checks the API version, token, subscription, and resource group. | [`a_vault_request_into_a_missing_group_answers_404_and_creates_nothing.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L2350)<br>[`a_vault_api_version_is_checked_before_the_token.rs`](../../../crates/azure-double/tests/arm_resource_groups.rs#L2428) | [⚠️](differences.md#vault-token-refusals) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
