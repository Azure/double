# Azure DNS provider

How the Azure DNS provider handles requests, and its answers that no run has compared with Azure. Users read [Azure DNS](../../docs/services/dns/README.md); this page is for changing the code.

## How the provider reads requests

- Resource Manager checks the `api-version`, the token, the authorization point, the subscription, and the resource group before the provider runs.
- The authorization action of a record set names its type, such as `Microsoft.Network/dnszones/A/write`. A list of every type uses `Microsoft.Network/dnszones/recordsets/read`, or `Microsoft.Network/dnszones/all/read` for the `all` path.
- A zone and its record sets are one entry of the store, so each write is one conditional write of its zone. A write that loses a race reads the zone again, and checks its conditions again.
- Zones register with the instance's resource index, so Resource Manager refuses to delete a resource group that holds one.
- The provider takes only the fields and query parameters it models. It refuses any other one with `501` and its name, so that a test never passes because the provider ignored something. It ignores the read-only fields, which a client sends back after a read.
- A missing record set, or a zone that the provider deleted, gets a `404` body without an `error` wrapper, as the recorded sessions of the .NET client show. A zone that never existed gets Resource Manager's `ResourceNotFound`, as the session [TestZoneSetNotFound](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.ZoneTests/TestZoneSetNotFound.json) of Azure PowerShell shows. A failed condition's `412` and the SOA delete's `400` have the same form, as the sessions [TestRecordSetEtagMismatch](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetEtagMismatch.json), [TestRecordSetnewAlreadyExists](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetnewAlreadyExists.json) and [TestRecordSetSOA](https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetSOA.json) of Azure PowerShell show.
- A zone's `PATCH` replaces its tags. The specification's [PatchZone](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/examples/PatchZone.json) example answers with the tags it sends, and the .NET client's [`RemoveTag`](https://github.com/Azure/azure-sdk-for-net/blob/b3c4a18706e4821a11955a936182b7eb94cf0cb3/sdk/dns/Azure.ResourceManager.Dns/src/Generated/DnsZoneResource.cs#L677-L684) removes a tag by sending the others.
- A list's `nextLink` names the last item of its page, through `paging` in [azure-double-provider](../azure-double-provider/src/paging.rs). The suffix filter applies before the page size.
- A new zone is pending until its resource group confirms it. Reads don't show a pending zone, and it counts toward the subscription's quota.

## Answers not checked against Azure

No scenario has run against Azure DNS. These answers follow Microsoft's documentation where it says something, and are otherwise Azure Double's own choice. [#1350](https://github.com/Azure/double/issues/1350) tracks checking them, and each is a candidate for a case in [pack.json](../../tests/acceptance/dns/pack.json).

- **Failed conditions.** A `PUT` or delete with a stale `If-Match` gets the recorded `412`. A `PATCH` with one gets `501`, because no session records its answer. `If-Match` for a zone or record set that doesn't exist gets `501`. So does `If-None-Match: *` on a `PATCH` or delete.
- **Missing zone.** A record set request to a zone that doesn't exist gets the `404` of a read of that zone.
- **Overlapping creates.** A create of a zone that another request is still creating gets `409` `Conflict`.
- **CNAME conflicts.** A CNAME record set beside another record set of its name gets `501`, in either order.
- **The zone's own records.** A delete of the NS record set named `@` gets `501`.
- **Missing resource group.** A zone in a resource group that doesn't exist gets Resource Manager's `404` `ResourceGroupNotFound`.
- **Names and limits.** A name, TTL, MX preference, TXT string, or number of records outside the documented limits gets `501`. So does a zone or record set over the default quota.
- **Malformed bodies.** A body that isn't a JSON zone or record set gets `501`. So does a field of the wrong type, a required field left out, or an address that isn't valid. A null field counts as left out.
- **The body's `etag`.** A write ignores an `etag` in its body, and checks only the `If-Match` and `If-None-Match` headers.
- **Lists.** Any `$top` from 1 to 2147483647 is the page size. Another `$top`, an empty `$recordsetnamesuffix`, a parameter sent twice, or a `$skipToken` that doesn't name a position in the list gets `501`. A token from another zone's list can name one, and is then taken. The suffix matches the names that end with a dot and the suffix, and the record sets it leaves out don't count toward the page size. The `all` path answers as `recordsets` does.
- **Zone updates.** A `PATCH` without `tags`, or with another field that isn't null, gets `501`. A null field counts as left out, so null `tags` get `501` too.
- **Host names.** A CNAME's `cname` and an MX record's `exchange` take any text that isn't empty.
