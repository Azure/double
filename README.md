<div align="center">

<img src="assets/azure-double.svg" alt="Azure Double mark: a blue tilted cube with a half-filled white circle" width="180">

# Azure Double

**Real tests. Fake cloud.**

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE.TXT)

</div>

> **Experimental, for development and testing only.** Azure Double is an experimental project, and its commands, output, and behavior may change in any version. Don't use it in production or as a substitute for Azure services, and never enter production credentials.

**Local test doubles for Azure applications.**

Azure Double is a project for testing Azure applications locally, with control over identity, resource state, and failure scenarios. Its goal is a small, hermetic environment that published Azure clients can use through local endpoints. For more details on its motivation, see [Why Azure Double?](docs/motivation.md).

The name comes from *test doubles*: substitutes for a dependency during testing. Azure Double focuses on **fakes**, which implement useful service behavior so an application can exercise its real interactions.

## Installation

Azure Double runs in a container. Install [Podman](https://podman.io/docs/installation) ([or Docker](docs/docker.md)) and the [GitHub CLI](https://cli.github.com/), then sign in with `gh auth login`. On a Mac or Windows, run `podman machine init` once, then `podman machine start`.

Pushes to `main` that pass CI publish builds on the [releases page](https://github.com/Azure/double/releases). To build Azure Double from its source code or run its command-line tool on your machine instead, follow [Build from source](docs/building.md).

To download the newest build, start it, and print the address of each fake, paste this in Bash or PowerShell. Paste it again later to replace it with a newer build. That removes the running Azure Double and everything it holds.

```shell
podman rm -f --ignore double
gh release download $(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName') --repo Azure/double --pattern "*-linux-$(podman info --format '{{.Host.Arch}}').tar.gz" --output azure-double.tar.gz --clobber
podman load -i azure-double.tar.gz
podman run -d --name double --read-only --pull=never -p 127.0.0.1:7400-7404:7400-7404 "localhost/azure-double:$(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName[1:]')"
podman logs double
```

If `podman run` reports that it doesn't know the image, a newer build came out while the block ran: paste it again.

Open the portal at http://127.0.0.1:7400/ to see what Azure Double holds and change it. Stop Azure Double with `podman rm -f double`. To check the image against the release's `SHA256SUMS` before you load it, follow [Run a release image](docs/container-image.md#run-a-release-image).

## Usage

The [Azure CLI](https://learn.microsoft.com/cli/azure/) can sign in to Azure Double as a fictional test app and list the test tenant's subscription. With Azure Double running, paste this in Bash. It adds a fictional tenant to the container, then gives the Azure CLI a new profile folder that trusts only Azure Double's certificate, so your own sign-in is unchanged:

```shell
podman exec double azure-double init --directory /tmp/seed
podman exec double azure-double tenant import --document /tmp/seed/tenant.json
podman exec double azure-double certificate export > azure-double-root.pem
export AZURE_CONFIG_DIR="$(mktemp -d)" REQUESTS_CA_BUNDLE="$PWD/azure-double-root.pem" AZURE_CORE_INSTANCE_DISCOVERY=false
az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
az cloud set --name AzureDouble
az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output table
az account list --output table
```

The last command prints the subscription `Contoso Test`. Paste it again on the same container and `init` and the import report that the seed and the tenant exist, then the sign-in runs as before. A new container starts without the tenant. The block needs Bash, so on Windows use WSL or Git Bash. Where the `azure-double` command is installed, [`azure-double cloud register`](docs/cli.md#register-azure-double-as-a-cloud) registers the cloud in place of the `az cloud register` line, and has a matching `unregister`.

The Azure CLI's default sign-in checks Azure Double's address with `login.microsoftonline.com`, so the block turns off its instance discovery, which also turns off authority validation. The setting stays in this shell, outside your application's code; [#389](https://github.com/Azure/double/issues/389) reviews that decision, and [Instance discovery](docs/services/entra/README.md#instance-discovery) explains it. For the steps one at a time, or to use your own tenant, see [Sign in with the Azure CLI](docs/services/arm/README.md#sign-in-with-the-azure-cli).

To use Azure Double from your own application, open the [guide of the service](docs/overview.md#services) it calls. Each guide lists the operations the service answers and the client and endpoint settings that work. A listener that Azure Double prints doesn't by itself mean that a client can use it: a listener can run before any operation is emulated, and some released clients [refuse an endpoint that uses plain HTTP](docs/client-endpoints.md).

## Documentation

The pages run from why to reference. Read down the list, or jump to the one you need.

| Page | What it covers |
|---|---|
| [Why Azure Double?](docs/motivation.md) | Why test locally, how to judge a fake, and prior art |
| [Supported functionality](docs/supported-functionality.md) | Each emulated service, its status, and its operations. Azure Double supports only what this page shows |
| [Services](docs/overview.md#services) | One folder for each emulated service: what it serves, how to point a released client at it, and its differences from Azure |
| [Samples](docs/overview.md#samples) | Small apps that sign a user in against Azure Double with released Azure clients, each started with one command in its own dev container |
| [Sign in with the Azure CLI](docs/services/arm/README.md#sign-in-with-the-azure-cli) | The Usage steps one at a time, and how to use your own tenant |
| [Run in a container](docs/container-image.md) | Pin a version, check a release image against its checksums, build the image locally, and import a tenant |
| [Run Azure Double with Docker](docs/docker.md) | Download, load, and run a release image with Docker in place of Podman |
| [Build from source](docs/building.md) | Build, install, and start Azure Double on Linux or Windows, and run a first request against it |
| [Start Azure Double](docs/start-azure-double.md) | The listeners that `azure-double start` runs and the options that change them |
| [Manage Azure Double](docs/management.md) | Read and change tenants, fault rules, and the service time, and read the request log, from a command, a script, or an agent |
| [Mail](docs/mail.md) | The fake email system: why it speaks no mail protocol, how a provider sends a message to per-address inboxes, and what the mailbox covers on the five surfaces |
| [Portal](docs/portal.md) | The local web page that shows status and changes what the services hold |
| [CLI guide](docs/cli.md) | Every `azure-double` command, HTTPS listeners, and exit statuses |
| [Management reference](docs/management-reference.md) | Every management command with its HTTP request, options, and output |
| [Project scope](docs/overview.md#project-scope) | What Azure Double plans to emulate, and the compatibility goals |

## Contributing

Read the [contribution guide](CONTRIBUTING.md) to build the workspace, run its checks, or open an issue or pull request. It links the pages for contributors: the architecture, the design documents, the development tasks, and the factory that builds the emulators.

This project follows the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md).

## Support and security

See [support](SUPPORT.md) for questions and bug reports. Report security vulnerabilities privately using the instructions in [SECURITY.md](SECURITY.md). Never report one in a public issue.

## License

This project is licensed under the [MIT License](LICENSE.TXT).

## Trademarks

This project may contain trademarks or logos for projects, products, or services. Authorized use of Microsoft trademarks or logos is subject to and must follow [Microsoft's Trademark & Brand Guidelines](https://www.microsoft.com/legal/intellectualproperty/trademarks/usage/general). Use of Microsoft trademarks or logos in modified versions of this project must not cause confusion or imply Microsoft sponsorship. Any use of third-party trademarks or logos is subject to those third parties' policies.
