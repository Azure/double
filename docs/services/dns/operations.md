# Operations

[Azure DNS](README.md) / Operations

Each section lists the requests of one Azure DNS interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of each interface.

## Resource Manager

Resource Manager serves zones and record sets at `api-version=2018-05-01`. Nothing exists at startup. Zone names, record set names, and record types match without regard to case.

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Zone | New zone: `201`.<br>Existing zone: `200`, with its tags replaced and its record sets kept.<br>`PATCH`: `200`, with its tags replaced. | Read: `200`.<br>List by resource group or subscription: [pages](#lists).<br>Delete: `202` with a link to poll, or `204` when it doesn't exist. |
| Record set | `PUT`: `201` for a new one, or `200` with the old one replaced.<br>`PATCH`: `200`, changing only what the body sends. | Read: `200`.<br>List all or one type: [pages](#lists).<br>Delete: `200`, or `204` when it doesn't exist. |
| Aliases of a resource | None | `POST` `getDnsResourceReference`: `200`, with the [aliases](#alias-record-sets)<br>of each resource ID sent. |
| Resource group | [Azure Resource Manager](../arm/README.md) creates it at `2024-11-01`. | Its delete succeeds only when it holds no zone. |
| Sign-in | [Microsoft Entra ID](../entra/README.md) serves discovery, keys, and tokens. | None |

Each write gives the zone or record set a new `etag`. A zone's delete answers with `Azure-AsyncOperation`, `Location`, and `Retry-After: 1`. A poll of the `Azure-AsyncOperation` link answers `200` with `{"status":"Succeeded"}`, and the `Location` link answers `200` with `true`.

A new zone has two record sets named `@`. The NS record set has a TTL of 172800 and the zone's four name servers. The SOA record set has a TTL of 3600, the first name server as its host, and the email `azuredns-hostmaster.microsoft.com`.

Both can change with a `PUT` or `PATCH`, within two limits: the NS record set keeps the zone's four name servers and can add others, and the SOA record keeps its `host`.

A write or delete of a zone or record set takes `If-Match` with the current `etag` or `*`. A create also takes `If-None-Match` with `*`. Azure Double ignores any other `If-None-Match` value, as the [specification](https://github.com/Azure/azure-rest-api-specs/blob/48a49f06399fbdf21f17406b5042f96a5d573bf0/specification/dns/resource-manager/Microsoft.Network/stable/2018-05-01/dns.json) says.

### Alias record sets

An A, AAAA, or CNAME record set with the resource ID of another record set in `properties.targetResource.id` is an alias of it. The other record set is in the same zone, has the same type, and isn't an alias itself. Up to 50 aliases can reference one record set, and a record set that has aliases can't become one.

An alias has its target's TTL, whatever `TTL` the request sends, and follows it when the target changes. It has no records field. After a delete of the target, the alias keeps its `etag` and TTL, with an empty `targetResource` and no records.

A `PUT` without a `targetResource` makes an alias an ordinary record set again, and then needs a `TTL`. A CNAME record set also needs a `CNAMERecord`, whose `cname` can be empty. A `PATCH` of an alias can change its `metadata`. Any other change gets `501`.

`getDnsResourceReference` takes resource IDs in `properties.targetResources`, and answers with one entry for each, in the same order. An entry's `dnsResources` lists the aliases in the subscription's zones, and is empty when none exists. IDs match without regard to case.

### Lists

A list page holds up to 100 items. `$top` sets another size, from 1 to 2147483647. When more items follow, the answer has a `nextLink`, which keeps the request's parameters and adds a `$skipToken`. The next page starts after the last item of the page before it, so a write between two pages repeats no item.

The record set lists are `recordsets`, `all`, and the one for a type. They take `$recordsetnamesuffix`, and then return the names that end with a dot and the suffix. For example, the suffix `dev` selects `a.dev`, and leaves out `dev` and `webdev`. Azure Double doesn't count the record sets the filter leaves out toward the page size.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Zone | Name | None | 2 to 34 labels separated by dots, at most 63 characters in all<br>Each label: letters, digits, `_`, and `-` |
| Zone | `location` | None | `global` |
| Zone | `tags` | None | An object whose values are strings |
| Zone | `properties.zoneType` | `Public` | `Public` |
| Record set | Name | None | `@`, or labels of 1 to 63 letters, digits, `_`, and `-`<br>`*` only as the first label<br>At most 253 characters with the zone's name |
| Record set | `properties.TTL` | None | 1 to 2147483647 |
| Record set | `properties.metadata` | None | An object whose values are strings |
| A, AAAA, CNAME | `targetResource` | Empty | An object with the `id` of a record set,<br>as in [Alias record sets](#alias-record-sets) |
| A | `ARecords` | Empty | Up to 20 records with an `ipv4Address` |
| AAAA | `AAAARecords` | Empty | Up to 20 records with an `ipv6Address` |
| CAA | `caaRecords` | Empty | Up to 20 records with a `value`, `flags` from 0 to 255,<br>and the `tag` `issue`, `issuewild`, or `iodef` |
| CNAME | `CNAMERecord` | None | One record with a `cname`<br>An empty `cname` leaves the record set without a record |
| MX | `MXRecords` | Empty | Up to 20 records with an `exchange`<br>and a `preference` from 0 to 65535 |
| NS | `NSRecords` | Empty | Up to 20 records with an `nsdname`<br>Name: `@`, or any without `*` |
| PTR | `PTRRecords` | Empty | Up to 20 records with a `ptrdname` |
| SOA | `SOARecord` | None | One record, only in the record set named `@`<br>`host`: the zone's own<br>`email`: text without a backslash or a dot before an `@`<br>`serialNumber`, `refreshTime`, `retryTime`, `expireTime`,<br>and `minimumTTL`: 0 to 4294967295 |
| SRV | `SRVRecords` | Empty | Up to 20 records with a `target`,<br>and a `priority`, `weight`, and `port` from 0 to 65535 |
| TXT | `TXTRecords` | Empty | Up to 400 records with a `value` array of strings<br>A string: up to 255 characters<br>The record set: up to 4096 characters |

A subscription holds up to 250 zones, and a zone up to 10,000 record sets.

### Read-only fields

A request can send these fields, and Azure Double ignores them.

| Field | Value |
|---|---|
| `id`<br>`name`<br>`type`<br>`etag` | Set by Azure Double |
| `properties.maxNumberOfRecordSets` | `10000` |
| `properties.numberOfRecordSets` | The number of record sets, with NS and SOA |
| `properties.nameServers` | Four names, such as `ns1-01.dns.azure-double.localhost.` |
| `properties.fqdn` | The record set's full name, with a final dot |
| `properties.provisioningState` | `Succeeded` |

### Refused requests

Each `501` answer has the error code `NotImplemented`, and changes nothing.

| Request | Answer |
|---|---|
| No `api-version` | `400` `MissingApiVersionParameter` |
| An `api-version` other than `2018-05-01` | `501` |
| A query parameter that the operation doesn't take, or one sent twice<br>A `$top`, suffix, or `$skipToken` outside [Lists](#lists) | `501` |
| No token | `401` |
| A resource group that doesn't exist | `404` `ResourceGroupNotFound` |
| A read, update, or record set request for a zone that never existed | `404` `ResourceNotFound` |
| The same request for a deleted zone<br>A read of a record set that doesn't exist | `404` `NotFound`, with no `error` wrapper |
| A body that isn't JSON<br>A field of the wrong type, or an address that isn't valid<br>A new record set without a `TTL` or a target, or a CNAME without a `cname`<br>An SOA record without one of its fields<br>A zone `PATCH` without `tags`, or with another field that isn't null | `501` |
| A field that Azure Double doesn't model | `501` |
| A `targetResource` outside [Alias record sets](#alias-record-sets), or one sent with records<br>A `PATCH` that makes a record set an alias<br>A `PATCH` that changes an alias's TTL, records, or target | `501` |
| A name, location, number, or text outside the [Settings](#settings) | `501` |
| A `PUT` or delete with a stale `If-Match`<br>A create with `If-None-Match: *` for an existing zone or record set | `412` `PreconditionFailed`, with no `error` wrapper |
| A `PATCH` with a stale `If-Match`<br>`If-Match` for a zone or record set that doesn't exist<br>`If-None-Match: *` on a `PATCH` or delete | `501` |
| A create of a zone that another request is creating | `409` `Conflict` |
| A CNAME record set beside another record set of its name | `501` |
| A write of the NS record set named `@` without one of the zone's name servers<br>A write of an SOA record with another `host`, or at a name other than `@`<br>An SOA `email` with a backslash, or with a dot before an `@`<br>An NS record set with `*` in its name | `501` |
| A delete of the SOA record set named `@` | `400` `BadRequest`, with no `error` wrapper |
| A delete of the NS record set named `@` | `501` |
