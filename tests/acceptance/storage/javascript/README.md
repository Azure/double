# Azurite Tests with the JavaScript Storage Libraries

This suite ports tests of [Azurite](https://github.com/Azure/Azurite/tree/b84d407df0df5901a4ab8cb2141db6bbde408d8d/tests), Microsoft's Storage emulator, and runs them against Azure Double's Blob and Queue Storage listeners with `@azure/storage-blob` 12.34.0 and `@azure/storage-queue` 12.32.0, as [package-lock.json](package-lock.json) pins them. The tests come from commit `b84d407df0df5901a4ab8cb2141db6bbde408d8d`, Copyright (c) Microsoft Corporation, under the MIT license in [LICENSE](LICENSE). [blob.mjs](blob.mjs) and [queue.mjs](queue.mjs) name the Azurite file of each test, and each case in [pack.json](pack.json) links the line of its test.

## Differences from Azurite

- In a run against Azure Double, each test uses a storage account that it creates [through Resource Manager](../../../../docs/services/storage/README.md#storage-accounts). Azurite's tests use its development account.
- A test that expects a refusal requires a status from the service, so a request that gets no answer fails. Azurite accepts any error. The tests with a wrong key or account name require `403`, the tests without a credential require `401` with `NoAuthenticationInformation`, and the missing-blob test requires `404`.
- `blob-anonymous-refused` and `queue-anonymous-refused` also read from a container or queue that exists. Azurite's tests only create one.
- `blockblob-upload-string` also requires the upload and the download to return `version` `2026-10-06`, the service version that the library sends.
- The listing tests compare container and blob names exactly. Azurite's `indexOf` checks pass when the name is absent.

## Tests Left Out

The suite holds Azurite Blob and Queue Storage tests that Azure Double passes and that show the behavior they name. It is a selection, not every such test. It leaves out tests that need an operation Azure Double answers with `501 NotImplemented`, and tests that pass without showing the behavior they name, such as one whose body sends no request. One of these is `blobclient.download should success when internal stream unexpected ends at the stream end`: it asks the library to fail the download stream after the last data arrives, so nothing fails. A failure in the middle of the stream makes the library resume with a ranged download, which Azure Double answers with `501 NotImplemented`.

Three tests of `queue/apis/messages.test.ts` fail against Azure Double, so the suite leaves them out:

- `enqueue, peek, dequeue and clear message with all parameters` sends a `messageTimeToLive` of `Number.MAX_SAFE_INTEGER` seconds. Azure Double refuses a `messagettl` that large.
- `enqueue negative with 65537B(64KB+1B) characters size which is computed after encoding` expects the error message "The request body is too large and exceeds the maximum permissible limit." Azure Double answers "The message exceeds the maximum allowed size."
- `enqueue,dequeue,update message with invalid visibilityTimeout` expects the error message "One of the query parameters specified in the request URI is outside the permissible range." Azure Double answers with a message that names the parameter.

## Run the Suite

```bash
cargo xtask acceptance-suite storage/javascript
```

[The task](../../../../docs/xtask.md#cargo-xtask-acceptance-suite) builds the product and client images and runs the suite and its control run with no external network. [The client image](Client.Containerfile) installs the locked packages from the public npm registry while it builds, and adds the product's installation root to the roots that Node trusts for the local HTTPS endpoints. A scenario ID runs one test alone, such as `node /acceptance/run.mjs blob-delete`.

Run the Blob and Queue cases against a temporary Azure storage account with [`cargo xtask acceptance-suite storage/javascript --azure <subscription> --test-tenant <tenant-id>`](../../../../docs/run-suites-against-azure.md). The runner uses that account when `STORAGE_AZURE_KEY` holds its key. `BLOB_ENDPOINT` and `QUEUE_ENDPOINT` must then be the account's `https://<account>.blob.core.windows.net/` and `https://<account>.queue.core.windows.net/` URLs. Azure mode runs the Blob and Queue cases and reports the local Table cases as skipped.

## Table Storage

[table.mjs](table.mjs) uses the locked `@azure/data-tables` 13.3.2 release to test table and entity lifecycles, conditional deletion, and account isolation. The same suite starts Azure Double with the opt-in Table HTTPS listener and provisions fictional `StorageV2` accounts through local Resource Manager. Node.js 24 trusts the installation root from the client image and keeps certificate validation enabled. These cases run only in the local suite, not in the suite's optional Azure mode.

## Update the Tests

To take in a newer Azurite, compare the two commits' `tests/blob` and `tests/queue` folders. Port each new or changed test that Azure Double supports, then change the commit here, in the headers of [blob.mjs](blob.mjs) and [queue.mjs](queue.mjs), and in [pack.json](pack.json).
