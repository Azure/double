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

Pushes to `main` that pass CI publish builds on the [releases page](https://github.com/Azure/double/releases). To pick the newest one, set `version` in Bash:

```bash
version=$(gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName[1:]')
```

Or on Windows, in [PowerShell](https://learn.microsoft.com/powershell/scripting/overview):

```powershell
$version = gh release list --repo Azure/double --exclude-drafts --limit 1 --json tagName --jq '.[0].tagName[1:]'
```

Then, in either shell, download the image for your container engine's CPU and load it:

```shell
gh release download "v$version" --repo Azure/double --pattern "*-linux-$(podman info --format '{{.Host.Arch}}').tar.gz" --output azure-double.tar.gz --clobber
podman load -i azure-double.tar.gz
```

To check the image against the release's `SHA256SUMS` before you load it, follow [Run a release image](docs/container-image.md#run-a-release-image), which keeps the release's file names. To build Azure Double from its source code or run its command-line tool on your machine instead, follow [Build from source](docs/building.md).

## Usage

In the same terminal, in either shell, start Azure Double, then print the address of each fake:

```shell
podman run -d --name double --read-only --pull=never -p 127.0.0.1:7400-7404:7400-7404 "localhost/azure-double:$version"
podman logs double
```

Open the portal at http://127.0.0.1:7400/ to see what Azure Double holds and change it. Stop Azure Double with `podman rm -f double`.

To use Azure Double from your own application, open the [guide of the service](docs/overview.md#services) it calls. Each guide lists the operations the service answers and the client and endpoint settings that work. A listener that Azure Double prints doesn't by itself mean that a client can use it: a listener can run before any operation is emulated, and some released clients [refuse an endpoint that uses plain HTTP](docs/client-endpoints.md).

## Documentation

| Page | What it covers |
|---|---|
| [Why Azure Double?](docs/motivation.md) | Why test locally, how to judge a fake, and prior art |
| [Run Azure Double with Docker](docs/docker.md) | Download, load, and run a release image with Docker in place of Podman |
| [Build from source](docs/building.md) | Build, install, and start Azure Double on Linux or Windows, and run a first request against it |
| [Supported functionality](docs/supported-functionality.md) | Each emulated service, its status, and its operations. Azure Double supports only what this page shows |
| [Services](docs/overview.md#services) | One folder for each emulated service: what it serves, how to point a released client at it, and its differences from Azure |
| [CLI guide](docs/cli.md) | Every `azure-double` command, HTTPS listeners, and exit statuses |
| [Start Azure Double](docs/start-azure-double.md) | The listeners that `azure-double start` runs and the options that change them |
| [Manage Azure Double](docs/management.md) | Read and change tenants, fault rules, and the service time, and read the request log, from a command, a script, or an agent |
| [Management reference](docs/management-reference.md) | Every management command with its HTTP request, options, and output |
| [Portal](docs/portal.md) | The local web page that shows status and changes what the services hold |
| [Samples](docs/overview.md#samples) | Small apps that sign a user in against Azure Double with released Azure clients, each started with one command in its own dev container |
| [Overview](docs/overview.md) | What the emulators are, the project's scope, and every user page |

## Contributing

Read the [contribution guide](CONTRIBUTING.md) to build the workspace, run its checks, or open an issue or pull request. It links the pages for contributors: the architecture, the design documents, the development tasks, and the factory that builds the emulators.

This project follows the [Microsoft Open Source Code of Conduct](CODE_OF_CONDUCT.md).

## Support and security

See [support](SUPPORT.md) for questions and bug reports. Report security vulnerabilities privately using the instructions in [SECURITY.md](SECURITY.md). Never report one in a public issue.

## License

This project is licensed under the [MIT License](LICENSE.TXT).

## Trademarks

This project may contain trademarks or logos for projects, products, or services. Authorized use of Microsoft trademarks or logos is subject to and must follow [Microsoft's Trademark & Brand Guidelines](https://www.microsoft.com/legal/intellectualproperty/trademarks/usage/general). Use of Microsoft trademarks or logos in modified versions of this project must not cause confusion or imply Microsoft sponsorship. Any use of third-party trademarks or logos is subject to those third parties' policies.
