# Services with an official emulator

Some Azure services have an official emulator that Microsoft publishes, such as the [Azure Service Bus emulator](https://learn.microsoft.com/en-us/azure/service-bus-messaging/overview-emulator). For such a service, the factory offers three outcomes, and the person running the factory picks one. When a service has both an integrated official emulator and a double, the person who starts Azure Double picks which one serves the service. This page describes the intended design and links to the code for each part that's built.

## Three outcomes

The person running the factory picks one outcome for each service that has an official emulator. Nothing picks it for them.

| Outcome | What the factory produces | Workflow |
|---|---|---|
| `official` | An integration of the official emulator through its documented controls. The service's page, linked from the [service catalog](../services.md), lists the released-client surface the emulator lacks. | [Integrate an official emulator or local runtime](../factory/workflows/official-integration.md) |
| `double` | A double with full parity with the service's released client SDKs and REST surface. | [Build one service](../factory/workflows/service-build.md) |
| `both` | The integration and the double. The person starting Azure Double [picks which one starts](#choose-the-implementation-at-start). | Both workflows, for the same service |

Pick an outcome from what the official emulator covers:

| When | Pick | Why |
|---|---|---|
| The emulator covers the [required set for the official implementation](../factory/workflows/official-integration.md#required-scenarios-for-each-side) | `official` | The integration alone serves those tests, and the factory doesn't build a second implementation. |
| The emulator leaves released-client surface uncovered | `both` | People who rely on the official emulator keep it, and the double serves the surface the emulator lacks. |
| The emulator's package or image can't be used where Azure Double runs, for example because its installation terms don't fit | `double` | The double serves the service without the emulator. |

A general-purpose local runtime, such as the [Azure Functions](https://learn.microsoft.com/en-us/azure/azure-functions/functions-develop-local) host or the [Logic Apps Standard](https://learn.microsoft.com/en-us/azure/logic-apps/create-standard-workflows-visual-studio-code) workflow engine, runs the application's own code. The factory integrates it and builds no double of it, as [the official-integration workflow](../factory/workflows/official-integration.md) describes.

## Why the person picks

The three outcomes and the start-time choice follow three ideas:

- **Easy things are easy** ([Easy things easy, hard things possible](principles.md#p22-easy-things-easy-hard-things-possible)). `azure-double start` with no implementation option serves every released client of the service and needs nothing installed beyond Azure Double ([No environment setup beyond install](principles.md#p5-no-environment-setup-beyond-install)).
- **Hard things are possible.** A person who relies on the official emulator selects it with one start option, and a person who builds Azure Double picks the outcome that fits the service.
- **People choose, and nothing is chosen for them.** The factory doesn't pick an outcome, and `azure-double start` doesn't replace the chosen implementation with the other one. An error says what to change instead ([Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people), [Least astonishment](principles.md#p15-least-astonishment)).

A double built for `double` or `both` takes its scope from the service's released client SDKs and its REST specification, not from one application's use case, because a person who picks a double expects every test their released clients can run to work. [Fake only what tests need](principles.md#p8-fake-only-what-tests-need) still applies: the tests are the released clients' operations. [Support only proven behavior](principles.md#p3-support-only-proven-behavior) still applies too: an operation that no released-client scenario has shown working fails with an error that names it, and the [write-and-validate-scenarios step](../../factory/prompts/service-build/write-and-validate-scenarios.md) lists it in its `unsupported` entries.

## How the factory produces each side

Scope selection records the outcome with the scope. The build request names the outcome the person picked on a line of its own, such as `Outcome: both`. The [select-scope prompt](../../factory/prompts/service-build/select-scope.md) records `official_implementation` as `true` when Microsoft publishes and supports one, even one that serves only some of the selected operations, records whether it's an `emulator` or a `local-runtime`, and records the requested outcome as `official`, `double`, or `both`. A local runtime takes `official`, because the factory doesn't double it. The [service-build workflow](../../factory/workflows/service-build.yaml) routes the scope by its outcome. A request that names no outcome the service can take, such as a request for a service with an official emulator that has no `Outcome:` line, blocks at scope selection: the scope's `block` gives the cause, names the `service` input as the missing input, and says which line clears it, offering only outcomes the service can take, and a new `service` input resumes the run at scope selection. The [prompts check](../../factory/checks/prompts/src/outcome.rs) compares the recorded outcome and the flags that route it with the request.

- For `official`, the service build calls [official integration](../factory/workflows/official-integration.md) and returns its result.
- For `double`, the service build discovers behavior and builds the double, as [Build one service](../factory/workflows/service-build.md) describes.
- For `both`, the service build calls official integration through its `integrate-before-double` step and then builds the double in the same worktree. Scope selection keeps each selected operation the official implementation doesn't serve, so the double takes over each required scenario the official implementation didn't pass, with the same case, and each selected operation it doesn't serve. A taken-over case whose expected result isn't settled stays unlocked: a pending reference run holds the run, and an open case is reported as a gap instead of built. The published result reports each side's coverage separately. Each side returns its own coverage, and [Required scenarios for each side](../factory/workflows/official-integration.md#required-scenarios-for-each-side) says which scenarios each side must pass.

Each side reports its coverage in the one format that every service uses: the coverage matrix in the [matrix schema](../../factory/schemas/matrix.schema.json), which gives each scenario its level and evidence, and the `unsupported` entries of the [write-and-validate-scenarios step](../../factory/prompts/service-build/write-and-validate-scenarios.md), which list what isn't served with their sources. The [service catalog](../services.md) has one row for each implementation of the service, such as `Azure Service Bus (official emulator)` and `Azure Service Bus (double)`, and each row links that implementation's matrix. A reader compares the two rows to see what each implementation covers and what it lacks. The official side's matrix comes from released-client tests of the pinned emulator, and each `unsupported` entry cites the test that failed or the Microsoft page that states the limitation.

## Choose the implementation at start

A service that has both implementations has one more start option, named after the service in the way the listener options such as `--key-vault-port` are: `--<service>-implementation <double|official>`. For example, `--service-bus-implementation official` and `--app-configuration-implementation official` select the official emulators. The default is `double`, for the reason that [the values document](values.md#example-conflicts-with-resolution) gives. Which services start and how their endpoints are addressed work as [Start Azure Double](../start-azure-double.md) describes for the other listeners. The startup output and the `--output json` object name the implementation that serves each such service.

The choice is made before anything starts. `azure-double start` checks that the selected implementation is installed, for example that each pinned image and dependency the official emulator needs, such as the Service Bus emulator image and the SQL Server Linux image it depends on, is available to the container runtime, before it binds a listener or prints the banner. When it isn't, the command writes the reason and the fix to standard error and exits with status `1`, as a listener that can't bind does. It never starts the other implementation in its place. The message states every missing package or image, how to install them, and the option that selects the other implementation. Microsoft's [Service Bus emulator setup](https://learn.microsoft.com/en-us/azure/service-bus-messaging/test-locally-with-service-bus-emulator) runs two containers, the emulator and SQL Server Linux, "a dependency for the emulator", so the message for Service Bus names both images:

```text
The official Azure Service Bus emulator images <emulator-image> and <sql-server-image> aren't installed, so Azure Service Bus can't start. Pull <emulator-image> and <sql-server-image> with your container runtime, or choose the double with --service-bus-implementation double.
```

A value other than `double` or `official` is a [usage error](../cli.md#usage-errors) and exits with status `2`:

```text
Invalid implementation "emulator" for --service-bus-implementation. Choose double or official. Run 'azure-double start --help' for usage.
```

## First services

Azure App Configuration and Azure Service Bus are the first services planned for `both`. Each has an official emulator, and the table shows what Microsoft's page for each emulator says it covers and lacks.

| Service | Official emulator | What Microsoft's page says it covers and lacks |
|---|---|---|
| [Azure App Configuration](https://learn.microsoft.com/en-us/azure/azure-app-configuration/overview) | [App Configuration emulator](https://learn.microsoft.com/en-us/azure/azure-app-configuration/emulator-overview), a container image or a build from source | The page lists the available authentication as anonymous and HMAC, and the available APIs as `/keys`, `/kv`, `/labels`, `/locks`, `/revisions`, and `/snapshots`. [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/what-is-entra) authentication isn't among the available features. |
| [Azure Service Bus](https://learn.microsoft.com/en-us/azure/service-bus-messaging/service-bus-messaging-overview) | [Service Bus emulator](https://learn.microsoft.com/en-us/azure/service-bus-messaging/overview-emulator), a Linux container | The page lists these limitations: no JMS streaming, no partitioned entities, and AMQP over TCP only, without AMQP WebSockets. It also says the emulator doesn't support Microsoft Entra ID integration, virtual network integration, activity logs, a UI portal, autoscale, geo-disaster recovery, large messages, or visual metrics and alerts, and that data and entities don't persist after a container restart. |

The official-integration run for each service records the exact released-client surface the emulator lacks by testing it with released clients. The double, with full parity, serves that surface along with the rest of the service.
