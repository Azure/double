# Tested clients

[Azure Storage](README.md) / Tested clients

The released client tests of Azure Storage, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Storage.Queues` 12.28.2<br>`Azure.Storage.Common` 12.29.1 | [suite.toml](../../../tests/acceptance/storage/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/pack.json) | `cargo xtask acceptance-suite storage` |
| .NET | `Azure.Storage.Blobs` 12.30.2<br>`Azure.Storage.Common` 12.29.1<br>`Azure.ResourceManager.Storage` 1.9.0 | [suite.toml](../../../tests/acceptance/storage/blob/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/blob/pack.json) | `cargo xtask acceptance-suite storage/blob` |
| .NET | `Azure.Storage.Queues` 12.28.2<br>`Azure.Storage.Blobs` 12.30.2<br>`Azure.Storage.Common` 12.29.1<br>`Azure.ResourceManager.Storage` 1.9.0<br>`Azure.ResourceManager` 1.14.0 | [suite.toml](../../../tests/acceptance/storage/lifecycle/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/lifecycle/pack.json)<br>[locked.toml](../../../tests/acceptance/storage/lifecycle/locked.toml) | `cargo xtask acceptance-suite storage/lifecycle` |
| Python | Azure CLI 2.94.1<br>`azure-cli-core` 2.94.1<br>`azure-mgmt-storage` 25.3.0<br>`azure-core` 1.39.0 | [suite.toml](../../../tests/acceptance/storage/lifecycle/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/lifecycle/pack.json)<br>[locked.toml](../../../tests/acceptance/storage/lifecycle/locked.toml) | `cargo xtask acceptance-suite storage/lifecycle` |
| Python | Azure CLI 2.94.1<br>`azure-cli-core` 2.94.1<br>`azure-mgmt-storage` 25.3.0<br>`azure-core` 1.39.0 | [suite.toml](../../../tests/acceptance/storage/listing/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/listing/pack.json) | `cargo xtask acceptance-suite storage/listing` |
| Python | Azure CLI 2.94.1<br>`azure-cli-core` 2.94.1<br>`azure-mgmt-storage` 25.3.0<br>`azure-core` 1.39.0<br>`azure-storage-blob` 12.29.0b1 | [suite.toml](../../../tests/acceptance/storage/update/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/update/pack.json) | `cargo xtask acceptance-suite storage/update` |
| JavaScript | `@azure/storage-blob` 12.34.0 and 12.31.0<br>`@azure/storage-queue` 12.32.0<br>`@azure/data-tables` 13.3.2 | [suite.toml](../../../tests/acceptance/storage/javascript/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/javascript/pack.json) | `cargo xtask acceptance-suite storage/javascript` |
| JavaScript | `@actions/artifact` 6.3.1<br>`@azure/storage-blob` 12.34.0 | [suite.toml](../../../tests/acceptance/storage/artifact/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/artifact/pack.json) | `cargo xtask acceptance-suite storage/artifact` |
| JavaScript | `@actions/cache` 6.3.0<br>`@azure/storage-blob` 12.31.0 | [suite.toml](../../../tests/acceptance/storage/cache/suite.toml)<br>[pack.json](../../../tests/acceptance/storage/cache/pack.json) | `cargo xtask acceptance-suite storage/cache` |

`suite.toml` pins the client versions and lists the required cases, and the cases it excludes with the reason. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs a suite on Linux with Podman. Rust request tests in [`tests/storage`](../../../crates/azure-double/tests/storage) cover the same behaviors without a client.

- The Python suites run in the official Azure CLI image without changing its clients.
- The JavaScript suite's Blob and Queue cases are ported from [Azurite](https://github.com/Azure/Azurite/tree/b84d407df0df5901a4ab8cb2141db6bbde408d8d) tests, its `blob-sas`, `blob-upload`, `blob-version`, and `blocks` cases are Azure Double's own, and its [guide](../../../tests/acceptance/storage/javascript/README.md) lists them.
- The artifact suite runs `@actions/artifact`, the client behind GitHub's `upload-artifact` and `download-artifact` actions. It [uploads in blocks](operations.md#blobs-from-blocks) and downloads through [signed addresses](operations.md#shared-access-signatures) that a service of GitHub's gives it. Azure Double doesn't emulate that service, so the [suite](../../../tests/acceptance/storage/artifact/README.md) runs a small server in its place.
- The cache suite runs `@actions/cache`, the client behind GitHub's `cache` action, with a [small server](../../../tests/acceptance/storage/cache/README.md) in place of GitHub's service. The client uploads an archive of up to 128 MiB in one request and a larger one in blocks. At an address whose host ends in `.blob.core.windows.net`, it downloads with ranged reads instead, which Azure Double doesn't emulate.
- The lifecycle suite's [locked.toml](../../../tests/acceptance/storage/lifecycle/locked.toml) holds ten required cases. `denied-storage-read-and-delete` is missing, because the Resource Manager gate has no control that denies one of two valid principals.
- The update suite leaves out `pipeline-invalid-tag-limits`, because Azure's answer is unverified.
- The [lifecycle guide](../../../tests/acceptance/storage/lifecycle/README.md) and [listing guide](../../../tests/acceptance/storage/listing/README.md) describe the hermetic boundary and the closed-connection control.

## Runs against Azure

The Queue, Blob, and JavaScript suites run against Azure. Each has a recording of Azure's answers to the same requests, and the local run compares every answer with it:

| Suite | Recording | Rules |
|---|---|---|
| `storage` | [azure-exchanges.json](../../../tests/acceptance/storage/azure-exchanges.json) | [exchange-rules.json](../../../tests/acceptance/storage/exchange-rules.json) |
| `storage/blob` | [azure-exchanges.json](../../../tests/acceptance/storage/blob/azure-exchanges.json) | [exchange-rules.json](../../../tests/acceptance/storage/blob/exchange-rules.json) |
| `storage/javascript` | [azure-exchanges.json](../../../tests/acceptance/storage/javascript/azure-exchanges.json) | [exchange-rules.json](../../../tests/acceptance/storage/javascript/exchange-rules.json) |

The rules name the answers that differ on purpose, such as [blob encryption](differences.md#blob-encryption). On Azure, the Queue suite skips `message-never-expires`, the Blob suite skips its two Resource Manager cases, and the JavaScript suite skips its Table cases. The artifact, cache, lifecycle, listing, and update suites have no Azure run. [Run suites against Azure](../../run-suites-against-azure.md) describes how to run one.

The JavaScript suite compares the signature, upload, and block requests that the artifact and cache clients send with Azure's recorded answers.

The [crate notes](../../../crates/azure-double-storage/README.md#answers-in-azures-recorded-form) list the answers that follow the recordings, and the answers no recording holds.

## Cases by client

The matrix lists each acceptance scenario of the Blob Storage build with its result against the released clients, from the [Blob Storage acceptance suite](../../../tests/acceptance/storage/blob/README.md). The `blob-sas`, `blob-upload-17-mib`, `blob-version`, and `blocks` rows are from the [JavaScript suite](../../../tests/acceptance/storage/javascript/README.md), the `artifact` rows are from the [GitHub Actions artifact suite](../../../tests/acceptance/storage/artifact/README.md), and the `cache` rows are from the [GitHub Actions cache suite](../../../tests/acceptance/storage/cache/README.md).

The request tests are in [`blob.rs`](../../../crates/azure-double/tests/storage/blob.rs), [`blocks.rs`](../../../crates/azure-double/tests/storage/blocks.rs), and [`sas.rs`](../../../crates/azure-double/tests/storage/sas.rs), and send signed HTTP requests.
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
| `blob-sas-response-headers` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-query-parameters-to-override-response-headers-blob-storage-and-azure-files-only). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-expired-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signature-validity-interval). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-not-started-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signature-validity-interval). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-wrong-key-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signature). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-other-blob-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-the-signed-resource-field-blob-storage-only). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-permission-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-permissions). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-sas-container-operation-refused` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
| `blob-version-2026-02-06` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/versioning-for-the-azure-storage-services). Acceptance: passed with @azure/storage-blob 12.31.0 on runner javascript-storage. |
| `blob-sas-version-2026-02-06` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/version-2026-04-06). Acceptance: passed with @azure/storage-blob 12.31.0 on runner javascript-storage. |
| `blob-sas-blocks` | Supported | Required. [Source](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob). Acceptance: passed with @azure/storage-blob 12.34.0 on runner javascript-storage. |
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

| Behavior | Answer | Test |
| --- | --- | --- |
| `container-create-invalid-name` | `400 InvalidResourceName`, from the [Blob Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-error-codes) | [`container_lifecycle_and_errors`](../../../crates/azure-double/tests/storage/blob.rs) |
| `wrong-key-refused` | `403 AuthenticationFailed` | [`a_request_signed_with_another_key_is_refused`](../../../crates/azure-double/tests/storage/blob.rs) |

The [crate notes](../../../crates/azure-double-storage/README.md#coverage-details) list the other behaviors the request tests cover.
