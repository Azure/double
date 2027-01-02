# Coverage

[Azure DNS](README.md) / Coverage

Every operation of each Azure DNS interface, in the order of [Operations](operations.md). `cargo xtask coverage` generates the Resource Manager table from the specification that the `dns` entry of the [service registry](../services.yaml) pins.

<!-- operations:start -->
Azure Double implements 14 of 14 operations of Azure DNS 2018-05-01, from [azure-rest-api-specs at 48a49f0](https://github.com/Azure/azure-rest-api-specs/tree/48a49f06399fbdf21f17406b5042f96a5d573bf0). The service may have more APIs, which aren't counted.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### In a Resource Group

12 of 12 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Network
```

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/dns.rs "a_cname_record_set_can_be_empty") | [RecordSets_Update](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L35)<br>`PATCH .../dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "a_cname_record_set_can_be_empty") | [RecordSets_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L158)<br>`PUT .../dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "a_record_set_is_updated_and_deleted_with_its_current_etag") | [RecordSets_Delete](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L298)<br>`DELETE .../dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "a_new_zone_has_its_ns_and_soa_record_sets") | [RecordSets_Get](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L409)<br>`GET .../dnsZones/{zoneName}/{recordType}/{relativeRecordSetName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "record_sets_are_listed_by_zone_and_type") | [RecordSets_ListByType](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L517)<br>`GET .../dnsZones/{zoneName}/{recordType}` |
| [✅](../../../crates/azure-double/tests/dns.rs "record_sets_are_listed_by_zone_and_type") | [RecordSets_ListByDnsZone](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L635)<br>`GET .../dnsZones/{zoneName}/recordsets` |
| [✅](../../../crates/azure-double/tests/dns.rs "record_sets_are_listed_in_pages") | [RecordSets_ListAllByDnsZone](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L703)<br>`GET .../dnsZones/{zoneName}/all` |
| [✅](../../../crates/azure-double/tests/dns.rs "zones_are_created_read_and_replaced") | [Zones_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L772)<br>`PUT .../dnsZones/{zoneName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "a_deleted_zone_is_gone_and_frees_its_group") | [Zones_Delete](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L851)<br>`DELETE .../dnsZones/{zoneName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "zones_are_created_read_and_replaced") | [Zones_Get](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L911)<br>`GET .../dnsZones/{zoneName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "a_zone_update_replaces_the_tags_alone") | [Zones_Update](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L959)<br>`PATCH .../dnsZones/{zoneName}` |
| [✅](../../../crates/azure-double/tests/dns.rs "zones_are_listed_by_group_and_subscription") | [Zones_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L1026)<br>`GET .../dnsZones` |

### In a Subscription

2 of 2 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/providers/Microsoft.Network
```

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/dns.rs "the_aliases_of_a_resource_are_listed") | [DnsResourceReference_GetByTargetResources](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L1077)<br>`POST .../getDnsResourceReference` |
| [✅](../../../crates/azure-double/tests/dns.rs "zones_are_listed_by_group_and_subscription") | [Zones_List](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json#L1122)<br>`GET .../dnszones` |
<!-- operations:end -->
