# Tested clients

[Azure DNS](README.md) / Tested clients

The released client tests of Azure DNS, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.ResourceManager.Dns` 1.1.1<br>`Microsoft.Azure.Management.Dns` 3.0.1<br>`Azure.ResourceManager` 1.14.0<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/dns/suite.toml)<br>[pack.json](../../../tests/acceptance/dns/pack.json)<br>[DnsAcceptance.csproj](../../../tests/acceptance/dns/DnsAcceptance.csproj) | `cargo xtask acceptance-suite dns` |

`suite.toml` lists the required cases, and the project file pins the clients. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs the client on Linux with rootless Podman, offline. Rust request tests in [dns.rs](../../../crates/azure-double/tests/dns.rs) cover the same operations without a client.

- Every case turns off the credential's authority validation in the test's own code, because the suite runs offline and `Azure.Identity` can't validate the local authority. They show how the service treats a token. Sign-in from an unchanged .NET application isn't supported, as [Authority validation](differences.md#authority-validation) explains.
- `dns-record-sets-list-all` uses `Microsoft.Azure.Management.Dns` 3.0.1, the .NET client before `Azure.ResourceManager.Dns`, because `GetAllRecordData` in `Azure.ResourceManager.Dns` 1.1.1 calls `RecordSets_ListByDnsZone`, not `RecordSets_ListAllByDnsZone`.

## Runs against Azure

No run has compared these cases with Azure DNS, so the suite has no recording such as `azure-exchanges.json`, and [Run suites against Azure](../../run-suites-against-azure.md) doesn't list it. [#1350](https://github.com/Azure/double/issues/1350) tracks checking its answers, and [Differences from Azure](differences.md) cites Microsoft's documentation and recorded sessions instead.

## Cases by client

The matrix lists each scenario the acceptance suite runs with the released client, what the emulator leaves out, and the operations other services provide.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `dns-zone-create-read` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-zone-apex-records` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-zone-list` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-zone-replace-tags` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-zone-update-tags` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-zone-delete` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-sets-create-read` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-sets-caa-ptr-srv` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-sets-delegation` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-zone-ns-update` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-zone-soa-update` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-sets-list` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-sets-list-all` | Supported | Required. Acceptance: passed with Microsoft.Azure.Management.Dns 3.0.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-lists-paged` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-if-match-update` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-if-match-stale` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-if-none-match-create` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-if-none-match-conflict` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-delete` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-alias` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-alias-clear` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-alias-target-delete` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-alias-references` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-record-set-cname-empty` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Dns 1.1.1 on runner dotnet-dns. [Details](#coverage-details) |
| `dns-cname-conflict` | Not implemented | No source gives the status and error code of a CNAME beside another record set of its name, so no scenario asserts it. Azure Double answers 501 and creates nothing. Sources: https://github.com/Azure/double/issues/1350 |
| `dns-apex-ns-delete-refused` | Not implemented | No source gives the status and error code of a delete of the zone's own NS record set, so no scenario asserts it. Azure Double answers 501 and keeps the record set. Sources: https://github.com/Azure/double/issues/1350 |
| `dns-zone-records-refused` | Not implemented | Microsoft Learn says that the zone's name servers can't be removed and that the SOA host can't change, and no source gives the status and error code, so no scenario asserts them. Azure Double answers 501 and keeps the record set. Sources: https://learn.microsoft.com/en-us/azure/dns/dns-zones-records; https://github.com/Azure/double/issues/1350 |
| `dns-apex-soa-delete-refused` | Not implemented | The released client has no method that deletes the SOA record set, so the integration tests cover the refusal: 400 BadRequest. Sources: https://github.com/Azure/azure-powershell/blob/a9aa14d8d366528dabfb833c28ecfd6de6678d13/src/Dns/Dns.Test/SessionRecords/Microsoft.Azure.Commands.ScenarioTest.DnsTests.RecordsTests/TestRecordSetSOA.json |
| `dns-record-set-alias-refused` | Not implemented | Azure Double has no public IP address, Traffic Manager profile, CDN endpoint, or Front Door to reference, and no source gives Azure's answer to an alias it refuses, so no scenario asserts one. Azure Double answers 501 and changes nothing. Sources: https://learn.microsoft.com/en-us/azure/dns/dns-alias; https://github.com/Azure/double/issues/1350 |
| `dns-zone-missing-resource-group` | Not implemented | No source gives Azure's answer to a zone in a resource group that doesn't exist, so no scenario asserts it. Azure Double answers Resource Manager's 404 ResourceGroupNotFound. Sources: https://github.com/Azure/double/issues/1350 |
| arm-bearer-token-after-cae-challenge | Unsupported | Azure Double never sends a claims challenge, so the client never resends a token after one. Sources: https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge; docs/design/principles.md |
| A DNS resolver queries the zone's name servers over port 53 and gets the records back. | Unsupported | Azure Double serves only the Resource Manager operations, and runs no name server. Sources: https://learn.microsoft.com/en-us/azure/dns/dns-overview; docs/design/principles.md |
| Private DNS zones and virtual network links, DNSSEC, zone delegation checks, zone import and export, and Azure Traffic Manager. | Unsupported | Azure Double answers 501 to these operations or has no route for them. Sources: https://learn.microsoft.com/en-us/azure/dns/dns-zones-records; docs/design/principles.md |
| `ResourceGroups_CreateOrUpdate` | Provided by [Azure Resource Manager](../arm/README.md) | Azure Resource Manager serves this operation; this service's build doesn't implement it. |
| `token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `openid-configuration` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

| Behavior | Operations | Sign-in |
|---|---|---|
| `dns-zone-create-read` | Zones_CreateOrUpdate<br>Zones_Get | Microsoft Entra token |
| `dns-zone-apex-records` | RecordSets_Get | Microsoft Entra token |
| `dns-zone-list` | Zones_ListByResourceGroup<br>Zones_List | Microsoft Entra token |
| `dns-zone-replace-tags` | Zones_CreateOrUpdate<br>Zones_Get<br>RecordSets_CreateOrUpdate<br>RecordSets_Get | Microsoft Entra token |
| `dns-zone-update-tags` | Zones_Update<br>Zones_Get | Microsoft Entra token |
| `dns-zone-delete` | Zones_Delete<br>Zones_Get | Microsoft Entra token |
| `dns-record-sets-create-read` | RecordSets_CreateOrUpdate<br>RecordSets_Get | Microsoft Entra token |
| `dns-record-sets-caa-ptr-srv` | RecordSets_CreateOrUpdate<br>RecordSets_Get<br>RecordSets_ListByType<br>RecordSets_Update<br>RecordSets_Delete | Microsoft Entra token |
| `dns-record-sets-delegation` | RecordSets_CreateOrUpdate<br>RecordSets_Get<br>RecordSets_ListByType<br>RecordSets_Update<br>RecordSets_Delete<br>Zones_Get | Microsoft Entra token |
| `dns-zone-ns-update` | RecordSets_CreateOrUpdate<br>RecordSets_Get | Microsoft Entra token |
| `dns-zone-soa-update` | RecordSets_CreateOrUpdate<br>RecordSets_Get | Microsoft Entra token |
| `dns-record-sets-list` | RecordSets_ListByDnsZone<br>RecordSets_ListByType | Microsoft Entra token |
| `dns-record-sets-list-all` | RecordSets_ListAllByDnsZone | Microsoft Entra token |
| `dns-lists-paged` | RecordSets_ListByDnsZone<br>RecordSets_ListByType<br>Zones_ListByResourceGroup<br>Zones_List | Microsoft Entra token |
| `dns-record-set-if-match-update` | RecordSets_Update | Microsoft Entra token |
| `dns-record-set-if-none-match-create` | RecordSets_CreateOrUpdate | Microsoft Entra token |
| `dns-record-set-if-match-stale` | RecordSets_CreateOrUpdate<br>RecordSets_Delete<br>RecordSets_Get | Microsoft Entra token |
| `dns-record-set-if-none-match-conflict` | RecordSets_CreateOrUpdate<br>RecordSets_Get | Microsoft Entra token |
| `dns-record-set-delete` | RecordSets_Delete<br>RecordSets_Get | Microsoft Entra token |
| `dns-record-set-alias` | RecordSets_CreateOrUpdate<br>RecordSets_Get | Microsoft Entra token |
| `dns-record-set-alias-clear` | RecordSets_CreateOrUpdate<br>RecordSets_Get<br>DnsResourceReference_GetByTargetResources | Microsoft Entra token |
| `dns-record-set-alias-target-delete` | RecordSets_Delete<br>RecordSets_Get | Microsoft Entra token |
| `dns-record-set-alias-references` | DnsResourceReference_GetByTargetResources | Microsoft Entra token |
| `dns-record-set-cname-empty` | RecordSets_CreateOrUpdate<br>RecordSets_Get | Microsoft Entra token |
