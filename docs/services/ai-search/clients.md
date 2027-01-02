# Tested clients

[Azure AI Search](README.md) / Tested clients

The released client tests of Azure AI Search, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Search.Documents` 12.1.0<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/ai-search/suite.toml)<br>[pack.json](../../../tests/acceptance/ai-search/pack.json)<br>[AiSearchAcceptance.csproj](../../../tests/acceptance/ai-search/AiSearchAcceptance.csproj) | `cargo xtask acceptance-suite ai-search` |

`suite.toml` lists the required cases, and the project file pins both clients. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs the client on Linux with rootless Podman, offline, against the opt-in listener. Rust request tests in [ai_search.rs](../../../crates/azure-double/tests/ai_search.rs) and [ai_search_access.rs](../../../crates/azure-double/tests/ai_search_access.rs) cover the same operations without a client.

- The test creates its search service and refuses one that already exists, because it deletes every index on the service. Run it against an Azure Double that the run starts with empty state.
- The test sends every request, including token requests, through one transport that connects only to loopback addresses and follows no redirect. It refuses an endpoint on another machine before sending anything, and checks both rules before its first request.
- The Microsoft Entra cases turn off the credential's authority validation in the test's own code, because the suite runs offline and `Azure.Identity` can't validate the local authority. They show how the service treats a token, not that an unchanged application can sign in.

## Runs against Azure

No run has compared these cases with an Azure search service, so the suite has no recording such as `azure-exchanges.json`, and [Run suites against Azure](../../run-suites-against-azure.md) doesn't list it. [#1342](https://github.com/Azure/double/issues/1342) tracks checking its answers, and [Differences from Azure](differences.md) cites Microsoft's documentation instead.

## Cases by client

The matrix lists each scenario the acceptance suite runs with the released client, what the emulator leaves out, and the operations the Microsoft Entra emulation serves.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `create-and-read-index` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `list-and-delete-index` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `document-batch` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `document-batch-limit` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `date-milliseconds` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `get-document-and-count` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `search-all-paged-ordered` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `search-filter` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `search-simple-term` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `search-total-count` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `search-follows-pages` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `query-key-reads-and-searches` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `query-key-create-index-refused` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `query-key-upload-refused` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `entra-token-all-operations` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `entra-reader-only-reads` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `entra-no-role-refused` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `error-document-not-found` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `error-index-not-found` | Supported | Required. Acceptance: passed with Azure.Search.Documents 12.1.0 on runner dotnet-ai-search. [Details](#coverage-details) |
| `error-unknown-field-document` | Unsupported | No source gives whether a document with a field the index lacks fails alone or fails the whole request, or with which status and message, so no scenario asserts it. Azure Double answers 400 to the whole request. Sources: https://github.com/Azure/double/issues/1342 |
| `error-filter-not-filterable` | Unsupported | No source gives the status, code, and message for a filter on a field that isn't filterable, so no scenario asserts it. Azure Double answers 400. Sources: https://github.com/Azure/double/issues/1342 |
| Relevance ranking, analyzers and language processing, full Lucene syntax, facets, suggesters and autocomplete, and vector, hybrid, and semantic search. | Unsupported | The listener answers 501 to them and doesn't rank results. Sources: https://learn.microsoft.com/en-us/azure/search/index-similarity-and-scoring; docs/design/principles.md |
| Indexers, data sources, skillsets, and synonym maps. | Unsupported | The listener answers 501 to these operations. Sources: https://learn.microsoft.com/en-us/azure/search/search-indexer-overview; docs/design/principles.md |
| Creating the search service through Azure Resource Manager. | Unsupported | The management API creates the service, and Resource Manager serves no search services. Sources: https://learn.microsoft.com/en-us/rest/api/searchmanagement/services/create-or-update; docs/design/principles.md |
| `Token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `OpenIdConfiguration` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `InstanceDiscovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

| Behavior | Operations | Sign-in |
|---|---|---|
| `create-and-read-index` | Indexes_Create<br>Indexes_Get | Admin key |
| `list-and-delete-index` | Indexes_List<br>Indexes_Delete | Admin key |
| `document-batch` | Documents_Index | Admin key |
| `document-batch-limit` | Documents_Index<br>Documents_Count<br>Documents_Get | Admin key |
| `date-milliseconds` | Documents_Index<br>Documents_Get | Admin key |
| `get-document-and-count` | Documents_Get<br>Documents_Count | Admin key |
| `search-all-paged-ordered` | Documents_SearchPost | Admin key |
| `search-filter` | Documents_SearchPost | Admin key |
| `search-simple-term` | Documents_SearchPost | Admin key |
| `search-total-count` | Documents_SearchPost | Admin key |
| `search-follows-pages` | Documents_SearchPost | Admin key |
| `query-key-reads-and-searches` | Documents_Get<br>Documents_SearchPost | Query key |
| `query-key-create-index-refused` | Indexes_Create | Query key |
| `query-key-upload-refused` | Documents_Index | Query key |
| `entra-token-all-operations` | All eight operations | Microsoft Entra token |
| `entra-reader-only-reads` | Documents_Get<br>Documents_Count<br>Documents_SearchPost<br>Documents_Index<br>Indexes_Delete | Microsoft Entra token |
| `entra-no-role-refused` | Documents_Get<br>Documents_SearchPost | Microsoft Entra token |
| `error-document-not-found` | Documents_Get | Admin key |
| `error-index-not-found` | Indexes_Get | Admin key |
