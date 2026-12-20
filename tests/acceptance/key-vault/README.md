# Run the Key Vault acceptance clients

The suite runs the named tests with the released [Azure Key Vault Secrets clients](https://learn.microsoft.com/en-us/azure/key-vault/secrets/quick-create-net). The [acceptance check](../../../factory/checks/acceptance/README.md) defines the suite and results formats.

The .NET `delete-recover-purge` case purges the same deleted secret twice. The first call returns HTTP 204. The second call must raise `RequestFailedException` with HTTP 404 and `SecretNotFound`. Reading the secret after the first purge alone doesn't check what a repeated purge returns.

The product image starts a loopback-only launch adapter on port 18445. Each test's `start` command asks that adapter to start the packaged executable with fresh state and `--service key-vault`, so the suite runs against an instance where only Key Vault, the directory it needs, and the platform's own services are running. Every launch, packaged or direct, reads the instance's `GET /api/status` before the test starts and fails unless `providers.running` lists exactly `clock`, `directory`, `faults`, and `key-vault`. The client image contains no product executable. The adapter returns the endpoints and exported public root certificate, so the existing clients retain TLS verification. The data plane listens on HTTPS port 18444.

Build the executable for Linux with `cargo build -j 4 --locked -p azure-double`. Use a build context containing that executable as `azure-double`, this directory at its repository-relative path, and the compiled .NET harness in `dotnet`. Build the images with Podman and the `Product.Containerfile` and `Client.Containerfile` recipes. Set the locally built image IDs in `suite.toml`.

Restore the .NET harness with `dotnet restore --locked-mode` from its `dotnet` directory, then compile it with `dotnet build --no-restore`. Copy the compiled output into the build context's `dotnet` directory.

The Python image installs every dependency from `requirements-lock.txt` in an isolated virtual environment with `pip install --require-hashes`. The lock records SHA-256 hashes of the downloaded Linux wheels, including the pinned client and identity packages. Dependency acquisition uses the configured package source during image build. The image needs no package downloads at runtime.

To test the suite's installed-version probes, run the following from the repository root in a disposable, offline Linux container. The container needs Python 3.11 or later at `/locked/bin/python`, with no SDKs installed there, and an empty, writable `/acceptance` directory. The test reads the commands from `suite.toml` and creates only synthetic metadata and assets. It does not run either released SDK or start Key Vault.

```sh
/locked/bin/python tests/acceptance/key-vault/test_version_probes.py -v
```

The runner runs each scenario's named tests from `tests.json`. A named test failure produces a failed case. A case without a named test produces no success record. The specification pack copies every supplied case unchanged. The suite includes every required case and records the reason for each excluded open case. Update the locked scenarios through scenario review rather than changing an expected result in `pack.json` independently.
