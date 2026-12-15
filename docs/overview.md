# Azure Double overview

Azure Double provides local test doubles for Azure applications. It has two parts. The emulators are local fakes of Azure services that an application's tests call in place of Azure. The factory builds each emulator and checks it with released Azure clients. This page is the entry point to the documentation for people who use Azure Double, people who contribute to it, and coding agents. It says what each part is and links to the pages that describe it.

[Supported functionality](supported-functionality.md) lists each emulated service and its status.

The [README](../README.md) states the project's purpose, scope, and tech stack, and the warning that Azure Double is for development and testing only.

## The emulators

An emulator is a stateful local fake of one Azure service. Tests reach it through local endpoints with unmodified published Azure clients, without external network access. A test controls each input the emulator reads from its surroundings, such as the current time or the caller's location. The [project scope](../README.md#project-scope) names the first services.

| Page | What it covers |
|---|---|
| [Get started](getting-started.md) | Build and install Azure Double on Linux or Windows, start it, check that it runs, load a tenant, get an access token from the sign-in authority, send a Microsoft Graph group check with it, read the request log, and clean up. `cargo xtask guide-check` runs every Linux command on the page |
| [Run in a container](container-image.md) | Build the container image from the Linux executable with Podman, run it as a non-root user with no network and a read-only root file system, publish its ports, check that it is ready, export the root certificate, and import a tenant. `cargo test` with the `engine` feature builds the image and runs it |
| [CLI guide](cli.md) | The `azure-double` command: [install it](cli.md#install-the-cli) from a release with one command, build it, show help, the banner, and the version, the `directory`, `certificate`, and `hosts` command groups, [reaching Azure Double at public host names](cli.md#reach-azure-double-at-public-host-names), the `start` and `portal start` commands, HTTPS listeners, the management commands, usage errors, and exit status |
| [Providers](providers.md) | The contract a provider implements to emulate an Azure service: its hosts, routes, calls, command group, and management operations, and how to add one |
| [Microsoft Entra ID authority](entra-authority.md) | HTTPS sign-in, application tokens, shared tenant inputs, browser selectors, signing keys, and released-client tests |
| [Manage Azure Double](management.md) | The management API and the commands it generates: how a person, a script, or an agent reads and changes tenants, fault rules, and the service time and reads the request log, how a provider declares its operations, and who may call them |
| [Management reference](management-reference.md) | Every management command with its HTTP request, options, and output, generated from the declarations |
| [Monitor](monitor.md) | The mock Azure Monitor: every request that enters Azure Double and how it ended, the Activity Log events of Resource Manager writes, and how to review the side effects of a test |
| [Microsoft Graph](graph.md) | Directory reads, membership actions, local token validation, released-client coverage and unresolved cases |
| [Azure Key Vault](key-vault.md) | Local HTTPS secrets, shared-directory authorization, secret versions, deletion, recovery and backup |
| [Mail](mail.md) | The fake email system: why it speaks no mail protocol, how a provider sends a message to per-address inboxes through the Rust `Mailbox`, and what the mailbox covers on the five surfaces |
| [Portal](portal.md) | The local portal's launch path, live runtime status, navigation, keyboard use, and appearance, and the Management, Directory, and Faults pages that change what the services hold, each action paired with its matching command |
| [Portal extensions design](design/portal-extensions.md) | How an installed provider adds tabs to a resource's panel, pages to the navigation, a header action, and search providers to the portal without changes to the shell, what the crate refuses and how one provider's refusal leaves the others working, and the lines that register extensions in the executable |
| [Portal extension host design](design/portal-extension-host.md) | How the browser mounts what installed providers add, the module contract a provider's script follows, the pages and the form and table helpers a module draws with, what the page host changes in the shell, what a provider module can do, the notice for refused providers, and what the browser checks cover |
| [Portal service catalog design](design/portal-service-catalog.md) | The catalog drawer that lists, for each service and each API or SDK version, what is the target, what is built and what a released client has verified, where its data comes from, and the records it refuses |
| [Emulator architecture](architecture.md) | The Rust workspace, its crates and how they relate, the portal server and assets, the state engine, the HTTPS certificates crate, and the lint policy |
| [State store design](design/state-store.md) | Why each environment's state lives in memory, and how the state engine versions and checks every write |
| [Certificates design](design/certificates.md) | How the `azure-double-tls` crate creates and stores the installation root, issues the `localhost` certificate, checks operator-supplied host certificates, and selects one for each TLS handshake |
| [Ambient sources](ambient-sources.md) | The `azure-double-ambient` sources for time, location, region, network address, and identifiers, and how to test behavior that reads them |
| [Ambient conditions](design/ambient-conditions.md) | The design for the inputs a test controls, such as time, location, and randomness |

### Services

Each emulated service has a page for test authors. It lists the operations the emulator serves, the released clients that reach it, the scenarios the acceptance run passed, and the differences from Azure.

- [Microsoft Graph](services/graph.md)
- [Azure Key Vault](providers/key-vault/README.md)

## The factory

The factory reads published Azure specifications, service documentation, and the behavior that released clients expect. It writes behavioral tests, checks them against real Azure, and builds an emulator that passes them. Contributors run the factory as a Copilot plugin, and it delivers each service as a [stack of small pull requests](design/factory.md#delivering-services-in-a-pull-request-stack) for maintainers to review.

| Page | What it covers |
|---|---|
| [Factory design](design/factory.md) | The factory architecture: its components, how a service is built and checked, and the acceptance environment |
| [Factory workflows](design/workflows/README.md) | How the factory chooses a workflow, and one page for each workflow |

The factory design describes the intended design. It links to the code for each part that's built.

## Principles and values

The [design principles](design/principles.md) decide Azure Double's design, the triage of feature requests, and pull request reviews. They're listed in priority order, and each has a test question. The [values](design/values.md) explain that order and show how conflicts between principles are resolved.

## Contributing

| Page | What it covers |
|---|---|
| [Contribution guide](../CONTRIBUTING.md) | How to open an issue or pull request, and the Contributor License Agreement |
| [Contribution review](../CONTRIBUTING.md#review-your-change-with-the-contribution-review-agent) | How to run the `contribution-review` custom agent, which reviews a pull request, a local change, a feature request, or selected Rust files and returns a report without posting it. Its [skill](../.github/skills/contribution-review/SKILL.md) defines the checks and the report format |
| [Changelog](../CHANGELOG.md) | The notable changes in each release, with the pull request and contributor for each entry |
| [Dependency policy](dependency-policy.md) | The rules every dependency meets, how `cargo xtask deny` checks them, and its output |
| [Development tasks](xtask.md) | The `cargo xtask` tasks, with their output, including `cargo xtask ci`, the standard CI suite |
| [Continuous integration](../CONTRIBUTING.md#continuous-integration) | How the CI workflow prepares a container and runs `cargo xtask ci` with external networking disabled |
| [Hermetic runs](hermetic-runs.md) | How `cargo xtask run` gives each check its own containers, networks, volumes, and directories, and removes only those |
| [Agent instructions](../AGENTS.md) | The rules for people and coding agents who change the repository, with links to the instructions for each task |
| [Documentation instructions](../.github/instructions/documentation.instructions.md) | Where pages live and how to write them, including diagrams, screenshots, and terminal output |
