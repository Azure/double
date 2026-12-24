# Azure Storage

Use the Azure Double [Queue Storage](https://learn.microsoft.com/en-us/azure/storage/queues/storage-queues-introduction) listener for local queue tests.

## Use Queue Storage in Azure Double

Start Azure Double with the [`--queue-port` option](../../start-azure-double.md#default-ports), for example `azure-double start --queue-port 7406`. [Sign in with the Azure CLI](../arm/README.md#sign-in-with-the-azure-cli), [create a resource group](../arm/README.md#create-and-read-resource-groups), and create a storage account in it through Resource Manager, as you would in Azure:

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

A request for an account that wasn't created, or signed with another key, gets `403 AuthenticationFailed`. Each account has its own queues. Never use an Azure account key.

The listener verifies [Shared Key requests](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) without contacting Azure. It keeps queues and messages in memory until the process exits. It supports the requests sent by `Azure.Storage.Queues` 12.28.2 with `Azure.Storage.Common` 12.29.1 at API version `2026-10-06`, which that client sends by default as `QueueClientOptions.ServiceVersion.V2026_10_06`. The [pinned Queue Storage REST specification](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json), version `2026-04-06`, describes the operation shapes. A request with another `x-ms-version`, or for an operation the table below lists as not implemented, gets `501 NotImplemented` with a message that gives the supported version or the request's method and path, without its query string. Azure refuses a request whose `x-ms-date` is more than 15 minutes from its own time. Azure Double checks only that the date is valid, because clients sign with the host's time while tests move service time.

Message visibility and expiration follow [service time](../../management.md#service-time). A receive hides the message and changes its dequeue count and pop receipt. A peek leaves those fields unchanged. Updating a message changes its pop receipt and the next time it becomes visible. Use the current pop receipt to delete or update it. As in Azure, [Put Message](https://learn.microsoft.com/en-us/rest/api/storageservices/put-message) and [Update Message](https://learn.microsoft.com/en-us/rest/api/storageservices/update-message) refuse a message larger than 64 KiB with `400 MessageTooLarge`, one of the [Queue Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/queue-service-error-codes). Azure Double counts the message text's UTF-8 bytes, so a message of exactly 65,536 bytes is accepted, and a refused update leaves the message unchanged. Delete Message and Update Message with an older receipt of an existing message get `400 PopReceiptMismatch`, the code the [Queue Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/queue-service-error-codes) list for it. The [Delete Message](https://learn.microsoft.com/en-us/rest/api/storageservices/delete-message2) and [Get Messages](https://learn.microsoft.com/en-us/rest/api/storageservices/get-messages) pages say `404` instead. Azure Double follows the error code list, as Azurite 3.38.0 does, and no run against a real Azure account verifies the answer. An update without `visibilitytimeout`, which [Update Message](https://learn.microsoft.com/en-us/rest/api/storageservices/update-message#uri-parameters) requires, gets `400 MissingRequiredQueryParameter`.

## Storage Accounts

Resource Manager serves three operations on `Microsoft.Storage/storageAccounts` at `api-version=2026-09-01`, the version that Azure CLI 2.94.1 and `Azure.ResourceManager.Storage` 1.9.0 send: check a name, create or update an account, and list its keys. An account is a `StorageV2` account with a standard SKU. A create request takes `location`, `kind`, `sku.name`, `tags`, and the platform-managed `properties.encryption` that the Azure CLI sends. Any other property, kind or SKU gets `501 NotImplemented` with a message that names it. Creating an account that exists in the same resource group updates its SKU and tags and keeps its keys and queues. `tags` is an object of string values, as for any [Azure resource tag](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/tag-resources), and another value gets `400 InvalidRequestContent`.

An account can't be read back, listed or deleted, so a resource group that holds one can't be deleted either. Restart Azure Double to remove accounts.

<!-- operations:start -->
Azure Double implements 11 of 17 operations of Azure Queue Storage 2026-10-06, from [azure-rest-api-specs at a0af72e](https://github.com/Azure/azure-rest-api-specs/tree/a0af72e72c4467678f58e404670c18a3f00ce2e1).

| Operation | Method and path | Status | Covering test |
| --- | --- | --- | --- |
| [Queue_Create](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L57) | `PUT /` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_Delete](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L159) | `DELETE /` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_ReceiveMessages](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L231) | `GET /messages` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_SendMessage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L324) | `POST /messages` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_Clear](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L426) | `DELETE /messages` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_UpdateMessage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L498) | `PUT /messages/{messageId}` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_DeleteMessage](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L611) | `DELETE /messages/{messageId}` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_GetAccessPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L700) | `GET ?comp=acl` | Not implemented | None |
| [Queue_SetAccessPolicy](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L775) | `PUT ?comp=acl&_overload=setAccessPolicy` | Not implemented | None |
| [Service_GetQueues](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L856) | `GET ?comp=list` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_GetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L979) | `GET ?comp=metadata` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Queue_SetMetadata](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1060) | `PUT ?comp=metadata&_overload=setMetadata` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
| [Service_SetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1140) | `PUT ?restype=service&comp=properties` | Not implemented | None |
| [Service_GetProperties](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1221) | `GET ?restype=service&comp=properties&_overload=getProperties` | Not implemented | None |
| [Service_GetStatistics](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1296) | `GET ?restype=service&comp=stats` | Not implemented | None |
| [Service_GetUserDelegationKey](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1371) | `POST ?restype=service&comp=userdelegationkey` | Not implemented | None |
| [Queue_PeekMessages](https://github.com/Azure/azure-rest-api-specs/blob/a0af72e72c4467678f58e404670c18a3f00ce2e1/specification/storage/data-plane/QueueStorage/stable/2026-04-06/generated_queue.json#L1455) | `GET /messages?peekonly=true` | Implemented | [`queue_operations_at_the_pinned_version`](../../../crates/azure-double/tests/storage/queue.rs) |
<!-- operations:end -->
