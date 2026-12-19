# Build one service

The [service-build workflow](../../../factory/workflows/service-build.yaml) runs this procedure. Each agent step follows its [step prompt](../../../factory/prompts/service-build).

**Start:** The plugin receives a bounded single-service build request, a [plan](planning.md) dispatches a service, or a [version check](version-update.md) identifies behavior that needs changing. The input names the service, client use case, target base, and required versions.

**Location:** Research and authoring run in the service's Git worktree. Acceptance runs the packaged product and released clients together [without external network access](../README.md#acceptance-environment).

| Step | Checked result and next step |
|---|---|
| Select scope | Record the operations, with their method and path, and the client versions the use case needs. Quote each paragraph, list item, table row, and code block of the use case as a requirement with the fields and behaviors it names, or set it aside with a reason. An operation that a released client calls on another service, or that this service sends to another service, records that service's registered short name in `provided_by`; that service's run writes the operation's scenarios and implements it. If Microsoft provides an emulator or local runtime, call [official integration](official-integration.md) and return its result. Otherwise discover behavior. |
| Discover behavior | Build a specification pack from the service contract, released clients, and observed behavior. Record every form of credential, token, or assertion the pinned clients send each in-scope operation, with the client source that builds it. Identify inputs that change what the client sees, then write scenarios. |
| Write and validate scenarios | Validate each required case against Azure, or reuse a recorded successful Azure run for the same behavior, versions, and conditions. When no reference run is authorized, lock the case from the service contract, documentation, and released-client analysis, report its Azure validation as open, and continue. A case whose authorized reference run has no result holds the build until its result arrives. Lock the expectations before building the fake. Every in-scope operation and experience has a scenario that covers it, or an `unsupported` entry with its sources. Every use-case requirement has a required scenario whose action or expected result mentions each field and behavior it lists, or an `unsupported` entry for what no scenario asserts. Every credential form discovery records is sent by a locked or required scenario that names it on each operation that receives it, or has an `unsupported` entry with its sources. Every case passes the pack validator acceptance runs before any client starts. |
| Build the fake | Implement request and state changes against the locked scenarios. Back each implemented scenario with named tests that run it through the released client against the fake, and list each scenario left unimplemented with its reason and the source that shows it. Keep the tests and documentation with the change, then check the package. Change only the service's registered paths and the files every service build shares. |
| Check and repair | Build the package and run the affected checks. Test each implemented claim against its documented behavior, and write the acceptance suite and specification pack. Return a failure to the agent responsible for the defect; repeat the affected checks. Continue to acceptance when they pass. |
| Run acceptance | Run all required scenarios against the package with unchanged released clients, then against a control product that closes every connection. A failed, missing, or unexpectedly skipped case, an implemented claim whose named tests didn't run and pass, or a scenario that passes under control returns to check and repair. When every required case passes, write the service docs. |
| Write service docs | Write the service's root page `docs/services/<short>/README.md`, in the folder named by its entry in the service registry `docs/services/services.yaml`, link it from the overview, and paste in the coverage matrix that `prompts --coverage-matrix` generates from the scope, discovery, scenarios, build, and acceptance results. Show a command that writes data and one that reads it back, with the output each printed. Capture each Portal page the scope lists in `portal_pages` in the light and dark themes from the built product, headless and offline, or record that the scope lists none. A page whose matrix, screenshots, commands, or links don't match the record returns to this step. When the check passes, publish results. |
| Publish results | Record the tested commit, versions, required count, outcomes, and gaps, and include the service's page and screenshots in the change. Hand the result to the caller for [delivery](README.md#from-a-request-to-a-stack). |

The build check reads file permissions from the [service registry](../../services/services.yaml). A service's registered `provider_crate` is writable only if the build's starting commit contains its package manifest and a direct entry for that package under `[dependencies]` in `crates/azure-double/Cargo.toml` with exactly `path = "../<crate>"`, where `<crate>` is the registered crate directory name. The entry must omit `optional` or set `optional = false`. If the build changes the registered crate and the check cannot read or parse a relevant manifest, it reports `provider-manifest` with the affected path. Register and link a new provider crate before starting a service build that changes its files. The registry also lists service-specific executable files, documentation (including `docs/services/<short>/images/`), and acceptance suites. These paths do not grant access to another service or to shared code beyond the files named in the workflow.

The published `azure_validated_open` list comes from the scenarios, not from offline acceptance outcomes. It includes cases excluded from offline acceptance when they still lack Azure validation. If the list differs, `prompts` reports which IDs to add or remove.

**Return:** A coverage report and tested change for the selected scope, or the specific evidence or input still needed. The [service diagram](../README.md#building-a-service) shows the same sequence.

In select-scope, record the client version as published. For example, use `"version": "1.0.0b1"` for a Python client published with that version. The [shared client schema](../../../factory/workflows/schemas/common.schema.json) checks the version string.

## Document a finished run

A service-build run whose pinned workflow predates the write-service-docs step finishes without a service page. Its page is written afterwards by a separate one-step run, [`service-docs.yaml`](../../../factory/workflows/service-docs.yaml), in the same state folder. That run dispatches the production prompt and applies the production check, so the page meets the same rules as one written in a full run.

1. Commit the current `factory/workflows/`, `factory/schemas/`, `factory/prompts/`, and `docs/services/services.yaml` to the finished run's working-directory branch, so the runner finds the docs prompt and schema there and the check and `prompts --coverage-matrix` resolve each provider through the registry. Build `prompts` from a commit that contains the write-service-docs check, not from the finished run's older check source, and put it on `PATH`. An older `prompts` checks only the page's schema.
2. Run `runner status --state STATE --run RUN`. For each of select-scope, discover-behavior, write-and-validate-scenarios, build-the-fake, and run-acceptance, take the `output` of the last `results[]` entry for that step with `passed: true`. The path is relative to `STATE`.
3. Start the docs run under a new run name:

   ```text
   runner run --state STATE --run RUN-docs --workflow factory/workflows/service-docs.yaml --budget UNITS --workdir DIR \
     --input select-scope=STATE/OUTPUT --input discover-behavior=STATE/OUTPUT \
     --input write-and-validate-scenarios=STATE/OUTPUT --input build-the-fake=STATE/OUTPUT \
     --input run-acceptance=STATE/OUTPUT -- PROGRAM [ARG]...
   ```

   A page that fails the check returns to the step within its attempt limit, as in a full run. The [step prompt](../../../factory/prompts/service-build/write-service-docs.md) says what the agent does when a provider isn't in the service registry.
4. When the docs run completes, commit the page and its images, then record the commit on the finished run with `runner act --state STATE --run RUN --by WHO --action WHAT --reason WHY --commit COMMIT`. The page ships in the same pull request as the emulator change.
