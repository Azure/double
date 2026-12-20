# Integrate an official emulator or local runtime

**Start:** [Service scope selection](service-build.md) sets `official_implementation` to `true` because a Microsoft implementation covers the selected operations. Recording the `official` or `both` outcome a person picks for an official emulator is planned, as [Services with an official emulator](../../design/official-emulators.md#how-the-factory-produces-each-side) describes. The caller supplies the client scenario, target versions, and worktree. The integration uses that worktree; it does not start a second implementation of the service. A successful integration completes the service run, as [`service-build.yaml`](../../../factory/workflows/service-build.yaml) routes it. For `both`, a planned runner change continues the run to build the double in the same worktree after this workflow returns.

| Step | Check and next action |
|---|---|
| Select the package | Pin the official package or image and check its installation terms, supported operations, and offline dependencies. Record a gap if the requested scenario depends on Azure. |
| Expose its controls | Give each CLI command a documented control to call. For example, `open` can launch the tool's documented interface. Record omitted controls and the reasons. Use the documented telemetry switch where one exists. |
| Test what the client sees | Install and start the pinned implementation in the isolated acceptance environment. Exercise its controls and the required scenarios with released clients. Repair a defective integration; report a limitation in the official implementation as a gap. |
| Return to the service run | Supply the command group, tests, documentation, and coverage for the tested version, in the coverage matrix format every service uses, which gives each scenario its level and evidence, with each released-client operation the official implementation lacks recorded with its source as an `unsupported` entry of the [write-and-validate-scenarios step](../../../factory/prompts/service-build/write-and-validate-scenarios.md). The [service catalog](../../supported-functionality.md#services) shows that matrix in the official implementation's own row. [Required scenarios for each side](#required-scenarios-for-each-side) says which missing behaviors block acceptance. |

## Required scenarios for each side

Each side has its own required set. For the official implementation, the required scenarios cover the operations scope selection selected and the credential forms released clients send for them, which are the surface the service's users test with. A released-client operation outside that scope that the official implementation lacks is reported, not required: it is an `unsupported` entry with its source in the official row, and it doesn't block acceptance. For the double, the required scenarios are the released clients' operations, as [Why the person picks](../../design/official-emulators.md#why-the-person-picks) describes. The outcome the person picked decides which side must pass each one.

| Outcome | The official implementation passes | The double passes |
|---|---|---|
| `official` | Every scenario in the official implementation's required set. A missing behavior in that set blocks acceptance of the integration; a gap outside it is reported in the official row. | Not built. |
| `both` | Every scenario in the official implementation's required set except a documented limitation of the official implementation. That limitation is a coverage gap in the official row, recorded with its source as an `unsupported` entry, because the double owns the requirement. | Every released-client operation, including each one the official implementation lacks. A double that fails one blocks the run. |

A limitation is documented when a Microsoft page states it or a released-client test of the unmodified, pinned implementation shows it. A defect in the integration itself blocks acceptance in either outcome: for example, the pinned package doesn't install or start, a documented control doesn't work, or the integration configures the official implementation wrongly. No outcome authorizes changing or replacing the official implementation inside the integration.

For [Logic Apps Standard](https://learn.microsoft.com/en-us/azure/logic-apps/create-standard-workflows-visual-studio-code) and [Azure Functions](https://learn.microsoft.com/en-us/azure/azure-functions/functions-develop-local), the official local runtime runs the application's workflow or function. For example, an alert fires and calls a local logic app. The workflow adds a message to a local queue, and a second client reads it. Azure Double supplies the surrounding services; it does not implement the workflow engine, connectors, or Functions host. A workflow that needs a cloud-hosted managed connector remains unsupported offline.

## Workflow contract

[`official-integration.yaml`](../../../factory/workflows/official-integration.yaml) defines these steps for the [factory runner](../../../factory/runner/README.md), and the `prompts` check holds each step's output to its schema and to the rules in [`official.rs`](../../../factory/checks/prompts/src/official.rs). The service build's `official-integration` call step checks the returned result against the same [`official-result.schema.json`](../../../factory/workflows/schemas/official-result.schema.json).

A live service build needs two more pieces to run the workflow: a prompt for each agent step under `factory/prompts/official-integration/`, and a dispatch program or runner that runs a `workflow:` call step as a child workflow and returns its checked result. The runner hands that step to the dispatch program, and no dispatch program in the repository runs a child workflow.

| Step | Agent | Output | The check fails |
|---|---|---|---|
| `select-package` | Linden | [`package.schema.json`](../../../factory/workflows/schemas/package.schema.json) | A package other than the scope's official implementation, a digest that isn't `sha256:`, a scope operation left out or listed twice, a `gap` flag or `block` that disagrees with the items that hold the run, or a `block` that names `package-decisions` when the package can't run offline or names no input when decisions can settle every item. |
| `expose-controls` | Rowan | [`controls.schema.json`](../../../factory/workflows/schemas/controls.schema.json) | A command or omitted control the package didn't document, a documented control neither called nor omitted, a command listed twice, another digest, or telemetry left on where the package records a switch. |
| `test-client-view` | Ellis | [`client-view.schema.json`](../../../factory/workflows/schemas/client-view.schema.json) | An output that doesn't follow its schema. |
| `return-result` | Sage | [`official-result.schema.json`](../../../factory/workflows/schemas/official-result.schema.json) | An output that doesn't follow its schema. |

A decision in `package-decisions` or `test-decisions` follows [`decisions.schema.json`](../../../factory/workflows/schemas/decisions.schema.json) and settles one item. Only the person running the factory makes it. `accept-terms` accepts installation terms that need acceptance. `leave-unsupported` leaves a scope operation or a required scenario unsupported, and the result then reports it as a gap. No decision authorizes building a replacement for the official implementation.
