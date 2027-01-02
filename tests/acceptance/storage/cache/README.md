# GitHub Actions Cache Tests

This suite saves and restores caches with the released `@actions/cache` 6.3.0, the client behind GitHub's `cache` action, against Azure Double's Blob Storage listener. [package-lock.json](package-lock.json) pins the client and its dependencies. It shows that an unchanged program that uses [shared access signatures](../../../../docs/services/storage/README.md#use-a-shared-access-signature), large uploads, and [blocks](../../../../docs/services/storage/README.md#upload-a-blob-in-blocks) works with Azure Double.

| Scenario | Checks |
|---|---|
| `cache-130-mib` | A 130 MiB file, saved in three blocks, restores with the same bytes. |
| `cache-20-mib` | A 20 MiB file, saved in one request, restores with the same bytes. |
| `cache-compressed-files` | Two files, one in a nested folder, restore with their paths and the same bytes. |
| `cache-expired-address-refused` | A save to an expired address gets `403 AuthenticationFailed` and leaves no blob. |

[pack.json](pack.json) holds the specification of each scenario.

The client treats a cache as optional: when a request fails, it prints a warning and returns `-1` or nothing instead of throwing. So each test checks the returned ID and key, the requests that the client sent to Blob Storage, and the restored files.

## GitHub's Service

The client asks a service of GitHub's for a signed address, and then sends the archive to Blob Storage at that address. Azure Double doesn't emulate that service. [cache-service.mjs](cache-service.mjs) takes its place in the test: it answers the three calls that the client makes, and returns addresses that `@azure/storage-blob` signed with the key of the test's storage account. It gives the client its address and a made-up token in `ACTIONS_RESULTS_URL` and `ACTIONS_RUNTIME_TOKEN`, as a GitHub runner does. It isn't a test of GitHub's service.

The client prints the signature of each address, as a command that tells a GitHub runner to hide it. [actions.mjs](../artifact/actions.mjs), which the [artifact suite](../artifact/README.md) shares, holds the client's output back and shows it only when a test fails, without its debug messages and with each signature replaced by `{signature}`.

The suite also shares [fixture.mjs](../javascript/fixture.mjs) with the [JavaScript suite](../javascript/README.md). It creates the storage account and signs the addresses. It also imports `@azure/storage-queue`, which is why this suite installs that package. The suite installs `@azure/storage-blob` 12.31.0, the version that the client depends on.

## What It Doesn't Cover

The client downloads in another way when the host of the address ends in `.blob.core.windows.net`: it reads the blob's properties and then ranges of it. The test's addresses are on `127.0.0.1`, where the client downloads the archive in one request.

## Run the Suite

```bash
cargo xtask acceptance-suite storage/cache
```

[The task](../../../../docs/xtask.md#cargo-xtask-acceptance-suite) builds the product and client images and runs the suite and its control run with no external network. [The client image](Client.Containerfile) installs `tar` and `zstd`, which the client runs, and the locked packages from the public npm registry while it builds. A scenario ID runs one test alone, such as `node /acceptance/run.mjs cache-130-mib`.

The suite has no run against Azure. The JavaScript suite compares Azure Double's answers to signature, upload, and block requests with [Azure's recorded answers](../javascript/README.md#compare-with-azures-exchanges).
