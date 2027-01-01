# Azure DNS

Test applications that create, read, list, and delete public [Azure DNS](https://learn.microsoft.com/en-us/azure/dns/dns-overview) zones and their record sets locally. Create a resource group, a zone, and its A, AAAA, CNAME, MX, and TXT record sets through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) with the released .NET management client, then read them back.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Run the .NET sample in its isolated suite. |
| [Seed test data](seed.md) | Import a fictional tenant, create a zone and a record set, and read them back. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Create and read a zone | The create returns the zone with its tags and four name servers.<br>A read returns the same zone. | [`test_dns_zone_create_read.cs`](../../../tests/acceptance/dns/Program.cs#L140)<br>[`zones_are_created_read_and_replaced.rs`](../../../crates/azure-double/tests/dns.rs#L157) | [⚠️](differences.md#name-servers) |
| Records of a new zone | A new zone already has an NS and an SOA record set named `@`.<br>The NS record set lists the zone's name servers. | [`test_dns_zone_apex_records.cs`](../../../tests/acceptance/dns/Program.cs#L156)<br>[`a_new_zone_has_its_ns_and_soa_record_sets.rs`](../../../crates/azure-double/tests/dns.rs#L296) | |
| List zones | A list returns the zones of the resource group or the subscription. | [`test_dns_zone_list.cs`](../../../tests/acceptance/dns/Program.cs#L183)<br>[`zones_are_listed_by_group_and_subscription.rs`](../../../crates/azure-double/tests/dns.rs#L206) | [⚠️](differences.md#lists) |
| Replace a zone's tags | A second `PUT` replaces the tags and keeps the record sets.<br>The zone gets a new `ETag`. | [`test_dns_zone_replace_tags.cs`](../../../tests/acceptance/dns/Program.cs#L202)<br>[`zones_are_created_read_and_replaced.rs`](../../../crates/azure-double/tests/dns.rs#L157) | |
| Update a zone's tags | A `PATCH` replaces the tags and keeps the record sets.<br>A stale `ETag` in `If-Match` gets `501`. | [`test_dns_zone_update_tags.cs`](../../../tests/acceptance/dns/Program.cs#L238)<br>[`a_zone_update_replaces_the_tags_alone.rs`](../../../crates/azure-double/tests/dns.rs#L598) | [⚠️](differences.md#failed-conditions) |
| Delete a zone | The client waits for the delete to finish.<br>A read then gets `404` `NotFound`. | [`test_dns_zone_delete.cs`](../../../tests/acceptance/dns/Program.cs#L264)<br>[`a_deleted_zone_is_gone_and_frees_its_group.rs`](../../../crates/azure-double/tests/dns.rs#L238) | [⚠️](differences.md#delete-results) |
| Create and read record sets | A, AAAA, CNAME, MX, and TXT record sets return as they were created.<br>Each has its `fqdn` and an `ETag`. | [`test_dns_record_sets_create_read.cs`](../../../tests/acceptance/dns/Program.cs#L283)<br>[`record_sets_are_created_and_read.rs`](../../../crates/azure-double/tests/dns.rs#L369) | [⚠️](differences.md#unserved-features) |
| List record sets | A list returns every record set of the zone, or those of one type. | [`test_dns_record_sets_list.cs`](../../../tests/acceptance/dns/Program.cs#L414)<br>[`record_sets_are_listed_by_zone_and_type.rs`](../../../crates/azure-double/tests/dns.rs#L411) | [⚠️](differences.md#lists) |
| Read a list in pages | `$top` sets the page size, and `nextLink` leads to the next page.<br>`$recordsetnamesuffix` selects record sets by the end of their names. | [`test_dns_lists_paged.cs`](../../../tests/acceptance/dns/Program.cs#L484)<br>[`test_dns_record_sets_list_all.cs`](../../../tests/acceptance/dns/Program.cs#L451)<br>[`record_sets_are_listed_in_pages.rs`](../../../crates/azure-double/tests/dns.rs#L476)<br>[`record_sets_are_listed_by_name_suffix.rs`](../../../crates/azure-double/tests/dns.rs#L514)<br>[`zones_are_listed_in_pages.rs`](../../../crates/azure-double/tests/dns.rs#L572) | [⚠️](differences.md#lists) |
| Update with a current `ETag` | A write with the current `ETag` in `If-Match` succeeds.<br>The record set gets a new `ETag`. | [`test_dns_record_set_if_match_update.cs`](../../../tests/acceptance/dns/Program.cs#L524)<br>[`a_record_set_is_updated_and_deleted_with_its_current_etag.rs`](../../../crates/azure-double/tests/dns.rs#L657) | [⚠️](differences.md#failed-conditions) |
| Create only if new | A create with `If-None-Match: *` succeeds when the record set is new. | [`test_dns_record_set_if_none_match_create.cs`](../../../tests/acceptance/dns/Program.cs#L541)<br>[`a_create_with_if_none_match_succeeds_for_a_new_record_set.rs`](../../../crates/azure-double/tests/dns.rs#L697) | [⚠️](differences.md#failed-conditions) |
| Delete a record set | The delete succeeds, and a read then gets `404` `NotFound`. | [`test_dns_record_set_delete.cs`](../../../tests/acceptance/dns/Program.cs#L590)<br>[`a_record_set_is_updated_and_deleted_with_its_current_etag.rs`](../../../crates/azure-double/tests/dns.rs#L657) | |
| Write with a stale `ETag` | A `PUT` or delete with an old `ETag` in `If-Match` gets `412` `PreconditionFailed`.<br>Nothing changes. | [`test_dns_record_set_if_match_stale.cs`](../../../tests/acceptance/dns/Program.cs#L560)<br>[`a_failed_condition_answers_412_and_changes_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L733) | [⚠️](differences.md#failed-conditions) |
| Create what exists | A create with `If-None-Match: *` gets `412` when the record set exists.<br>Nothing changes. | [`test_dns_record_set_if_none_match_conflict.cs`](../../../tests/acceptance/dns/Program.cs#L576)<br>[`a_failed_condition_answers_412_and_changes_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L733) | |
| Delete the zone's own records | A delete of the SOA record set named `@` gets `400` `BadRequest`.<br>A delete of the NS record set gets `501`. | [`the_apex_ns_and_soa_record_sets_cant_be_deleted.rs`](../../../crates/azure-double/tests/dns.rs#L883) | [⚠️](differences.md#zone-records) |
| Requests without a known answer | A CNAME conflict or a malformed body gets `501`, and nothing changes. | [`unpublished_refusals_answer_501_and_change_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L827)<br>[`malformed_bodies_answer_501_and_change_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L904) | [⚠️](differences.md#malformed-bodies) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
