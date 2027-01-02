# Storage Tests with the JavaScript Libraries

This suite ports tests of [Azurite](https://github.com/Azure/Azurite/tree/b84d407df0df5901a4ab8cb2141db6bbde408d8d/tests), Microsoft's Storage emulator, and runs them against Azure Double's Blob and Queue Storage listeners with `@azure/storage-blob` 12.34.0 and `@azure/storage-queue` 12.32.0, as [package-lock.json](package-lock.json) pins them. The tests come from commit `b84d407df0df5901a4ab8cb2141db6bbde408d8d`, Copyright (c) Microsoft Corporation, under the MIT license in [LICENSE](LICENSE). [blob.mjs](blob.mjs) and [queue.mjs](queue.mjs) name the Azurite file of each test, and each case in [pack.json](pack.json) links the line of its test.

[sas.mjs](sas.mjs) is not from Azurite. It holds Azure Double's own tests of [shared access signatures](../../../../docs/services/storage/README.md#use-a-shared-access-signature) for a blob or a container, and their cases link Microsoft's documentation. The released client makes each signature. [blocks.mjs](blocks.mjs) isn't from Azurite either. It tests [blobs uploaded in blocks](../../../../docs/services/storage/README.md#upload-a-blob-in-blocks) in the same way.

[versions.mjs](versions.mjs) tests `@azure/storage-blob` 12.31.0, which sends service version `2026-02-06`. `@actions/cache` 6.3.0 uses that release. [package.json](package.json) installs it beside 12.34.0 under the name `storage-blob-2026-02-06`. The first case calls Blob Storage with the account key. The second signs addresses, and shows that permission `c` writes blocks only from version `2026-04-06`.

## Differences from Azurite

- In a run against Azure Double, each test uses a storage account that it creates [through Resource Manager](../../../../docs/services/storage/README.md#storage-accounts). Azurite's tests use its development account.
- A test that expects a refusal requires a status from the service, so a request that gets no answer fails. Azurite accepts any error. The tests with a wrong key or account name require `403`, the tests without a credential require `401` with `NoAuthenticationInformation`, and the missing-blob test requires `404`.
- `blob-anonymous-refused` and `queue-anonymous-refused` also read from a container or queue that exists. Azurite's tests only create one.
- `blockblob-upload-string` also requires the upload and the download to return `version` `2026-10-06`, the service version that the library sends.
- The listing tests compare container and blob names exactly. Azurite's `indexOf` checks pass when the name is absent.

## Tests Left Out

The suite holds Azurite Blob and Queue Storage tests that Azure Double passes and that show the behavior they name. It is a selection, not every such test. It leaves out tests that need an operation Azure Double answers with `501 NotImplemented`, and tests that pass without showing the behavior they name, such as one whose body sends no request. One of these is `blobclient.download should success when internal stream unexpected ends at the stream end`: it asks the library to fail the download stream after the last data arrives, so nothing fails. A failure in the middle of the stream makes the library resume with a ranged download, which Azure Double answers with `501 NotImplemented`.

The suite leaves out three tests of `queue/apis/messages.test.ts`. The first two fail against Azure Double, and the third needs answers that no recording holds:

- `enqueue, peek, dequeue and clear message with all parameters` sends a `messageTimeToLive` of `Number.MAX_SAFE_INTEGER` seconds. Azure Double refuses a `messagettl` that large.
- `enqueue negative with 65537B(64KB+1B) characters size which is computed after encoding` expects the error message "The request body is too large and exceeds the maximum permissible limit." Azure Double answers "The message exceeds the maximum allowed size."
- `enqueue,dequeue,update message with invalid visibilityTimeout` expects `OutOfRangeQueryParameterValue` for a `visibilityTimeout` outside its range in a send, a receive, and an update. The recording holds Azure's answer for `numofmessages` only.

## Run the Suite

```bash
cargo xtask acceptance-suite storage/javascript
```

[The task](../../../../docs/xtask.md#cargo-xtask-acceptance-suite) builds the product and client images and runs the suite and its control run with no external network. [The client image](Client.Containerfile) installs the locked packages from the public npm registry while it builds, and adds the product's installation root to the roots that Node trusts for the local HTTPS endpoints. A scenario ID runs one test alone, such as `node /acceptance/run.mjs blob-delete`.

Run the Blob and Queue cases against a temporary Azure storage account with [`cargo xtask acceptance-suite storage/javascript --azure <subscription> --test-tenant <tenant-id>`](../../../../docs/run-suites-against-azure.md). The runner uses that account when `STORAGE_AZURE_KEY` holds its key. `BLOB_ENDPOINT` and `QUEUE_ENDPOINT` must then be the account's `https://<account>.blob.core.windows.net/` and `https://<account>.queue.core.windows.net/` URLs. Azure mode runs the Blob and Queue cases and reports the local Table cases as skipped.

## Table Storage

[table.mjs](table.mjs) uses the locked `@azure/data-tables` 13.3.2 release to test table and entity lifecycles, conditional deletion, and account isolation. The same suite starts Azure Double with the opt-in Table HTTPS listener and provisions fictional `StorageV2` accounts through local Resource Manager. Node.js 24 trusts the installation root from the client image and keeps certificate validation enabled. These cases run only in the local suite, not in the suite's optional Azure mode.

## Compare with Azure's Exchanges

A run against Azure Double also compares each exchange of a test with Azure's. An exchange is one request a Storage client sent and the response to it. [exchanges.mjs](exchanges.mjs) records them through Node's diagnostics channels, `http.client.request.created` and `http.client.response.finish`, so the clients run unchanged. It records the headers that Node sent, without the value of `Authorization`, and replaces the signature in an address with `{signature}`. The runner writes each test's exchanges in its results, and fails instead if they hold a signature that the run made, in any URL, JSON, or HTML escaping, or if a signed request lost its `sv`, `sr`, or `sp`. A failed test that made a signature shows the numbers that its assertion compared, or the status, and the lines that failed, but not its error, which could quote an answer that holds the signature. Each time the runner starts, it checks both with a server that quotes a made-up signature. A run against Azure that passes saves them in [azure-exchanges.json](azure-exchanges.json), as [the recording](../../../../docs/run-suites-against-azure.md#the-recording) describes. It holds 65 tests, and lists each local Table case as skipped with the reason that [run.mjs](run.mjs) gives. In a run against Azure Double, the [acceptance check](../../../../factory/checks/acceptance/README.md#exchanges) fails a test whose exchanges differ from the saved ones and prints each difference, with Azure's value and Azure Double's. A run of a single test records nothing. An exchange whose response the client didn't read to its end is left out in both runs, so the comparison doesn't check one that neither run read.

To settle a difference, change Azure Double so that it answers as Azure does. [exchange-rules.json](exchange-rules.json) holds what changes in an exchange before it is saved or compared, in both runs:

| Field | Holds |
|---|---|
| `redact` | The headers whose values are never saved. |
| `bodiless` | The statuses of an answer whose `Content-Length` isn't recorded. `204` is the only one: Azure Storage states `Content-Length: 0` on it, and the HTTP library of Azure Double leaves the header out. |
| `connection` | The headers that belong to one connection and aren't recorded: `Transfer-Encoding`, `Host`, and `Connection`. `Server` is also here, because only some of Azure's front ends send it. |
| `patterns` | The values that change from run to run, each with the text that replaces it. The 18 digits that end each name or text a test makes up become `{unique}`. The MD5 and the CRC64 of content that holds those digits become `{md5}` and `{crc64}`, through a pattern whose `body` is `{unique}`, and those of other content are compared, a pop receipt becomes `{pop-receipt}`, and the sign-in address of the `WWW-Authenticate` challenge becomes `{authority}`. The others are dates, the times and the `sig` of a shared access signature, request IDs, ETag values, the signature that a refusal quotes, and the clients' `User-Agent`. |
| `headers` | The headers whose values the recording may hold. A run against Azure saves nothing when another header has a value that isn't only a placeholder. |
| `fixed` | The recorded values that look like a secret or an identifier and are the same in every run, each with what it is. A run against Azure saves nothing when it finds another one. |
| `known` | The answers that differ on purpose, each with its reason: Azure encrypts every blob and says so, and Azure Double doesn't encrypt blobs and answers `false`. They apply to the comparison, not to the recording. |

The runner's results also name the addresses of the account's Blob and Queue Storage and the account's name, which become `{blob}`, `{queue}`, and `{account}`.

Two parts of the suite keep both runs the same. [fixture.mjs](fixture.mjs) gives each client its own pipeline options, because the Queue client writes its default `timeout` into the options object it is given. `blockblob-upload-file` uploads 15 MiB of repeatable bytes, from `bytes()` in [fixture.mjs](fixture.mjs), instead of random ones, so both runs send the same content.

## Update the Tests

To take in a newer Azurite, compare the two commits' `tests/blob` and `tests/queue` folders. Port each new or changed test that Azure Double supports, then change the commit here, in the headers of [blob.mjs](blob.mjs) and [queue.mjs](queue.mjs), and in [pack.json](pack.json).
