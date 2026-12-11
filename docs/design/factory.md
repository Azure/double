# How the Azure Double factory builds an emulator

The factory starts with published Azure specifications, service documentation, and the behavior expected by released clients. It writes behavioral tests, validates them against real Azure or reuses applicable Azure-validated scenarios, and builds a stateful local fake that passes the required scenarios. The same scenarios exercise the packaged product with released clients in an environment without external network access.

Azure Double's factory drives deterministic workflow execution, isolated acceptance, and recovery of completed work.

This design specifies the factory. Its workflow files, checks, and acceptance environment are required artifacts. The [principles](principles.md) govern its behavior, and the [values document](values.md) explains the values the principles are rooted in and helps agents weigh trade-offs between both the principles and the values.

## Components

The factory is an installable Copilot plugin that conforms to the [Agent Plugins](https://agent-plugins.org/specification) standard. A contributor starts a service or client-version run with one command. A person can use Azure Double without installing or running the factory.

| Component | Purpose |
|---|---|
| Workflow | A declarative definition of steps, inputs, checks, transitions, limits, and restart behavior for one kind of work. |
| Runner | Executes the workflow, runs checks, records results, and selects the next step from declared transitions. |
| Agent | A named model-assisted role that performs a judgment task or repairs an artifact when the runner dispatches it. |
| Model provider | The service or local model used by an agent. Its connection belongs to the agent host and is separate from the acceptance environment. |
| Specification pack | The selected contracts, source references, client analysis, and test expectations for a run. |
| Coverage matrix | The supported behavior, client versions, evidence, and acceptance results for each area in scope. |
| Acceptance environment | An isolated container containing the packaged product, released clients, and test runner. |
| Run record | The runner's durable state for one workflow execution: inputs, completed step results, checks, repair tasks, transitions, and spending. It is stored in the factory's state directory, outside the repository. |
| Factory view | A read-only view of the run record and coverage matrix, including replay of a recorded run. |

The structural diagram shows how the runner relates to the inputs, agents, and checks.

```mermaid
flowchart LR
    Operator["Contributor"] --> Workflow["Workflow"]
    Workflow --> Runner["Runner"]
    Sources["Specifications and reference evidence"] --> Pack["Specification pack"]
    Pack --> Runner
    Runner --> Agent["Agent"]
    Agent --> Provider["Model provider"]
    Runner --> Acceptance["Acceptance environment"]
    Acceptance --> Product["Packaged Azure Double"]
    Acceptance --> Client["Released clients"]
    Runner --> Record["Run record"]
    Runner --> Matrix["Coverage matrix"]
    Record --> View["Factory view"]
    Matrix --> View
```

The view reports the current step, active agents, check results, produced artifacts, and coverage counts with their denominators. It has no chat interface, Model Context Protocol server, or shipped binary. A locally built viewer can display a live run or replay a recorded one.

## Workflow execution

The runner uses the same workflow representation for service construction, planning, release and data upgrades, SDK and API version updates, official-emulator integration, and scheduled audits. Agents supply analysis, design judgment, and repair within declared steps. The runner dispatches them and decides transitions from check results.

Each step specifies its identifier, kind, input artifacts, output schema, validation command, success and failure transitions, time and attempt limits, authorized spending, and behavior after interruption. A step can run a command, request agent work, or invoke another workflow. The runner checks actual outputs; an agent's statement that work succeeded does not advance a step.

The state diagram shows how a run proceeds when a check fails, a step is interrupted, or the budget runs short.

```mermaid
stateDiagram-v2
    [*] --> Ready
    Ready --> Running: Inputs ready and budget covers the step
    Running --> Checking: Step produces output
    Running --> Recovering: Process interrupted
    Checking --> Recovering: Process interrupted
    Recovering --> Ready: Completed results verified and reused
    Recovering --> Diagnosing: Side-effect outcome unknown
    Checking --> Ready: Check passes and result is saved
    Checking --> Repairing: Check finds a defect
    Repairing --> Checking: Repair produces a candidate
    Repairing --> Diagnosing: Repeated ineffective repairs
    Diagnosing --> Repairing: Remedy identified
    Diagnosing --> Ready: Outcome established or recovery procedure followed
    Diagnosing --> Incomplete: No remedy within the run's scope
    Ready --> Decision: Budget exhausted or insufficient
    Repairing --> Decision: Budget exhausted or insufficient
    Diagnosing --> Decision: Budget exhausted or insufficient
    Decision --> Ready: Spending authorization recorded
    Checking --> Complete: All required checks pass
    Complete --> [*]
    Incomplete --> [*]
```

**Decision** is the only state that waits for a person, and only an exhausted or insufficient spending budget leads to it. The person records a spending authorization, and the run continues from its run record. Agents handle every other blocked state:

- **Interrupted step with an unknown outcome.** When the runner cannot establish whether an interrupted step's side effects happened, the step goes to diagnosis. The diagnosis agent establishes the outcome or follows the workflow's declared recovery procedure.
- **Repeated ineffective repairs.** Repeated equivalent failures or unchanged repair candidates go to diagnosis. The diagnosis agent identifies a remedy, and the run returns to repair.
- **No remedy.** When diagnosis finds no remedy within the run's scope, the diagnosis agent records the cause in the run record, and the run ends **Incomplete** with its completed work kept for recovery.

A failed check adds a **repair task** to the run record. The task holds the failing input, expected and actual results, relevant artifacts, and the responsible role. A repair task is never a file in the repository, and uncommitted work never gets a GitHub issue. A failure in a test expectation goes to scenario review; a repair agent cannot silently change the expected result to make an implementation pass. Independent work continues when its inputs and budget remain valid.

Transient failures receive bounded retries. Diagnosis is also bounded, and it spends from the existing budget without increasing it.

The runner uses [Microsoft Conductor](https://github.com/microsoft/conductor) as its workflow engine. Conductor's documented declarative routing and checkpoints need integration tests against this design. Conductor's [resume behavior](https://github.com/microsoft/conductor/blob/5e37ac7c09d0c37e0192285d2ab1530e85e57424/docs/cli-reference.md#conductor-resume) allows parallel work or sub-workflows to rerun. The inspected [spending limits](https://github.com/microsoft/conductor/blob/5e37ac7c09d0c37e0192285d2ab1530e85e57424/src/conductor/engine/limits.py) start a new budget window on ordinary resume, and terminal failure can remove recovery checkpoints. Because Conductor's resume and limits behavior alone does not meet the recovery and spending guarantees, the runner adds its own durable step-result and cumulative spending records.

## Sources and expected behavior

The factory discovers operations and client expectations from these sources:

| Source | Use |
|---|---|
| [Azure REST API specifications](https://github.com/Azure/azure-rest-api-specs) and [TypeSpec](https://typespec.io/) | Resource operations, API versions, request and response schemas, and documented errors. |
| [Azure documentation](https://learn.microsoft.com/azure/) and [Microsoft Entra documentation](https://learn.microsoft.com/entra/) | Service behavior, examples, limits, authentication, and scenarios beyond schema shape. |
| Released SDK and client source, such as [Azure SDK for .NET](https://github.com/Azure/azure-sdk-for-net) | Responses that change application-visible behavior, including retries, pagination, typed errors, and follow-up calls. |
| Published SDK test recordings, including [Azure SDK assets](https://github.com/Azure/azure-sdk-assets) | Previously observed requests and responses when their version and conditions answer the scenario's question. |
| Separately authorized real-Azure tests | Expected behavior that the other sources do not settle. |

The pack records each source's location, applicable license, and version or commit; for unversioned documentation, it retains the relevant content and retrieval date. A scenario states its initial state, request or client action, expected result, and supporting source. Generated identifiers, time, and other variable fields have explicit comparison rules. A scenario is Azure-validated when it passes in a successful reference execution or when an existing successful Azure run covers the same scenario under applicable versions and conditions. Documentation alone does not establish that status. The pack records the applicable reference result; missing validation remains visible and the scenario cannot count as complete. When sources disagree or do not determine an expected result, the matrix records the uncertainty and routes investigation; an unsupported guess cannot become an acceptance expectation.

The factory prefers existing evidence when it answers the question. A real-Azure test requires a specific unresolved question, an estimated cost, an operator-provided target, and a spending authorization that covers the cost. The operator uses existing authenticated tools outside the agents' context. Factory agents do not receive real credentials. The factory does not store or manage real credentials in code, configuration, prompts, or results, read authentication caches, or retain authenticated traffic. Any observation admitted to the pack contains only the approved test facts needed for comparison, without authentication material.

Client analysis examines the selected application-facing operations at a pinned release and their reachable core, identity, transport, and generated-client dependencies. Syntax-aware searches and focused source reading identify response handling for errors, retries, pagination, polling, authentication challenges, and token acquisition. The client analyst groups paths by observable expectation and records source locations, resolved dependency versions, analysis settings, and unresolved dynamic dispatch or infeasible paths. Existing lockfiles and package-integrity checks verify the dependencies. Static analysis does not establish that all paths are known.

Scenarios exercise the expectations without requiring a permanent public matrix row for every source branch. A separate instrumented coverage run checks which identified branches run; acceptance uses the unmodified released client. A relevant dependency, source, API version, or configuration change invalidates the affected analysis and tests. Matching request shapes across API versions does not establish matching behavior.

## Building a service

The service-construction workflow follows these steps. Each transition requires its stated output and a passing check.

1. **Select scope.** Identify the service, operations, API versions, released clients, and real use cases. Check whether Microsoft provides an official emulator.
2. **Discover behavior.** Read the sources, identify client expectations and inputs that affect responses, and record gaps in the coverage matrix.
3. **Write and validate scenarios.** Create executable positive, negative, and state-transition tests from documentation, examples, client behavior, and relevant reference observations. Before implementing the corresponding fake behavior, validate each required behavioral scenario against real Azure or establish that a recorded successful Azure run applies.
4. **Build the fake.** Implement the selected operations using request data and environment state. Where a configuration service is in scope, tests create, update, list, and read values with varied names and inputs, then verify deletion and absence.
5. **Check and repair.** Build the actual package, run the checks and scenarios, route failures to repair, and repeat the affected checks.
6. **Run acceptance.** Start the packaged product and released clients together in the isolated environment. Require every in-scope scenario to pass, with zero unexpected skips or errors.
7. **Publish results.** Generate the coverage matrix and report from the checked results. Unsupported behavior and out-of-scope cases remain visible; neither changes the denominator for required scenarios.

Independent evaluation challenges the scenarios and implementation using varied inputs, invalid examples, and state transitions. It runs separately from the authoring step and uses the preserved acceptance criteria. At execution time, the evaluator generates previously unseen valid names and values and records them for reproduction. Independent clients verify creation, update, reading, listing, deletion, and absence where those operations apply. Expected results derive from the contract and qualified reference evidence. The evaluator does not need secret tests. A canned response that passes one example but ignores a changed request or prior state fails the varied-input scenarios.

Tests vary resource names, values, tenant, principal, and operation order where relevant. A second client observes state changes, and rejected conditional writes or authorization attempts leave state and notification effects unchanged. Deliberately faulty examples that return constants, ignore updates, share tenant state, or authorize every request must fail the corresponding scenarios.

Coverage distinguishes inventoried operations, implemented stateful behavior, reference comparison, and successful released-client execution under [Support only proven behavior](principles.md#p3-support-only-proven-behavior). The report states the suite version, required scenario count, passes, failures, skips, errors, and exclusions. A missing result, a skipped required scenario, or unsupported required behavior makes the run incomplete under [Evidence decides](principles.md#p13-evidence-decides).

## Acceptance environment

Research, dependency acquisition, and code authoring can use the network. The acceptance environment starts from prepared images and packages. It runs the packaged product, client programs, and test runner together without external network access. The runner checks that local communication works and that an external connection attempt fails. The acceptance environment receives no host credential directories or container-engine socket.

The boundary prevents a scenario from succeeding by reaching real Azure. It does not show whether a third-party component attempted to send telemetry or whether that component disabled telemetry. Azure Double's own behavior and the documented controls of managed tools follow [Stay on the machine](principles.md#p1-stay-on-the-machine) and [No telemetry leaves the machine](principles.md#p2-no-telemetry-leaves-the-machine); a separate observation is required to assess attempted outbound traffic.

Released clients and application code remain unmodified. Scenarios record the documented endpoint and certificate settings they use and keep production security checks enabled under [Work with the clients customers ship](principles.md#p4-work-with-the-clients-customers-ship). A client that cannot connect under those conditions remains a coverage gap.

For example, the [Microsoft Authentication Library for .NET uses instance discovery](https://learn.microsoft.com/en-us/entra/msal/dotnet/advanced/custom-authority-aliases) to validate an authority. An identity scenario starts the application with its usual authority builder and an empty cache, blocks external network access, and attempts to acquire a token. If that path needs a public endpoint, the matrix names the client version and the operation that could not complete offline. A different builder that works in a sample does not establish support for the application's original path.

**Testing is hermetic.** Several worktrees can run checks at the same time, each with its own acceptance container. Each run derives its container and network names, volumes, temporary directories, and state from its run, and chooses its ports at run time. A run never reads, changes, or removes another run's resources, and it never changes host-wide settings. Cleanup removes only what the run created.

## State, ambient conditions, and asynchronous behavior

The factory derives state transitions from service evidence and tests different valid requests and operation sequences.

A service also reads **ambient conditions**, inputs from its surroundings such as the time, the caller's location, or a sign-in policy's outcome. [Ambient conditions](ambient-conditions.md) defines each condition, how tests control it, and how the factory decides which conditions a service reads.

Monitoring illustrates behavior that crosses protocol planes. A scenario uses a released client to configure a [metric alert rule](https://learn.microsoft.com/azure/azure-monitor/alerts/alerts-overview), which evaluates a metric condition, and an [action group](https://learn.microsoft.com/azure/azure-monitor/alerts/action-groups), which specifies notification recipients and actions. An [alert processing rule](https://learn.microsoft.com/azure/azure-monitor/alerts/alerts-processing-rules) can add or suppress action groups for a fired alert.

The scenario supplies timestamped samples through an Azure Double test-control API, sets the clock to instants across the rule's evaluation windows, and checks alert state. It reads the local synthetic message through both the portal and an API. A suppression case keeps the alert visible, emits no message, and does not send the suppressed message later. A stateful metric-alert recovery test exercises the documented consecutive nonbreaching evaluations and a subsequent breach. The test-control API establishes evaluation of supplied samples; it does not establish Azure Monitor ingestion compatibility.

The tenant-scoped local message record identifies the recipient, event, resource, rule, simulated time, and structured payload. Messages use Azure Double's own visual identity and local links, do not copy exact Microsoft email templates, and never send external mail. This example defines a factory capability; it does not add monitoring to the initial ARM and Entra implementation scope.

## Reference models and generated tests

Azure service behavior has no formal model. Observed Azure behavior is the authority on expected behavior, and a formal specification would only restate the team's interpretation of it.

**Service behavior** is checked against a reference model:

- Each stateful resource has an **executable reference model** in plain Rust. Qualified reference evidence validates the model's transitions.
- Generated operation sequences from [`proptest`](https://docs.rs/proptest) and [`proptest-state-machine`](https://docs.rs/proptest-state-machine) compare the emulator with the model across varied inputs.
- When a sequence fails, the test runner reduces it and records the reduced sequence, initial state, expected and actual results, and the seed needed to rerun it. The reduced failure becomes a repair task in the run record.

**Concurrency** is checked from externally observed histories:

- Concurrency checks independently observe invocation, completion, reads, failures, and effects. Each observed history must be linearizable against the reference model: every operation appears to take effect at one instant between its invocation and its completion. An implementation's own commit order cannot establish a valid history by itself.
- [`shuttle`](https://docs.rs/shuttle) explores thread schedules. [`loom`](https://docs.rs/loom) checks only small custom atomic primitives. Both support [No locks](principles.md#p9-no-locks).

**Save and restore, and scheduled evaluations,** are checked with generated metamorphic properties and an injected clock. A metamorphic property states that two ways of reaching a state give the same result. These properties come from the [time checks](ambient-conditions.md#time-checks):

- Setting the clock once to an instant beyond several boundaries produces the same result as setting it to each boundary in order.
- Restoring a saved environment reproduces its state, clock, and pending work.
- Crossing a completed evaluation's instant again never repeats that evaluation.

**The factory runner's crash, restart, retry, and spending protocol** is the only formal model. The factory designs this protocol itself, its state space is small, and its defects depend on exact crash interleavings that sampled tests miss.

- [`stateright`](https://docs.rs/stateright) checks the model exhaustively in Rust within bounds of about 3 steps, 1 side-effecting step, 2 crashes, and 1 budget increase.
- The same model drives `proptest-state-machine` conformance tests of the real runner. A fake provider and a fake filesystem inject a crash at every durable write.
- Reachability checks confirm that the crash-after-charge and unknown-outcome states occur.
- Deliberately faulty runners produce counterexamples, such as a runner that resets spending, one that retries without inspecting the outcome, and one that dispatches after a failed write.

The model checks these properties. A spending reservation is budget committed to work already dispatched.

- Provider charges plus outstanding reservations never exceed total authorized spending.
- A run never reaches **Complete** without every required check passing.
- An increased authorization never resets recorded spending.
- A failed result write blocks the next paid dispatch.
- A side-effecting step whose outcome is unknown is never repeated until diagnosis establishes the outcome or the workflow's declared recovery procedure allows the repeat.

A model check covers only its stated bounds, and a sampled test is not an exhaustive proof. The tech stack excludes TLA+, Lean, the [P language](https://p-org.github.io/P/), and Kani.

## Recovery and spending

The runner writes each completed step's validated result before advancing. The run record identifies the workflow revision, expanded prompt or command, each completed step's inputs and retained outputs, validation result, transitions, attempts, and cumulative authorized spending. It uses existing immutable identifiers, such as commits, package versions, and image digests, where they are available, and checksums only for unversioned local artifacts whose contents must stay unchanged for reuse. The runner retains completed outputs and outstanding reservations across process restarts and budget increases.

Before reusing a completed result on restart, the runner confirms that its inputs and retained outputs still match the recorded versions or, for unversioned local artifacts, their recorded checksums. Before retrying an interrupted side-effecting step, including tool installation or data migration, the runner inspects the observed outcome. It reuses a verified completed effect or follows the workflow's declared safe retry or recovery procedure. When the outcome cannot be established, the step goes to diagnosis, and the runner repeats the action only after the diagnosis agent establishes the outcome or the declared recovery procedure allows the repeat. Changed inputs invalidate affected results. A new authorization increases the budget for the same run; it does not reset prior spending. A failed result write prevents the next paid dispatch until the record can be saved.

A provider request may incur cost immediately before a crash even when no response is durably received. The runner records that uncertainty and reconciles it through the provider when supported. When the result cannot be recovered, the runner counts the possible charge as spent and retries only when the remaining budget covers the retry. The factory does not promise to recover a response that was never saved.

## Agents and session start

Agent names identify roles in the plugin. Definitions state each agent's expertise, inputs, outputs, and tools.

| Agent | Role |
|---|---|
| Linden | Reads service contracts and documentation. |
| Marin | Analyzes released clients and their response-dependent behavior. |
| Sage | Writes scenarios and identifies missing reference evidence. |
| Rowan | Repairs implementation or workflow defects identified by a check. |
| Ellis | Independently evaluates scenarios, artifacts, and check results. |
| Dana | Reviews reference models, the runner model, assumptions, and generated state-machine tests. |
| Noor | Diagnoses repeated ineffective repairs and interrupted steps with unknown outcomes, and identifies remedies. |
| Avery | Reviews sign-in protocols, tokens, and identity behavior. |
| Iris | Reviews portal and CLI behavior and accessibility. |
| Quinn | Reviews Rust implementation and state-engine design. |

The plugin's routing table lists the agents and their roles. Session-start hooks provide the table and the factory launch command as context on Windows, macOS, and Linux. The hooks do not start a model turn. A consistency check compares agent definitions with the table and runs both the PowerShell and shell hooks to verify their output.

The plugin includes one self-contained writing skill. Every agent uses it for text that people read: pull request titles and descriptions, commit messages, issue and review comments, reports, documentation, CLI help and errors, and portal text. The skill states its writing rules and gives a procedure for each kind of text, including the documentation procedures. Its checker reports mechanical rule breaks on Windows, macOS, and Linux without network access. A different agent then reads the text as its intended reader and confirms that the reader learns what they need on the first read.

## Other workflows

**Planning and decomposition.** A plan states the outcome, constraints, evidence, and remaining questions. It decomposes the next piece when enough is known to do so and uses small experiments to resolve questions before the next decision. The approach follows [Will AI learn how planning actually works?](https://nickhauenstein.com/blog/2026/04/14/will-ai-learn-how-planning-actually-works/).

**SDK and API updates.** The workflow detects new releases, compares contracts and client behavior, updates scenarios, and routes implementation or compatibility changes. A version enters the support matrix only after its required released-client scenarios pass.

**Official-emulator integration.** When Microsoft provides an official emulator, the factory builds a command group around its documented controls rather than building another fake. It pins the package or image, exercises documented installation and lifecycle controls with released clients, and records omitted commands and reasons. An `open` command can invoke any documented user interface; a web interface is not required. The workflow uses a documented telemetry switch when available and states the limits of what it can verify.

**Release and state upgrades.** The workflow identifies public compatibility and persisted-data changes separately. Releases use [Semantic Versioning](https://semver.org/); incompatible public or persisted-state changes receive an appropriate major version. Release guidance lists supported source releases and data versions, required bridge releases, and the tested upgrade path. The upgrader checks the data version before modification, creates a consistent backup, and tests recovery after interrupted migration. Unsupported data receives an error before modification. Downgrade is offered only for combinations that have been tested. [The code is easy, the change is hard](https://nickhauenstein.com/blog/2026/04/21/the-code-is-easy-the-change-is-hard/) explains the value of incremental compatible changes; desktop state migration uses the tested local path rather than assuming live-service dual writes.

**Scheduled audit.** A weekly [GitHub Agentic Workflow](https://github.github.com/gh-aw/) invokes the same audit workflow as a local run. It prepares the image and dependencies, starts the actual packaged Azure Double in a container, checks readiness, and runs released-client scenarios without external network access. The report records the product version, exact container image digest, client versions, scenario counts, and results. Missing reports, failed cases, and incomplete execution produce a failed audit. The audit runs against committed code, so the workflow opens or updates a GitHub issue for each failure. A separate online check can identify changed public contracts or client releases; live Azure comparisons require a separate spending authorization.

## Checks and required artifacts

The following paths and invocation contracts specify work required to implement the factory. These commands do not exist yet. Each check returns zero only after all required cases pass; it returns nonzero for a failure or incomplete execution and writes machine-readable results.

| Required artifact | Invocation contract and result |
|---|---|
| `factory/workflows/service-build.yaml` and the other workflow definitions | `factory/runner validate --workflow <workflow>` checks inputs, output schemas, transitions, limits, and restart behavior. Invalid or missing definitions produce an error. |
| `factory/checks/workflows` | `factory/checks/workflows --workflow <workflow> --fixtures <fixtures>` runs success, failure, repair, interruption, restart, changed-input, and budget-increase cases. Fixtures cover completed side effects, safe recovery, and unknown outcomes that go to diagnosis. Results identify each transition and reused paid result. |
| `factory/checks/prompts` | `factory/checks/prompts --workflow <workflow> --fixtures <fixtures>` evaluates each expanded dispatched prompt against its complete step criteria. Fixtures include dependency-aware client analysis with omitted pagination or authentication, missing evidence, repair, credentials, and retained acceptance expectations. Checks assess returned evidence and scenarios as well as prompt text. |
| `factory/checks/agent-routing` | `factory/checks/agent-routing --agents <directory> --table <file> --hooks <directory>` compares definitions and the routing table, detects added, removed, and renamed agents, and runs both startup hooks. The hook context must match the table. |
| `factory/checks/contribution-review` | `factory/checks/contribution-review --base <revision> --head <revision>` reports agent definitions, `AGENTS.md`, agent instructions, permissions, and project-rule changes prominently for maintainer review. |
| `factory/checks/acceptance` | `factory/checks/acceptance --image <digest> --suite <suite> --report <file>` starts the packaged product and released clients in the isolated environment and checks connectivity, readiness, required counts, and results. |
| `factory/checks/models` | `factory/checks/models --model <file> --fixtures <fixtures> --report <file>` runs `stateright` model checking of the runner protocol, including its reachability checks and faulty-runner counterexamples, and runs conformance tests that compare the emulator with each reference model. |
| `factory/checks/security` | `factory/checks/security --artifact <package> --fixtures <fixtures> --report <file>` runs the selected authentication, authorization, and tenant-isolation cases against the built package and reports failures. |
| `factory/checks/source-similarity` | `factory/checks/source-similarity --source <directory> --references <sources> --report <file>` reports matching exact or normalized code spans with their source locations for maintainer review. A match does not decide whether copying occurred. |
| `.github/workflows/weekly-re-audit.md` | `gh aw compile weekly-re-audit --strict` compiles the scheduled and manually dispatched workflow. The generated workflow runs acceptance, retains results, and opens or updates a GitHub issue for each failure. |

The implementation also runs these checks:

- Each contract in the table has an executable command, with tests of its exit status and output and documented prerequisites.
- `cargo fmt --all -- --check` checks Rust formatting.
- `cargo build --workspace --locked` builds the Rust workspace with its locked dependency versions.
- `cargo test --workspace --locked` runs the Rust workspace tests.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` fails on any Rust lint warning.
- `cargo deny check licenses bans sources advisories` checks dependency licenses, banned crates, sources, and security advisories against a reviewed `deny.toml` and a recorded advisory database revision.
- Configured GitHub secret scanning and security review provide separate evidence about secrets. No agent decides whether a suspected secret is real.
- A `factory/checks/source-similarity` finding starts a maintainer review and does not prove copying.
- The [AI-Scan CLI](https://github.com/microsoft/accessibility-insights-service/blob/main/packages/cli/README.md) checks each portal page, and the run records its version and results.
- Human interaction review follows [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface).

Prompt inspection alone cannot establish that a workflow works. Generated workflows also run against fixtures that exercise successful and failing checks, missing artifacts, repair, restart, and budget changes. Deliberately invalid inputs must make the corresponding checks fail. The runner reports incomplete evidence rather than accepting an agent-authored success field.
