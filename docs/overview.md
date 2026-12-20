# Azure Double overview

This page indexes the service guides and the samples, and states the project's scope. The [README](../README.md) says what Azure Double is, how to install it, and where each user page is. [Why Azure Double?](motivation.md) explains why the project pairs local emulators with a factory that checks their behavior. [Supported functionality](supported-functionality.md) lists each emulated service and its status.

## Services

Each emulated service has a page for test authors. It lists the operations the emulator serves, the released client setup, the acceptance scenarios, and the differences from Azure.

| Page | What it covers |
|---|---|
| [Microsoft Entra ID authority](services/entra/README.md) | [Pick a local test account](services/entra/README.md#local-sign-in), HTTPS sign-in, application tokens, signing keys, and local protocol tests |
| [Azure Resource Manager](services/arm/README.md) | Discover local endpoints with the Azure CLI, [list subscriptions](services/arm/README.md#list-subscriptions), and [read a subscription](services/arm/README.md#read-a-subscription) by ID |
| [Microsoft Graph](services/graph/README.md) | Directory reads, membership checks, and released-client coverage |
| [Azure Key Vault](services/key-vault/README.md) | Operation coverage, released-client coverage, and differences from Azure for Azure Key Vault |
| [Azure DevOps](services/azure-devops/README.md) | Opt-in project and Git workflows by organization and project, PR fixtures, and local extension hosting |

## Samples

Each sample is a small app that runs against Azure Double with released Azure clients. Its page walks through its dev container from a clean clone to a working app.

| Page | What it covers |
|---|---|
| [Contoso Expenses](samples/contoso-dotnet.md) | An [ASP.NET Core](https://learn.microsoft.com/en-us/aspnet/core/) app that signs a user in and out with [Microsoft.Identity.Web](https://learn.microsoft.com/en-us/entra/msal/dotnet/microsoft-identity-web/) and shows the signed-in account, started with one command in its dev container |

## Project scope

The project's plan has two parts:

- A local environment with one CLI and management experience for Azure control-plane and data-plane fakes.
- An installable Copilot plugin to help contributors research service contracts, build additional emulators, and verify them with real clients.

The compatibility goals are unmodified published [Azure SDKs](https://azure.github.io/azure-sdk/), [custom cloud registration](https://learn.microsoft.com/en-us/cli/azure/cloud#az-cloud-register) through [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli), HTTP where the client's security checks allow it and HTTPS where required, and operation without external network access.

The initial service focus is the required subsets of [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) providers, [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis), [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview), [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview), and [managed identities for Azure resources](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview), where the [Azure Instance Metadata Service](https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service?tabs=linux) issues tokens for a managed identity.

When Microsoft provides a local runtime, the factory is designed to integrate it, such as the local host for Azure Functions. When Microsoft provides an official emulator, such as [Azurite](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite) for Azure Storage, the person running the factory picks whether the factory integrates it, builds a double, or does both.

## The factory

The factory builds each emulator and checks it with released Azure clients. Contributors run it, and the [contribution guide](../CONTRIBUTING.md#the-factory) describes it.

## Principles and Values

The [design principles](design/principles.md) decide Azure Double's design, the triage of feature requests, and pull request reviews. They're listed in priority order, and each has a test question. The [values](design/values.md) explain that order and show how conflicts between principles are resolved.
