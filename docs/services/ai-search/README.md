# Azure AI Search

Test applications that index and search documents with [Azure AI Search](https://learn.microsoft.com/en-us/azure/search/search-what-is-azure-search) locally. Create the search service through the management API, then use the released client to create indexes, write and read documents, and search them, signed in with an API key or a [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) token.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start the listener, create the search service, and connect the released client. |
| [Seed test data](seed.md) | Create an index, upload documents, and search them. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Indexes | An index reads back with the fields it was created with.<br>A list returns every index, or only the names.<br>A deleted or missing index gets `404`. | [`test_create_and_read_index.cs`](../../../tests/acceptance/ai-search/Program.cs#L275)<br>[`test_list_and_delete_index.cs`](../../../tests/acceptance/ai-search/Program.cs#L294)<br>[`test_error_index_not_found.cs`](../../../tests/acceptance/ai-search/Program.cs#L475) | [⚠️](differences.md#index-definitions) |
| Document batches | A batch uploads, merges, and deletes documents.<br>Each action has its own result.<br>A batch of more than 1,000 actions gets `413`, and none of them applies. | [`test_document_batch.cs`](../../../tests/acceptance/ai-search/Program.cs#L308)<br>[`test_document_batch_limit.cs`](../../../tests/acceptance/ai-search/Program.cs#L320) | [⚠️](differences.md#document-errors) |
| Document reads | A document reads back with its typed values.<br>A date keeps whole milliseconds, in UTC.<br>The count is the number of documents.<br>A missing document gets `404`. | [`test_get_document_and_count.cs`](../../../tests/acceptance/ai-search/Program.cs#L358)<br>[`test_error_document_not_found.cs`](../../../tests/acceptance/ai-search/Program.cs#L469)<br>[`test_date_milliseconds.cs`](../../../tests/acceptance/ai-search/Program.cs#L333) | |
| Search by word | A word finds the documents whose searchable text holds it, in any case. | [`test_search_simple_term.cs`](../../../tests/acceptance/ai-search/Program.cs#L407) | [⚠️](differences.md#text-matching) |
| Filters | A filter compares fields, combines comparisons, and tests a list of values. | [`test_search_filter.cs`](../../../tests/acceptance/ai-search/Program.cs#L391) | [⚠️](differences.md#filters) |
| Order, pages, and counts | Results come in the order the request asks for, with only the selected fields.<br>The client follows pages of 50 results.<br>The total count covers every match. | [`test_search_all_paged_ordered.cs`](../../../tests/acceptance/ai-search/Program.cs#L374)<br>[`test_search_total_count.cs`](../../../tests/acceptance/ai-search/Program.cs#L413)<br>[`test_search_follows_pages.cs`](../../../tests/acceptance/ai-search/Program.cs#L426) | [⚠️](differences.md#scores) |
| API keys | An admin key does everything.<br>A query key reads and searches documents, and gets `403` for a write. | [`test_query_key_reads_and_searches.cs`](../../../tests/acceptance/ai-search/Program.cs#L440)<br>[`test_query_key_create_index_refused.cs`](../../../tests/acceptance/ai-search/Program.cs#L451)<br>[`test_query_key_upload_refused.cs`](../../../tests/acceptance/ai-search/Program.cs#L460) | [⚠️](differences.md#refused-credentials) |
| Microsoft Entra sign-in and roles | A token does what its caller's roles allow.<br>Search Index Data Reader only reads documents.<br>A caller without a role gets `403`. | [`test_entra_token_all_operations.cs`](../../../tests/acceptance/ai-search/Program.cs#L481)<br>[`test_entra_reader_only_reads.cs`](../../../tests/acceptance/ai-search/Program.cs#L500)<br>[`test_entra_no_role_refused.cs`](../../../tests/acceptance/ai-search/Program.cs#L514) | [⚠️](differences.md#role-assignments) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
