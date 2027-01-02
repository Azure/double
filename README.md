<div align="center">

<img src="assets/azure-double.svg" alt="Azure Double mark: a blue tilted cube with a half-filled white circle" width="180">

# Azure Double

**Real tests. Fake cloud.**

[![Coverage](https://coveralls.io/repos/github/Azure/double/badge.svg?branch=main)](https://coveralls.io/github/Azure/double?branch=main)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE.TXT)

</div>

> **Experimental, for development and testing only.** All commands, output, and behavior may change in any version. Don't use in production or as a substitute for Azure services, and never enter production credentials.

Azure Double lets you test Azure applications locally with published Azure clients and emulated services.

## Installation

Run the latest stable image from the GitHub Container Registry (GHCR) with [Podman](https://podman.io/docs/installation). On macOS or Windows, run `podman machine init` once, then `podman machine start`.

```shell
podman run -d --name double --read-only --pull=newer -p 127.0.0.1:7400-7404:7400-7404 ghcr.io/azure/double:latest
```

Use the [Docker instructions](docs/docker.md) if you prefer Docker. On Linux x86-64 or arm64, you can [download the latest stable release](https://github.com/Azure/double/releases/latest) and [install the CLI](docs/install-cli.md#install-the-cli) without a container. Stable releases after 0.2.0 and recent `next` pre-releases also have an executable for [macOS arm64](docs/install-cli.md#install-on-macos) and for [Windows x86-64](docs/install-cli.md#install-on-windows).

## Usage

If you installed the CLI, run `azure-double start`. The [startup guide](docs/start-azure-double.md#read-startup-output) explains the addresses it prints.

Open the [local portal](http://127.0.0.1:7400/). If you started Azure Double in a container, follow [Getting Started](docs/getting-started.md) to sign in and list a test subscription. To remove the Podman container and its test state, run `podman rm -f double`.

## Services

Azure Double aims to emulate all Azure services and builds on a [different approach](docs/motivation.md#why-another-emulator) from existing emulators. [Emulated Services](docs/services.md#emulated-services) shows each service's status, and [API Coverage](docs/services.md#api-coverage) counts the REST operations it implements for each pinned specification. [Not Emulated](docs/services.md#not-emulated) lists well-known services without an emulator. We would love your [help](docs/factory/one-shot.md)!

✅ Implemented · 🚧 Implemented for an earlier API version · 🟡 Partially implemented · ❌ Not implemented

## Documentation

- **Learn:** [Why Azure Double?](docs/motivation.md), [Getting Started](docs/getting-started.md), [Services](docs/services.md), [Clients](docs/clients/README.md), [Samples](docs/samples/contoso-dotnet.md)
- **Run:** [Container Images](docs/container-image.md), [Docker](docs/docker.md), [GitHub Actions](docs/github-actions.md), [Startup Options](docs/start-azure-double.md)
- **Reference:** [Portal](docs/portal.md), [CLI Guide](docs/cli.md), [Management](docs/management.md), [Management Reference](docs/management-reference.md), [Mail](docs/mail.md)

## Contributing

To add a feature that Azure Double lacks, such as a service that's [not emulated](docs/services.md#not-emulated), [build it with one request](docs/factory/one-shot.md): find or open an issue for one scenario and tell a coding agent what should work. For other changes or to work by hand, see the [contribution guide](CONTRIBUTING.md#start-here).

This project follows the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md).

## Support and security

See [support](SUPPORT.md) for questions and bug reports. Report security vulnerabilities privately using the instructions in [SECURITY.md](SECURITY.md). Never report one in a public issue.

## License

This project is licensed under the [MIT License](LICENSE.TXT).

## Trademarks

This project may contain trademarks or logos for projects, products, or services. Authorized use of Microsoft trademarks or logos is subject to and must follow [Microsoft's Trademark & Brand Guidelines](https://www.microsoft.com/legal/intellectualproperty/trademarks/usage/general). Use of Microsoft trademarks or logos in modified versions of this project must not cause confusion or imply Microsoft sponsorship. Any use of third-party trademarks or logos is subject to those third parties' policies.
