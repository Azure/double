# Account Metadata Updates

Use Azure Double to test [Azure Storage account updates](https://learn.microsoft.com/en-us/rest/api/storagerp/storage-accounts/update?view=rest-storagerp-2026-09-01) through the local Resource Manager endpoint. The operation changes the metadata of an existing account without replacing its keys or Blob and Queue data.

## Request Contract

`StorageAccounts_Update` is `PATCH /subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.Storage/storageAccounts/{accountName}?api-version=2026-09-01`, defined by the [pinned Storage REST specification](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/storage/resource-manager/Microsoft.Storage/Storage/stable/2026-09-01/openapi.json). Its update body has no required fields.

| Field | Supported behavior |
| --- | --- |
| `tags` | Replace the string tag map. An empty map clears it. |
| `sku.name` | Switch between `Standard_LRS` and `Standard_GRS`. |
| An omitted field | Keep the current value. |
| An empty object | Return the existing account without changing it. |

The tag map accepts at most 15 entries, 128 characters per key, and 256 characters per value.

A successful PATCH returns `200` and the current account document. Account GET and subscription and resource-group lists return that same metadata. The account keeps its resource ID, location, kind, keys, and existing data. Other accounts do not change. The SKU describes metadata only; Azure Double does not simulate geo-replication.

A missing account returns `404 ResourceNotFound`; PATCH never creates it. The existing Resource Manager authorization gate checks the request. Unsupported fields, query parameters other than `api-version`, tag maps outside the limits, and restricted SKU transitions get `501 NotImplemented` without changing the account. A body that is not a JSON object gets `400 InvalidRequestContent`. Malformed or repeated query parameters get the same response. Kind changes, networking, identity, encryption changes, and TLS configuration are outside this metadata slice.

The account document includes `sku.tier: Standard` and `properties.encryption.keySource: Microsoft.Storage` so the CLI can read its current configuration before updating it. These fields describe metadata; Azure Double does not encrypt the stored data. PATCH accepts an unchanged encryption object and refuses a changed one.

## Update an Account

First follow the [local Azure CLI routing and certificate setup](../../cli.md#run-a-client-scenario). These commands assume an existing `metadataclitags` account in the fictional resource group `metadata-group`. Azure CLI 2.94.1 reads the account before sending PATCH.

Replace the tags, switch the standard SKU, and clear the tags:

```bash
az storage account update --resource-group metadata-group --name metadataclitags --tags env=new purpose=metadata
az storage account update --resource-group metadata-group --name metadataclitags --sku Standard_GRS
az storage account update --resource-group metadata-group --name metadataclitags --tags ""
az storage account show --resource-group metadata-group --name metadataclitags --query '{tags:tags,sku:sku.name}'
```

The final read shows an empty tag map and `Standard_GRS`. Use [account listing](README.md#account-listing) to inspect the change in either collection. A Python `azure-mgmt-storage` 25.3.0 client uses `storage_accounts.update` on the [configured local client](../../../tests/acceptance/storage/update/run.py); `azure-core` 1.39.0 exercises the request and error paths through its unmodified pipeline.

## State and Validation

An update uses the existing versioned account store and resource-group admission. It changes the account document while preserving the account incarnation that contains its keys and data. Deleting the account or its resource group still removes that lifetime; metadata updates do not restore a deleted account or transfer old data to its replacement.

Run `cargo xtask acceptance-suite storage/update` for the 13 locked cases. The suite uses the pinned official Azure CLI 2.94.1 image, including `azure-cli-core` 2.94.1, `azure-mgmt-storage` 25.3.0, and `azure-core` 1.39.0, without modifying those clients or installing replacement packages. Its Shared Key signer comes from the image's shipped `azure-storage-blob` 12.29.0b1 dependency. Each run controls its fictional accounts and local endpoints and verifies HTTPS certificates.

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

The [driver](../../../tests/acceptance/storage/update/run.py) and [locked pack](../../../tests/acceptance/storage/update/pack.json) contain the exact requests and assertions. A fourteenth definition, `pipeline-invalid-tag-limits`, remains an open investigation excluded from the required suite: the expected Azure `400` response and unchanged-state behavior have not been qualified against Azure. The local `501` refusal is covered by Rust tests and is not a claim of Azure error parity. These checks do not establish per-principal role enforcement, restricted SKU transitions, or real Azure replication behavior. The [lifecycle](README.md#storage-accounts) and [listing](README.md#account-listing) suites remain separate; this page's ARM coverage does not alter the generated Blob Storage operation catalog.
