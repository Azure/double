<div align="center">

<img src="assets/azure-double.svg" alt="Azure Double mark: a blue tilted cube with a half-filled white circle" width="180">

# Azure Double

**Real tests. Fake cloud.**

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE.TXT)

</div>

**Local test doubles for Azure applications.**

Azure Double is a project for testing Azure applications locally, with control over identity, resource state, and failure scenarios. Its goal is a small, hermetic environment that published Azure clients can use through local endpoints.

The name comes from *test doubles*: substitutes for a dependency during testing. Azure Double focuses on **fakes**, which implement useful service behavior so an application can exercise its real interactions.

The [documentation overview](docs/overview.md) explains the emulators and the factory that builds them, and links to every page.

> **For development and testing only. Do not use in production or as a substitute for Azure services. Never enter production credentials.**

## Project status

The [Rust workspace](CONTRIBUTING.md#build-and-check-the-rust-workspace) builds the `azure-double` executable. Run `cargo run --locked -p azure-double -- --version` from the repository root to print its version. The version identifies the build; it does not establish support for an Azure service. The [CLI guide](docs/cli.md) describes its help, version, and error output. A running Azure Double has a management API on its portal listener. Each management operation is one HTTP request, which an `azure-double <noun> <verb>` command, a script, or a portal page sends the same way, such as `azure-double tenant import` to load a Microsoft Entra tenant and `azure-double fault set` to make a listener answer chosen requests with an error, such as `429 Too Many Requests` from Microsoft Graph. [Manage Azure Double](docs/management.md) describes how a person or an agent uses it. Released clients have public host names built in, such as `graph.microsoft.com`; a one-time `azure-double hosts apply`, run with the privilege it needs, points those names at Azure Double in the system's hosts file and, on Linux, lets Azure Double listen on port 443, as the [CLI guide](docs/cli.md#reach-azure-double-at-public-host-names) describes.

## Releases and coverage

The opt-in [Azure DevOps experiments](docs/azure-devops.md) exercise project, repository, commit and PR reviewer workflows with a pinned released Node client and run a genuine Request Review VSIX against stored local PRs. They are local compatibility experiments, not reference-validated Azure DevOps support.

Each release lists the services, API versions, and clients it supports on the [releases page](https://github.com/Azure/double/releases). Azure Double supports only what a release's support matrix shows.

## Project scope

The project's plan has two parts:

- A local environment with one CLI and management experience for Azure control-plane and data-plane fakes.
- An installable Copilot plugin to help contributors research service contracts, build additional emulators, and verify them with real clients.

The compatibility goals are unmodified published [Azure SDKs](https://azure.github.io/azure-sdk/), [custom cloud registration](https://learn.microsoft.com/en-us/cli/azure/cloud#az-cloud-register) through [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli), HTTP where the client's security checks allow it and HTTPS where required, and operation without external network access. The [factory design](docs/design/factory.md) describes how the factory builds an emulator and proves it with real clients.

The initial service focus is the required subsets of [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) providers, [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis), [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview), [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview), and [managed identities for Azure resources](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview), where the [Azure Instance Metadata Service](https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service?tabs=linux) issues tokens for a managed identity.

When Microsoft provides an emulator or local runtime, the factory is designed to [integrate it](docs/design/workflows/official-integration.md). Examples include [Azurite](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite) for Azure Storage and the local host for Azure Functions.

## Tech stack

The planned implementation uses this stack:

- [Rust](https://www.rust-lang.org/) is the implementation language.
- [Podman](https://podman.io/) is the container runtime. Azure Double uses it for its own development and testing and wherever it starts a container for a person.
- [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/) 4 is the target platform for building and testing Azure Double. Other Azure Linux major versions and operating systems aren't targeted for support.
- A [Dev Container](https://containers.dev/) based on Azure Linux 4 is the planned development environment for building Azure Double and running the complete local end-to-end experience.
- [OpenTelemetry](https://opentelemetry.io/) is the planned instrumentation. The [design principles](docs/design/principles.md#p2-no-telemetry-leaves-the-machine) require Azure Double's logs, traces, and metrics to stay on the machine.
- The standalone `azure-double-state` crate keeps state in process memory, as an immutable map behind an atomic pointer from [arc-swap](https://docs.rs/arc-swap). The example provider, the shared Microsoft Entra tenant store in `azure-double-directory`, and the fault rules keep their data in it. The [state store experiment](docs/design/state-store.md) compares it with [SQLite](https://sqlite.org/) and records the decision.
- [rustls](https://github.com/rustls/rustls), [rcgen](https://github.com/rustls/rcgen), and [ring](https://github.com/briansmith/ring) create and select the certificates Azure Double uses for HTTPS. The [certificates design](docs/design/certificates.md) describes them.

## Contributing

Read the [contribution guide](CONTRIBUTING.md) to build the workspace, run its checks, or open an issue or pull request.

This project follows the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md).

## Support and security

See [support](SUPPORT.md) for questions and bug reports. Report security vulnerabilities privately using the instructions in [SECURITY.md](SECURITY.md). Never report one in a public issue.

## License

This project is licensed under the [MIT License](LICENSE.TXT).

## Trademarks

This project may contain trademarks or logos for projects, products, or services. Authorized use of Microsoft trademarks or logos is subject to and must follow [Microsoft's Trademark & Brand Guidelines](https://www.microsoft.com/legal/intellectualproperty/trademarks/usage/general). Use of Microsoft trademarks or logos in modified versions of this project must not cause confusion or imply Microsoft sponsorship. Any use of third-party trademarks or logos is subject to those third parties' policies.
