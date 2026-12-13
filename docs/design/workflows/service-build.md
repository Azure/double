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
| Run acceptance | Run all required scenarios against the package with unchanged released clients, then against a control product that closes every connection. A failed, missing, or unexpectedly skipped case, an implemented claim whose named tests didn't run and pass, or a scenario that passes under control returns to check and repair. When every required case passes, write the service docs. |
| Write service docs | Write the service's page `docs/services/<short>.md`, named by its entry in the service registry `docs/services/services.yaml`, link it from the overview, and paste in the coverage matrix that `prompts --coverage-matrix` generates from the scope, discovery, scenarios, build, and acceptance results. Show a command that writes data and one that reads it back, with the output each printed. Capture each Portal page the scope lists in `portal_pages` in the light and dark themes from the built product, headless and offline, or record that the scope lists none. Generate the [service catalog](#service-catalog), index, and README progress block from those same accepted inputs. A page or catalog whose evidence, screenshots, commands, links, or summaries don't match the record returns to this step. When the check passes, publish results. |
| Publish results | Record the tested commit, versions, required count, outcomes, and gaps, and include the service's page and screenshots in the change. Hand the result to the caller for [delivery](README.md#from-a-request-to-a-stack). |

**Return:** A coverage report and tested change for the selected scope, or the specific evidence or input still needed. The [service diagram](../factory.md#building-a-service) shows the same sequence.

## Service catalog

The mandatory documentation gate updates the [service catalog](../../services/README.md) after acceptance, before publication. The [catalog generator and check](../../../factory/checks/prompts/src/catalog.rs) use the same five inputs as the service page's matrix. This follows [Support only proven behavior](../principles.md#p3-support-only-proven-behavior): listeners and registry entries alone cannot increase the progress count. It follows [Don't repeat yourself (DRY)](../principles.md#p14-dont-repeat-yourself-dry): the agent supplies evidence, not independently maintained summary counts.

Run this command from the service's repository root after writing its page, using the accepted output files from the run:

```shell
prompts --service-catalog docs/services --input select-scope <file> --input discover-behavior <file> --input write-and-validate-scenarios <file> --input build-the-fake <file> --input run-acceptance <file>
prompts --check-service-catalog docs/services
```

The first command writes `docs/services/<short>.coverage.json`, regenerates `docs/services/README.md`, and replaces only the marked progress block in the root README. Its record includes the tested scope, API versions, released-client versions, product digest, passed scenario IDs and tests, open Azure validation, and the page matrix's checksum. The record describes the service's current scope; an extension retains existing supported scenarios in its scope and acceptance suite, rather than replacing them with only the new cases. A failed acceptance, an untested implemented claim, or a control run that passes cannot create a coverage record.

The second command checks the records against their schema and service-page matrices, and rejects stale summaries without changing files. It also checks the previous delivery's coverage at Git `HEAD`, so deleting a record cannot silently discard supported scenarios. `cargo xtask ci` runs this freshness check. To regenerate summaries after changing only the registry or dated inventory, run `prompts --service-catalog docs/services` without inputs. Removing an emulator requires removing its provider registration and coverage record together; the known Azure service remains in the inventory and denominator. The check reads only this working tree and its `HEAD`, never other branches or the factory's external state directory.

The progress bar counts services with accepted partial API coverage against the [full dated inventory of known Azure services](../../services/inventory.md). That inventory, not the provider registry, supplies the denominator. The target is 100% Azure parity at a known date and a matching release; the breadth percentage does not itself establish full API or behavior parity. Every inventoried service appears in the index, including those with no emulator. A dependency listed as provided by another service does not establish that service's support. A service without a coverage record appears as **No accepted coverage**, without a placeholder service page.

The docs output's `catalog` field identifies its generated record. Contract 5 checks that it matches the run's accepted inputs and that both summaries are current. Runs pinned to older contracts keep their original requirements; the backfill workflow below uses contract 5. Publish the record, index, README, detailed page, and screenshots in the same change as the emulator. No service is counted from an implementation that exists only on another branch.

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

   A page that fails the check returns to the step within its attempt limit, as in a full run. A provider missing from the service registry is a blocker for the agent to report. If the provider's page is added in a later pull request of the same stack, `prompts --service-links docs/services` checks the link when that pull request runs CI. The agent never writes a placeholder page.
4. When the docs run completes, commit the page, its images, its generated coverage record, the service index, and the README progress block, then record the commit on the finished run with `runner act --state STATE --run RUN --by WHO --action WHAT --reason WHY --commit COMMIT`. These artifacts ship in the same pull request as the emulator change.
