# Azure Storage

Use the Azure Double [Queue Storage](https://learn.microsoft.com/en-us/azure/storage/queues/storage-queues-introduction), [Blob Storage](https://learn.microsoft.com/en-us/azure/storage/blobs/storage-blobs-introduction), and [Table Storage](https://learn.microsoft.com/en-us/azure/storage/tables/table-storage-overview) listeners to test queues, block blobs, and tables locally.

## What it emulates

The Blob Storage listener serves containers and block blobs of the Blob Storage data plane at API version `2026-10-06`, the `x-ms-version` that `Azure.Storage.Blobs` 12.30.2 sends, and `2026-02-06`, which `@azure/storage-blob` 12.31.0 sends, with operation shapes from the [pinned Blob Storage REST specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json), version `2026-04-06`. It authorizes each request with [Shared Key](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) and a key of a storage account created through Resource Manager at `api-version=2026-09-01`, or with a [service shared access signature](#use-a-shared-access-signature) that such a key made. Microsoft Entra ID signs the test in and Azure Resource Manager creates the resource group, so a test needs no Azure subscription. The table lists each operation a Blob Storage test calls, and which service serves it.

| Operation | Method and path | Served by |
| --- | --- | --- |
| [token](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow#get-a-token) | `POST /{tenant}/oauth2/v2.0/token` | [Microsoft Entra ID](../entra/README.md) |
| [ResourceGroups_CreateOrUpdate](https://learn.microsoft.com/en-us/rest/api/resources/resource-groups/create-or-update?view=rest-resources-2024-11-01) | `PUT /subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}` | [Azure Resource Manager](../arm/README.md) |
| [StorageAccounts_Create](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/create) | `PUT /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}` | Azure Storage, `2026-09-01` |
| [StorageAccounts_ListKeys](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/list-keys) | `POST /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}/listKeys` | Azure Storage, `2026-09-01` |
| [Container_Create](https://learn.microsoft.com/en-us/rest/api/storageservices/create-container) | `PUT /{containerName}?restype=container` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [Container_Delete](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-container) | `DELETE /{containerName}?restype=container` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [Service_ListContainersSegment](https://learn.microsoft.com/en-us/rest/api/storageservices/list-containers2) | `GET /?comp=list` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [Container_ListBlobFlatSegment](https://learn.microsoft.com/en-us/rest/api/storageservices/list-blobs) | `GET /{containerName}?restype=container&comp=list` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [BlockBlob_Upload](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob) | `PUT /{containerName}/{blob}` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [BlockBlob_StageBlock](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block) | `PUT /{containerName}/{blob}?comp=block` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [BlockBlob_CommitBlockList](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list) | `PUT /{containerName}/{blob}?comp=blocklist` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [Blob_Download](https://learn.microsoft.com/en-us/rest/api/storageservices/get-blob) | `GET /{containerName}/{blob}` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [Blob_GetProperties](https://learn.microsoft.com/en-us/rest/api/storageservices/get-blob-properties) | `HEAD /{containerName}/{blob}` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |
| [Blob_Delete](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-blob) | `DELETE /{containerName}/{blob}` | Azure Storage Blob listener, `2026-02-06` and `2026-10-06` |

## Full Storage Operation Reference

<!-- operations:start -->
Azure Double implements 21 of 86 operations of Azure Storage 2026-10-06, from [azure-rest-api-specs at a0af72e](https://github.com/Azure/azure-rest-api-specs/tree/a0af72e72c4467678f58e404670c18a3f00ce2e1). `blob.json` at the newer stable version 2026-06-06 isn't pinned. `generated_blob.json` at the newer stable version 2026-06-06 isn't pinned. More APIs have no pinned specification and aren't counted: Table Storage, File Storage, Data Lake Storage, Storage resource provider.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

21 of 86 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_Create](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L57)<br>`PUT /` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_Delete](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L159)<br>`DELETE /` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_ReceiveMessages](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L231)<br>`GET /messages` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_SendMessage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L324)<br>`POST /messages` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_Clear](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L426)<br>`DELETE /messages` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_UpdateMessage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L498)<br>`PUT /messages/{messageId}` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_DeleteMessage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L611)<br>`DELETE /messages/{messageId}` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Service_GetQueues](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L856)<br>`GET ?comp=list` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_GetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L979)<br>`GET ?comp=metadata` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_SetMetadata](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1060)<br>`PUT ?comp=metadata&_overload=setMetadata` |
| [✅](../../../crates/azure-double/tests/storage/queue.rs "queue_operations_at_the_pinned_version") | [Queue_PeekMessages](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1455)<br>`GET /messages?peekonly=true` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "container_lifecycle_and_errors") | [Service_ListContainersSegment](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L255)<br>`GET /?comp=list` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "container_lifecycle_and_errors") | [Container_Create](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L711)<br>`PUT /{containerName}?restype=container` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "container_lifecycle_and_errors") | [Container_Delete](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L943)<br>`DELETE /{containerName}?restype=container` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "blob_listing_filters_by_prefix") | [Container_ListBlobFlatSegment](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L2307)<br>`GET /{containerName}?restype=container&comp=list&flat` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "block_blob_round_trip_overwrite_and_delete") | [Blob_Download](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L2652)<br>`GET /{containerName}/{blob}` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "block_blob_round_trip_overwrite_and_delete") | [Blob_GetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L3306)<br>`HEAD /{containerName}/{blob}` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "block_blob_round_trip_overwrite_and_delete") | [Blob_Delete](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L3678)<br>`DELETE /{containerName}/{blob}` |
| [✅](../../../crates/azure-double/tests/storage/blob.rs "block_blob_round_trip_overwrite_and_delete") | [BlockBlob_Upload](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L4162)<br>`PUT /{containerName}/{blob}?BlockBlob` |
| [✅](../../../crates/azure-double/tests/storage/blocks.rs "staging_changes_nothing_that_a_read_returns_until_the_commit") | [BlockBlob_StageBlock](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L6767)<br>`PUT /{containerName}/{blob}?comp=block` |
| [✅](../../../crates/azure-double/tests/storage/blocks.rs "staging_changes_nothing_that_a_read_returns_until_the_commit") | [BlockBlob_CommitBlockList](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L7084)<br>`PUT /{containerName}/{blob}?comp=blocklist` |
| ❌ | [Queue_GetAccessPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L700)<br>`GET ?comp=acl` |
| ❌ | [Queue_SetAccessPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L775)<br>`PUT ?comp=acl&_overload=setAccessPolicy` |
| ❌ | [Service_SetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1140)<br>`PUT ?restype=service&comp=properties` |
| ❌ | [Service_GetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1221)<br>`GET ?restype=service&comp=properties&_overload=getProperties` |
| ❌ | [Service_GetStatistics](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1296)<br>`GET ?restype=service&comp=stats` |
| ❌ | [Service_GetUserDelegationKey](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1371)<br>`POST ?restype=service&comp=userdelegationkey` |
| ❌ | [Service_SetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L37)<br>`PUT /?restype=service&comp=properties` |
| ❌ | [Service_GetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L92)<br>`GET /?restype=service&comp=properties` |
| ❌ | [Service_GetStatistics](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L171)<br>`GET /?restype=service&comp=stats` |
| ❌ | [Service_GetUserDelegationKey](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L339)<br>`POST /?restype=service&comp=userdelegationkey` |
| ❌ | [Service_GetAccountInfo](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L426)<br>`GET /?restype=account&comp=properties` |
| ❌ | [Service_SubmitBatch](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L547)<br>`POST /?comp=batch` |
| ❌ | [Service_FilterBlobs](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L625)<br>`GET /?comp=blobs` |
| ❌ | [Container_GetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L789)<br>`GET /{containerName}?restype=container` |
| ❌ | [Container_SetMetadata](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1026)<br>`PUT /{containerName}?restype=container&comp=metadata` |
| ❌ | [Container_GetAccessPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1128)<br>`GET /{containerName}?restype=container&comp=acl` |
| ❌ | [Container_SetAccessPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1213)<br>`PUT /{containerName}?restype=container&comp=acl` |
| ❌ | [Container_Restore](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1321)<br>`PUT /{containerName}?restype=container&comp=undelete` |
| ❌ | [Container_Rename](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1411)<br>`PUT /{containerName}?restype=container&comp=rename` |
| ❌ | [Container_SubmitBatch](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1501)<br>`POST /{containerName}?restype=container&comp=batch` |
| ❌ | [Container_FilterBlobs](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1592)<br>`GET /{containerName}?restype=container&comp=blobs` |
| ❌ | [Container_AcquireLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1691)<br>`PUT /{containerName}?comp=lease&restype=container&acquire` |
| ❌ | [Container_ReleaseLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1817)<br>`PUT /{containerName}?comp=lease&restype=container&release` |
| ❌ | [Container_RenewLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L1935)<br>`PUT /{containerName}?comp=lease&restype=container&renew` |
| ❌ | [Container_BreakLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L2058)<br>`PUT /{containerName}?comp=lease&restype=container&break` |
| ❌ | [Container_ChangeLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L2181)<br>`PUT /{containerName}?comp=lease&restype=container&change` |
| ❌ | [Container_ListBlobHierarchySegment](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L2416)<br>`GET /{containerName}?restype=container&comp=list&hierarchy` |
| ❌ | [Container_GetAccountInfo](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L2528)<br>`GET /{containerName}?restype=account&comp=properties` |
| ❌ | [PageBlob_Create](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L3781)<br>`PUT /{containerName}/{blob}?PageBlob` |
| ❌ | [AppendBlob_Create](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L3976)<br>`PUT /{containerName}/{blob}?AppendBlob` |
| ❌ | [BlockBlob_PutBlobFromUrl](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L4371)<br>`PUT /{containerName}/{blob}?BlockBlob&fromUrl` |
| ❌ | [Blob_Undelete](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L4605)<br>`PUT /{containerName}/{blob}?comp=undelete` |
| ❌ | [Blob_SetExpiry](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L4682)<br>`PUT /{containerName}/{blob}?comp=expiry` |
| ❌ | [Blob_SetHTTPHeaders](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L4774)<br>`PUT /{containerName}/{blob}?comp=properties&SetHTTPHeaders` |
| ❌ | [Blob_SetImmutabilityPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L4902)<br>`PUT /{containerName}/{blob}?comp=immutabilityPolicies` |
| ❌ | [Blob_DeleteImmutabilityPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L4994)<br>`DELETE /{containerName}/{blob}?comp=immutabilityPolicies` |
| ❌ | [Blob_SetLegalHold](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5077)<br>`PUT /{containerName}/{blob}?comp=legalhold` |
| ❌ | [Blob_SetMetadata](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5168)<br>`PUT /{containerName}/{blob}?comp=metadata` |
| ❌ | [Blob_AcquireLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5307)<br>`PUT /{containerName}/{blob}?comp=lease&acquire` |
| ❌ | [Blob_ReleaseLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5435)<br>`PUT /{containerName}/{blob}?comp=lease&release` |
| ❌ | [Blob_RenewLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5555)<br>`PUT /{containerName}/{blob}?comp=lease&renew` |
| ❌ | [Blob_ChangeLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5680)<br>`PUT /{containerName}/{blob}?comp=lease&change` |
| ❌ | [Blob_BreakLease](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5808)<br>`PUT /{containerName}/{blob}?comp=lease&break` |
| ❌ | [Blob_CreateSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L5933)<br>`PUT /{containerName}/{blob}?comp=snapshot` |
| ❌ | [Blob_StartCopyFromURL](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L6067)<br>`PUT /{containerName}/{blob}?comp=copy` |
| ❌ | [Blob_CopyFromURL](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L6237)<br>`PUT /{containerName}/{blob}?comp=copy&sync` |
| ❌ | [Blob_AbortCopyFromURL](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L6435)<br>`PUT /{containerName}/{blob}?comp=copy&copyid` |
| ❌ | [Blob_SetTier](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L6530)<br>`PUT /{containerName}/{blob}?comp=tier` |
| ❌ | [Blob_GetAccountInfo](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L6640)<br>`GET /{containerName}/{blob}?restype=account&comp=properties&blob` |
| ❌ | [BlockBlob_StageBlockFromURL](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L6913)<br>`PUT /{containerName}/{blob}?comp=block&fromURL` |
| ❌ | [BlockBlob_GetBlockList](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L7261)<br>`GET /{containerName}/{blob}?comp=blocklist` |
| ❌ | [PageBlob_UploadPages](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L7372)<br>`PUT /{containerName}/{blob}?comp=page&update` |
| ❌ | [PageBlob_ClearPages](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L7573)<br>`PUT /{containerName}/{blob}?comp=page&clear` |
| ❌ | [PageBlob_UploadPagesFromURL](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L7739)<br>`PUT /{containerName}/{blob}?comp=page&update&fromUrl` |
| ❌ | [PageBlob_GetPageRanges](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L7963)<br>`GET /{containerName}/{blob}?comp=pagelist` |
| ❌ | [PageBlob_GetPageRangesDiff](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L8091)<br>`GET /{containerName}/{blob}?comp=pagelist&diff` |
| ❌ | [PageBlob_Resize](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L8225)<br>`PUT /{containerName}/{blob}?comp=properties&Resize` |
| ❌ | [PageBlob_UpdateSequenceNumber](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L8350)<br>`PUT /{containerName}/{blob}?comp=properties&UpdateSequenceNumber` |
| ❌ | [PageBlob_CopyIncremental](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L8466)<br>`PUT /{containerName}/{blob}?comp=incrementalcopy` |
| ❌ | [AppendBlob_AppendBlock](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L8593)<br>`PUT /{containerName}/{blob}?comp=appendblock` |
| ❌ | [AppendBlob_AppendBlockFromUrl](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L8773)<br>`PUT /{containerName}/{blob}?comp=appendblock&fromUrl` |
| ❌ | [AppendBlob_Seal](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L8979)<br>`PUT /{containerName}/{blob}?comp=seal` |
| ❌ | [Blob_Query](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L9088)<br>`POST /{containerName}/{blob}?comp=query` |
| ❌ | [Blob_GetTags](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L9599)<br>`GET /{containerName}/{blob}?comp=tags` |
| ❌ | [Blob_SetTags](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json#L9683)<br>`PUT /{containerName}/{blob}?comp=tags` |
<!-- operations:end -->

## Point a client at the emulator

Start Azure Double with `azure-double start --blob-port 7407`. Each client below reaches it through a documented setting. Never patch or wrap a client.

- `Azure.Identity` 1.21.0: set [`TokenCredentialOptions.AuthorityHost`](https://learn.microsoft.com/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to the sign-in authority, `https://localhost:7402/`, and give `ClientSecretCredential` the tenant, client ID, and secret of an application in the [seeded tenant](../entra/README.md). Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process. The library also [asks Microsoft about an authority it doesn't know](../entra/README.md#differences-from-azure), so a successful sign-in doesn't show authority validation.
- `Azure.ResourceManager` 1.14.0: set [`ArmClientOptions.Environment`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.armclientoptions.environment) to an `ArmEnvironment` whose endpoint is `https://localhost:7401/`.
- `Azure.ResourceManager.Storage` 1.9.0: create the account with [`StorageAccountCollection.CreateOrUpdate`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.storage.storageaccountcollection.createorupdate) through the `ArmClient` above, and read its generated key with [`StorageAccountResource.GetKeys`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.storage.storageaccountresource.getkeys).
- `Azure.Storage.Blobs` 12.30.2: pass a [connection string](https://learn.microsoft.com/azure/storage/common/storage-configure-connection-string) whose `BlobEndpoint` is the account's path-style address, such as `http://127.0.0.1:7407/contosophotos`, to the [`BlobServiceClient` constructor](https://learn.microsoft.com/dotnet/api/azure.storage.blobs.blobserviceclient.-ctor).
- `Azure.Storage.Common` 12.29.1: sign with a [`StorageSharedKeyCredential`](https://learn.microsoft.com/dotnet/api/azure.storage.storagesharedkeycredential) made from the account name and the key that `GetKeys` returns, or let the connection string make it.

## Coverage

The matrix lists each acceptance scenario of the Blob Storage build with its result against the released clients, from the [Blob Storage acceptance suite](../../../tests/acceptance/storage/blob/README.md). The `blob-sas` and `blocks` rows are from the [JavaScript suite](../../../tests/acceptance/storage/javascript/README.md), the `artifact` rows are from the [GitHub Actions artifact suite](#github-actions-artifacts), and the `cache` rows are from the [GitHub Actions cache suite](#github-actions-cache). The request tests are in [`blob.rs`](../../../crates/azure-double/tests/storage/blob.rs) and [`blocks.rs`](../../../crates/azure-double/tests/storage/blocks.rs) and send signed HTTP requests.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `arm-create-storage-account` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Storage 1.9.0 on runner dotnet-blob; suite dependencies: Azure.Storage.Blobs 12.30.2, Azure.Storage.Common 12.29.1. |
| `arm-list-storage-account-keys` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Storage 1.9.0 on runner dotnet-blob; suite dependencies: Azure.Storage.Blobs 12.30.2, Azure.Storage.Common 12.29.1. |
| `container-create` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `container-list-finds-created` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `container-delete` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `container-create-already-exists` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `container-create-invalid-name` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. [Details](#coverage-details) |
| `blob-upload-download-round-trip` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `blob-get-properties` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `blob-upload-without-overwrite-conflicts` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `blob-upload-with-overwrite` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `blob-list-by-prefix` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `blob-delete-then-missing` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `container-not-found` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. |
| `wrong-key-refused` | Supported | Required. Acceptance: passed with Azure.Storage.Blobs 12.30.2 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Common 12.29.1. [Details](#coverage-details) |
| `common-shared-key-blob-flow` | Supported | Required. Acceptance: passed with Azure.Storage.Common 12.29.1 on runner dotnet-blob; suite dependencies: Azure.ResourceManager.Storage 1.9.0, Azure.Storage.Blobs 12.30.2. |
| `blob-sas-read` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-read-without-version` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/versioning-for-the-azure-storage-services). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-write` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-create` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-delete` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-container` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signed-resource-field-blob-storage-only). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-expired-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signature-validity-interval). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-not-started-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signature-validity-interval). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-wrong-key-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signature). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-other-blob-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signed-resource-field-blob-storage-only). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-permission-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-permissions). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-container-operation-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-blocks` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-version-2026-02-06` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/versioning-for-the-azure-storage-services). Acceptance: passed with @azure/storage-blob 12.31.0 on runner javascript-storage. |
| `blob-sas-version-2026-02-06` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/version-2026-04-06). Acceptance: passed with @azure/storage-blob 12.31.0 on runner javascript-storage. |
| `blocks-commit` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-uncommitted-blob-missing` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-commit-again` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-staged-again` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-unknown-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-invalid-id-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-empty-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#request-headers). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-upload-drops-staged` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-delete-drops-staged` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-if-none-match` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-missing-container-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-error-codes). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-upload-17-mib` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blocks-17-mib` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#remarks). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `artifact-50-mib` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list#remarks). Acceptance: passed with @actions/artifact 6.3.1 on runner actions-artifact. |
| `artifact-compressed-files` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list#remarks). Acceptance: passed with @actions/artifact 6.3.1 on runner actions-artifact. |
| `artifact-expired-address-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-access-policy). Acceptance: passed with @actions/artifact 6.3.1 on runner actions-artifact. |
| `cache-130-mib` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list#remarks). Acceptance: passed with @actions/cache 6.3.0 on runner actions-cache. |
| `cache-20-mib` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#remarks). Acceptance: passed with @actions/cache 6.3.0 on runner actions-cache. |
| `cache-compressed-files` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#remarks). Acceptance: passed with @actions/cache 6.3.0 on runner actions-cache. |
| `cache-expired-address-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-access-policy). Acceptance: passed with @actions/cache 6.3.0 on runner actions-cache. |
| A Blob Storage test uses account or user delegation shared access signatures, Get Block List, page or append blobs, leases, snapshots, versions, soft delete, tags, access tiers, copy, access policies, public access, Entra ID data-plane authorization, or hierarchical namespace. | Unsupported | The use case names these as later work outside this slice. Leaving them out keeps the double to proven behavior ([Support only proven behavior](../../design/principles.md#p3-support-only-proven-behavior)); a request for them gets no emulated behavior. Sources: https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-rest-api; docs/design/principles.md |
| `token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `ResourceGroups_CreateOrUpdate` | Provided by [Azure Resource Manager](../arm/README.md) | Azure Resource Manager serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

A row that names a queue request covers Queue Storage, and the other rows cover Blob Storage.

| Behavior | Answer | Test |
| --- | --- | --- |
| `container-create-invalid-name` | `400 InvalidResourceName`, from the [Blob Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-error-codes) | [`container_lifecycle_and_errors`](../../../crates/azure-double/tests/storage/blob.rs) |
| `wrong-key-refused` | `403 AuthenticationFailed` | [`a_request_signed_with_another_key_is_refused`](../../../crates/azure-double/tests/storage/blob.rs) |
| A request without an `Authorization` header | `401 NoAuthenticationInformation` ([more](#use-queue-storage-in-azure-double)) | [`a_request_without_an_authorization_header_is_refused`](../../../crates/azure-double/tests/storage/blob.rs) |
| A queue request without an `Authorization` header | `401 NoAuthenticationInformation` ([more](#use-queue-storage-in-azure-double)) | [`a_queue_request_without_an_authorization_header_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| Page blob upload | `501 NotImplemented` | [`a_page_blob_upload_is_not_emulated`](../../../crates/azure-double/tests/storage/blob.rs) |
| A header Azure Double doesn't emulate, such as a range or a lease ID | `501 NotImplemented`, and nothing changes | [`headers_azure_double_does_not_emulate_are_refused_and_change_nothing`](../../../crates/azure-double/tests/storage/blob.rs) |
| `maxresults` of 0 or less, or not an integer | `400 OutOfRangeQueryParameterValue` or `400 InvalidQueryParameterValue` | [`listing_limits_and_prefixes_a_listing_cannot_carry_are_refused`](../../../crates/azure-double/tests/storage/blob.rs) |
| A blob name with U+FFFE or U+FFFF | Listed [encoded](https://learn.microsoft.com/en-us/rest/api/storageservices/list-blobs#response-body-xml), with `Encoded="true"` | [`a_name_xml_cannot_carry_is_listed_encoded_and_paged_over`](../../../crates/azure-double/tests/storage/blob.rs) |
| A `prefix` with U+FFFE or U+FFFF | Listed, and echoed with `Encoded="true"` | [`a_prefix_xml_cannot_carry_is_listed_and_echoed_encoded`](../../../crates/azure-double/tests/storage/blob.rs) |
| A control character in a name or `prefix`, or `marker` XML can't carry | `501 NotImplemented` | [`listing_limits_and_prefixes_a_listing_cannot_carry_are_refused`](../../../crates/azure-double/tests/storage/blob.rs) |
| Upload encryption | `x-ms-request-server-encrypted: false`, because Azure Double doesn't encrypt blobs | [`listing_limits_and_prefixes_a_listing_cannot_carry_are_refused`](../../../crates/azure-double/tests/storage/blob.rs) |
| A container created again, also while requests run | Old blobs, deletes and uploads don't affect it | [`a_delete_leaves_the_container_that_replaced_the_one_it_read`](../../../crates/azure-double-storage/src/blob.rs) |
| An upload that ends after its container is deleted | `404 ContainerNotFound`, and no blob is kept | [`an_upload_that_ends_after_its_container_is_deleted_keeps_nothing`](../../../crates/azure-double-storage/src/blob.rs) |
| Request IDs and a blob's `Content-MD5` | New `x-ms-request-id`, and the content's MD5 | [`responses_carry_request_ids_and_the_content_md5`](../../../crates/azure-double/tests/storage/blob.rs) |
| Blob `timeout` of 0 or less, or not an integer | `501 NotImplemented` | [`a_timeout_that_is_not_a_positive_integer_is_not_implemented`](../../../crates/azure-double/tests/storage/blob.rs) |
| A blob `POST` | `501 NotImplemented` | [`post_requests_are_not_implemented`](../../../crates/azure-double/tests/storage/blob.rs) |
| A blob request with a service signature (SAS) | As the same request with Shared Key | [`either_account_key_signs_for_a_blob_or_its_container`](../../../crates/azure-double/tests/storage/sas.rs) |
| A blob signature that is expired, early, or wrong | `403 AuthenticationFailed` with an `AuthenticationErrorDetail` | [`a_refused_signature_says_what_is_wrong_with_it`](../../../crates/azure-double/tests/storage/sas.rs) |
| A blob signature without the needed permission | `403 AuthorizationPermissionMismatch` | [`an_operation_needs_its_permission`](../../../crates/azure-double/tests/storage/sas.rs) |
| An upload over a blob with only permission `c` | `403 UnauthorizedBlobOverwrite` | [`create_permission_writes_only_a_new_blob`](../../../crates/azure-double/tests/storage/sas.rs) |
| Container creation or deletion with a signature for the container | `403 AuthorizationFailure` | [`a_container_signature_does_not_create_or_delete_the_container`](../../../crates/azure-double/tests/storage/sas.rs) |
| Any other form of blob signature | `501 NotImplemented` | [`a_signature_that_is_not_emulated_is_not_implemented`](../../../crates/azure-double/tests/storage/sas.rs) |
| A block staged for a blob | Nothing that a read or a list returns changes until a commit | [`staging_changes_nothing_that_a_read_returns_until_the_commit`](../../../crates/azure-double/tests/storage/blocks.rs) |
| A block ID of another length | `400 InvalidBlobOrBlock`, or `400 InvalidBlockList` if the list mixes lengths | [`a_list_names_ids_of_one_length`](../../../crates/azure-double/tests/storage/blocks.rs) |
| A block ID in a list that isn't Base64 | `400 InvalidBlockId` with the ID and its position | [`a_list_with_an_id_that_is_not_base64_says_where_it_is`](../../../crates/azure-double/tests/storage/blocks.rs) |
| A block list with an invalid metadata name | `400 InvalidMetadata` | [`a_list_with_an_invalid_metadata_name_is_refused`](../../../crates/azure-double/tests/storage/blocks.rs) |
| A block request that Azure Double doesn't emulate | `501 NotImplemented`, and nothing changes | [`block_requests_that_are_not_emulated_are_refused_and_change_nothing`](../../../crates/azure-double/tests/storage/blocks.rs) |
| A block or a block list with a service signature | As an upload with the same permissions | [`blocks_need_the_permissions_of_an_upload`](../../../crates/azure-double/tests/storage/sas.rs) |
| Blocks of one blob staged at the same time | All are kept | [`blocks_staged_at_the_same_time_are_all_kept`](../../../crates/azure-double-storage/src/blob.rs) |
| A queue query value outside its range, or not an integer | `400 OutOfRangeQueryParameterValue` or `400 InvalidQueryParameterValue` | [`query_parameters_are_checked_and_unsupported_requests_are_not_implemented`](../../../crates/azure-double/tests/storage/queue.rs) |
| Queue `timeout` of 0 or text, a signature (SAS), or an account `POST` | `501 NotImplemented` | [`query_parameters_are_checked_and_unsupported_requests_are_not_implemented`](../../../crates/azure-double/tests/storage/queue.rs) |
| A queue created again | `204` with the metadata it has, or `409 QueueAlreadyExists` with other metadata | [`a_queue_is_created_again_only_with_its_own_metadata`](../../../crates/azure-double/tests/storage/queue.rs) |
| An operation other than creation on a queue that doesn't exist | `404 QueueNotFound` | [`an_operation_on_a_missing_queue_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A queue name that breaks the naming rules | `400 OutOfRangeInput` for its length, else `400 InvalidResourceName` | [`a_queue_name_that_breaks_the_naming_rules_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| Each queue answer's headers and body | As Azure's recorded answer | [`queue_answers_have_the_form_of_azures_recorded_answers`](../../../crates/azure-double/tests/storage/queue.rs) |
| A queue request with a signature that doesn't verify | `403 AuthenticationFailed` with an `AuthenticationErrorDetail` | [`a_refused_queue_signature_has_the_form_of_azures_recorded_refusal`](../../../crates/azure-double/tests/storage/queue.rs) |
| A queue metadata name that isn't an identifier | `400 InvalidInput`, and the metadata stays | [`a_queue_is_created_again_only_with_its_own_metadata`](../../../crates/azure-double/tests/storage/queue.rs) |
| An update or delete of a message with no `popreceipt` | `400 InvalidInput`, and the message stays as it was | [`invalid_queue_input_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A message sent without a body | `400 InvalidInput`, and no message is stored | [`invalid_queue_input_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A message sent or updated with a body that isn't a `QueueMessage` with plain text | `400 InvalidInput`, and no message is stored or changed | [`invalid_queue_input_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A read of messages with `numofmessages` twice, or without an equals sign | `400 InvalidInput` | [`invalid_queue_input_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A message sent to stay hidden until it expires | `400 InvalidQueryParameterValue`, and no message is stored | [`invalid_queue_input_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A message sent to expire after the year 9999 | `400 InvalidInput`, and no message is stored | [`invalid_queue_input_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A delete or update with a `popreceipt` that isn't Base64 text | `400 InvalidQueryParameterValue`, with a body that names `popreceipt` and the reason | [`invalid_queue_input_is_refused`](../../../crates/azure-double/tests/storage/queue.rs) |
| A positive integer `timeout` | Answered as without it | [`blob.rs`](../../../crates/azure-double/tests/storage/blob.rs), [`queue.rs`](../../../crates/azure-double/tests/storage/queue.rs) |
| Blob `x-ms-version` `2026-02-06`, which `@azure/storage-blob` 12.31.0 sends | Answered as at `2026-10-06`; other versions get `501` | [`blob.rs`](../../../crates/azure-double/tests/storage/blob.rs) |
| Queue `x-ms-version` `2026-04-06`, which `@azure/storage-queue` 12.32.0 sends | Answered as at `2026-10-06`; other versions get `501` | [`queue.rs`](../../../crates/azure-double/tests/storage/queue.rs) |
| The `x-ms-version` of a blob or queue answer | The accepted version sent | [`blob.rs`](../../../crates/azure-double/tests/storage/blob.rs), [`queue.rs`](../../../crates/azure-double/tests/storage/queue.rs) |

#### Answers in Azure's Recorded Form

These answers follow [Azure's recording](../../../tests/acceptance/storage/blob/azure-exchanges.json), in which `Azure.Storage.Blobs` 12.30.2 for .NET called Blob Storage at API version `2026-10-06`. The acceptance suite sends the same requests with the same client and compares every answer with the recording. Four tests in [`blob.rs`](../../../crates/azure-double/tests/storage/blob.rs) check the rows without a container engine. `a_refused_signature_has_the_form_of_azures_recorded_refusal` checks the three rows for a refused signature, `a_refused_signature_redacts_secrets_and_says_so` checks the row for its secrets, `lists_have_the_form_of_azures_recorded_lists` checks the rows for lists, and `answers_have_the_form_of_azures_recorded_answers` checks the others.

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

The answer then says that Azure Double redacted the string, and how to [show the secrets](../../start-azure-double.md#show-secrets-in-signature-errors).

The [pinned specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json) requires a list's `ServiceEndpoint`, and doesn't describe its form. That form, the empty `<Containers />` and `<NextMarker />` elements, and the missing `Content-Length` are seen in the recording only. The recording leaves out `Transfer-Encoding`, and has no list of an empty container, so `<Blobs />` follows `<Containers />`.

The recordings show a refusal for a wrong signature and for a signature that names an account that doesn't exist. When a request has no valid `x-ms-date`, or is signed for an account that exists but isn't the one in its path, the listener compares no signature, so its answer has no `AuthenticationErrorDetail`. `a_refusal_without_a_comparison_does_not_blame_the_signature` checks these.

One recorded answer differs on purpose. Azure answers that it encrypts each blob. Azure Double keeps blobs in memory and doesn't encrypt them, so it answers `false` in `x-ms-request-server-encrypted`, `x-ms-server-encrypted`, and a list's `ServerEncrypted`. The recording keeps Azure's `true`, the suite's [rules](../../../tests/acceptance/storage/blob/exchange-rules.json) name the difference, and the suite fails when Azure Double answers `true`. The [rules](../../../tests/acceptance/storage/javascript/exchange-rules.json) of the JavaScript suite name the same difference.

#### Answers Unresolved Against Azure

No recording holds Azure's answer to these requests, and no released client has shown it. Azure Double answers each as Azure answered the similar request that the last column names. The fields in the second column are unresolved.

| Request | Unresolved fields | Similar recorded request |
| --- | --- | --- |
| A queue name with characters that aren't allowed | The code `InvalidResourceName` and its message | A container name with such characters, `container-create-invalid-name` |
| A queue name of more than 63 characters | The code `OutOfRangeInput` and its message | A queue name of 2 characters |
| A query value that isn't an integer | The error body's `QueryParameterName`, `QueryParameterValue`, and `Reason` | A queue `visibilitytimeout` and `popreceipt` that Azure refused |
| A blob `maxresults` of 0 or less | `MinimumAllowed` and `MaximumAllowed`, which is Azure Double's own limit | A queue `numofmessages` that Azure refused |
| A blob signature for an account that doesn't exist | All. Azure has no address for such an account. | A signature that another key made |
| An expired blob signature in a container's address | Which of the two details Azure gives | A valid blob signature there |

#### Released Clients and Response Behaviors

The matrix above records the acceptance scenarios. This table records what released clients show about the response behaviors, at API version `2026-10-06`. No committed test runs these checks: they were run by hand against the built service. `Blobs` and `Queues` are `Azure.Storage.Blobs` 12.30.2 and `Azure.Storage.Queues` 12.28.2 for .NET, and `Python` is `azure-storage-blob` 12.31.1 with `azure-storage-queue` 12.18.2.

| Behavior | Client | Passed | Not shown by a released client |
| --- | --- | --- | --- |
| Request IDs | `Blobs`, `Queues` | Container and queue creation | The client ID limit |
| `Content-MD5` | `Blobs` | Upload, download, properties, list | None |
| Positive `timeout` | `Python` | Container and queue creation | Other values |
| Value out of range | `Queues` | `numofmessages`, `visibilitytimeout` | A non-integer |
| Shared access signature | `Queues` | `501` for a read | Support for it |
| `POST` | `Blobs` | `501` for a user delegation key | Other `POST` requests |

What a released client doesn't show has HTTP tests only, except support for queue signatures, which isn't emulated. The [JavaScript suite](#javascript-storage-tests) also checks returned request IDs and versions, and blob signatures. The .NET clients have no option that sends `timeout`. The sources are [Put Blob response headers](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#response) for request IDs and `Content-MD5`, the [Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-blob-service-operations) and [Queue](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-queue-service-operations) timeout pages, and the [common error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/common-rest-api-error-codes) for values out of range. [Azure's recorded answers](../../../tests/acceptance/storage/javascript/azure-exchanges.json) to `@azure/storage-queue` 12.32.0 hold `OutOfRangeQueryParameterValue` for `numofmessages`, and `InvalidQueryParameterValue` for `visibilitytimeout` and `popreceipt`. Refusing queue signatures and `POST` with `501` is Azure Double's own rule for what it doesn't emulate.

## Seed and inspect data

A test seeds blobs with the same requests the clients send. The demonstrations below run in Bash with `curl` against `azure-double start --seed tests/acceptance/storage/tenant.json --blob-port 7407` from the repository root, which loads the fictional tenant of the acceptance suite. Save the installation root with `azure-double certificate export > root.pem`, so that `curl` verifies the listeners' certificates. Set the listener addresses first; `ENDPOINT` is the path-style address of the account `contosophotos`:

```text
export ENDPOINT=http://localhost:7407/contosophotos
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
```

Get a Resource Manager token, create a resource group and a storage account, and keep the account's generated `key1` in `KEY`:

```console
$ TOKEN=$(curl -s --cacert root.pem -X POST "$AUTHORITY/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=22222222-2222-4222-8222-222222222222 -d client_secret=synthetic-client-secret -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
$ curl -s --cacert root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/photos?api-version=2024-11-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus"}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos","location":"westus","name":"photos","properties":{"provisioningState":"Succeeded"},"type":"Microsoft.Resources/resourceGroups"}
$ curl -s --cacert root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos/providers/Microsoft.Storage/storageAccounts/contosophotos?api-version=2026-09-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus","kind":"StorageV2","sku":{"name":"Standard_LRS"}}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos/providers/Microsoft.Storage/storageAccounts/contosophotos","kind":"StorageV2","location":"westus","name":"contosophotos","properties":{"primaryEndpoints":{},"primaryLocation":"westus","provisioningState":"Succeeded"},"sku":{"name":"Standard_LRS","tier":"Standard"},"type":"Microsoft.Storage/storageAccounts"}
$ KEY=$(curl -s --cacert root.pem -X POST "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos/providers/Microsoft.Storage/storageAccounts/contosophotos/listKeys?api-version=2026-09-01" -H "Authorization: Bearer $TOKEN" -H "Content-Length: 0" | sed 's/.*"key1","permissions":"FULL","value":"\([^"]*\)".*/\1/')
```

The `sign` function computes the [Shared Key signature](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) of a string to sign with `KEY`, using only Bash, `od`, and `sha256sum`. Create the container `vacation`, upload the block blob `beach.txt`, and read it back:

```console
$ sign() { local k i ip= op= h; k=$(printf %s "$KEY" | base64 -d | od -An -v -tx1 | tr -d ' \n'); for ((i=0; i<128; i+=2)); do ip+=$(printf '\\x%02x' $((0x${k:i:2} ^ 0x36))); op+=$(printf '\\x%02x' $((0x${k:i:2} ^ 0x5c))); done; h=$({ printf "$ip"; printf '%b' "$1"; } | sha256sum | sed 's/ .*//; s/../\\x&/g'); h=$({ printf "$op"; printf "$h"; } | sha256sum | sed 's/ .*//; s/../\\x&/g'); printf "$h" | base64; }
$ DATE=$(date -u '+%a, %d %b %Y %H:%M:%S GMT')
$ curl -s -X PUT "$ENDPOINT/vacation?restype=container" -H "x-ms-date: $DATE" -H "x-ms-version: 2026-10-06" -H "Content-Length: 0" -H "Authorization: SharedKey contosophotos:$(sign "PUT\n\n\n\n\n\n\n\n\n\n\n\nx-ms-date:$DATE\nx-ms-version:2026-10-06\n/contosophotos/contosophotos/vacation\nrestype:container")" -w '%{http_code}\n'
201
$ curl -s -X PUT "$ENDPOINT/vacation/beach.txt" -H "x-ms-blob-type: BlockBlob" -H "Content-Type: text/plain" -H "x-ms-date: $DATE" -H "x-ms-version: 2026-10-06" --data-binary "Fictional beach photo notes" -H "Authorization: SharedKey contosophotos:$(sign "PUT\n\n\n27\n\ntext/plain\n\n\n\n\n\n\nx-ms-blob-type:BlockBlob\nx-ms-date:$DATE\nx-ms-version:2026-10-06\n/contosophotos/contosophotos/vacation/beach.txt")" -w '%{http_code}\n'
201
$ curl -s -X GET "$ENDPOINT/vacation/beach.txt" -H "x-ms-date: $DATE" -H "x-ms-version: 2026-10-06" -H "Authorization: SharedKey contosophotos:$(sign "GET\n\n\n\n\n\n\n\n\n\n\n\nx-ms-date:$DATE\nx-ms-version:2026-10-06\n/contosophotos/contosophotos/vacation/beach.txt")" -w '\n'
Fictional beach photo notes
```

## Differences from Azure

- The Blob Storage listener answers a page blob upload, an append blob, a lease, a tier, or a tag request with `501 NotImplemented`, as [Use Blob Storage in Azure Double](#use-blob-storage-in-azure-double) lists. Azure Double has no Azure Files listener.

## Use Queue Storage in Azure Double

Start Azure Double with the [`--queue-port` option](../../start-azure-double.md#default-ports), for example `azure-double start --queue-port 7406`. [Sign in with the Azure CLI](../../clients/azure-cli.md#sign-in), [create a resource group](../arm/README.md#create-and-read-resource-groups), and create a storage account in it through Resource Manager, as you would in Azure:

```sh
az group create --name queues --location westus
az storage account create --name contosoqueues --resource-group queues
az storage account keys list --account-name contosoqueues --resource-group queues
```

Creating an account generates two keys, `key1` and `key2`, each 64 random bytes (512 bits) as base64, as Azure [generates two 512-bit access keys](https://learn.microsoft.com/en-us/azure/storage/common/storage-account-keys-manage) for a storage account. Azure Double builds in no account or key, and reads none from its environment or startup options. Accounts and keys last until the process exits.

The account's `primaryEndpoints.queue` is its path-style Queue Storage address. Give the client a connection string with that address and either key:

```text
DefaultEndpointsProtocol=http;AccountName=contosoqueues;AccountKey=<key1 or key2>;QueueEndpoint=http://127.0.0.1:7406/contosoqueues
```

Build the string yourself: `az storage account show-connection-string` needs a storage DNS suffix, which the registered cloud doesn't have. The `az storage queue` and `az storage message` commands of Azure CLI 2.94.1 send another `x-ms-version` and get `501 NotImplemented`, so send queue requests with the SDK below.

A request for an account that wasn't created, or signed with another key, gets `403 AuthenticationFailed`. Its `AuthenticationErrorDetail` quotes the signature and the string that the listener signed, or says "Cannot find the claimed account" when the signature names an account that doesn't exist. A request without an `Authorization` header gets `401 NoAuthenticationInformation`. A real Azure storage account answered `@azure/storage-blob` 12.34.0 and `@azure/storage-queue` 12.32.0 with that code, a `WWW-Authenticate` header for signing in with Microsoft Entra ID, and a message that refers to the header. When the account's creator signed in to a tenant, Azure Double sends the same message and the header `Bearer authorization_uri=<authority>/<tenant>/oauth2/authorize resource_id=https://storage.azure.com`, with its own sign-in address and that tenant. For any other account it sends no such header, and its own message says to sign the request with Shared Key. Azure Double doesn't accept a Microsoft Entra ID token for Storage in either case. Each account has its own queues. Never use an Azure account key.

The listener verifies [Shared Key requests](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) without contacting Azure. It keeps queues and messages in memory until the process exits. It supports the requests sent by `Azure.Storage.Queues` 12.28.2 with `Azure.Storage.Common` 12.29.1 at API version `2026-10-06`, which that client sends by default as `QueueClientOptions.ServiceVersion.V2026_10_06`. It also accepts `2026-04-06`, which the JavaScript `@azure/storage-queue` 12.32.0 sends. The [pinned Queue Storage REST specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json), version `2026-04-06`, describes the operation shapes. A request with another `x-ms-version`, or for an operation the table below lists as not implemented, gets `501 NotImplemented` with a message that gives the supported versions or the request's method and path, without its query string. Azure refuses a request whose `x-ms-date` is more than 15 minutes from its own time. Azure Double checks only that the date is valid, because clients sign with the host's time while tests move service time. Each answer the service itself gives has its own `x-ms-request-id`, and returns an `x-ms-client-request-id` of at most 1,024 visible ASCII characters, as the [Create Queue response headers](https://learn.microsoft.com/en-us/rest/api/storageservices/create-queue4#response) describe. Answers the server gives before the service sees the request, such as `413` for a large upload, have neither. The service's own answer to a request at an accepted version also returns that `x-ms-version`, the version that ran the request, as the [Put Message response headers](https://learn.microsoft.com/en-us/rest/api/storageservices/put-message#response) describe. A positive integer server `timeout`, as for [Queue Storage](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-queue-service-operations) or [Blob Storage](https://learn.microsoft.com/en-us/rest/api/storageservices/setting-timeouts-for-blob-service-operations), is accepted and changes nothing, because Azure Double answers at once. Another value gets `501 NotImplemented`, and so does a request with a shared access signature instead of an `Authorization` header.

Message visibility and expiration follow [service time](../../management.md#service-time). [Put Message](https://learn.microsoft.com/en-us/rest/api/storageservices/put-message#uri-parameters) accepts `messagettl=-1` for a message that never expires. Azure Double reports its expiration as the last second of the year 9999, as a real Azure storage account did for `@azure/storage-queue` 12.32.0 at `x-ms-version` `2026-04-06`. That date is not a deadline: the message stays in the queue when service time reaches it. A receive or update whose visibility timeout would end after that second gets `400 InvalidInput`, for any message. A receive hides the message and changes its dequeue count and pop receipt. A peek leaves those fields unchanged. Updating a message changes its pop receipt and the next time it becomes visible. Use the current pop receipt to delete or update it. A `numofmessages`, `messagettl`, or `visibilitytimeout` outside its range gets `400 OutOfRangeQueryParameterValue`, and one that isn't an integer gets `400 InvalidQueryParameterValue`, as the [common error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/common-rest-api-error-codes) name them. The body names the parameter and its value, and for a value outside its range the smallest and largest value allowed. A message sent with a `visibilitytimeout` that isn't less than its `messagettl` gets `400 InvalidQueryParameterValue` with the reason. As in Azure, [Put Message](https://learn.microsoft.com/en-us/rest/api/storageservices/put-message) and [Update Message](https://learn.microsoft.com/en-us/rest/api/storageservices/update-message) refuse a message larger than 64 KiB with `400 MessageTooLarge`, one of the [Queue Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/queue-service-error-codes). Azure Double counts the message text's UTF-8 bytes, so a message of exactly 65,536 bytes is accepted, and a refused update leaves the message unchanged. Delete Message and Update Message with an older receipt of an existing message get `404 MessageNotFound`, as the [Delete Message](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-message2) page says and as a real Azure storage account answered `@azure/storage-queue` 12.32.0 at `x-ms-version` `2026-04-06`. The [Queue Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/queue-service-error-codes) also list `400 PopReceiptMismatch`, which that run did not get. [Azurite answers it](https://github.com/Azure/Azurite/issues/2955). A delete or update of a message with a `popreceipt` that isn't Base64 text gets `400 InvalidQueryParameterValue`, and the body gives the parameter `popreceipt`. Base64 text of any length that the service didn't give for the message gets `404 MessageNotFound`. An update without `visibilitytimeout`, which [Update Message](https://learn.microsoft.com/en-us/rest/api/storageservices/update-message#uri-parameters) requires, gets `400 MissingRequiredQueryParameter`.

Each answer in an acceptance scenario has the headers and the body of [Azure's recorded answer](../../../tests/acceptance/storage/azure-exchanges.json), and the [acceptance suite](../../../tests/acceptance/storage/README.md) compares them. An answer has the `Server` header `Windows-Azure-Queue/1.0 Microsoft-HTTPAPI/2.0`, and a successful answer to a `GET` has `Cache-Control: no-cache`. A body starts with a byte order mark and an XML declaration. A list of queues or messages is sent in chunks, the `ServiceEndpoint` of a list of queues is the address the client used, and a list without items or a message without text is one empty element, such as `<QueueMessagesList />` or `<MessageText />`. An error's message ends with the request's ID and the service's time. A queue name shorter than 3 or longer than 63 characters gets `400 OutOfRangeInput`, and another invalid name gets `400 InvalidResourceName` with Azure's message, "The specifed resource name contains invalid characters."

## Use Blob Storage in Azure Double

Start Azure Double with the [`--blob-port` option](../../start-azure-double.md#default-ports), for example `azure-double start --blob-port 7407`, and create a storage account through Resource Manager as for [Queue Storage](#use-queue-storage-in-azure-double). Give the client a connection string with the account's path-style Blob Storage address and either key:

```text
DefaultEndpointsProtocol=http;AccountName=contosoblobs;AccountKey=<key1 or key2>;BlobEndpoint=http://127.0.0.1:7407/contosoblobs
```

The listener verifies [Shared Key requests](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) without contacting Azure, and keeps containers and blobs in memory until the process exits. A request for an account that wasn't created, or signed with another key, gets `403 AuthenticationFailed`. It supports the requests sent by `Azure.Storage.Blobs` 12.30.2 with `Azure.Storage.Common` 12.29.1 at API version `2026-10-06`, and it also accepts `2026-02-06`, which `@azure/storage-blob` 12.31.0 sends. The [pinned Blob Storage REST specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/Microsoft.BlobStorage/stable/2026-04-06/blob.json), version `2026-04-06`, describes the operation shapes. A request with another `x-ms-version`, or for an operation the table below lists as not implemented, gets `501 NotImplemented`. An answer to a request at an accepted version returns it as `x-ms-version`, as the [Put Blob response headers](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#response) describe. Requests without an `Authorization` header, request IDs, and `timeout` behave as for [Queue Storage](#use-queue-storage-in-azure-double). A request can carry a [shared access signature](#use-a-shared-access-signature) instead of that header.

It creates, lists, and deletes containers, and uploads, downloads, reads the properties of, lists, and deletes block blobs. It also makes a blob [from blocks](#upload-a-blob-in-blocks). These follow the [Blob Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-error-codes):

- Creating a container that exists gets `409 ContainerAlreadyExists`, and an invalid [container name](https://learn.microsoft.com/en-us/rest/api/storageservices/naming-and-referencing-containers--blobs--and-metadata#container-names) gets `400 InvalidResourceName`.
- A request for a missing container gets `404 ContainerNotFound`, and for a missing blob `404 BlobNotFound`. Deleting a container deletes its blobs.
- An upload replaces an existing blob and changes its ETag. An upload with `If-None-Match: *`, which the client sends when it shouldn't overwrite, gets `409 BlobAlreadyExists` for an existing blob.
- A list takes `prefix`, `marker`, and `maxresults`, and returns names in order. A `maxresults` of zero or less gets `400 OutOfRangeQueryParameterValue`, and one that isn't an integer gets `400 InvalidQueryParameterValue`, both from the [common error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/common-rest-api-error-codes).

Container metadata and public access, page and append blobs, ranges, copies, conditional requests other than `If-None-Match: *`, leases, tiers, tags, checksums, encryption scopes, and content properties other than the content type get `501 NotImplemented`. A client call that sends a range to download a whole blob gets `501` too, so download with `DownloadContent`. A blob keeps the `x-ms-meta-*` metadata of its upload. It also keeps the MD5 of its content, which the upload, a download, a properties read, and List Blobs return as `Content-MD5`, as [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob) documents. An upload that sends its own `Content-MD5` gets `501 NotImplemented`. An upload larger than 256 MiB gets `413`, the [body limit](../../providers.md#body-limit) that Azure Double sets for a request to a blob. `@azure/storage-blob` sends up to that size in one request by default. Azure [accepts up to 5,000 MiB](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#remarks). A blob name with a control character, which Azure [doesn't allow](https://learn.microsoft.com/en-us/rest/api/storageservices/naming-and-referencing-containers--blobs--and-metadata#blob-names), gets `501 NotImplemented`, and so does a `prefix` with a control character, or a `marker` with a control character, U+FFFE, or U+FFFF. A list returns a name or `prefix` with U+FFFE or U+FFFF percent-encoded and marked `Encoded="true"`, and the client decodes names. Each answer in an acceptance scenario has the headers and the body of [Azure's recorded answer](../../../tests/acceptance/storage/blob/azure-exchanges.json), and the [acceptance suite](../../../tests/acceptance/storage/blob/README.md) compares them. So an answer also has values for features that Azure Double doesn't emulate, as a new Azure account answers them: a blob and a container report no lease, a blob reports the `Hot` access tier, an upload answers the CRC64 of its content, and a delete answers `x-ms-delete-type-permanent: true`. An error's message ends with the request's ID and the service's time, and a refused signature quotes the signature and the string that the listener signed, with [secrets redacted](#answers-in-azures-recorded-form). A list is sent in chunks, and its `ServiceEndpoint` is the address the client used. Two differences remain. Azure answers that it encrypts each blob, and Azure Double answers `false`, because it keeps blobs in memory and doesn't encrypt them. Azure answers a `HEAD` request for a missing blob with `Transfer-Encoding: chunked`, and Azure Double sends no such header. The recording has no `Transfer-Encoding` header, so the suite compares only the first. A blob name has at most four `/`-separated segments; a deeper name gets `501 NotImplemented`.

### Upload a Blob in Blocks

A released client uploads a large blob in blocks. [Put Block](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block) stages each block under an ID, and [Put Block List](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block-list) names the blocks that make the blob, in order. Azure Double answers as Azure answered `@azure/storage-blob` 12.34.0:

- A staged block isn't part of the blob. Until the first commit, a download gets `404 BlobNotFound` and a list leaves the blob out.
- A commit replaces the blob's content, content type, and metadata, and drops every staged block. It sets the content type from `x-ms-blob-content-type`. The blob has no `Content-MD5`.
- A list can name staged blocks and blocks of the blob's last commit, and can name one more than once. A staged block replaces a committed one with the same ID. An empty list makes an empty blob.
- An ID is Base64 text for at most 64 bytes. All staged blocks of a blob have IDs of one length, and another length gets `400 InvalidBlobOrBlock`.
- A list that names an unknown block gets `400 InvalidBlockList`, and the staged blocks stay. When no block is staged and the blob came from a single upload, the answer is `400 InvalidBlobOrBlock`.
- A single upload to the blob or its deletion also drops the staged blocks.

Azure Double doesn't emulate Get Block List, a block from a URL, a checksum sent with a block or a list, or anything in a list but `Latest` elements. These get `501 NotImplemented`, and so does a list of more than 50,000 blocks, which Azure refuses. A block larger than 256 MiB gets `413`, as a [single upload](#use-blob-storage-in-azure-double) does. Azure [accepts blocks of up to 4,000 MiB](https://learn.microsoft.com/en-us/rest/api/storageservices/put-block#remarks). Azure also limits a blob to 100,000 uncommitted blocks and removes them after a week. Azure Double does neither. It keeps the whole committed blob in memory, and a block that a list names more than once takes memory each time.

### Use a Shared Access Signature

A [service shared access signature](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas) is an address that lets a client use one blob or one container without the account key. Make it with a released client and either key of the account, such as with `generateBlobSASQueryParameters` of `@azure/storage-blob`. Azure Double checks the signature, its times, and its permissions, and reads the time from its [service clock](../../cli.md#control-the-service-time). A request that it accepts gets the same answer as with Shared Key.

| Operation | Permission |
| --- | --- |
| Download a blob or read its properties | `r` |
| Upload a new blob, or stage or commit its blocks | `c` or `w` |
| Replace a blob, or stage or commit blocks for one that exists | `w` |
| Delete a blob | `d` |
| List a container's blobs | `l`, in a signature for the container |
| Create or delete a container, or list containers | No service signature allows it |

Azure Double reads the fields `sv`, `sr`, `sp`, `st`, `se`, and `sig`. `sv` must be `2026-02-06` or `2026-10-06`, `sr` must be `b` or `c`, and the times must have the form `2026-01-02T03:04:05Z` and be in 1970 or later. A request without an `x-ms-version` header uses [the version in `sv`](https://learn.microsoft.com/en-us/rest/api/storageservices/versioning-for-the-azure-storage-services), so a plain HTTP client can use the address. In a signature whose `sv` is `2026-02-06`, `c` doesn't stage or commit blocks, because Azure [added that in `2026-04-06`](https://learn.microsoft.com/en-us/rest/api/storageservices/version-2026-04-06). Every other signature gets `501 NotImplemented`: an account signature, a user delegation signature, and one with a stored access policy, an IP range, a protocol, an encryption scope, or response headers. Listing containers needs an account signature, so it gets `501` too. Queue and Table Storage accept no signature.

The refusals are as [Azure's recorded answers](../../../tests/acceptance/storage/javascript/azure-exchanges.json) to `@azure/storage-blob` 12.34.0 and 12.31.0. Azure checks the times before the signature, so an expired signature that a wrong key made is refused as expired.

## Use Table Storage in Azure Double

The Table Storage listener is off by default. Add `--table-origin https://localhost:7410` to `azure-double start` to enable HTTPS, or `--table-port 7410` to enable plain HTTP. Use HTTPS with `@azure/data-tables` and trust the [installation root](../../cli.md#manage-the-installation-root) in the Node.js process with `NODE_EXTRA_CA_CERTS`. The management commands identify the listener as `table`; it appears as Azure Table Storage in the portal.

Create a `StorageV2` account through local Resource Manager at `api-version=2026-09-01` using [StorageAccounts_Create](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/create?view=rest-storagerp-2026-09-01#endpoints). When the Table listener is enabled, the create response's `properties.primaryEndpoints.table` points to the account path on that listener, such as `https://localhost:7410/contosoorchard/`. Read either key through [StorageAccounts_ListKeys](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/list-keys?view=rest-storagerp-2026-09-01), and pass the endpoint and an `AzureNamedKeyCredential` made with the account name and key to `TableServiceClient` or `TableClient`. Requests use [Shared Key Lite](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key#shared-key-lite-and-table-service-format-for-2009-09-19-and-later); a key from a different account gets `403 AuthenticationFailed`.

When the Table listener is disabled, Resource Manager omits `properties.primaryEndpoints.table` from the account response. A table list returns at most 1,000 tables; a larger collection gets `501 NotImplemented` because continuation is not emulated, without changing the collection. Partition and row keys have at most 1,024 characters and cannot contain `/`, `\`, `#`, `?`, or control characters U+0000 through U+001F and U+007F through U+009F, as the [Table service data model](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#characters-disallowed-in-key-fields) specifies. An insert with an invalid key returns `400 InvalidInput`. A string property holds at most 64 KiB of UTF-16, which is 32,768 code units, and an entity holds at most 252 custom properties besides `PartitionKey`, `RowKey`, and `Timestamp`, as the [property limitations](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#property-limitations) and [property types](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#property-types) say. A character outside the Basic Multilingual Plane takes two code units. A longer string returns `400 PropertyValueTooLarge` and more properties return `400 TooManyProperties`, the codes in the [Table Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-error-codes). A refused insert stores no entity. Entity deletion accepts a matching ETag or `If-Match: *` for unconditional deletion, which the SDK sends when no explicit ETag is supplied.

The listener implements these requests at `x-ms-version: 2019-02-02`, the default in `@azure/data-tables` 13.3.2. Prepend `/{account}` to each path.

| Operation | Method and path |
| --- | --- |
| [Create Table](https://learn.microsoft.com/en-us/rest/api/storageservices/create-table) | `POST /Tables` |
| [Query Tables](https://learn.microsoft.com/en-us/rest/api/storageservices/query-tables) | `GET /Tables` |
| [Delete Table](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-table) | `DELETE /Tables('{table}')` |
| [Insert Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/insert-entity) with `Prefer: return-no-content` | `POST /{table}` |
| [Get Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/query-entities) | `GET /{table}(PartitionKey='{partitionKey}',RowKey='{rowKey}')` |
| [Delete Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1) | `DELETE /{table}(PartitionKey='{partitionKey}',RowKey='{rowKey}')` |

Tables and entities live in memory and are isolated by account. An entity stores string and Boolean properties and has an opaque ETag. For point requests, the client doubles apostrophes in the partition and row keys, as the [released client's OData helper](https://github.com/Azure/azure-sdk-for-js/blob/659538c762dbfe16b228bb5f5170927e4445ee6a/sdk/tables/data-tables/src/odata.ts) shows. A point read of a missing entity returns `404 EntityNotFound`, a duplicate insert returns `409 EntityAlreadyExists`, and a delete with a nonmatching ETag returns `412 UpdateConditionNotSatisfied`, as listed in the [Table Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-error-codes). The exact Azure error envelope with this SDK version is unverified. Filters, pagination, entity scans, updates, upserts, batches, SAS, and Microsoft Entra ID authentication on the Table listener are not emulated.

### Native Table Storage Differences

The native listener implements the six operations above. Its scope is smaller than Azure Storage and Azurite's Table preview. The [Table service REST API](https://learn.microsoft.com/en-us/rest/api/storageservices/table-service-rest-api) describes Azure's surface; [Azurite's published support matrix](https://github.com/Azure/Azurite/blob/b84d407df0df5901a4ab8cb2141db6bbde408d8d/README.md#support-matrix) describes its Table preview, including its own limitations.

| Feature | Azure Storage | Azurite Table Preview | Native Azure Double |
| --- | --- | --- | --- |
| Table and point-entity creation, reads, and deletion | REST operations | Listed as supported | Six operations above |
| Entity queries | Filters, scans, and projection | Query Entities; complex conditions are limited | Point reads only; queries are refused |
| Entity updates and merges | Update and Merge Entity | Both listed as supported | Refused |
| Entity batches | Entity group transactions | Batch API; transaction limitations listed | Refused |
| Data-plane authentication | Shared Key/Lite, SAS, and Microsoft Entra ID | Shared Key, Shared Key Lite, SAS, and basic OAuth over HTTPS | Shared Key Lite only |
| REST versions | Released API versions | `2026-06-06` baseline; older versions use its behavior | `2019-02-02` only |
| Service properties, table access policies, and statistics | REST operations | Listed as unsupported or limited | Refused |
| Persistence | Cloud storage | Disk by default; optional in-memory storage | Memory until the process exits |

The native listener also lacks Azure's continuation tokens: a table list above 1,000 tables returns `501 NotImplemented`, and entity pagination is refused. It accepts only string and Boolean entity properties; Azure also defines binary, date/time, floating-point, GUID, and integer types in the [Table service data model](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#property-types). Azurite's pagination and property-type parity are not verified by this build.

Azure limits the combined size of an entity's properties to 1 MiB and a property name to 255 characters. The native listener does not enforce those two limits. Table names retain their creation spelling; table lookup is case-insensitive, as Azure's [table naming rules](https://learn.microsoft.com/en-us/rest/api/storageservices/understanding-the-table-service-data-model#table-names) require. Azure error envelopes, persistence, and production-scale behavior are not verified by the local acceptance suite.

Measure the six native request paths with [`cargo xtask bench --table --samples 100`](../../xtask.md#cargo-xtask-bench). The benchmark uses signed HTTP requests against the built executable; it does not compare performance with Azure or Azurite, include SDK or TLS costs, or establish a Table-specific budget.

Tables and entities belong to the account incarnation, just like Blob and Queue data. Repeating a Resource Manager create preserves the keys and Table contents. Deleting and recreating the account gives it new keys and an empty table collection; old clients cannot authenticate, while other accounts retain their entities. The opt-in listener defaults to HTTP, and an HTTPS `--table-origin` enables certificate-validated clients.

The [JavaScript acceptance suite](../../../tests/acceptance/storage/javascript/README.md#table-storage) exercises the following behavior with `@azure/data-tables` 13.3.2 over certificate-validated HTTPS. The locked cases are in [the suite's specification pack](../../../tests/acceptance/storage/javascript/pack.json).

| Behavior | Local Acceptance Scenario | Azure Contract |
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

The executable ARM test [`an_account_omits_the_table_endpoint_when_the_listener_is_disabled`](../../../crates/azure-double/tests/storage/queue.rs) covers endpoint omission when Table is off, against the [Storage Accounts - Create contract](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/create?view=rest-storagerp-2026-09-01#endpoints).

The table below gives the results of curl 8.11.1 runs over HTTPS, with certificate validation against the installation root. The runs used a build of commit `9a7537c3d`, not `main`. The [plain HTTP tests](../../../crates/azure-double/tests/storage/table.rs) exercise the same server behavior.

| Behavior | Local Result | Azure Contract |
| --- | --- | --- |
| Insert properties with matching `Edm.String` and `Edm.Boolean` annotations | `204`; both values read back unchanged | [JSON property types](https://learn.microsoft.com/en-us/rest/api/storageservices/payload-format-for-table-service-operations#property-types-in-a-json-feed) |
| Refuse a mismatched annotation or one without its property | `501 NotImplemented`; a point read returns `404 EntityNotFound` | [JSON property types](https://learn.microsoft.com/en-us/rest/api/storageservices/payload-format-for-table-service-operations#property-types-in-a-json-feed) |
| Delete without the required `If-Match` header | `400 MissingRequiredHeader`; the entity and ETag stay unchanged | [Delete Entity](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-entity1#remarks) |

Azure Double does not emulate invalid annotation handling beyond this refusal. The generated [operations table](#full-storage-operation-reference) covers Blob and Queue Storage. The Storage registry's REST specification pin does not contain a Table service specification. No run against Azure verifies the Table scenarios.

## JavaScript Storage Tests

Azure Double runs tests ported from Azurite's Blob and Queue Storage tests with the JavaScript Storage libraries, and its own tests of shared access signatures and blocks. The [suite's guide](../../../tests/acceptance/storage/javascript/README.md) says which tests it holds and how to run them.

## GitHub Actions Artifacts

`@actions/artifact` 6.3.1, the client behind GitHub's `upload-artifact` and `download-artifact` actions, works with Azure Double's Blob Storage. It [uploads in blocks](#upload-a-blob-in-blocks) and downloads through [signed addresses](#use-a-shared-access-signature) that a service of GitHub's gives it. Azure Double doesn't emulate that service, so the [suite](../../../tests/acceptance/storage/artifact/README.md) runs a small server in its place. The suite has no run against Azure. The [JavaScript suite](#javascript-storage-tests) compares the signature and block requests with Azure's recorded answers.

## GitHub Actions Cache

`@actions/cache` 6.3.0, the client behind GitHub's `cache` action, works with Azure Double's Blob Storage. It uploads an archive of up to 128 MiB in one request and a larger one [in blocks](#upload-a-blob-in-blocks), and downloads it through a [signed address](#use-a-shared-access-signature) that a service of GitHub's gives it. Azure Double doesn't emulate that service, so the [suite](../../../tests/acceptance/storage/cache/README.md) runs a small server in its place. At an address whose host ends in `.blob.core.windows.net`, the client downloads with ranged reads instead, which Azure Double doesn't emulate. The suite has no run against Azure. The [JavaScript suite](#javascript-storage-tests) compares the signature, upload, and block requests with Azure's recorded answers.

## Storage Accounts

Resource Manager checks names, creates or updates accounts, reads and deletes accounts, and lists their keys at `api-version=2026-09-01`. An account is a `StorageV2` account with a standard SKU. A create request takes `location`, `kind`, `sku.name`, `tags`, and the platform-managed `properties.encryption` that the Azure CLI sends. Any other property, kind or SKU gets `501 NotImplemented` with a message that names it. Creating an account that exists in the same resource group updates its SKU and tags and keeps its keys, queues, containers, and blobs. `tags` is an object of string values, as for any [Azure resource tag](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/tag-resources), and another value gets `400 InvalidRequestContent`. So does a body that isn't a JSON object, a `location`, `kind` or `sku.name` that is missing or isn't a string, an empty `location`, or `properties` that aren't an object. A name check gets the same error without the strings `name` and `type`, or for another resource type.

Read an account with `GET` on its Resource Manager ID. The response gives the same identity, location, kind, SKU, tags, provisioning state, primary location, and local endpoints as the last successful `PUT`. It excludes account keys; use `listKeys` to get them. A missing account returns `404 ResourceNotFound` even when its group exists. Query parameters other than `api-version`, including `$expand=geoReplicationStats` and `$expand=blobRestoreStatus`, return `501 NotImplemented` with the parameter named rather than claiming expansion support.

Delete an account with `DELETE` on the same ID. The response is `200` when it removes an account and `204` when the account is already absent. Deleting an account releases its name and its hold on the resource group. A new account with the same name has new keys and starts with no Blob or Queue data. Other accounts keep their keys and data. Delete the account before [deleting its resource group](../arm/README.md#delete-resource-groups).

Use the [local Azure CLI routing and certificate setup](../../cli.md#run-a-client-scenario) for the account lifecycle. The [CLI and Python acceptance driver](../../../tests/acceptance/storage/lifecycle/run.py) uses a private Azure CLI profile, explicit cloud endpoints with `--skip-endpoint-discovery`, and the installation root for HTTPS. The [.NET acceptance driver](../../../tests/acceptance/storage/blob/Program.cs) also checks the lifecycle with the default Storage API version and `ArmClientOptions.Environment` set to the local HTTPS Resource Manager endpoint. Account listing has a separate [suite](#account-listing); PATCH updates are outside this lifecycle.

Storage account reads and deletes pass through the Resource Manager authorization gate. The default gate does not evaluate Azure role assignments, so this lifecycle does not cover denial based on an account-scoped role.

The lifecycle suite pins Azure CLI and `azure-cli-core` 2.94.1, `azure-mgmt-storage` 25.3.0, and `Azure.ResourceManager.Storage` 1.9.0. Run the nine supported regressions with `cargo xtask acceptance-suite storage/lifecycle`; passing them does not complete the factory gate. The separate [locked suite](../../../tests/acceptance/storage/lifecycle/locked.toml) keeps all ten required executable cases and remains incomplete while principal-specific denial is unsupported. The [guide](../../../tests/acceptance/storage/lifecycle/README.md) describes both suites, the hermetic boundary, and unsupported cases.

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

### Account Listing

Use `az storage account list` for the selected subscription, or add `--resource-group <group>` to restrict it to one resource group. Group names are case-insensitive. Both REST list operations return `200` and a `value` array with the same supported fields as account GET: resource ID, name, type, location, kind, SKU, tags, provisioning state, primary location, and primary endpoints. An empty list returns `{"value":[]}`. The tested collections fit on a single page; compare membership without assuming an order. Lists leave out keys; use `listKeys` separately when your test needs a Shared Key.

A repeated create request updates the current account document and keeps its keys and existing Blob and Queue data. Deleting the account removes it from both lists. Recreating the same name returns one document at the same resource ID with the new properties and fresh keys. Delete the account before [deleting its resource group](../arm/README.md#delete-resource-groups).

Both collection routes are defined by the pinned [Storage Accounts REST specification](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/storage/resource-manager/Microsoft.Storage/Storage/stable/2026-09-01/openapi.json) at `api-version=2026-09-01`: `GET /subscriptions/{subscriptionId}/providers/Microsoft.Storage/storageAccounts` and `GET /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts`.

Run the separate nine-case locked suite with `cargo xtask acceptance-suite storage/listing`. It uses Azure CLI and `azure-cli-core` 2.94.1, `azure-mgmt-storage` 25.3.0, and `azure-core` 1.39.0 from the pinned official Azure CLI image. The suite controls its fictional tenants and subscriptions, checks membership without ordering assumptions, and keeps TLS verification enabled. The repeat-PUT case uses the Shared Key policy already shipped in that image to verify preserved Blob and Queue contents. [The suite guide](../../../tests/acceptance/storage/listing/README.md) explains the local green and closed-connection control checks.

| Behavior | Status | Evidence or Reason |
| --- | --- | --- |
| `cli-scoped-storage-account-documents` | Supported | azure-cli 2.94.1; [Details](#listing-coverage-details) |
| `cli-empty-storage-account-collections` | Supported | azure-cli 2.94.1; [Details](#listing-coverage-details) |
| `cli-list-after-storage-account-delete-and-recreate` | Supported | azure-cli 2.94.1; [Details](#listing-coverage-details) |
| `sdk-list-after-repeat-storage-account-put` | Supported | azure-mgmt-storage 25.3.0; [Details](#listing-coverage-details) |
| `cli-rest-storage-account-list-wire` | Supported | azure-cli 2.94.1; [Details](#listing-coverage-details) |
| `cli-core-raw-storage-account-list-wire` | Supported | azure-cli-core 2.94.1; [Details](#listing-coverage-details) |
| `cli-core-managed-storage-account-list-lifecycle` | Supported | azure-cli-core 2.94.1; [Details](#listing-coverage-details) |
| `azure-core-pipeline-storage-account-list-lifecycle` | Supported | azure-core 1.39.0; [Details](#listing-coverage-details) |
| `cli-unauthenticated-storage-listing-gate` | Supported | azure-cli 2.94.1; [Details](#listing-coverage-details) |

#### Listing Coverage Details

| Behavior | What the test checks |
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

Azure validation remains open. The missing-header case shows the existing Resource Manager gate, not account-level role enforcement or an insufficient-claims challenge. Pagination fixtures, PATCH, new data-plane operations, and per-principal role assignment evaluation are outside this listing slice. The original incomplete lifecycle gate remains unchanged.

### Account Metadata Updates

Use `StorageAccounts_Update` at `api-version=2026-09-01` to replace or clear an account's tags and switch between `Standard_LRS` and `Standard_GRS`. PATCH preserves omitted fields, account keys, and existing Blob and Queue contents. Account GET and both lists show the updated document. [Account Metadata Updates](account-updates.md) describes the request limits, client commands, and separate 13-case suite.
