# Run the Key Vault acceptance clients

The suite runs the named tests with the released [Azure Key Vault Secrets clients](https://learn.microsoft.com/en-us/azure/key-vault/secrets/quick-create-net). The [acceptance check](../../../factory/checks/acceptance/README.md) defines the suite and results formats.

The .NET `delete-recover-purge` case purges the same deleted secret twice. The first call returns HTTP 204. The second call must raise `RequestFailedException` with HTTP 404 and `SecretNotFound`. Reading the secret after the first purge alone doesn't check what a repeated purge returns.

## Build and run the suite

The product image starts a loopback-only launch adapter on port 18445. Each test's `start` command asks that adapter to start the packaged executable with fresh state. The adapter uses that state's installation root to sign a short-lived server certificate for `vault.azure-double.localhost`. The product chooses the HTTPS port. The client adapter sends no certificate files or keys. It receives the endpoints and public root so the SDKs can verify TLS and the challenge resource. The client image contains no product executable.

Use a local Azure Linux 4 SDK image pinned by digest. It needs a `dev` account, .NET SDK 10, the packages from `dotnet/packages.lock.json` cached at `/nuget-packages`, and a Python virtual environment at `/locked` on `PATH`. Provision that environment from `requirements-lock.txt` with `pip install --require-hashes` and keep the input at `/locked-requirements.txt`. Both recipes compare that file with the suite lock. The product uses `cryptography` from this environment to issue the fixture certificate.

Build the executable for Linux with `cargo build -j 4 --locked -p azure-double`. Use a clean build context containing that executable as `azure-double` and this directory at its repository-relative path without `bin`, `obj` or test state. Set `SDK_IMAGE` to the local digest reference and run these commands from the context root, using unique tags for the run:

```sh
podman build --pull=never --network none --http-proxy=false --build-arg SDK_IMAGE="$SDK_IMAGE" -f tests/acceptance/key-vault/Product.Containerfile -t "$PRODUCT_TAG" .
podman build --pull=never --network none --http-proxy=false --build-arg SDK_IMAGE="$SDK_IMAGE" -f tests/acceptance/key-vault/Client.Containerfile -t "$CLIENT_TAG" .
```

The client build restores in locked mode and compiles the .NET harness offline. The checker reads installed Python distribution metadata and the .NET runtime dependency manifest alongside the deployed assemblies. Set both client image references and the tools image reference in a run-local copy of `suite.toml` beside `pack.json`. Pass that suite, the product image ID and `--control` to the acceptance check.

To test the suite's installed-version probes, run the following from the repository root in a disposable, offline Linux container. The container needs Python 3.11 or later at `/locked/bin/python`, with no SDKs installed there, and an empty, writable `/acceptance` directory. The test reads the commands from `suite.toml` and creates only synthetic metadata and assets. It does not run either released SDK or start Key Vault.

```sh
/locked/bin/python tests/acceptance/key-vault/test_version_probes.py -v
```

The runner runs each scenario's named tests from `tests.json`. A named test failure produces a failed case. A case without a named test produces no success record. The specification pack copies every supplied case unchanged. The suite includes every required case and records the reason for each excluded open case. Update the locked scenarios through scenario review rather than changing an expected result in `pack.json` independently.

## What the client results establish

The shared conditions in [`secret-version-lifecycle` and `python-latest-property-update`](pack.json) specify challenge verification exceptions for `localhost`. The clients use `vault.azure-double.localhost` and leave challenge verification on. The [client settings](../../../docs/services/key-vault/configure.md#client-settings) explain the hostname and loopback transport. The runner reports the two locked cases and their direct and indirect dependents as `skipped` (untested), with no executed tests. They remain required and do not count as passes.

The three certificate cases specify their own conditions. The registered .NET case checks that the authenticated PUT and GET return 200 and carry `api-version=2026-04-01`. The unregistered .NET case checks the token refusal and that no authenticated request is attempted at the vault origin, even without a response. Python stops during discovery and supplies no evidence of an authenticated vault API version. The report retains observed destinations, methods, sanitized paths, statuses (null means no response), and authorization presence, not query strings or header values. See [Certificate client credentials](../../../docs/services/entra/README.md#certificate-client-credentials) for the limits of those results.

A connection-closing control that fails at the launch adapter establishes a dependency on that adapter only. It does not distinguish registered-certificate success from unregistered-certificate or discovery refusal.

Run `test_run_suite.py -v` with the offline image's Python to check report attribution and evidence handling without the SDKs. Run `dotnet /acceptance/dotnet/KeyVaultAcceptance.dll test_certificate_trace` in the built client image to check recording with a synthetic no-response transport, without starting Key Vault.
