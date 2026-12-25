# Why Azure Double?

Suppose an application grants access only to members of a particular group. Does it check the right group, let members in, and keep nonmembers out?

Now suppose [Microsoft Graph throttles the request](https://learn.microsoft.com/en-us/graph/throttling). Does the application retry, report that the check failed, or mistake the failure for a negative answer?

Azure Double is an experiment in testing both everyday behavior and failures on demand, locally, with the same published clients the application uses in [Azure](https://learn.microsoft.com/en-us/azure/).

## What a mock can miss

A mock that always returns `true` can hide a bug where the application checks the wrong group. A stateful fake lets a test put the user in one group but not another, so which group the application checks changes the result.

With Azure Double, the test can [set a fault rule](management.md) that returns `429 Too Many Requests` for the next three matching requests. The fourth gets through to the local service. The test can run the published client, inspect the request log to see whether it retried, and check what the user sees. The test controls the failure without prescribing how the client handles it.

## Why not run every test against Azure?

Run tests against Azure to find out how Azure behaves. But a test shouldn't generate enough traffic to trigger throttling just to check how the application handles it. Other tests running at the same time can get throttled too if they share the same quota. Even a successful request can depend on who last changed a shared test tenant.

Two coding agents can run tests at the same time on one machine. Each starts a separate Azure Double instance on different ports and points its application at [that instance's local endpoints](start-azure-double.md#read-startup-output). Each instance has its own test state, so a group change or a throttling rule in one test doesn't affect the other. Developers and continuous integration jobs can run the same supported scenarios without a subscription, real credentials, or external network access. An agent can repeat a failure as it edits the application, and a developer can reproduce it without reconstructing a shared tenant.

An API emulator tests an application that calls the service; it doesn't run or validate the service's own implementation. Local tests complement testing against Azure. They don't replace production-scale, hardware, security, or distributed-systems validation.

## Why another emulator?

The Azure Double team considered contributing to the [existing projects](#prior-art) that already do excellent work in local cloud testing. If the goal were to add a missing operation to an emulator, an upstream contribution would be a natural choice.

Azure Double tests whether a factory can keep many emulators accurate as their services change. That affects how contributors build each emulator, what evidence they require before calling an operation supported, and how they detect changes in Azure. Adding operations one at a time wouldn't test that approach. A separate project lets the team try it across services without asking another project's maintainers to change how they build and review every contribution.

The people who build a service are also well placed to maintain its emulator. They know which details clients rely on and when those details change. All while open source lets teams share test cases and contribute fixes upstream when they find differences.

## Why not an emulator for each service?

Several Azure services already have dedicated emulators, including [Azurite for Azure Storage](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite), the [Azure Cosmos DB emulator](https://learn.microsoft.com/en-us/azure/cosmos-db/emulator), and the [Azure Service Bus emulator](https://learn.microsoft.com/en-us/azure/service-bus-messaging/overview-emulator).

However, an application often crosses service boundaries. For example, it can get a token from [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/identity-platform/) and use it to [check group membership](building.md#try-it-check-a-group-membership) through Microsoft Graph. Two independent fakes can each return a plausible response even if they disagree about which tenant the caller belongs to. The test needs both services to agree on the caller and the directory, and a way to change one condition at a time.

That said, The [factory workflow](factory/workflows/official-integration.md) explains how contributors integrate official emulators and local runtimes through documented controls and record gaps.

## Why a factory?

The hard part is keeping a fake accurate as the service and its clients change. An API specification can describe a request and its response without telling you how a released client reacts to a particular error or what a second request observes after the first changes a resource.

The [factory](../CONTRIBUTING.md#the-factory) turns those questions into executable scenarios. Contributors can check a scenario against Azure, then run it against the local fake with a released client. When the results differ, the scenario gives contributors a way to reproduce the difference and check a fix. Coding agents can repeat that work across operations. Generating more code alone can't tell them which result is right.

To judge whether the factory approach scales, compare the effort to add an operation, detect a change in service behavior, and restore fidelity after a change. Those measures complement the time it takes a developer to get useful feedback from a local test.

A passing local test and a comparison with Azure answer different questions. The first shows what the application does against the fake. The second checks whether the fake reproduces the Azure behavior the test depends on. See [Support only proven behavior](design/principles.md#p3-support-only-proven-behavior) for how Azure Double handles unsupported operations. Start with the [features](services.md) and check the [service guides](services.md) for evidence and differences before deciding which tests to run locally.

## What Azure Double Covers

An emulator is a stateful local fake of one Azure service. Tests reach it through local endpoints with unmodified published Azure clients, without external network access, and a test controls each input the emulator reads from its surroundings, such as the current time or the caller's location.

The project's plan has two parts:

- A local environment with one CLI and management experience for Azure control-plane and data-plane fakes.
- An installable Copilot plugin to help contributors research service contracts, build additional emulators, and verify them with real clients.

The compatibility goals are unmodified published [Azure SDKs](https://azure.github.io/azure-sdk/), [custom cloud registration](https://learn.microsoft.com/en-us/cli/azure/cloud#az-cloud-register) through [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli), HTTP where the client's security checks allow it and HTTPS where required, and operation without external network access.

The initial service focus is the required subsets of [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) providers, [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis), [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview), [Azure Key Vault](https://learn.microsoft.com/en-us/azure/key-vault/general/overview), and [managed identities for Azure resources](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview), where the [Azure Instance Metadata Service](https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service?tabs=linux) issues tokens for a managed identity.

When Microsoft provides a local runtime, the factory is designed to integrate it, such as [Azure Functions Core Tools](https://learn.microsoft.com/en-us/azure/azure-functions/functions-run-local?tabs=linux) for Azure Functions. When Microsoft provides an official emulator, such as [Azurite](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite) for Azure Storage, the person running the factory picks whether the factory integrates it, builds a double, or does both.

## Prior art

These projects are prior art for different approaches to local cloud testing.

| Area | Prior art |
|---|---|
| Local environments for several Azure services | [Floci Az](https://github.com/floci-io/floci-az), [LocalStack](https://docs.localstack.cloud/azure/services/), [Vera](https://vera-platforms.com/emulator/), [Armite](https://github.com/ioflux-org/armite), [miniblue](https://github.com/moabukar/miniblue), [cloudemu](https://github.com/stackshy/cloudemu), [Azuniverse](https://github.com/monk-eee/azuniverse) |
| Orchestrating existing Azure emulators | [azlocal](https://github.com/DanielTangnes/azlocal) |
| Emulators for individual Azure services | [Azurite](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite), [Azuifer](https://github.com/monk-eee/azuifer), [Azure Cosmos DB emulator](https://learn.microsoft.com/en-us/azure/cosmos-db/emulator), [Azure Service Bus emulator](https://learn.microsoft.com/en-us/azure/service-bus-messaging/overview-emulator), [Azure Event Hubs emulator](https://learn.microsoft.com/en-us/azure/event-hubs/overview-emulator), [Azure App Configuration emulator](https://learn.microsoft.com/en-us/azure/azure-app-configuration/emulator-overview), [entra-emulator](https://github.com/calvinchengx/entra-emulator), [Lowkey Vault](https://github.com/nagyesta/lowkey-vault) |
| Official local runtimes for Azure services | [Azure Functions Core Tools](https://github.com/Azure/azure-functions-core-tools) |
| Isolated database state for parallel tests | [Azure Cosmos DB emulator database branching](https://devblogs.microsoft.com/cosmosdb/announcing-database-branching-for-the-azure-cosmos-db-emulator-in-public-preview/) gives each task a writable branch from the same sealed test data. Each branch keeps its own writes. |
| Simulating API responses | [Dev Proxy](https://learn.microsoft.com/en-us/microsoft-cloud/dev/dev-proxy/how-to/mock-responses) |
| Interoperable local service suites | [Firebase Local Emulator Suite](https://firebase.google.com/docs/emulator-suite) |
| Running applications and their dependencies together | [Aspire](https://aspire.dev/), [Testcontainers](https://testcontainers.com/) |
| Fault injection in deployed environments | [Azure Chaos Studio](https://learn.microsoft.com/en-us/azure/chaos-studio/chaos-studio-overview) |
| Agent-maintained emulation | [AWS Emulator](https://github.com/aws/aws-emulator), which agents maintain from service models, and its [evaluation suite](https://github.com/aws/aws-emulator-evaluation-suite), which measures fidelity with workflows verified against live services, including failure cases. |
| Other tools for local testing | [Moto](https://github.com/getmoto/moto) |

Know of other tools? [Edit this page](https://github.com/Azure/double/edit/main/docs/motivation.md).
