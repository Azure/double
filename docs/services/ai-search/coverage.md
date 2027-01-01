# Coverage

[Azure AI Search](README.md) / Coverage

Every operation of each Azure AI Search interface, in the order of [Operations](operations.md). `cargo xtask coverage` generates the data plane table from the specification that the `ai-search` entry of the [service registry](../services.yaml) pins.

<!-- operations:start -->
Azure Double implements 8 of 65 operations of Azure AI Search 2026-10-01, from [azure-rest-api-specs at e5e59f7](https://github.com/Azure/azure-rest-api-specs/tree/e5e59f73918da507f1295b2d6e7b6667206c7ae6). More APIs have no pinned specification and aren't counted: AI Search resource provider.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

8 of 65 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/ai_search.rs "an_admin_key_creates_reads_lists_and_deletes_indexes") | [Indexes_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1406)<br>`GET /indexes` |
| [✅](../../../crates/azure-double/tests/ai_search.rs "an_admin_key_creates_reads_lists_and_deletes_indexes") | [Indexes_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1493)<br>`POST /indexes` |
| [✅](../../../crates/azure-double/tests/ai_search.rs "an_admin_key_creates_reads_lists_and_deletes_indexes") | [Indexes_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1552)<br>`GET /indexes('{indexName}')` |
| [✅](../../../crates/azure-double/tests/ai_search.rs "an_admin_key_creates_reads_lists_and_deletes_indexes") | [Indexes_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1710)<br>`DELETE /indexes('{indexName}')` |
| [✅](../../../crates/azure-double/tests/ai_search.rs "documents_are_indexed_read_and_counted") | [Documents_Count](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1949)<br>`GET /indexes('{indexName}')/docs/$count` |
| [✅](../../../crates/azure-double/tests/ai_search.rs "documents_are_indexed_read_and_counted") | [Documents_Index](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2168)<br>`POST /indexes('{indexName}')/docs/search.index` |
| [✅](../../../crates/azure-double/tests/ai_search.rs "searches_filter_order_page_select_and_count") | [Documents_SearchPost](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2301)<br>`POST /indexes('{indexName}')/docs/search.post.search` |
| [✅](../../../crates/azure-double/tests/ai_search.rs "documents_are_indexed_read_and_counted") | [Documents_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2551)<br>`GET /indexes('{indexName}')/docs('{key}')` |
| ❌ | [Aliases_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L66)<br>`GET /aliases` |
| ❌ | [Aliases_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L153)<br>`POST /aliases` |
| ❌ | [Aliases_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L209)<br>`GET /aliases('{aliasName}')` |
| ❌ | [Aliases_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L262)<br>`PUT /aliases('{aliasName}')` |
| ❌ | [Aliases_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L360)<br>`DELETE /aliases('{aliasName}')` |
| ❌ | [DataSources_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L431)<br>`GET /datasources` |
| ❌ | [DataSources_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L529)<br>`POST /datasources` |
| ❌ | [DataSources_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L585)<br>`GET /datasources('{dataSourceName}')` |
| ❌ | [DataSources_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L638)<br>`PUT /datasources('{dataSourceName}')` |
| ❌ | [DataSources_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L736)<br>`DELETE /datasources('{dataSourceName}')` |
| ❌ | [Indexers_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L807)<br>`GET /indexers` |
| ❌ | [Indexers_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L905)<br>`POST /indexers` |
| ❌ | [Indexers_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L961)<br>`GET /indexers('{indexerName}')` |
| ❌ | [Indexers_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1014)<br>`PUT /indexers('{indexerName}')` |
| ❌ | [Indexers_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1112)<br>`DELETE /indexers('{indexerName}')` |
| ❌ | [Indexers_Reset](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1183)<br>`POST /indexers('{indexerName}')/search.reset` |
| ❌ | [Indexers_Resync](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1235)<br>`POST /indexers('{indexerName}')/search.resync` |
| ❌ | [Indexers_Run](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1296)<br>`POST /indexers('{indexerName}')/search.run` |
| ❌ | [Indexers_GetStatus](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1348)<br>`GET /indexers('{indexerName}')/search.status` |
| ❌ | [Indexes_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1605)<br>`PUT /indexes('{indexName}')` |
| ❌ | [Documents_SearchGet](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L1781)<br>`GET /indexes('{indexName}')/docs` |
| ❌ | [Documents_AutocompleteGet](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2009)<br>`GET /indexes('{indexName}')/docs/search.autocomplete` |
| ❌ | [Documents_AutocompletePost](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2238)<br>`POST /indexes('{indexName}')/docs/search.post.autocomplete` |
| ❌ | [Documents_SuggestPost](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2391)<br>`POST /indexes('{indexName}')/docs/search.post.suggest` |
| ❌ | [Documents_SuggestGet](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2454)<br>`GET /indexes('{indexName}')/docs/search.suggest` |
| ❌ | [Indexes_Analyze](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2643)<br>`POST /indexes('{indexName}')/search.analyze` |
| ❌ | [Indexes_GetStatistics](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2707)<br>`GET /indexes('{indexName}')/search.stats` |
| ❌ | [GetIndexStatsSummary](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2762)<br>`GET /indexstats` |
| ❌ | [KnowledgeBases_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2851)<br>`GET /knowledgebases` |
| ❌ | [KnowledgeBases_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2938)<br>`POST /knowledgebases` |
| ❌ | [KnowledgeBases_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L2994)<br>`GET /knowledgebases('{knowledgeBaseName}')` |
| ❌ | [KnowledgeBases_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3047)<br>`PUT /knowledgebases('{knowledgeBaseName}')` |
| ❌ | [KnowledgeBases_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3145)<br>`DELETE /knowledgebases('{knowledgeBaseName}')` |
| ❌ | [KnowledgeRetrieval_Retrieve](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3216)<br>`POST /knowledgebases('{knowledgeBaseName}')/retrieve` |
| ❌ | [KnowledgeSources_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3298)<br>`GET /knowledgesources` |
| ❌ | [KnowledgeSources_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3403)<br>`POST /knowledgesources` |
| ❌ | [KnowledgeSources_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3477)<br>`GET /knowledgesources('{sourceName}')` |
| ❌ | [KnowledgeSources_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3548)<br>`PUT /knowledgesources('{sourceName}')` |
| ❌ | [KnowledgeSources_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3664)<br>`DELETE /knowledgesources('{sourceName}')` |
| ❌ | [KnowledgeSources_ListFiles](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3753)<br>`GET /knowledgesources('{sourceName}')/files` |
| ❌ | [KnowledgeSources_UploadFileMultipart](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3855)<br>`POST /knowledgesources('{sourceName}')/files` |
| ❌ | [KnowledgeSources_UpdateFile](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3913)<br>`PUT /knowledgesources('{sourceName}')/files('{fileId}')` |
| ❌ | [KnowledgeSources_DeleteFile](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L3976)<br>`DELETE /knowledgesources('{sourceName}')/files('{fileId}')` |
| ❌ | [KnowledgeSources_GetStatus](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4038)<br>`GET /knowledgesources('{sourceName}')/status` |
| ❌ | [GetServiceStatistics](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4096)<br>`GET /servicestats` |
| ❌ | [Skillsets_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4146)<br>`GET /skillsets` |
| ❌ | [Skillsets_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4244)<br>`POST /skillsets` |
| ❌ | [Skillsets_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4300)<br>`GET /skillsets('{skillsetName}')` |
| ❌ | [Skillsets_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4353)<br>`PUT /skillsets('{skillsetName}')` |
| ❌ | [Skillsets_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4451)<br>`DELETE /skillsets('{skillsetName}')` |
| ❌ | [SynonymMaps_List](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4522)<br>`GET /synonymmaps` |
| ❌ | [SynonymMaps_Create](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4620)<br>`POST /synonymmaps` |
| ❌ | [SynonymMaps_Get](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4676)<br>`GET /synonymmaps('{synonymMapName}')` |
| ❌ | [SynonymMaps_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4729)<br>`PUT /synonymmaps('{synonymMapName}')` |
| ❌ | [SynonymMaps_Delete](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4827)<br>`DELETE /synonymmaps('{synonymMapName}')` |
| ❌ | [Indexes_ListWithSelectedProperties](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L4900)<br>`GET /indexes?_overload=listWithSelectedProperties` |
| ❌ | [KnowledgeRetrieval_RetrieveStream](https://github.com/Azure/azure-rest-api-specs/blob/e5e59f73918da507f1295b2d6e7b6667206c7ae6/specification/search/data-plane/Search/stable/2026-10-01/search.json#L5000)<br>`POST /knowledgebases('{knowledgeBaseName}')/retrieve?_overload=retrieveStream` |
<!-- operations:end -->

## Microsoft Entra sign-in

The instance's authority serves the sign-in operations that [Operations](operations.md#microsoft-entra-sign-in) lists, and [Microsoft Entra ID](../entra/coverage.md) lists the rest.
