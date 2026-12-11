<div align="center">

![Azure Double mark: a blue tilted cube with a half-filled white circle](assets/azure-double-stacked-mark.svg)

# Azure Double

**Real tests. Fake cloud.**

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/Azure/double/blob/main/LICENSE)

</div>

**Local test doubles for Azure applications.**

Azure Double is a project for testing Azure applications locally, with control over identity, resource state, and failure scenarios. Its goal is a small, hermetic environment that published Azure clients can use through local endpoints.

The name comes from *test doubles*: substitutes for a dependency during testing. Azure Double focuses on **fakes**, which implement useful service behavior so an application can exercise its real interactions.

> **For development and testing only. Do not use in production or as a substitute for Azure services. Never enter production credentials.**

## Project status

The [Rust workspace](CONTRIBUTING.md#build-and-check-the-rust-workspace) builds the `azure-double` executable. Run `cargo run --locked -p azure-double -- --version` from the repository root to print its version. The version identifies the build; it does not establish support for an Azure service. The [release coverage](#releases-and-coverage) lists supported operations.

## Releases and coverage

Each release on the [releases page](https://github.com/Azure/double/releases) lists the services, API versions, and clients it supports. Azure Double supports only what a release's support matrix shows.

## Project scope

The project has two parts:

- A local environment with one CLI and management experience for Azure control-plane and data-plane fakes.
- An installable Copilot plugin that helps contributors research service contracts, build additional emulators, and verify them with real clients.

The compatibility goals are unmodified published [Azure SDKs](https://azure.github.io/azure-sdk/), [custom cloud registration](https://learn.microsoft.com/en-us/cli/azure/cloud#az-cloud-register) through [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli), HTTP where the client's security checks allow it and HTTPS where required, and operation without external network access. The [factory design](docs/design/factory.md) describes how the factory builds an emulator and proves it with real clients.

The initial service focus is the required subsets of [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) providers, [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis), [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview), [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview), and [managed identities for Azure resources](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview), where the [Azure Instance Metadata Service](https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service?tabs=linux) issues tokens for a managed identity.

When Microsoft provides an emulator or local runtime, the factory [integrates it](docs/design/workflows/official-integration.md). Examples include [Azurite](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite) for Azure Storage and the local host for Azure Functions.

## Tech stack

- [Rust](https://www.rust-lang.org/) is the implementation language.
- [Podman](https://podman.io/) is the container runtime for the project's own development and testing. Wherever Azure Double starts a container for a person, [Docker](https://www.docker.com/) and Podman both work.
- The supported development environment is [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/), inside a [Dev Container](https://containers.dev/) that builds Azure Double and runs the complete local end-to-end experience.
- [OpenTelemetry](https://opentelemetry.io/) instruments Azure Double. Its logs, traces, and metrics stay on the machine, and none is sent anywhere.

## Contributing

Read the [contribution guide](CONTRIBUTING.md) to build the workspace, run its checks, or open an issue or pull request.

This project follows the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md).

## Support and security

See [support](SUPPORT.md) for questions and bug reports. Use the [private reporting instructions](SECURITY.md) for security vulnerabilities.

## License

This project is licensed under the [MIT License](LICENSE).
