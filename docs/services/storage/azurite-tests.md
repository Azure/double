# Azurite Tests Against Azure Double

These checks run the Blob and Queue Storage tests of [Azurite](https://github.com/Azure/Azurite) against Azure Double. The tests come from Azurite, which has the MIT license, Copyright (c) Microsoft Corporation. [LICENSE](../../../tests/acceptance/storage/azurite-tests/LICENSE) holds its text. The repository keeps no test files. [tests/acceptance/storage/azurite-tests/](../../../tests/acceptance/storage/azurite-tests/README.md) keeps the commit to fetch, a patch and the list of expected results:

| File | What it holds |
| --- | --- |
| [Containerfile](../../../tests/acceptance/storage/azurite-tests/Containerfile) | The Azurite commit, [b84d407df0df5901a4ab8cb2141db6bbde408d8d](https://github.com/Azure/Azurite/tree/b84d407df0df5901a4ab8cb2141db6bbde408d8d), and the image that runs its tests |
| [double.patch](../../../tests/acceptance/storage/azurite-tests/double.patch) | The changes that send the tests to Azure Double. It carries lines from Azurite. |
| [expected.toml](../../../tests/acceptance/storage/azurite-tests/expected.toml) | The tests that pass, by their Azurite test names |
| [LICENSE](../../../tests/acceptance/storage/azurite-tests/LICENSE) | Azurite's license |

## Run the Tests

The command needs Podman and a Linux `azure-double` executable for the container engine's architecture. On Linux, build the executable and run the tests from the repository root:

```sh
cargo build --locked --release -p azure-double
cargo xtask azurite-tests --azure-double target/release/azure-double
```

`--output-directory <directory>` chooses where the results go, and `--build-option <option>` passes an option to each `podman build`. For each test file, the command writes Mocha's JSON report, its output and the server's log to the output directory.

The command builds [the product image](../../../tests/acceptance/storage/Product.Containerfile) and the tests image. The image builds need network access to the image registry, the package repository of the base image, GitHub and the npm registry. npm installs the packages in Azurite's lockfile with `npm ci` and runs no package scripts. The tests run in a Podman pod with no network. Each test file gets a new Azure Double and a storage account named `devstoreaccount1`, which the command creates through Resource Manager.

The [Azurite tests workflow](../../../.github/workflows/azurite-tests.yml) runs the command in CI.

## Results

The run fails in each of these cases:

- A test in `pass` doesn't pass.
- A test passes and is in neither list. Add it to `pass`, or to `unproven` with a comment that says why.
- A test file is in the tests image and `expected.toml` doesn't name it, or the other way around.
- Mocha reports no results for a file.
- A test in `unproven` doesn't run. Such a test may pass or fail.

A test belongs in `pass` when it passes in two runs and its pass shows correct behavior. Check the requests that the test sends before you add it. A test belongs in `unproven` when it passes for another reason, for example it sends no request, or it expects any error and Azure Double answers `501 NotImplemented`. `not_run` names the test files that don't run.

## Differences from an Azurite Run

[double.patch](../../../tests/acceptance/storage/azurite-tests/double.patch) makes these changes:

- The tests read the account key of the storage account from `AZURE_DOUBLE_ACCOUNT_KEY`.
- The server that a test starts in its own process never listens, and cleaning it does nothing.
- Connections to ports 11000 and 11001 go to Azure Double on ports 10000 and 10001.
- The released Queue Storage SDK sends service version `2026-04-06`, which Azure Double refuses. The patch loads the SDK with `2026-10-06` in its place. This is a deviation from the SDK as released.
- A failing `before` or `beforeEach` hook fails each test that it covers, so that the other tests report their results.
- A failing `after` or `afterEach` hook writes its error to the test output and fails no test, so that the other tests run.

The patch leaves the `timeout` query parameter of the Queue Storage SDK as released.

## Update the Azurite Commit

1. Set `AZURITE_COMMIT` in [Containerfile](../../../tests/acceptance/storage/azurite-tests/Containerfile) and the commit in this page to the new full commit ID.
2. Copy the `LICENSE` file of that commit over [LICENSE](../../../tests/acceptance/storage/azurite-tests/LICENSE), and check the copyright line in the headers of the suite's files.
3. In a clone of Azurite at that commit, apply the patch with `git apply`, resolve what doesn't apply, and write the patch again from `git diff`. Keep the patch's header. `git add --intent-to-add tests/double.js` puts the new file in the diff.
4. Run the command. Each `FAIL` line names a test or a file that differs from [expected.toml](../../../tests/acceptance/storage/azurite-tests/expected.toml).
5. Find out why each listed test that no longer passes fails. Remove a test only when Azurite changed it. A test that fails because Azure Double changed is a regression to fix.
6. Add the new passing tests to `pass` or `unproven`, and a new test file as its own table or to `not_run`.
7. Run the command a second time, and check that it passes.
