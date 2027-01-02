# GitHub Actions Artifact Tests

This suite uploads and downloads artifacts with the released `@actions/artifact` 6.3.1, the client behind GitHub's `upload-artifact` and `download-artifact` actions, against Azure Double's Blob Storage listener. [package-lock.json](package-lock.json) pins the client and its dependencies. It shows that an unchanged program that uses [shared access signatures](../../../../docs/services/storage/README.md#use-a-shared-access-signature) and [blocks](../../../../docs/services/storage/README.md#upload-a-blob-in-blocks) works with Azure Double.

| Scenario | Checks |
|---|---|
| `artifact-50-mib` | A 50 MiB file, uploaded without compression in several blocks, downloads with the same bytes. |
| `artifact-compressed-files` | Two files, one in a folder, download with their paths and the same bytes. |
| `artifact-expired-address-refused` | An upload to an expired address fails with `403 AuthenticationFailed` and leaves no blob. |

[pack.json](pack.json) holds the specification of each scenario.

## GitHub's Service

The client asks a service of GitHub's for a signed address, and then sends the artifact to Blob Storage at that address. Azure Double doesn't emulate that service. [results-service.mjs](results-service.mjs) takes its place in the test: it answers the four calls that the client makes, and returns addresses that `@azure/storage-blob` signed with the key of the test's storage account. It gives the client its address and a made-up token in `ACTIONS_RESULTS_URL` and `ACTIONS_RUNTIME_TOKEN`, as a GitHub runner does. It isn't a test of GitHub's service.

The client prints the signature of each address, as a command that tells a GitHub runner to hide it. [actions.mjs](actions.mjs), which the [cache suite](../cache/README.md) shares, holds the client's output back and shows it only when a test fails, without its debug messages and with each signature replaced by `{signature}`.

The suite shares [fixture.mjs](../javascript/fixture.mjs) with the [JavaScript suite](../javascript/README.md). It creates the storage account and signs the addresses. It also imports `@azure/storage-queue`, which is why this suite installs that package.

## Run the Suite

```bash
cargo xtask acceptance-suite storage/artifact
```

[The task](../../../../docs/xtask.md#cargo-xtask-acceptance-suite) builds the product and client images and runs the suite and its control run with no external network. [The client image](Client.Containerfile) installs the locked packages from the public npm registry while it builds. A scenario ID runs one test alone, such as `node /acceptance/run.mjs artifact-50-mib`.

The suite has no run against Azure. The JavaScript suite compares Azure Double's answers to signature and block requests with [Azure's recorded answers](../javascript/README.md#compare-with-azures-exchanges).
