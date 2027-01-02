# Operations

[Azure Storage](README.md) / Operations

What each request does and what it answers. Azure Resource Manager manages storage accounts at `api-version=2026-09-01`, and the Queue, Blob, and Table listeners serve the data planes with Shared Key signatures. The Blob listener also accepts a [service shared access signature](#shared-access-signatures). [Coverage](coverage.md) lists every operation of the pinned specifications.

- [Resource Manager](#resource-manager)
- [Data plane requests](#data-plane-requests)
- [Queue Storage](#queue-storage)
- [Blob Storage](#blob-storage)
- [Table Storage](#table-storage)

## Resource Manager

The routes follow the pinned [Storage Accounts REST specification](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/storage/resource-manager/Microsoft.Storage/Storage/stable/2026-09-01/openapi.json). Nothing exists at startup, and accounts last until the process exits.

| Operation | Method and path |
|---|---|
| [Check Name Availability](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/check-name-availability?view=rest-storagerp-2026-09-01) | `POST /subscriptions/{subscriptionId}/providers/Microsoft.Storage/checkNameAvailability` |
| [Create](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/create?view=rest-storagerp-2026-09-01) | `PUT /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}` |
| [Get Properties](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/get-properties?view=rest-storagerp-2026-09-01) | `GET /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}` |
| [Update](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/update?view=rest-storagerp-2026-09-01) | `PATCH /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}` |
| [Delete](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/delete?view=rest-storagerp-2026-09-01) | `DELETE /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}` |
| [List Keys](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/list-keys?view=rest-storagerp-2026-09-01) | `POST /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}/listKeys` |
| [List](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/list?view=rest-storagerp-2026-09-01) | `GET /subscriptions/{subscriptionId}/providers/Microsoft.Storage/storageAccounts` |
| [List By Resource Group](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/list-by-resource-group?view=rest-storagerp-2026-09-01) | `GET /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts` |

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Account | `PUT` creates it. A repeat `PUT` updates SKU and tags.<br>A repeat keeps keys, queues, containers, blobs, and tables.<br>`PATCH` changes [tags and SKU](#account-settings) only, and answers `200`. | A read gives the last stored document, without keys.<br>Delete answers `200`, or `204` when the account is already absent. |
| Keys | Each account gets `key1` and `key2`, 64 random bytes each.<br>A recreated account gets new keys. | `listKeys` returns both with permission `FULL`. |
| Name | | Check Name Availability answers whether a name is free.<br>A delete frees it at once. |
| List | | By subscription or by resource group, as `{"value":[...]}`.<br>Each item is the document a read returns. Group names ignore case.<br>The order isn't fixed. |

A `PATCH` keeps omitted fields, and an empty object returns the account unchanged. Deleting an account frees its hold on the resource group, so delete it before you [delete the group](../arm/operations.md#delete-resource-groups).

### Account settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Account | Name | | 3 to 24 lowercase letters and digits |
| Account | `kind` | | `StorageV2` |
| Account | `sku.name` | | `Standard_LRS`, `Standard_GRS`, `Standard_RAGRS`<br>`Standard_ZRS`, `Standard_GZRS`, or `Standard_RAGZRS`<br>`PATCH` switches only between `Standard_LRS` and `Standard_GRS` |
| Account | `location` | | Any non-empty string |
| Account | `tags` | None | An object of string values<br>`PATCH`: at most 15 tags, 128-character keys, 256-character values<br>An empty map clears them |
| Account | `properties.encryption` | Platform-managed | Only the value the Azure CLI sends<br>`PATCH` accepts it unchanged and refuses a change |

### Read-only fields

| Field | Value |
|---|---|
| `provisioningState` | `Succeeded` |
| `primaryLocation` | The account's `location` |
| `sku.tier` | `Standard` |
| `properties.encryption.keySource` | `Microsoft.Storage` |
| `primaryEndpoints` | `queue` and `table`: the account path on each running listener<br>Such as `https://localhost:7410/contosoorchard/`<br>A listener that doesn't run has no entry |

### Refused requests

| Request | Answer |
|---|---|
| Another property, kind, or SKU<br>An SKU change other than LRS and GRS | `501` naming it, and nothing changes |
| A query parameter other than `api-version`<br>Such as `$expand=geoReplicationStats` or `$expand=blobRestoreStatus` | `501` naming it |
| Tags outside the limits on `PATCH` | `501`, and nothing changes |
| A body that isn't a JSON object, or `properties` that aren't one<br>A missing or non-string `location`, `kind`, or `sku.name`<br>An empty `location`, or a non-string tag | `400 InvalidRequestContent` |
| A malformed or repeated query parameter on `PATCH` | `400 InvalidRequestContent` |
| A name check without `name` and `type`, or for another resource type | `400 InvalidRequestContent` |
| A missing account on read or `PATCH` | `404 ResourceNotFound`<br>`PATCH` never creates one |
| A list without an `Authorization` header | `401 AuthenticationFailed` |

## Data plane requests

These rules apply to the Queue and Blob listeners. The Table listener uses Shared Key Lite and answers a wrong key the same way.

| Request | Answer |
|---|---|
| Signed with another key, or for an account that wasn't created | `403 AuthenticationFailed`<br>Quotes the string the listener signed, with secrets redacted |
| No valid `x-ms-date`, or signed for another account than the path's | `403 AuthenticationFailed`, with no string to compare |
| No `Authorization` header and no shared access signature | `401 NoAuthenticationInformation` |
| A `POST`, or a bad `timeout` | `501` |
| A shared access signature (SAS) on the Queue listener | `501`; the Blob listener accepts [service signatures](#shared-access-signatures) |
| An `x-ms-version` the listener doesn't serve | `501`, naming the supported versions |
| An operation the listener doesn't serve | `501`, naming the method and the path without its query |
| A body over 16 MiB, or over 256 MiB for a request to a blob | `413`, from the server before the service sees it |

- A `timeout` that is a positive integer changes nothing, because Azure Double answers at once. Another value gets `501`.
- `x-ms-date` is checked for form only, because tests move [service time](../../management.md#service-time).
- A `401` carries a `WWW-Authenticate` header when the account's creator signed in to a tenant, as [Differences from Azure](differences.md#missing-authorization-header) describes.
- Each answer of the service carries its own `x-ms-request-id`, the `x-ms-client-request-id` sent, of at most 1,024 visible ASCII characters, and the `x-ms-version` that ran it. A `413` has neither ID.
- To see redacted secrets, follow [Show secrets in signature errors](../../start-azure-double.md#show-secrets-in-signature-errors).

## Queue Storage

The listener serves `2026-10-06`, which `Azure.Storage.Queues` 12.28.2 sends, and `2026-04-06`, which `@azure/storage-queue` 12.32.0 sends. The [pinned Queue Storage REST specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json), version `2026-04-06`, describes the operation shapes.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Queue | Create with metadata. A repeat with the same metadata answers `204`.<br>A repeat with other metadata answers `409 QueueAlreadyExists`. | List by prefix, and delete.<br>Another request for a missing queue: `404 QueueNotFound`. |
| Message | Send with a time to live and a visibility timeout.<br>Update changes text, visibility, and pop receipt. | Receive hides it and changes its dequeue count and pop receipt.<br>Peek changes nothing. Delete and update need the latest pop receipt. |

Message visibility and expiration follow [service time](../../management.md#service-time).

### Queue settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Message | Text | | At most 64 KiB of UTF-8 in a `QueueMessage`; 65,536 bytes is accepted |
| Message | `messagettl` | 7 days | 1 second to the end of 9999, or `-1` for never |
| Message | `visibilitytimeout` on send | 0 | 0 to 7 days, less than `messagettl` |
| Message | `visibilitytimeout` on receive | 30 seconds | 1 second to 7 days |
| Message | `visibilitytimeout` on update | Required | 0 to 7 days |
| Receive or peek | `numofmessages` | 1 | 1 to 32 |
| Queue | Name | | 3 to 63 characters<br>The [queue naming rules](https://learn.microsoft.com/en-us/rest/api/storageservices/naming-queues-and-metadata) |
| Queue | Metadata names | | Identifiers |

### Read-only fields

| Field | Value |
|---|---|
| Expiration of a `messagettl=-1` message | The last second of 9999; the message stays when service time reaches it |
| Pop receipt | Base64 text, new on each receive and update |

### Refused requests

| Request | Answer |
|---|---|
| A value outside its range | `400 OutOfRangeQueryParameterValue`<br>Names the parameter, its value, and the smallest and largest allowed |
| A value that isn't an integer<br>A send `visibilitytimeout` not less than `messagettl`<br>A `popreceipt` that isn't Base64 | `400 InvalidQueryParameterValue`, naming the parameter |
| Message text over 64 KiB | `400 MessageTooLarge`, and nothing changes |
| No body, or no plain-text `QueueMessage`<br>No `popreceipt`, or `numofmessages` twice or without `=`<br>A metadata name that isn't an identifier<br>A time to live or visibility that ends after 9999 | `400 InvalidInput`, and nothing changes |
| An update without `visibilitytimeout` | `400 MissingRequiredQueryParameter` |
| A queue name shorter than 3 or longer than 63 characters | `400 OutOfRangeInput` |
| A queue name with characters that aren't allowed | `400 InvalidResourceName` |
| A Base64 `popreceipt` that isn't the latest for the message | `404 MessageNotFound` |

## Blob Storage

The listener serves containers and block blobs at `2026-10-06`, which `Azure.Storage.Blobs` 12.30.2 sends, and `2026-02-06`, which `@azure/storage-blob` 12.31.0 sends. A request with another `x-ms-version` gets `501`. The [pinned Blob Storage REST specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json), version `2026-04-06`, describes the operation shapes. Errors follow the [Blob Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-error-codes).

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Container | Create. Existing: `409 ContainerAlreadyExists`. | List and delete. Delete removes its blobs.<br>Missing: `404 ContainerNotFound`. |
| Block blob | Upload in one request, or [in blocks](#blobs-from-blocks), with content type and `x-ms-meta-*` metadata.<br>An upload replaces a blob and changes its ETag. | Download, read properties, list in name order, and delete.<br>Missing: `404 BlobNotFound`. |

### Blobs from blocks

A released client uploads a large blob in blocks. [Put Block](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block) stages each block under an ID, and [Put Block List](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list) names the blocks that make the blob, in order. Azure Double answers as [Azure answered](../../../tests/acceptance/storage/javascript/azure-exchanges.json) `@azure/storage-blob` 12.34.0:

- A staged block isn't part of the blob. Until the first commit, a download gets `404 BlobNotFound` and a list leaves the blob out.
- A commit replaces the blob's content, content type, and metadata, and drops every staged block. It sets the content type from `x-ms-blob-content-type`. The blob has no `Content-MD5`.
- A list can name staged blocks and blocks of the blob's last commit, and can name one more than once. A staged block replaces a committed one with the same ID. An empty list makes an empty blob.
- An ID is Base64 text for at most 64 bytes. All staged blocks of a blob have IDs of one length.
- A single upload to the blob or its deletion also drops the staged blocks.

| Request | Answer |
|---|---|
| A block whose ID has another length than the staged ones | `400 InvalidBlobOrBlock` |
| A list that names an unknown block | `400 InvalidBlockList`, and the staged blocks stay |
| The same, when no block is staged and the blob came from a single upload | `400 InvalidBlobOrBlock` |
| Get Block List, a block from a URL, or a checksum sent with a block or a list<br>A list with anything but `Latest` elements, or with more than 50,000 blocks | `501` |
| A block larger than 256 MiB | `413`, the [body limit](../../providers.md#body-limit) |

### Shared access signatures

A [service shared access signature](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas) is an address that lets a client use one blob or one container without the account key. Make it with a released client and either key of the account, such as with `generateBlobSASQueryParameters` of `@azure/storage-blob`.

Azure Double checks the signature, its times against [service time](../../management.md#service-time), and its permissions. An accepted request gets the same answer as with Shared Key, except for the headers that the signature overrides.

| Operation | Permission |
|---|---|
| Download a blob or read its properties | `r` |
| Upload a new blob | `c` or `w` |
| Stage or commit blocks for a new blob | `c` or `w`<br>Only `w` at `sv=2026-02-06`, because Azure [added `c` in `2026-04-06`](https://learn.microsoft.com/en-us/rest/api/storageservices/version-2026-04-06) |
| Replace a blob, or stage or commit blocks for one that exists | `w` |
| Delete a blob | `d` |
| List a container's blobs | `l`, in a signature for the container |
| Create or delete a container, or list containers | No service signature allows it |

| Field | Accepted |
|---|---|
| `sv` | `2026-02-06` or `2026-10-06` |
| `sr` | `b` for a blob, or `c` for a container |
| `sp` | Letters of `racwdxltmeop`, each once and [in that order](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-permissions)<br>`l` only for a container, and `t` only for a blob |
| `st`, `se` | The form `2026-01-02T03:04:05Z`, in 1970 or later; `st` is optional |
| `rscc`, `rscd`, `rsce`, `rscl`, `rsct` | Optional. Each [overrides a response header](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-query-parameters-to-override-response-headers-blob-storage-and-azure-files-only) |
| `sig` | The signature |

The header overrides change a successful blob download or properties read, and any other operation ignores them. In their values, a `+` is a space, as the .NET and Go clients write it, and `%2B` is a plus sign.

A request without an `x-ms-version` header [uses the version in `sv`](https://learn.microsoft.com/en-us/rest/api/storageservices/versioning-for-the-azure-storage-services), so a plain HTTP client can use the address.

| Request | Answer |
|---|---|
| A signature that is expired, early, or wrong | `403 AuthenticationFailed`, with the reason in `AuthenticationErrorDetail` |
| A signature without the needed permission | `403 AuthorizationPermissionMismatch` |
| An upload over a blob with only permission `c` | `403 UnauthorizedBlobOverwrite` |
| Creating or deleting the container with a signature for it | `403 AuthorizationFailure` |
| Listing containers, which needs an account signature | `501` |
| An account or user delegation signature<br>A stored access policy, IP range, protocol, or encryption scope<br>A header override with an unsupported value | `501` |

A header override is unsupported when its value is empty, starts or ends with a space, or has characters other than visible ASCII and spaces.

The refusals are as [Azure's recorded answers](../../../tests/acceptance/storage/javascript/azure-exchanges.json) to `@azure/storage-blob` 12.34.0 and 12.31.0. Azure checks the times before the signature, so an expired signature that a wrong key made is refused as expired.

### Blob settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Blob | Content type | `application/octet-stream` | Any |
| Blob | Name | | At most 4 `/`-separated segments, no control characters |
| Blob | Size | | At most 256 MiB in one request or block |
| List | `maxresults` | 5,000 | 1 or more; a page holds at most 5,000 |
| List | `prefix`, `marker` | None | No control characters; a `marker` also without U+FFFE or U+FFFF |
| Upload | `If-None-Match` | None | `*` only |

By default, `@azure/storage-blob` sends up to 256 MiB in one request.

A list returns a name or `prefix` with U+FFFE or U+FFFF [percent-encoded](https://learn.microsoft.com/en-us/rest/api/storageservices/list-blobs#response-body-xml) and marked `Encoded="true"`, and the client decodes it.

### Read-only fields

| Field | Value |
|---|---|
| `Content-MD5` | The MD5 of the content, on upload, download, properties, and list<br>None for a blob made from blocks |
| `x-ms-content-crc64` | The CRC64 of the content, on upload |
| Access tier | `Hot` |
| Lease | None, for a blob and a container |
| `x-ms-delete-type-permanent` | `true` |
| Server encryption | `false`, as [Differences from Azure](differences.md#blob-encryption) explains |

### Refused requests

| Request | Answer |
|---|---|
| An upload with `If-None-Match: *` over an existing blob | `409 BlobAlreadyExists` |
| An invalid [container name](https://learn.microsoft.com/en-us/rest/api/storageservices/naming-and-referencing-containers--blobs--and-metadata#container-names) | `400 InvalidResourceName` |
| A `maxresults` of 0 or less | `400 OutOfRangeQueryParameterValue` |
| A `maxresults` that isn't an integer | `400 InvalidQueryParameterValue` |
| An upload that ends after its container is deleted | `404 ContainerNotFound`, and no blob is kept |
| Page and append blobs, ranges, copies, leases, tiers, tags<br>Encryption scopes, container metadata, or public access | `501`, and nothing changes |
| Conditions other than `If-None-Match: *`, or a client `Content-MD5`<br>Content properties other than content type | `501`, and nothing changes |
| A name or `prefix` with a control character, or a name over 4 segments | `501` |

A client call that sends a range to download a whole blob gets `501`, so download with `DownloadContent`.

## Table Storage

The listener serves `x-ms-version: 2019-02-02`, the default of `@azure/data-tables` 13.3.2, and signs with [Shared Key Lite](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key#shared-key-lite-and-table-service-format-for-2009-09-19-and-later). No REST specification of Table Storage is pinned. Prepend `/{account}` to each path.

| Operation | Method and path | What the client does with it |
|---|---|---|
| [Create Table](https://learn.microsoft.com/en-us/rest/api/storageservices/create-table) | `POST /Tables` | Creates a table |
| [Query Tables](https://learn.microsoft.com/en-us/rest/api/storageservices/query-tables) | `GET /Tables` | Lists tables |
| [Delete Table](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-table) | `DELETE /Tables('{table}')` | Deletes a table |
| [Insert Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/insert-entity) | `POST /{table}` with `Prefer: return-no-content` | Inserts an entity |
| [Get Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/query-entities) | `GET /{table}(PartitionKey='{pk}',RowKey='{rk}')` | Reads one entity by its keys |
| [Delete Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1) | `DELETE /{table}(PartitionKey='{pk}',RowKey='{rk}')` | Deletes an entity by ETag or with `If-Match: *` |

Tables and entities are isolated by account. A table keeps the spelling it was created with, and lookup ignores case, as the [table naming rules](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#table-names) require. An entity has an opaque ETag. The client doubles apostrophes in keys, as the [released client's OData helper](https://github.com/Azure/azure-sdk-for-js/blob/659538c762dbfe16b228bb5f5170927e4445ee6a/sdk/tables/data-tables/src/odata.ts) shows, and sends `If-Match: *` when no ETag is given.

### Table settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Table | Name | | 3 to 63 ASCII letters and digits, starting with a letter<br>Not `Tables` in any case |
| Table list | Size | | At most 1,000 tables |
| Entity | `PartitionKey`, `RowKey` | | At most 1,024 characters<br>No `/`, `\`, `#`, `?`, U+0000 to U+001F, or U+007F to U+009F |
| Entity | Property types | | `Edm.String` and `Edm.Boolean`, with or without a matching annotation |
| Entity | String property | | At most 32,768 UTF-16 code units (64 KiB) |
| Entity | Custom properties | | At most 252, besides `PartitionKey`, `RowKey`, and `Timestamp` |

The limits come from the [Table service data model](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#property-limitations). A character outside the Basic Multilingual Plane takes two code units.

### Refused requests

| Request | Answer |
|---|---|
| An invalid key | `400 InvalidInput` |
| A string over the limit | `400 PropertyValueTooLarge` |
| Too many properties | `400 TooManyProperties` |
| A delete without `If-Match` | `400 MissingRequiredHeader`, and the entity and ETag stay |
| A key from another account | `403 AuthenticationFailed` |
| A missing entity | `404 EntityNotFound` |
| A duplicate insert | `409 EntityAlreadyExists`, and the original stays |
| A delete with a nonmatching ETag | `412 UpdateConditionNotSatisfied`, and the entity stays |
| Another property type, a mismatched annotation, or one without its property | `501`, and nothing is stored |
| A list over 1,000 tables, or a request the table above doesn't list | `501`, and the collection doesn't change |

The codes are the [Table Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-error-codes). A refused request stores and changes nothing.
