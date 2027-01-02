# Azure DNS

Test applications that create, read, list, and delete public [Azure DNS](https://learn.microsoft.com/en-us/azure/dns/dns-overview) zones and their record sets locally. Create a resource group, a zone, and its record sets through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) with the released .NET management client, then read them back.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Run the .NET sample in its isolated suite. |
| [Seed test data](seed.md) | Import a fictional tenant, create a zone and a record set, and read them back. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Create and read a zone | The create returns the zone with its tags and four name servers.<br>A read returns the same zone. | [`test_dns_zone_create_read.cs`](../../../tests/acceptance/dns/Program.cs#L150)<br>[`zones_are_created_read_and_replaced.rs`](../../../crates/azure-double/tests/dns.rs#L157) | [⚠️](differences.md#name-servers) |
| Records of a new zone | A new zone already has an NS and an SOA record set named `@`.<br>The NS record set lists the zone's name servers. | [`test_dns_zone_apex_records.cs`](../../../tests/acceptance/dns/Program.cs#L166)<br>[`a_new_zone_has_its_ns_and_soa_record_sets.rs`](../../../crates/azure-double/tests/dns.rs#L296) | |
| List zones | A list returns the zones of the resource group or the subscription. | [`test_dns_zone_list.cs`](../../../tests/acceptance/dns/Program.cs#L193)<br>[`zones_are_listed_by_group_and_subscription.rs`](../../../crates/azure-double/tests/dns.rs#L206) | [⚠️](differences.md#lists) |
| Replace a zone's tags | A second `PUT` replaces the tags and keeps the record sets.<br>The zone gets a new `ETag`. | [`test_dns_zone_replace_tags.cs`](../../../tests/acceptance/dns/Program.cs#L212)<br>[`zones_are_created_read_and_replaced.rs`](../../../crates/azure-double/tests/dns.rs#L157) | |
| Update a zone's tags | A `PATCH` replaces the tags and keeps the record sets.<br>A stale `ETag` in `If-Match` gets `501`. | [`test_dns_zone_update_tags.cs`](../../../tests/acceptance/dns/Program.cs#L248)<br>[`a_zone_update_replaces_the_tags_alone.rs`](../../../crates/azure-double/tests/dns.rs#L627) | [⚠️](differences.md#failed-conditions) |
| Delete a zone | The client waits for the delete to finish.<br>A read then gets `404` `NotFound`. | [`test_dns_zone_delete.cs`](../../../tests/acceptance/dns/Program.cs#L274)<br>[`a_deleted_zone_is_gone_and_frees_its_group.rs`](../../../crates/azure-double/tests/dns.rs#L238) | [⚠️](differences.md#delete-results) |
| Create and read record sets | A, AAAA, CNAME, MX, and TXT record sets return as they were created.<br>Each has its `fqdn` and an `ETag`. | [`test_dns_record_sets_create_read.cs`](../../../tests/acceptance/dns/Program.cs#L293)<br>[`record_sets_are_created_and_read.rs`](../../../crates/azure-double/tests/dns.rs#L391) | [⚠️](differences.md#unserved-features) |
| Create CAA, PTR, and SRV record sets | Each returns as it was created, and a list of its type holds it. | [`test_dns_record_sets_caa_ptr_srv.cs`](../../../tests/acceptance/dns/Program.cs#L460)<br>[`record_sets_are_created_and_read.rs`](../../../crates/azure-double/tests/dns.rs#L391) | |
| Delegate a child zone | An NS record set with the child's name holds its name servers.<br>It can be deleted. | [`test_dns_record_sets_delegation.cs`](../../../tests/acceptance/dns/Program.cs#L540)<br>[`record_sets_are_created_and_read.rs`](../../../crates/azure-double/tests/dns.rs#L391) | [⚠️](differences.md#dns-queries) |
| Change the zone's NS record set | The TTL and metadata change, and name servers are added.<br>A write without one of the zone's own gets `501`. | [`test_dns_zone_ns_update.cs`](../../../tests/acceptance/dns/Program.cs#L569)<br>[`the_apex_ns_record_set_keeps_its_name_servers.rs`](../../../crates/azure-double/tests/dns.rs#L942) | [⚠️](differences.md#zone-records) |
| Change the zone's SOA record | The TTL and every field but the host change.<br>A write with another host gets `501`. | [`test_dns_zone_soa_update.cs`](../../../tests/acceptance/dns/Program.cs#L589)<br>[`the_soa_record_changes_and_keeps_its_host.rs`](../../../crates/azure-double/tests/dns.rs#L994) | [⚠️](differences.md#zone-records) |
| List record sets | A list returns every record set of the zone, or those of one type. | [`test_dns_record_sets_list.cs`](../../../tests/acceptance/dns/Program.cs#L613)<br>[`record_sets_are_listed_by_zone_and_type.rs`](../../../crates/azure-double/tests/dns.rs#L433) | [⚠️](differences.md#lists) |
| Read a list in pages | `$top` sets the page size, and `nextLink` leads to the next page.<br>`$recordsetnamesuffix` selects record sets by the end of their names. | [`test_dns_lists_paged.cs`](../../../tests/acceptance/dns/Program.cs#L683)<br>[`test_dns_record_sets_list_all.cs`](../../../tests/acceptance/dns/Program.cs#L650)<br>[`record_sets_are_listed_in_pages.rs`](../../../crates/azure-double/tests/dns.rs#L504)<br>[`record_sets_are_listed_by_name_suffix.rs`](../../../crates/azure-double/tests/dns.rs#L543)<br>[`zones_are_listed_in_pages.rs`](../../../crates/azure-double/tests/dns.rs#L601) | [⚠️](differences.md#lists) |
| Update with a current `ETag` | A write with the current `ETag` in `If-Match` succeeds.<br>The record set gets a new `ETag`. | [`test_dns_record_set_if_match_update.cs`](../../../tests/acceptance/dns/Program.cs#L723)<br>[`a_record_set_is_updated_and_deleted_with_its_current_etag.rs`](../../../crates/azure-double/tests/dns.rs#L686) | [⚠️](differences.md#failed-conditions) |
| Create only if new | A create with `If-None-Match: *` succeeds when the record set is new. | [`test_dns_record_set_if_none_match_create.cs`](../../../tests/acceptance/dns/Program.cs#L740)<br>[`a_create_with_if_none_match_succeeds_for_a_new_record_set.rs`](../../../crates/azure-double/tests/dns.rs#L726) | [⚠️](differences.md#failed-conditions) |
| Delete a record set | The delete succeeds, and a read then gets `404` `NotFound`. | [`test_dns_record_set_delete.cs`](../../../tests/acceptance/dns/Program.cs#L789)<br>[`a_record_set_is_updated_and_deleted_with_its_current_etag.rs`](../../../crates/azure-double/tests/dns.rs#L686) | |
| Point a record set at another | An alias has its target's TTL and no records of its own. | [`test_dns_record_set_alias.cs`](../../../tests/acceptance/dns/Program.cs#L822)<br>[`an_alias_follows_its_target_until_the_target_is_deleted.rs`](../../../crates/azure-double/tests/dns.rs#L1071) | [⚠️](differences.md#alias-record-sets) |
| Turn an alias back into a record set | A `PUT` without a target removes the reference. | [`test_dns_record_set_alias_clear.cs`](../../../tests/acceptance/dns/Program.cs#L831)<br>[`a_record_set_becomes_an_alias_and_back.rs`](../../../crates/azure-double/tests/dns.rs#L1125) | |
| Delete an alias's target | The alias stays, without a target or records. | [`test_dns_record_set_alias_target_delete.cs`](../../../tests/acceptance/dns/Program.cs#L841)<br>[`an_alias_follows_its_target_until_the_target_is_deleted.rs`](../../../crates/azure-double/tests/dns.rs#L1071) | |
| List the aliases of a record set | The answer names each alias that references the record set. | [`test_dns_record_set_alias_references.cs`](../../../tests/acceptance/dns/Program.cs#L863)<br>[`the_aliases_of_a_resource_are_listed.rs`](../../../crates/azure-double/tests/dns.rs#L1289) | |
| Create an empty CNAME record set | A CNAME record set with an empty `cname` has no record. | [`test_dns_record_set_cname_empty.cs`](../../../tests/acceptance/dns/Program.cs#L871)<br>[`a_cname_record_set_can_be_empty.rs`](../../../crates/azure-double/tests/dns.rs#L1266) | |
| Write with a stale `ETag` | A `PUT` or delete with an old `ETag` in `If-Match` gets `412` `PreconditionFailed`.<br>Nothing changes. | [`test_dns_record_set_if_match_stale.cs`](../../../tests/acceptance/dns/Program.cs#L759)<br>[`a_failed_condition_answers_412_and_changes_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L762) | [⚠️](differences.md#failed-conditions) |
| Create what exists | A create with `If-None-Match: *` gets `412` when the record set exists.<br>Nothing changes. | [`test_dns_record_set_if_none_match_conflict.cs`](../../../tests/acceptance/dns/Program.cs#L775)<br>[`a_failed_condition_answers_412_and_changes_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L762) | |
| Delete the zone's own records | A delete of the SOA record set named `@` gets `400` `BadRequest`.<br>A delete of the NS record set gets `501`. | [`the_apex_ns_and_soa_record_sets_cant_be_deleted.rs`](../../../crates/azure-double/tests/dns.rs#L912) | [⚠️](differences.md#zone-records) |
| Requests without a known answer | A CNAME conflict or a malformed body gets `501`, and nothing changes. | [`unpublished_refusals_answer_501_and_change_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L856)<br>[`malformed_bodies_answer_501_and_change_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L1341) | [⚠️](differences.md#malformed-bodies) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
