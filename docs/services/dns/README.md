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
| Create and read a zone | The create returns the zone with its tags and four name servers.<br>A read returns the same zone. | [`test_dns_zone_create_read.cs`](../../../tests/acceptance/dns/Program.cs#L134)<br>[`zones_are_created_read_and_replaced.rs`](../../../crates/azure-double/tests/dns.rs#L157) | [⚠️](differences.md#name-servers) |
| Records of a new zone | A new zone already has an NS and an SOA record set named `@`.<br>The NS record set lists the zone's name servers. | [`test_dns_zone_apex_records.cs`](../../../tests/acceptance/dns/Program.cs#L150)<br>[`a_new_zone_has_its_ns_and_soa_record_sets.rs`](../../../crates/azure-double/tests/dns.rs#L296) | |
| List zones | A list returns the zones of the resource group or the subscription. | [`test_dns_zone_list.cs`](../../../tests/acceptance/dns/Program.cs#L177)<br>[`zones_are_listed_by_group_and_subscription.rs`](../../../crates/azure-double/tests/dns.rs#L206) | [⚠️](differences.md#lists) |
| Replace a zone's tags | A second `PUT` replaces the tags and keeps the record sets.<br>The zone gets a new `ETag`. | [`test_dns_zone_replace_tags.cs`](../../../tests/acceptance/dns/Program.cs#L196)<br>[`zones_are_created_read_and_replaced.rs`](../../../crates/azure-double/tests/dns.rs#L157) | |
| Delete a zone | The client waits for the delete to finish.<br>A read then gets `404` `NotFound`. | [`test_dns_zone_delete.cs`](../../../tests/acceptance/dns/Program.cs#L237)<br>[`a_deleted_zone_is_gone_and_frees_its_group.rs`](../../../crates/azure-double/tests/dns.rs#L238) | [⚠️](differences.md#delete-results) |
| Create and read record sets | A, AAAA, CNAME, MX, and TXT record sets return as they were created.<br>Each has its `fqdn` and an `ETag`. | [`test_dns_record_sets_create_read.cs`](../../../tests/acceptance/dns/Program.cs#L256)<br>[`record_sets_are_created_and_read.rs`](../../../crates/azure-double/tests/dns.rs#L369) | [⚠️](differences.md#unserved-features) |
| List record sets | A list returns every record set of the zone, or those of one type. | [`test_dns_record_sets_list.cs`](../../../tests/acceptance/dns/Program.cs#L387)<br>[`record_sets_are_listed_by_zone_and_type.rs`](../../../crates/azure-double/tests/dns.rs#L411) | [⚠️](differences.md#lists) |
| Update with a current `ETag` | A write with the current `ETag` in `If-Match` succeeds.<br>The record set gets a new `ETag`. | [`test_dns_record_set_if_match_update.cs`](../../../tests/acceptance/dns/Program.cs#L432)<br>[`a_record_set_is_updated_and_deleted_with_its_current_etag.rs`](../../../crates/azure-double/tests/dns.rs#L474) | [⚠️](differences.md#failed-conditions) |
| Create only if new | A create with `If-None-Match: *` succeeds when the record set is new. | [`test_dns_record_set_if_none_match_create.cs`](../../../tests/acceptance/dns/Program.cs#L449)<br>[`a_create_with_if_none_match_succeeds_for_a_new_record_set.rs`](../../../crates/azure-double/tests/dns.rs#L514) | [⚠️](differences.md#failed-conditions) |
| Delete a record set | The delete succeeds, and a read then gets `404` `NotFound`. | [`test_dns_record_set_delete.cs`](../../../tests/acceptance/dns/Program.cs#L498)<br>[`a_record_set_is_updated_and_deleted_with_its_current_etag.rs`](../../../crates/azure-double/tests/dns.rs#L474) | |
| Write with a stale `ETag` | A `PUT` or delete with an old `ETag` in `If-Match` gets `412` `PreconditionFailed`.<br>Nothing changes. | [`test_dns_record_set_if_match_stale.cs`](../../../tests/acceptance/dns/Program.cs#L468)<br>[`a_failed_condition_answers_412_and_changes_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L550) | [⚠️](differences.md#failed-conditions) |
| Create what exists | A create with `If-None-Match: *` gets `412` when the record set exists.<br>Nothing changes. | [`test_dns_record_set_if_none_match_conflict.cs`](../../../tests/acceptance/dns/Program.cs#L484)<br>[`a_failed_condition_answers_412_and_changes_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L550) | |
| Delete the zone's own records | A delete of the SOA record set named `@` gets `400` `BadRequest`.<br>A delete of the NS record set gets `501`. | [`the_apex_ns_and_soa_record_sets_cant_be_deleted.rs`](../../../crates/azure-double/tests/dns.rs#L700) | [⚠️](differences.md#zone-records) |
| Requests without a known answer | A CNAME conflict or a malformed body gets `501`, and nothing changes. | [`unpublished_refusals_answer_501_and_change_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L644)<br>[`malformed_bodies_answer_501_and_change_nothing.rs`](../../../crates/azure-double/tests/dns.rs#L721) | [⚠️](differences.md#malformed-bodies) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
