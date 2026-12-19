# Integrate an official emulator or local runtime

**Start:** [Service scope selection](service-build.md) finds a Microsoft implementation for the requested service. For an official emulator, scope selection also records the `official` or `both` outcome that the person running the factory picked, as [Services with an official emulator](../../design/official-emulators.md#three-outcomes) describes. The caller supplies the client scenario, target versions, and worktree. The integration uses that worktree; it does not start a second implementation of the service. Today a successful integration completes the service run, as [`service-build.yaml`](../../../factory/workflows/service-build.yaml) routes it. For `both`, a planned runner change continues the run to build the double in the same worktree after this workflow returns.

| Step | Check and next action |
|---|---|
| Select the package | Pin the official package or image and check its installation terms, supported operations, and offline dependencies. Record a gap if the requested scenario depends on Azure. |
| Expose its controls | Give each CLI command a documented control to call. For example, `open` can launch the tool's documented interface. Record omitted controls and the reasons. Use the documented telemetry switch where one exists. |
| Test what the client sees | Install and start the pinned implementation in the isolated acceptance environment. Exercise its controls and the required scenarios with released clients. Repair a defective integration; report a limitation in the official implementation as a gap. |
| Return to the service run | Supply the command group, tests, documentation, and coverage for the tested version, in the coverage matrix format every service uses, which gives each scenario its level and evidence, with each released-client operation the official implementation lacks recorded with its source as an `unsupported` entry of the [write-and-validate-scenarios step](../../../factory/prompts/service-build/write-and-validate-scenarios.md). The [service catalog](../../supported-functionality.md#services) shows that matrix in the official implementation's own row. [Required scenarios for each side](#required-scenarios-for-each-side) says which missing behaviors block acceptance. |

## Required scenarios for each side

The required scenarios are the released clients' operations, as [Services with an official emulator](../../design/official-emulators.md#why-the-person-picks) describes. The outcome the person picked decides which side must pass each one.

| Outcome | The official implementation passes | The double passes |
|---|---|---|
| `official` | Every required scenario. A missing required behavior blocks acceptance of the integration. | Not built. |
| `both` | Every required scenario except a documented limitation of the official implementation. That limitation is a coverage gap in the official row, recorded with its source as an `unsupported` entry, because the double owns the requirement. | Every required scenario, including each one the official implementation lacks. A double that fails one blocks the run. |

A limitation is documented when a Microsoft page states it or a released-client test of the unmodified, pinned implementation shows it. A defect in the integration itself blocks acceptance in either outcome: for example, the pinned package doesn't install or start, a documented control doesn't work, or the integration configures the official implementation wrongly. No outcome authorizes changing or replacing the official implementation inside the integration.

For [Logic Apps Standard](https://learn.microsoft.com/en-us/azure/logic-apps/create-standard-workflows-visual-studio-code) and [Azure Functions](https://learn.microsoft.com/en-us/azure/azure-functions/functions-develop-local), the official local runtime runs the application's workflow or function. For example, an alert fires and calls a local logic app. The workflow adds a message to a local queue, and a second client reads it. Azure Double supplies the surrounding services; it does not implement the workflow engine, connectors, or Functions host. A workflow that needs a cloud-hosted managed connector remains unsupported offline.
