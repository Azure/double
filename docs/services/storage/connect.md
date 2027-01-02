# Connect a client

[Azure Storage](README.md) / Connect a client

Start the Storage listeners, create an account through Azure Resource Manager, and point a released client at the account with its key. Never patch or wrap a client: each one below reaches Azure Double through a documented setting.

## Start the listeners

Each Storage listener is off until you select it. Start Azure Double with the options for the services your test uses, as [Default ports](../../start-azure-double.md#default-ports) describes:

| Service | Option | Address of account `contosoqueues` |
|---|---|---|
| Queue Storage | `--queue-port 7406` or `--queue-origin <https-origin>` | `http://localhost:7406/contosoqueues/` |
| Blob Storage | `--blob-port 7407` or `--blob-origin <https-origin>` | `http://localhost:7407/contosoqueues/` |
| Table Storage | `--table-port 7410` or `--table-origin https://localhost:7410` | `https://localhost:7410/contosoqueues/` |

Each address is path-style: the account name is the first path segment, where Azure puts it in the host name. A port option serves plain HTTP, and an HTTPS origin serves certificate-validated clients. Resource Manager listens on `https://localhost:7401/` and the sign-in authority on `https://localhost:7402/`. Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process for every HTTPS address.

The management commands name the Table listener `table`, and the portal shows it as Azure Table Storage.

## Create an account and read its key

Azure Double builds in no account or key, and reads none from its environment or startup options.

Sign in to [Microsoft Entra ID](../entra/README.md), [create a resource group](../arm/operations.md#create-and-read-resource-groups) through [Azure Resource Manager](../arm/README.md), then create the account at `api-version=2026-09-01` with `kind` `StorageV2` and a standard SKU such as `Standard_LRS`. The account's `properties.primaryEndpoints` gives its `queue` and `table` addresses on the listeners that run.

Read `key1` or `key2` with `listKeys`. Each key is 64 random bytes (512 bits) as Base64, as Azure [generates two 512-bit access keys](https://learn.microsoft.com/en-us/azure/storage/common/storage-account-keys-manage), and lasts until the account is deleted or the process exits. Never use an Azure account key. [Seed test data](seed.md) shows these requests with `curl`, and [Manage storage accounts](manage-accounts.md) shows them with the Azure CLI.

Give the client a [connection string](https://learn.microsoft.com/azure/storage/common/storage-configure-connection-string) with the account's address and key. Build it yourself, because `az storage account show-connection-string` needs a storage DNS suffix that the registered cloud doesn't have:

```text
DefaultEndpointsProtocol=http;AccountName=contosoqueues;AccountKey=<key1 or key2>;QueueEndpoint=http://127.0.0.1:7406/contosoqueues
```

For Blob Storage, use `BlobEndpoint=http://127.0.0.1:7407/<account>` in place of `QueueEndpoint`.

## Connect a released client

The setup above applies to every client. Each language below starts with a working sample and the command that runs it, then explains the configuration and what the sample does.

### .NET

**Sample:** [`test_create_and_list`](../../../tests/acceptance/storage/Program.cs#L266) creates and lists queues with `Azure.Storage.Queues` 12.28.2, and [`test_blob_upload_download_round_trip`](../../../tests/acceptance/storage/blob/Program.cs#L506) uploads and downloads a blob with `Azure.Storage.Blobs` 12.30.2. Run them on Linux with Podman with [`cargo xtask acceptance-suite storage`](../../xtask.md#cargo-xtask-acceptance-suite) and `cargo xtask acceptance-suite storage/blob`.

#### Configure the client

- `Azure.Identity` 1.21.0, if your test signs in with it: set [`TokenCredentialOptions.AuthorityHost`](https://learn.microsoft.com/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to `https://localhost:7402/`, and give `ClientSecretCredential` the tenant, client ID, and secret of an application in the [seeded tenant](../entra/README.md). The library also [asks Microsoft about an authority it doesn't know](../entra/differences.md#client-validation), so a successful sign-in doesn't show authority validation. The samples request the token with a plain `HttpClient` instead.
- `Azure.ResourceManager` 1.14.0: set [`ArmClientOptions.Environment`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.armclientoptions.environment) to an `ArmEnvironment` whose endpoint is `https://localhost:7401/`.
- `Azure.ResourceManager.Storage` 1.9.0: create the account with [`StorageAccountCollection.CreateOrUpdate`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.storage.storageaccountcollection.createorupdate) through that `ArmClient`, and read its key with [`StorageAccountResource.GetKeys`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.storage.storageaccountresource.getkeys).
- `Azure.Storage.Queues` 12.28.2 and `Azure.Storage.Blobs` 12.30.2 with `Azure.Storage.Common` 12.29.1: pass the connection string to the [`QueueServiceClient`](https://learn.microsoft.com/dotnet/api/azure.storage.queues.queueserviceclient.-ctor) or [`BlobServiceClient`](https://learn.microsoft.com/dotnet/api/azure.storage.blobs.blobserviceclient.-ctor) constructor. You can also pass the address and a [`StorageSharedKeyCredential`](https://learn.microsoft.com/dotnet/api/azure.storage.storagesharedkeycredential) made from the account name and key. Both clients send API version `2026-10-06` by default, which the Queues client names `QueueClientOptions.ServiceVersion.V2026_10_06`.

#### What the sample does

1. Gets a token from the authority for the synthetic application in [`tenant.json`](../../../tests/acceptance/storage/tenant.json), creates the resource group `queue-acceptance`, and creates the account with `Standard_LRS`, `StorageV2`, and `westus`.
2. Reads `key1` with `listKeys` and builds a `QueueServiceClient` from a connection string with that key and the account's `QueueEndpoint`.
3. Creates the queue `work-ready` with metadata through `CreateIfNotExists`, which answers `201`, and calls it again, which returns nothing for the same queue.
4. Creates the queue `other-ready`, and checks that `GetQueues` with the prefix `work-` returns only `work-ready`.

The Blob sample creates the account with `StorageAccountCollection.CreateOrUpdate` and reads `key1` with `GetKeys`. It uploads `Hello, world!` to `greeting.txt` in one request, then `DownloadContent` returns the same bytes, content type, ETag, and metadata. Download a whole blob with `DownloadContent`: a call that sends a range gets `501`.

### Python

**Sample:** [`test_cli_storage_account_lifecycle`](../../../tests/acceptance/storage/lifecycle/run.py#L175) creates, reads, and deletes an account with Azure CLI 2.94.1. Run it on Linux with Podman with [`cargo xtask acceptance-suite storage/lifecycle`](../../xtask.md#cargo-xtask-acceptance-suite).

#### Configure the client

Follow the [local Azure CLI routing and certificate setup](../../cli.md#run-a-client-scenario). The sample uses a private Azure CLI profile, registers a cloud whose Resource Manager endpoint is `https://localhost:7401` with `--skip-endpoint-discovery`, signs in with the seeded application, and trusts the installation root through `REQUESTS_CA_BUNDLE`.

The `azure-mgmt-storage` 25.3.0 client takes `base_url` `https://localhost:7401` and `api_version` `2026-09-01`. The `az storage queue` and `az storage message` commands of Azure CLI 2.94.1 send an `x-ms-version` that Azure Double doesn't serve, so send queue requests with a Storage client library.

#### What the sample does

1. Creates the resource group `cli-lifecycle` and checks that the name `clilifecycle` is available.
2. Creates the account with `az storage account create`, then reads it with `az storage account show` and compares the two documents. The read has no keys.
3. Lists the key names with `az storage account keys list`, which are `key1` and `key2`.
4. Deletes the account, reads it again to get `404`, and deletes the resource group.

### JavaScript

**Sample:** [`blockblob-upload-string`](../../../tests/acceptance/storage/javascript/blob.mjs#L136) uploads and downloads a string with `@azure/storage-blob` 12.34.0, and [`table-endpoint-from-local-arm`](../../../tests/acceptance/storage/javascript/table.mjs#L72) lists tables with `@azure/data-tables` 13.3.2. Run them on Linux with Podman with [`cargo xtask acceptance-suite storage/javascript`](../../xtask.md#cargo-xtask-acceptance-suite).

#### Configure the client

- `@azure/storage-blob` 12.34.0 and `@azure/storage-queue` 12.32.0: pass the account's path-style address and a `StorageSharedKeyCredential` made from the account name and key to `newPipeline`, and the pipeline to `BlobServiceClient` or `QueueServiceClient`. The [fixture](../../../tests/acceptance/storage/javascript/fixture.mjs) sets `retryOptions.maxTries` to 1. The Queue client sends API version `2026-04-06`, which the Queue listener also serves.
- `@azure/data-tables` 13.3.2: start the listener with `--table-origin https://localhost:7410`, and set `NODE_EXTRA_CA_CERTS` to the installation root in the Node.js process. Pass the account's `primaryEndpoints.table` and an `AzureNamedKeyCredential` made from the account name and key to `TableServiceClient` or `TableClient`.

#### What the sample does

1. Gets a token, creates the resource group `azurite-acceptance`, creates the account, and reads `key1`, as the [fixture](../../../tests/acceptance/storage/javascript/fixture.mjs) does for every test.
2. Creates a container, and uploads a unique string to a new block blob.
3. Checks that the upload answer carries the client request ID it sent and the version `2026-10-06`.
4. Downloads the blob and checks that it returns the same string.
