# AI Search data plane

How the AI Search service handles requests, and its answers that no run has compared with Azure. Users read [Azure AI Search](../../docs/services/ai-search/README.md); this page is for changing the code.

## How the service reads requests

- An instance has one search service, which the management API creates with two admin keys and a query key. The keys come from the operating system's random source. Until it exists, no credential is valid: a key gets `403`, and any other request gets `401`.
- `auth.rs` checks the credential before the operation runs. A request with an `api-key` header is checked by that key alone. A bearer token goes through the check that Resource Manager, Microsoft Graph, and App Configuration share, and then needs a role from the service's grants.
- The token's audience is `https://search.azure.com`, which `Azure.Search.Documents` 12.1.0 asks for on any host unless `SearchClientOptions.Audience` is set.
- Each operation takes only the parameters and properties it models. It refuses any other one that's set with `501` and its name, so that a test never passes because the service ignored something. A property that's `null` or an empty array counts as not set.
- An index and its documents are one entry of the store, so a batch applies in one write. A batch that loses a race with another write is read again against the new index.
- A search reads every document of the index: it matches the words, applies the filter, orders, counts, and then cuts the page.
- A word is a [Unicode word](https://www.unicode.org/reports/tr29/#Word_Boundaries) in lower case, for the document's text and for the search.
- `@search.nextPageParameters` repeats the request with the next `skip` and the results still to come. The client sends it to `@odata.nextLink`.

## Answers not checked against Azure

No scenario has run against an Azure search service. These answers follow Microsoft's documentation where it says something, and are otherwise Azure Double's own choice. [#1342](https://github.com/Azure/double/issues/1342) tracks checking them, and each is a candidate for a case in [pack.json](../../tests/acceptance/ai-search/pack.json).

- **Refused credentials.** Microsoft's pages disagree about `401` and `403`. The service answers `403` to an unknown key, to a query key on an operation it can't call, and to a valid token without a role. It answers `401` to a missing credential and to a token that doesn't verify.
- **Empty `401` and `403` answers.** The service sends no body and no `WWW-Authenticate` header.
- **A key and a token.** When a request has both, the key counts.
- **Token audience.** The service also accepts the listener's own origin as the audience.
- **Bad documents.** A field that the index lacks, a value of the wrong type, or a bad key fails the whole batch with `400`, and no action applies.
- **Fields without the needed attribute.** A filter on a field that isn't filterable gets `400` with a message that starts `Invalid expression`. An order by a field that isn't sortable does too.
- **Error codes.** The `400` for a bad index definition or search request has an empty code.
- **Duplicate index.** Creating an index whose name exists gets `409`.
- **Deleting a missing document.** The action's result is `200`.
- **Oversized batch.** A batch of more than 1,000 actions gets `413` with an empty code and Azure Double's own message, and no action applies. Microsoft's documentation gives the status but not the body. The service doesn't check a batch's size in bytes.
- **Instants below a millisecond.** The service drops the digits of an `Edm.DateTimeOffset` below the millisecond. The [data types page](https://learn.microsoft.com/en-us/rest/api/searchservice/supported-data-types) says the value is rounded up, but its example, `.7552052` returned as `.7550000`, rules out only rounding up: dropping the digits and rounding to the nearest millisecond both give it. Dropping them is Azure Double's own choice, which [#1342](https://github.com/Azure/double/issues/1342) tracks checking against Azure.
- **Equal documents.** Documents that `orderby` leaves equal come in the order of their keys.
- **Unsupported `api-version`.** The service answers `400`.
