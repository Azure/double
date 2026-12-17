# Integrate an official emulator or local runtime

**Start:** [Service scope selection](service-build.md) finds a Microsoft implementation for the requested service. The caller supplies the client scenario, target versions, and worktree. The integration uses that worktree; it does not start a second implementation of the service.

| Step | Check and next action |
|---|---|
| Select the package | Pin the official package or image and check its installation terms, supported operations, and offline dependencies. Record a gap if the requested scenario depends on Azure. |
| Expose its controls | Give each CLI command a documented control to call. For example, `open` can launch the tool's documented interface. Record omitted controls and the reasons. Use the documented telemetry switch where one exists. |
| Test what the client sees | Install and start the pinned implementation in the isolated acceptance environment. Exercise its controls and the required scenarios with released clients. Repair a defective integration; report a limitation in the official implementation as a gap. |
| Return to the service run | Supply the command group, tests, documentation, and coverage for the tested version. A missing required behavior prevents acceptance; it does not authorize a replacement engine. |

For [Logic Apps Standard](https://learn.microsoft.com/en-us/azure/logic-apps/create-standard-workflows-visual-studio-code) and [Azure Functions](https://learn.microsoft.com/en-us/azure/azure-functions/functions-develop-local), the official local runtime runs the application's workflow or function. For example, an alert fires and calls a local logic app. The workflow adds a message to a local queue, and a second client reads it. Azure Double supplies the surrounding services; it does not implement the workflow engine, connectors, or Functions host. A workflow that needs a cloud-hosted managed connector remains unsupported offline.
