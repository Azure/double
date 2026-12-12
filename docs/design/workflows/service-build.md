# Build one service

The [service-build workflow](../../../factory/workflows/service-build.yaml) runs this procedure. Each agent step follows its [step prompt](../../../factory/prompts/service-build).

**Start:** The plugin receives a bounded single-service build request, a [plan](planning.md) dispatches a service, or a [version check](version-update.md) identifies behavior that needs changing. The input names the service, client use case, target base, and required versions.

**Location:** Research and authoring run in the service's Git worktree. Acceptance runs the packaged product and released clients together [without external network access](../factory.md#acceptance-environment).

| Step | Checked result and next step |
|---|---|
| Select scope | Record the operations, with their method and path, and the client versions the use case needs. Quote each paragraph, list item, table row, and code block of the use case as a requirement with the fields and behaviors it names, or set it aside with a reason. An operation that a released client calls on another service, or that this service sends to another service, names that service's registered short name in `provided_by`; its run owns the operation. If Microsoft provides an emulator or local runtime, call [official integration](official-integration.md) and return its result. Otherwise discover behavior. |
| Discover behavior | Build a specification pack from the service contract, released clients, and observed behavior. Identify inputs that change what the client sees, then write scenarios. |
| Write and validate scenarios | Validate each required case against Azure, or reuse a recorded successful Azure run for the same behavior, versions, and conditions. When no reference run is authorized, lock the case from the service contract, documentation, and released-client analysis, report its Azure validation as open, and continue. A case whose authorized reference run hasn't run yet holds the build until its result arrives. Lock the expectations before building the fake. Every in-scope operation and experience has a scenario that covers it, or an `unsupported` entry with its sources. Every use-case requirement has a required scenario that names each field and behavior it lists, or an `unsupported` entry for what no scenario asserts. |
| Build the fake | Implement request and state changes against the locked scenarios. Back each implemented scenario with named tests that run it through the released client against the fake, and list each scenario left unimplemented with its reason and the source that shows it. Keep the tests and documentation with the change, then check the package. |
| Check and repair | Build the package and run the affected checks. Test each implemented claim against its documented behavior, and write the acceptance suite and specification pack. Return a failure to the agent responsible for the defect; repeat the affected checks. Continue to acceptance when they pass. |
| Run acceptance | Run all required scenarios against the package with unchanged released clients, then against a control product that closes every connection. A failed, missing, or unexpectedly skipped case, an implemented claim whose named tests didn't run and pass, or a scenario that passes under control returns to check and repair. |
| Publish results | Record the tested commit, versions, required count, outcomes, and gaps. Hand the result to the caller for [delivery](README.md#from-a-request-to-a-stack). |

**Return:** A coverage report and tested change for the selected scope, or the specific evidence or input still needed. The [service diagram](../factory.md#building-a-service) shows the same sequence.
