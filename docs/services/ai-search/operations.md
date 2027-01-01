# Operations

[Azure AI Search](README.md) / Operations

Each section lists the requests of one Azure AI Search interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of each interface.

## Management API

| Request | What it does |
|---|---|
| `POST /api/management/ai-search/service`<br>`azure-double ai-search service create` | Creates the search service, two admin keys, and a query key.<br>Returns `endpoint`, the keys, `tenant`, and `grants`. |
| `GET /api/management/ai-search/service`<br>`azure-double ai-search service show` | Returns the same fields again. |

The [management reference](../../management-reference.md#azure-double-ai-search-service-create) lists the fields. A second `create` gets `409 ServiceExists`, `show` before `create` gets `404`, and either gets `409 ListenerNotRunning` when the AI Search listener is off.

## Data plane

The listener serves the search service at its origin.

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Index | `POST /indexes`: `201` with the definition, or `409` when the name exists. | `GET /indexes`: every index, ordered by name; `$select=name` returns only the names.<br>`GET /indexes('{index}')`: `200`, or `404` with no body.<br>`DELETE /indexes('{index}')`: `204`, or `404`. |
| Document | `POST /indexes('{index}')/docs/search.index`: applies a batch of actions in order. | `GET /indexes('{index}')/docs('{key}')`: `200`, or `404` with no body.<br>`$select` limits the fields.<br>`GET /indexes('{index}')/docs/$count`: the number of documents. |
| Search | | `POST /indexes('{index}')/docs/search.post.search`: the documents that match. |

An index definition has a `name`, a `description`, and `fields`. Selecting any other property of an index answers `501`. A field's type is `Edm.String`, `Edm.Int32`, `Edm.Int64`, `Edm.Double`, `Edm.Boolean`, or `Edm.DateTimeOffset`, or a collection of one of them. An `Edm.DateTimeOffset` value is stored in UTC, to the whole millisecond.

### Document actions

The batch's answer has a result for each action, in order. It's `200` when every action succeeds, and `207` otherwise.

| Action | The document exists | It doesn't exist |
|---|---|---|
| `upload`, the default | Replaces it, `200` | Creates it, `201` |
| `merge` | Changes the fields it names, `200` | `404` with `Document not found.` |
| `mergeOrUpload` | Changes the fields it names, `200` | Creates it, `201` |
| `delete` | Removes it, `200` | `200` |

### Filters and pages

| Request field | What it does |
|---|---|
| `search` | Finds documents that hold one of its words.<br>`*`, or no text, matches every document. |
| `searchFields`, `searchMode` | Limits the fields to search.<br>`all` asks for every word, and `any` for one. |
| `filter` | Takes `eq`, `ne`, `gt`, `ge`, `lt`, `le`, `and`, `or`, `not`, parentheses, and `search.in`. |
| `orderby` | Orders by sortable fields, each with an optional `asc` or `desc`.<br>Documents that are still equal come in key order. |
| `select` | Returns only the fields it names. |
| `count` | Adds `@odata.count`, the number of matches on every page. |
| `skip`, `top` | Skips results, and limits how many come back. |

A page that has a next page carries `@odata.nextLink` and `@search.nextPageParameters`, which the released client follows. Every result has an `@search.score` of 1.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Request | `api-version` | | `2026-10-01` only |
| Index | Name | | 2 to 128 lowercase letters, digits, hyphens, and underscores |
| Field | Name | | 1 to 128 letters, digits, and underscores, starting with a letter |
| Field | `searchable` | `true` for strings | Strings only |
| Field | `sortable` | `true`, except for collections | Single values only |
| Field | `filterable`, `facetable`, `retrievable` | `true` | |
| Document | Key | | Up to 1,024 characters |
| Batch | Actions | | Up to 1,000 |
| Search | Page size | 50 results | Up to 1,000 |
| Search | `skip` | 0 | Up to 100,000 |
| Search | `orderby` clauses | | Up to 32 |

### Authentication

| Scheme | Accepted | Refused |
|---|---|---|
| API key | An admin key or the query key in the `api-key` header. | `403` for a key the service doesn't have, or a query key on another operation |
| Microsoft Entra token | A token from the local authority for the service's tenant.<br>Audience `https://search.azure.com` or the listener's origin. | `401` for a token that doesn't verify, and `403` without a role |
| Neither | | `401` |

- A request with both is checked by its key alone. No refusal has a body.
- A token fails when its signature, issuer, audience, or lifetime on the [service clock](../../management.md#service-time) doesn't check out, or when its user or service principal has been deleted from the tenant.
- A token from a tenant other than the service's, or any token when the service has no tenant, gets `401`.

### Data roles

A token's caller needs a role that the service's grants give to the caller itself or to a group that holds it, directly or through other groups. [Connect using roles](https://learn.microsoft.com/en-us/azure/search/search-security-rbac) describes each [built-in role](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles/ai-machine-learning):

| Role | Creates, reads, and deletes indexes | Reads documents | Changes documents |
|---|---|---|---|
| Search Service Contributor | Yes | No | No |
| Search Index Data Contributor | No | Yes | Yes |
| Search Index Data Reader | No | Yes | No |

A grant names a role or its ID, and takes several separated by commas.

### Refused requests

| Request | Answer |
|---|---|
| An index without exactly one key field, or with a field that breaks a rule | `400` |
| A document with a field that the index lacks, a value of the wrong type,<br>or a bad key | `400`, and no action of the batch applies |
| A batch of more than 1,000 actions | `413`, and no action of the batch applies |
| An action without the key field | `400 OperationNotAllowed` with the detail `MissingKeyField` |
| A filter, order, or field list that can't be read<br>A field without the attribute that the request needs | `400` with a message that starts `Invalid expression` |
| No `api-version`, or another version | `400` |
| Any other index or field property that's set<br>Any other search or query parameter that's set | `501` with an error that names it |
| `+`, `\|`, `"`, parentheses, `\`, a leading `-`, or a trailing `*` in `search`<br>A term that isn't one word, such as `wi-fi` | `501` |
| `any`, `all`, and the `geo` and other `search` functions in a filter<br>A function in `orderby` | `501` |
| `If-Match` and `If-None-Match`<br>`x-ms-query-source-authorization` and `x-ms-enable-elevated-read` | `501` |
| The specification's other operations | `501` |

## Microsoft Entra sign-in

The instance's [Microsoft Entra ID](../entra/README.md) authority serves these requests, outside the AI Search listener.

| Operation | Request | What the client does with it |
|---|---|---|
| [`Token`](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow) | `POST /{tenant}/oauth2/v2.0/token` | Gets a token for the service |
| [`OpenIdConfiguration`](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) | `GET /{tenant}/v2.0/.well-known/openid-configuration` | Finds the authority's endpoints |
| [`InstanceDiscovery`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs) | `GET /common/discovery/instance` | Validates the authority |
