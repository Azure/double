# azure-double-storage

Notes for contributors to the Azure Storage provider. The [Azure Storage](../../docs/services/storage/README.md) pages describe what a test sees; this page holds the evidence behind them and the checks that aren't in a suite.

## Accounts

An account's keys and its Blob, Queue, and Table data belong to one account incarnation. A repeated Resource Manager create keeps the incarnation, so it keeps keys and data. A delete ends the incarnation, and a new account with the same name starts a new one with new keys and no data, so old clients can't sign in.

A metadata update (`PATCH`) uses the versioned account store and resource group admission, and changes the document while keeping the incarnation. It doesn't restore a deleted account or move old data to its replacement. The SKU and encryption fields are metadata, so the CLI can read the account before it updates it.

The Table listener serves HTTP by default, and an HTTPS `--table-origin` serves certificate-validated clients. [`an_account_omits_the_table_endpoint_when_the_listener_is_disabled`](../azure-double/tests/storage/queue.rs) checks that Resource Manager leaves out `primaryEndpoints.table` when the listener is off, against the [Create contract](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/create?view=rest-storagerp-2026-09-01#endpoints).

### Lifecycle

The [CLI and Python driver](../../tests/acceptance/storage/lifecycle/run.py) uses a private Azure CLI profile, explicit cloud endpoints with `--skip-endpoint-discovery`, and the installation root for HTTPS. The [.NET driver](../../tests/acceptance/storage/blob/Program.cs) also checks the lifecycle with the default Storage API version and `ArmClientOptions.Environment` set to the local HTTPS Resource Manager endpoint.

`cargo xtask acceptance-suite storage/lifecycle` runs the nine supported regressions, and passing them doesn't complete the factory gate. The [locked suite](../../tests/acceptance/storage/lifecycle/locked.toml) keeps all ten required cases and stays incomplete while principal-specific denial is unsupported. The [guide](../../tests/acceptance/storage/lifecycle/README.md) describes both suites and the hermetic boundary.

| Lifecycle behavior | Published source | Local client pin | Azure validation |
| --- | --- | --- | --- |
| Check a name before create, while in use, and after deletion | [Check Name Availability](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/check-name-availability?view=rest-storagerp-2026-09-01#responses) | Azure CLI 2.94.1; `azure-mgmt-storage` 25.3.0 | Open |
| Create and update by repeat `PUT` | [Create](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/create?view=rest-storagerp-2026-09-01) | Azure CLI 2.94.1; `azure-mgmt-storage` 25.3.0 | Open |
| Read the stored account; distinguish absence | [Get Properties](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/get-properties?view=rest-storagerp-2026-09-01#responses), [ResourceNotFound](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-not-found#symptoms) | CLI, Python SDK, and .NET management SDK | Open |
| Return keys only through `listKeys`; generate new keys on recreation | [List Keys](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/list-keys?view=rest-storagerp-2026-09-01#responses), [Manage account access keys](https://learn.microsoft.com/en-us/azure/storage/common/storage-account-keys-manage) | Azure CLI and `azure-cli-core` 2.94.1; `azure-mgmt-storage` 25.3.0 | Open |
| Delete an existing account and repeat the delete before removing its group | [Delete](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/delete?view=rest-storagerp-2026-09-01#responses) | Azure CLI 2.94.1; `Azure.ResourceManager.Storage` 1.9.0 | Open |
| Remove only the deleted account's data and reject its old keys | [Recover a deleted storage account](https://learn.microsoft.com/en-us/azure/storage/common/storage-account-recover), [Authorize with Shared Key](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) | `Azure.Storage.Blobs` 12.30.2; `Azure.Storage.Queues` 12.28.2 | Open |
| `denied-storage-read-and-delete` | [Microsoft.Storage permissions](https://learn.microsoft.com/en-us/azure/role-based-access-control/permissions/storage#microsoftstorage) | Unsupported: the gate lacks per-principal controls. | Open |
| Deleted Blob endpoint before account recreation | [Recover a deleted storage account](https://learn.microsoft.com/en-us/azure/storage/common/storage-account-recover) | No local parity claim for DNS or a specific response. | Open |
| Determine when Azure makes a deleted account name available again | [Delete](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/delete?view=rest-storagerp-2026-09-01#responses) | No local parity claim for the Azure name-release interval. | Open |

### Listing

`cargo xtask acceptance-suite storage/listing` runs nine locked cases from the pinned official Azure CLI image. The suite controls its fictional tenants and subscriptions, checks membership without ordering assumptions, and keeps TLS verification on. The repeat-`PUT` case uses the Shared Key policy in that image to check Blob and Queue contents. The [suite guide](../../tests/acceptance/storage/listing/README.md) explains the closed-connection control.

| Case | What the test checks |
| --- | --- |
| `cli-scoped-storage-account-documents` | Group names ignore case; both lists match account GET without keys. |
| `cli-empty-storage-account-collections` | An empty group and a subscription after deletion return an empty array. |
| `cli-list-after-storage-account-delete-and-recreate` | Recreation lists the new document once; other accounts stay unchanged. |
| `sdk-list-after-repeat-storage-account-put` | Repeat PUT updates the list and preserves keys, a blob, and a queue message. |
| `cli-rest-storage-account-list-wire` | Explicit REST URLs return the expected account documents without keys. |
| `cli-core-raw-storage-account-list-wire` | Raw CLI core requests check an existing account and an empty group. |
| `cli-core-managed-storage-account-list-lifecycle` | The managed CLI core client lists before and after account deletion. |
| `azure-core-pipeline-storage-account-list-lifecycle` | The Azure Core pipeline checks creation, listing, and deletion. |
| `cli-unauthenticated-storage-listing-gate` | Both list routes return `401 AuthenticationFailed` without `Authorization`. |

Azure validation is open. The missing-header case shows the Resource Manager gate, not account-level role enforcement or an insufficient-claims challenge. The tested collections fit on one page, so no fixture checks pagination.

### Updates

`cargo xtask acceptance-suite storage/update` runs 13 locked cases from the pinned Azure CLI 2.94.1 image, without changing its clients. Its Shared Key signer comes from the image's `azure-storage-blob` 12.29.0b1. The [driver](../../tests/acceptance/storage/update/run.py) and [pack](../../tests/acceptance/storage/update/pack.json) hold the exact requests and assertions.

| Locked case | Behavior checked |
| --- | --- |
| `cli-native-account-fixture` | Create and inspect the CLI account fixture. |
| `cli-replace-and-clear-tags` | Replace and clear tags through the released CLI, then read the account. |
| `sdk-switch-standard-sku` | Switch standard SKUs through the released SDK and preserve other fields. |
| `az-rest-tags-and-lists` | Replace tags with `az rest` and read both account lists. |
| `cli-core-raw-empty-and-tags` | Preserve an empty PATCH and replace tags through CLI core. |
| `cli-core-native-management` | Exercise the CLI core management client. |
| `sdk-repeat-and-isolate-metadata` | Repeat updates, preserve keys and data, and leave another account unchanged. |
| `pipeline-patch-and-read` | Update and read metadata through the SDK pipeline. |
| `pipeline-absent-account` | Refuse an update of a missing account. |
| `pipeline-no-authorization-header` | Refuse a request without the authorization header. |
| `pipeline-valid-tag-limits` | Accept 15 string tags, a 128-character key, and a 256-character value. |
| `shared-key-blob-survives-metadata-update` | Preserve Blob contents across updates and leave another account unchanged. |
| `shared-key-queue-survives-metadata-update` | Preserve Queue contents across updates and leave another account unchanged. |

A fourteenth case, `pipeline-invalid-tag-limits`, is excluded: Azure's expected `400` and unchanged state aren't qualified against Azure. Rust tests cover the local `501`, which claims no Azure error parity. These checks don't show per-principal roles, restricted SKU transitions, or replication.

## Queue answers

Each answer in a Queue scenario has the headers and body of [Azure's recorded answer](../../tests/acceptance/storage/azure-exchanges.json), and the [acceptance suite](../../tests/acceptance/storage/README.md) compares them:

- The `Server` header is `Windows-Azure-Queue/1.0 Microsoft-HTTPAPI/2.0`, and a successful `GET` answer has `Cache-Control: no-cache`.
- A body starts with a byte order mark and an XML declaration.
- A list of queues or messages is sent in chunks, and its `ServiceEndpoint` is the address the client used.
- A list without items, or a message without text, is one empty element, such as `<QueueMessagesList />` or `<MessageText />`.
- An error's message ends with the request's ID and the service's time.
- An invalid queue name gets Azure's message, "The specifed resource name contains invalid characters.", with Azure's spelling.

A refused signature's `AuthenticationErrorDetail` quotes the signature and the string the listener signed. When the signature names an account that doesn't exist, it says "Cannot find the claimed account". A `401 NoAuthenticationInformation` for an account whose creator signed in to a tenant carries `WWW-Authenticate: Bearer authorization_uri=<authority>/<tenant>/oauth2/authorize resource_id=https://storage.azure.com`, with Azure Double's own sign-in address and that tenant, as Azure answered `@azure/storage-blob` 12.34.0 and `@azure/storage-queue` 12.32.0.

Request IDs follow the [Create Queue response headers](https://learn.microsoft.com/en-us/rest/api/storageservices/create-queue4#response), and the `x-ms-version` answer follows the [Put Message response headers](https://learn.microsoft.com/en-us/rest/api/storageservices/put-message#response). A `messagettl=-1` message reports the last second of 9999, as Azure did for `@azure/storage-queue` 12.32.0 at `2026-04-06`.

The [Queue Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/queue-service-error-codes) list `400 PopReceiptMismatch`. A run against Azure with `@azure/storage-queue` 12.32.0 got `404 MessageNotFound` for an older pop receipt, as [Delete Message](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-message2) says, and Azure Double answers the same. [Azurite answers `PopReceiptMismatch`](https://github.com/Azure/Azurite/issues/2955).

## Coverage details

A row that names a queue request covers Queue Storage, and the other rows cover Blob Storage.

| Behavior | Answer | Test |
| --- | --- | --- |
| `container-create-invalid-name` | `400 InvalidResourceName`, from the [Blob Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-error-codes) | [`container_lifecycle_and_errors`](../../crates/azure-double/tests/storage/blob.rs) |
| `wrong-key-refused` | `403 AuthenticationFailed` | [`a_request_signed_with_another_key_is_refused`](../../crates/azure-double/tests/storage/blob.rs) |
| A request without an `Authorization` header | `401 NoAuthenticationInformation` ([more](../../docs/services/storage/operations.md#data-plane-requests)) | [`a_request_without_an_authorization_header_is_refused`](../../crates/azure-double/tests/storage/blob.rs) |
| A queue request without an `Authorization` header | `401 NoAuthenticationInformation` ([more](../../docs/services/storage/operations.md#data-plane-requests)) | [`a_queue_request_without_an_authorization_header_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| Page blob upload | `501 NotImplemented` | [`a_page_blob_upload_is_not_emulated`](../../crates/azure-double/tests/storage/blob.rs) |
| A header Azure Double doesn't emulate, such as a range or a lease ID | `501 NotImplemented`, and nothing changes | [`headers_azure_double_does_not_emulate_are_refused_and_change_nothing`](../../crates/azure-double/tests/storage/blob.rs) |
| `maxresults` of 0 or less, or not an integer | `400 OutOfRangeQueryParameterValue` or `400 InvalidQueryParameterValue` | [`listing_limits_and_prefixes_a_listing_cannot_carry_are_refused`](../../crates/azure-double/tests/storage/blob.rs) |
| A blob name with U+FFFE or U+FFFF | Listed [encoded](https://learn.microsoft.com/en-us/rest/api/storageservices/list-blobs#response-body-xml), with `Encoded="true"` | [`a_name_xml_cannot_carry_is_listed_encoded_and_paged_over`](../../crates/azure-double/tests/storage/blob.rs) |
| A `prefix` with U+FFFE or U+FFFF | Listed, and echoed with `Encoded="true"` | [`a_prefix_xml_cannot_carry_is_listed_and_echoed_encoded`](../../crates/azure-double/tests/storage/blob.rs) |
| A control character in a name or `prefix`, or `marker` XML can't carry | `501 NotImplemented` | [`listing_limits_and_prefixes_a_listing_cannot_carry_are_refused`](../../crates/azure-double/tests/storage/blob.rs) |
| Upload encryption | `x-ms-request-server-encrypted: false`, because Azure Double doesn't encrypt blobs | [`listing_limits_and_prefixes_a_listing_cannot_carry_are_refused`](../../crates/azure-double/tests/storage/blob.rs) |
| A container created again, also while requests run | Old blobs, deletes and uploads don't affect it | [`a_delete_leaves_the_container_that_replaced_the_one_it_read`](src/blob.rs) |
| An upload that ends after its container is deleted | `404 ContainerNotFound`, and no blob is kept | [`an_upload_that_ends_after_its_container_is_deleted_keeps_nothing`](src/blob.rs) |
| Request IDs and a blob's `Content-MD5` | New `x-ms-request-id`, and the content's MD5 | [`responses_carry_request_ids_and_the_content_md5`](../../crates/azure-double/tests/storage/blob.rs) |
| Blob `timeout` of 0 or less, or not an integer | `501 NotImplemented` | [`a_timeout_that_is_not_a_positive_integer_is_not_implemented`](../../crates/azure-double/tests/storage/blob.rs) |
| A blob `POST` | `501 NotImplemented` | [`post_requests_are_not_implemented`](../../crates/azure-double/tests/storage/blob.rs) |
| A block staged for a blob | Nothing that a read or a list returns changes until a commit | [`staging_changes_nothing_that_a_read_returns_until_the_commit`](../../crates/azure-double/tests/storage/blocks.rs) |
| A block ID of another length | `400 InvalidBlobOrBlock`, or `400 InvalidBlockList` if the list mixes lengths | [`a_list_names_ids_of_one_length`](../../crates/azure-double/tests/storage/blocks.rs) |
| A block ID in a list that isn't Base64 | `400 InvalidBlockId` with the ID and its position | [`a_list_with_an_id_that_is_not_base64_says_where_it_is`](../../crates/azure-double/tests/storage/blocks.rs) |
| A block list with an invalid metadata name | `400 InvalidMetadata` | [`a_list_with_an_invalid_metadata_name_is_refused`](../../crates/azure-double/tests/storage/blocks.rs) |
| A block request that Azure Double doesn't emulate | `501 NotImplemented`, and nothing changes | [`block_requests_that_are_not_emulated_are_refused_and_change_nothing`](../../crates/azure-double/tests/storage/blocks.rs) |
| A block or a block list with a service signature | As an upload with the same permissions | [`blocks_need_the_permissions_of_an_upload`](../../crates/azure-double/tests/storage/sas.rs) |
| Blocks of one blob staged at the same time | All are kept | [`blocks_staged_at_the_same_time_are_all_kept`](src/blob.rs) |
| Blob `x-ms-version` `2026-02-06`, which `@azure/storage-blob` 12.31.0 sends | Answered as at `2026-10-06`; other versions get `501` | [`blob.rs`](../../crates/azure-double/tests/storage/blob.rs) |
| A blob request with a service signature (SAS) | As the same request with Shared Key | [`either_account_key_signs_for_a_blob_or_its_container`](../../crates/azure-double/tests/storage/sas.rs) |
| A blob read with a signature that overrides response headers | The blob, with the signature's values in those headers | [`a_signature_overrides_the_headers_of_a_read`](../../crates/azure-double/tests/storage/sas.rs) |
| A blob signature that is expired, early, or wrong | `403 AuthenticationFailed` with an `AuthenticationErrorDetail` | [`a_refused_signature_says_what_is_wrong_with_it`](../../crates/azure-double/tests/storage/sas.rs) |
| A blob signature without the needed permission | `403 AuthorizationPermissionMismatch` | [`an_operation_needs_its_permission`](../../crates/azure-double/tests/storage/sas.rs) |
| An upload over a blob with only permission `c` | `403 UnauthorizedBlobOverwrite` | [`create_permission_writes_only_a_new_blob`](../../crates/azure-double/tests/storage/sas.rs) |
| Container creation or deletion with a signature for the container | `403 AuthorizationFailure` | [`a_container_signature_does_not_create_or_delete_the_container`](../../crates/azure-double/tests/storage/sas.rs) |
| Any other form of blob signature | `501 NotImplemented` | [`a_signature_that_is_not_emulated_is_not_implemented`](../../crates/azure-double/tests/storage/sas.rs) |
| A queue query value outside its range, or not an integer | `400 OutOfRangeQueryParameterValue` or `400 InvalidQueryParameterValue` | [`query_parameters_are_checked_and_unsupported_requests_are_not_implemented`](../../crates/azure-double/tests/storage/queue.rs) |
| Queue `timeout` of 0 or text, a signature (SAS), or an account `POST` | `501 NotImplemented` | [`query_parameters_are_checked_and_unsupported_requests_are_not_implemented`](../../crates/azure-double/tests/storage/queue.rs) |
| A queue created again | `204` with the metadata it has, or `409 QueueAlreadyExists` with other metadata | [`a_queue_is_created_again_only_with_its_own_metadata`](../../crates/azure-double/tests/storage/queue.rs) |
| An operation other than creation on a queue that doesn't exist | `404 QueueNotFound` | [`an_operation_on_a_missing_queue_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A queue name that breaks the naming rules | `400 OutOfRangeInput` for its length, else `400 InvalidResourceName` | [`a_queue_name_that_breaks_the_naming_rules_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| Each queue answer's headers and body | As Azure's recorded answer | [`queue_answers_have_the_form_of_azures_recorded_answers`](../../crates/azure-double/tests/storage/queue.rs) |
| A queue request with a signature that doesn't verify | `403 AuthenticationFailed` with an `AuthenticationErrorDetail` | [`a_refused_queue_signature_has_the_form_of_azures_recorded_refusal`](../../crates/azure-double/tests/storage/queue.rs) |
| A queue metadata name that isn't an identifier | `400 InvalidInput`, and the metadata stays | [`a_queue_is_created_again_only_with_its_own_metadata`](../../crates/azure-double/tests/storage/queue.rs) |
| An update or delete of a message with no `popreceipt` | `400 InvalidInput`, and the message stays as it was | [`invalid_queue_input_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A message sent without a body | `400 InvalidInput`, and no message is stored | [`invalid_queue_input_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A message sent or updated with a body that isn't a `QueueMessage` with plain text | `400 InvalidInput`, and no message is stored or changed | [`invalid_queue_input_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A read of messages with `numofmessages` twice, or without an equals sign | `400 InvalidInput` | [`invalid_queue_input_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A message sent to stay hidden until it expires | `400 InvalidQueryParameterValue`, and no message is stored | [`invalid_queue_input_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A message sent to expire after the year 9999 | `400 InvalidInput`, and no message is stored | [`invalid_queue_input_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A delete or update with a `popreceipt` that isn't Base64 text | `400 InvalidQueryParameterValue`, with a body that names `popreceipt` and the reason | [`invalid_queue_input_is_refused`](../../crates/azure-double/tests/storage/queue.rs) |
| A positive integer `timeout` | Answered as without it | [`blob.rs`](../../crates/azure-double/tests/storage/blob.rs), [`queue.rs`](../../crates/azure-double/tests/storage/queue.rs) |
| Queue `x-ms-version` `2026-04-06`, which `@azure/storage-queue` 12.32.0 sends | Answered as at `2026-10-06`; other versions get `501` | [`queue.rs`](../../crates/azure-double/tests/storage/queue.rs) |
| The `x-ms-version` of a blob or queue answer | The accepted version sent | [`blob.rs`](../../crates/azure-double/tests/storage/blob.rs), [`queue.rs`](../../crates/azure-double/tests/storage/queue.rs) |

## Answers in Azure's Recorded Form

These answers follow [Azure's recording](../../tests/acceptance/storage/blob/azure-exchanges.json), in which `Azure.Storage.Blobs` 12.30.2 for .NET called Blob Storage at API version `2026-10-06`. The acceptance suite sends the same requests with the same client and compares every answer with the recording. Four tests in [`blob.rs`](../../crates/azure-double/tests/storage/blob.rs) check the rows without a container engine. `a_refused_signature_has_the_form_of_azures_recorded_refusal` checks the three rows for a refused signature, `a_refused_signature_redacts_secrets_and_says_so` checks the row for its secrets, `lists_have_the_form_of_azures_recorded_lists` checks the rows for lists, and `answers_have_the_form_of_azures_recorded_answers` checks the others.

| Behavior | Answer | Recorded case |
| --- | --- | --- |
| `Server` header | `Windows-Azure-Blob/1.0 Microsoft-HTTPAPI/2.0` | `container-create` |
| `Server` header when the signature is refused | `Microsoft-HTTPAPI/2.0` | `wrong-key-refused` |
| Error body | The code, and a message with the request's ID and the time | `container-create-already-exists` |
| Error message for an invalid container name | `The specifed resource name contains invalid characters.`, with Azure's spelling | `container-create-invalid-name` |
| Refused signature's body | The string that was signed, in `AuthenticationErrorDetail` | `wrong-key-refused` |
| Refused signature's secrets | `{redacted by Azure Double}`, and a sentence that says so | None |
| Refused signature's headers | No `x-ms-version` or `x-ms-client-request-id` | `wrong-key-refused` |
| Container list | A byte order mark, and a quoted `Etag` for each container | `container-list-finds-created` |
| Default fields in a container list | Lease, encryption scope, and immutability | `container-list-finds-created` |
| Blob list | A byte order mark, empty content properties, and default tier and lease fields | `blob-list-by-prefix` |
| `ServiceEndpoint` of a list | The account's address as the client used it, with `/` at the end | `container-list-finds-created` |
| Container list without items | `<Containers />` | `container-delete` |
| Blob list without items | `<Blobs />` | None |
| Last page of a list | `<NextMarker />` | `blob-list-by-prefix` |
| Length of a list | `Transfer-Encoding: chunked`, and no `Content-Length` | `container-list-finds-created` |
| Upload checksum | `x-ms-content-crc64`, the content's CRC64 | `blob-upload-download-round-trip` |
| Blob properties | The default access tier and lease headers | `blob-get-properties` |
| Blob delete | `x-ms-delete-type-permanent: true`, as for an account without soft delete | `blob-delete-then-missing` |

Redacting a refused signature's secrets is Azure Double's own rule. The string that was signed holds the value of every `x-ms-*` header and query parameter, and Azure shows them all. Azure Double replaces only these values, and shows every other one:

- The `sig` parameter of a shared access signature.
- The encryption keys in `x-ms-encryption-key` and `x-ms-source-encryption-key`.
- The token in `x-ms-copy-source-authorization`.
- The URLs in `x-ms-copy-source`, `x-ms-previous-snapshot-url`, `x-ms-rename-source`, and `x-ms-file-rename-source`, which can carry a shared access signature.

The answer then says that Azure Double redacted the string, and how to [show the secrets](../../docs/start-azure-double.md#show-secrets-in-signature-errors).

The [pinned specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json) requires a list's `ServiceEndpoint`, and doesn't describe its form. That form, the empty `<Containers />` and `<NextMarker />` elements, and the missing `Content-Length` are seen in the recording only. The recording leaves out `Transfer-Encoding`, and has no list of an empty container, so `<Blobs />` follows `<Containers />`.

The recordings show a refusal for a wrong signature and for a signature that names an account that doesn't exist. When a request has no valid `x-ms-date`, or is signed for an account that exists but isn't the one in its path, the listener compares no signature, so its answer has no `AuthenticationErrorDetail`. `a_refusal_without_a_comparison_does_not_blame_the_signature` checks these.

One recorded answer differs on purpose. Azure answers that it encrypts each blob. Azure Double keeps blobs in memory and doesn't encrypt them, so it answers `false` in `x-ms-request-server-encrypted`, `x-ms-server-encrypted`, and a list's `ServerEncrypted`. The recording keeps Azure's `true`, the suite's [rules](../../tests/acceptance/storage/blob/exchange-rules.json) name the difference, and the suite fails when Azure Double answers `true`. The [rules](../../tests/acceptance/storage/javascript/exchange-rules.json) of the JavaScript suite name the same difference.

## Answers Unresolved Against Azure

No recording holds Azure's answer to these requests, and no released client has shown it. Azure Double answers each as Azure answered the similar request that the last column names. The fields in the second column are unresolved.

| Request | Unresolved fields | Similar recorded request |
| --- | --- | --- |
| A queue name with characters that aren't allowed | The code `InvalidResourceName` and its message | A container name with such characters, `container-create-invalid-name` |
| A queue name of more than 63 characters | The code `OutOfRangeInput` and its message | A queue name of 2 characters |
| A query value that isn't an integer | The error body's `QueryParameterName`, `QueryParameterValue`, and `Reason` | A queue `visibilitytimeout` and `popreceipt` that Azure refused |
| A blob `maxresults` of 0 or less | `MinimumAllowed` and `MaximumAllowed`, which is Azure Double's own limit | A queue `numofmessages` that Azure refused |
| A blob signature for an account that doesn't exist | All. Azure has no address for such an account. | A signature that another key made |
| An expired blob signature in a container's address | Which of the two details Azure gives | A valid blob signature there |

## Released Clients and Response Behaviors

The [released clients matrix](../../docs/services/storage/clients.md#cases-by-client) records the acceptance scenarios. This table records what released clients show about the response behaviors, at API version `2026-10-06`. No committed test runs these checks: they were run by hand against the built service. `Blobs` and `Queues` are `Azure.Storage.Blobs` 12.30.2 and `Azure.Storage.Queues` 12.28.2 for .NET, and `Python` is `azure-storage-blob` 12.31.1 with `azure-storage-queue` 12.18.2.

| Behavior | Client | Passed | Not shown by a released client |
| --- | --- | --- | --- |
| Request IDs | `Blobs`, `Queues` | Container and queue creation | The client ID limit |
| `Content-MD5` | `Blobs` | Upload, download, properties, list | None |
| Positive `timeout` | `Python` | Container and queue creation | Other values |
| Value out of range | `Queues` | `numofmessages`, `visibilitytimeout` | A non-integer |
| Shared access signature | `Queues` | `501` for a read | Support for it |
| `POST` | `Blobs` | `501` for a user delegation key | Other `POST` requests |

What a released client doesn't show has HTTP tests only, except support for queue signatures, which isn't emulated. The [JavaScript suite](../../tests/acceptance/storage/javascript/README.md) also checks returned request IDs and versions, and blob signatures. The .NET clients have no option that sends `timeout`. The sources are [Put Blob response headers](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#response) for request IDs and `Content-MD5`, the [Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-blob-service-operations) and [Queue](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-queue-service-operations) timeout pages, and the [common error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/common-rest-api-error-codes) for values out of range. [Azure's recorded answers](../../tests/acceptance/storage/javascript/azure-exchanges.json) to `@azure/storage-queue` 12.32.0 hold `OutOfRangeQueryParameterValue` for `numofmessages`, and `InvalidQueryParameterValue` for `visibilitytimeout` and `popreceipt`. Refusing queue signatures and `POST` with `501` is Azure Double's own rule for what it doesn't emulate.

## Table Storage

The listener's scope is smaller than Azure Storage and Azurite's Table preview. The [Table service REST API](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-rest-api) describes Azure's surface, and [Azurite's support matrix](https://github.com/Azure/Azurite/blob/b84d407df0df5901a4ab8cb2141db6bbde408d8d/README.md#support-matrix) describes its Table preview.

| Feature | Azure Storage | Azurite Table Preview | Azure Double |
| --- | --- | --- | --- |
| Table and point-entity creation, reads, and deletion | REST operations | Listed as supported | Six operations |
| Entity queries | Filters, scans, and projection | Query Entities; complex conditions are limited | Point reads only; queries are refused |
| Entity updates and merges | Update and Merge Entity | Both listed as supported | Refused |
| Entity batches | Entity group transactions | Batch API; transaction limitations listed | Refused |
| Data-plane authentication | Shared Key/Lite, SAS, and Microsoft Entra ID | Shared Key, Shared Key Lite, SAS, and basic OAuth over HTTPS | Shared Key Lite only |
| REST versions | Released API versions | `2026-06-06` baseline; older versions use its behavior | `2019-02-02` only |
| Service properties, table access policies, and statistics | REST operations | Listed as unsupported or limited | Refused |
| Persistence | Cloud storage | Disk by default; optional in-memory storage | Memory until the process exits |

Azurite's pagination and property-type parity aren't verified. Azure error envelopes, persistence, and production-scale behavior aren't verified by the local suite, and no run against Azure covers the Table cases. The Storage registry's REST specification pin has no Table specification, so [Operation coverage](../../docs/services/storage/coverage.md) lists Blob and Queue only.

The [JavaScript suite](../../tests/acceptance/storage/javascript/README.md#table-storage) checks these behaviors with `@azure/data-tables` 13.3.2 over certificate-validated HTTPS. The [pack](../../tests/acceptance/storage/javascript/pack.json) holds the locked cases.

| Behavior | Case | Azure contract |
| --- | --- | --- |
| Use the account key to list tables at the endpoint from Resource Manager | `table-endpoint-from-local-arm` | [Storage Accounts - Create](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/create?view=rest-storagerp-2026-09-01#endpoints) |
| Create, list, and delete a table | `table-create-list-delete` | [Table Service REST API](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-rest-api) |
| List 1,000 tables; refuse a larger list without changing the collection | `table-create-list-delete` | [Query Tables](https://learn.microsoft.com/en-us/rest/api/storageservices/query-tables) |
| Refuse the reserved table name `Tables` regardless of case | `reserved-table-name-refused` | [Table names](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#table-names) |
| Insert, read and conditionally delete an entity whose keys contain quotes | `entity-insert-read-delete` | [Delete Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1) and [Table Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-error-codes) |
| Delete with the SDK's default wildcard ETag and verify absence | `entity-insert-read-delete` | [Delete Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1#remarks) |
| Refuse an unsupported `Edm.Int64` value and leave the entity absent | `unsupported-entity-type-refused` | [Released SDK serialization](https://github.com/Azure/azure-sdk-for-js/blob/659538c762dbfe16b228bb5f5170927e4445ee6a/sdk/tables/data-tables/src/serialization.ts) |
| Refuse forbidden or oversized keys without insertion; read a 1,024-character key | `unsupported-entity-type-refused` | [Key fields](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#characters-disallowed-in-key-fields) |
| Enforce string and property-count limits; store no refused entity | `entity-limits-enforced` | [Property limitations](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#property-limitations) and [Table Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-error-codes) |
| Refuse a duplicate insert and keep the original entity | `duplicate-entity-preserves-original` | [Insert Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/insert-entity) |
| Refuse a nonmatching ETag and keep the original entity | `stale-etag-preserves-entity` | [Delete Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1) |
| Preserve repeat creates; isolate account deletion and recreation | `table-and-entity-account-isolation` | [Table service data model](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model), [Storage account deletion](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/delete?view=rest-storagerp-2026-09-01) |
| Refuse a request signed with a different account's key | `wrong-account-key-refused` | [Authorize with Shared Key](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) |

Table OData annotations were checked with curl 8.11.1 over HTTPS, validating certificates against the installation root, with a build of commit `9a7537c3d`, not `main`. The [plain HTTP tests](../azure-double/tests/storage/table.rs) check the same server behavior. Azure Double doesn't emulate invalid annotations beyond this refusal.

| Behavior | Local result | Azure contract |
| --- | --- | --- |
| Insert properties with matching `Edm.String` and `Edm.Boolean` annotations | `204`; both values read back unchanged | [JSON property types](https://learn.microsoft.com/en-us/rest/api/storageservices/payload-format-for-table-service-operations#property-types-in-a-json-feed) |
| Refuse a mismatched annotation or one without its property | `501 NotImplemented`; a point read returns `404 EntityNotFound` | [JSON property types](https://learn.microsoft.com/en-us/rest/api/storageservices/payload-format-for-table-service-operations#property-types-in-a-json-feed) |
| Delete without the required `If-Match` header | `400 MissingRequiredHeader`; the entity and ETag stay unchanged | [Delete Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1#remarks) |

## Crate tests

Two tests in [`src/blob.rs`](src/blob.rs) check concurrency: `a_delete_leaves_the_container_that_replaced_the_one_it_read` and `an_upload_that_ends_after_its_container_is_deleted_keeps_nothing`.

## Benchmark

Measure the six Table request paths with [`cargo xtask bench --table --samples 100`](../../docs/xtask.md#cargo-xtask-bench). The benchmark sends signed HTTP requests to the built executable. It doesn't compare with Azure or Azurite, include client library or TLS costs, or set a Table budget.
