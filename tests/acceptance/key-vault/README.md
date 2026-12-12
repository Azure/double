# Run the Key Vault acceptance clients

The suite runs the named tests with the released [Azure Key Vault Secrets clients](https://learn.microsoft.com/en-us/azure/key-vault/secrets/quick-create-net). The [acceptance check](../../../factory/checks/acceptance/README.md) defines the suite and results formats.

The product image starts a loopback-only launch adapter on port 18445. Each test's `start` command asks that adapter to start the packaged executable with fresh state. The client image contains no product executable. The adapter returns the endpoints and exported public root certificate, so the existing clients retain TLS verification. The data plane listens on HTTPS port 18444.

Build the executable for Linux with `cargo build -j 6 --locked -p azure-double`. Use a build context containing that executable as `azure-double`, this directory at its repository-relative path, and the compiled .NET harness in `dotnet`. Build the images with Podman and the `Product.Containerfile` and `Client.Containerfile` recipes. Set the locally built image IDs in `suite.toml`.

The .NET harness restores with `dotnet restore --locked-mode` from its `dotnet` directory. The Python image starts from a locally cached image ID; the declared package versions must match the installed releases. A client release without a locally built image remains undeclared rather than being represented by another release.

The runner runs each scenario's named tests from `tests.json`. A named test failure produces a failed case. A case without a named test produces no success record. Required cases remain required even when their expected results are unsettled; the acceptance check rejects those cases before starting containers. Update the locked scenarios through scenario review rather than changing `pack.json` independently.
