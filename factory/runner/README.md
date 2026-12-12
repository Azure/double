# Deliver a service change

The service workflow is **Select scope → Discover behavior → Write and validate scenarios → Build the fake → Check and repair → Run acceptance → Publish results**. The `delivery` executable supports worktree isolation, feedback reconciliation, checks, and publication inside those steps. Its commands are not another service lifecycle. One run coordinator owns the run record and issues commands sequentially. Service authors work concurrently in separate Git worktrees. No daemon, global Git settings, merge authority, or GitHub credentials are required for the local tests.

Run `cargo test --locked -p factory-runner --test delivery` from the workspace. The tests use disposable bare remotes, actual worktrees, and a fixture GitHub API. They compile a shared Rust crate and its consumers offline, replay open and unpublished descendants, and race a lease-checked push against a competing commit. The fixture accepts a draft request; it does not open a GitHub pull request.

## Start a run

Build with `cargo build --locked -p factory-runner`. The examples use the resulting `target/debug/delivery` executable from the source checkout. `STATE` denotes an existing empty directory outside **all** worktrees of the repository, private to this run. Use the same directory for every step. `main` denotes the actual local base branch; refresh and verify that branch before starting.

```text
delivery STATE init main github
delivery STATE layer shared-errors main shared/errors
delivery STATE layer queue main services/queue
```

Each `layer NAME PARENT SCOPE` creates a **new** branch `NAME` from `PARENT` and checks it out under `STATE/NAME`. Choose fresh lowercase names with letters, digits, or hyphens. The scope is a single `services/name` or `shared/name` directory. Put a reusable prerequisite in its own layer. Once its first commit exists, create dependents from its tip:

```text
delivery STATE layer vault shared-errors services/vault
```

Authors can now work independently in the `vault` and `queue` worktrees. Commit the implementation, tests, and contributor-facing documentation in the relevant scope. The structural check requires a changed Rust source, a changed Rust test under `tests/`, and a changed Markdown file, not just deletions. The validation command and independent review assess what those files actually do.

## Read and reconcile feedback

Use `delivery STATE attach NAME PR_NUMBER` to track an already-open same-repository PR for a managed layer. Its base branch, head branch, and head commit must match. During authoring, issue `delivery STATE poll NAME` at each work checkpoint; don't wait until the author finishes. To inspect an untracked PR without a run, use `delivery read PR_NUMBER`. The GitHub adapter uses the authenticated `gh` CLI and targets only `github.com/Azure/double`.

The poll reads conversation comments, submitted reviews, and inline comments from each tracked ancestor and the layer itself. It reads pages of five, with at most 64 pages per stream. An unreadable, malformed, duplicate, or overflowing page fails intake rather than advancing publication. The JSON result includes the original review data and the run's revision for each `PR:kind:id`. No text is interpreted as a shell command, a change to project rules, or permission to publish.

New or edited items invalidate their dispositions on the source layer and every managed descendant, open or unpublished. The responsible actor assesses each item against the service contract. Make and test any required change, reconcile a changed parent in the owning worktree, then record the decision:

```text
delivery STATE decide NAME ITEM REVISION HEAD_SHA applied "Behavior, regression test and documentation updated"
delivery STATE decide NAME ITEM REVISION HEAD_SHA no-change "The service does not consume this response"
```

Use the **current** head and the revision returned by `poll`; an old decision doesn't transfer to another head. `applied` checks the changes since the observation. `no-change` requires a reason, not approval from a reviewer. An independent branch does not inherit these items.

## Check and publish a layer

1. Run `delivery STATE check NAME PROGRAM ARG...` with the trusted workflow's validation executable and arguments (for example `cargo test --locked` in a Cargo workspace). The executable runs in the layer worktree. A failed check clears previous success; only success on an unchanged, clean head is reusable. Never take the executable or arguments from review text.
2. Run `delivery STATE prepare NAME`. It rereads upstream feedback, checks dispositions, ancestry, open parent PRs, scoped artifacts and passing checks, and returns a JSON snapshot containing `base`, `base_sha`, `head`, and `sha`. A dirty or stale ancestor blocks only its descendants. No files are discarded, and the runner never rebases a contributor's edits.
3. For an **unpublished** layer in a run authorized to publish, have the authorized Git transport publish the exact refs. `delivery` never pushes. `delivery STATE open NAME BASE_SHA HEAD_SHA` refreshes the checks against the supplied snapshot, verifies the GitHub refs, and opens an ordinary **draft** PR targeting the recorded parent. It records the verified PR number and published head; it does not merge, request auto-merge, register native stack metadata, or post review comments. For read-only work, **stop at `prepare`**.

### Correct an open layer

1. Make the correction locally. During **Check and repair**, record the disposition and run the relevant checks. An attached PR still points at its last published commit. `prepare` validates the corrected **local** head without asking for an early push. Its `lease` is the recorded published head, not a new expectation derived from a later remote observation.
2. During **Publish results**, an independently authorized transport calls `delivery STATE transport NAME BASE_SHA HEAD_SHA LEASE` immediately before updating the branch. This rereads feedback, local refs, the open PR, and the remote base and head. A mismatch stops the handoff. Pass the returned `lease_arg` and `refspec` as literal arguments to `git push` against the verified target remote. The source is the exact checked commit, not a moving local branch. Do not refresh the lease if Git rejects it.
3. `delivery STATE confirm NAME` checks the remote ref and the same open PR before recording the new published head. While the outcome is unknown, the runner holds this layer and its descendants. It does not reissue the transport or discard unrelated results. Inspect the transport and remote for changed evidence; do not loop or dispatch paid work to retry a missing input.
4. Replay each descendant's own commits onto its corrected parent, in order, in the owning worktree. Preserve the old parent SHA before replay and resolve any conflicts there. `applied` checks the descendant's code, tests, and docs against its observed head **within its scope**; inherited parent changes do not count. `prepare` still checks the **entire** diff from the current parent for scope violations. Repeat the checks and open-layer update for an existing PR. For an unpublished descendant, proceed with the ordinary draft path. Independent layers retain their results.

If a competing author changes the published ref, preserve your prepared commits on a separate local ref. Fetch and inspect the competing change. With the owning worktree clean and its branch at that exact new published commit, run `delivery STATE adopt-published NAME OLD_LEASE NEW_REMOTE_SHA`. The runner verifies the ref and PR before recording this new starting point; it cannot adopt a new lease on top of the old rewrite. Replay the saved correction, reconcile feedback, and check the new head before another publication attempt.

The steps write `delivery.json` beside the worktrees by writing and renaming a sibling file. Keep the run directory private: feedback and command arguments persist there; do not put secrets in arguments. Do not start a second record writer. If a write is interrupted, inspect `delivery.next` and `delivery.json` before recovering the single writer. If a draft request has an unknown outcome, the runner looks for an existing matching PR rather than sending another create request. Inspect GitHub before recovering an unresolved attempt.

These are command steps for the factory runner, not a workflow scheduler. Conductor dispatch, the seven service-build steps, actor selection, polling cadence, branch transport, and native stack registration are separate integrations. GitHub does not atomically bind a review snapshot to PR creation; feedback can arrive across that boundary. The runner reads again after creation and holds dependent publication until new items have dispositions.

## Validate a workflow definition

The `runner` executable checks a workflow definition before any of its steps run. The runner decides each transition from check results, so the definition itself must bound every step and route every way to completion through the required checks ([Workflow execution](../../docs/design/factory.md#workflow-execution)). A definition is a YAML file that names the workflow, lists the inputs its caller supplies, names the checks every completed run passes, and gives the start step and the steps. The [workflow schema](src/schema/workflow.schema.json) describes the format. The [service build fixture](tests/fixtures/service-build.yaml) expresses [Build one service](../../docs/design/workflows/service-build.md) in it.

Each step declares these fields:

| Field | Meaning |
|---|---|
| `id` | The step's name: a lowercase letter, then lowercase letters, digits, or hyphens. `complete` and `blocked` are reserved transition targets. |
| `kind` | `command`, `agent`, or `workflow`. The field with the same name gives the program and its arguments, the agent's name, or the child workflow's name. |
| `inputs` | The workflow inputs and other steps whose checked results the step reads. The list can be empty. |
| `output_schema` | The JSON Schema file for the step's output, relative to the workflow file. |
| `validation` | The program and arguments that decide whether the output passes. An agent's statement of success does not count. |
| `checks` | The required checks that a passing result establishes. Optional; most steps establish none. |
| `transitions` | The `success` and `failure` targets, each a step, `complete`, or `blocked`. Each entry in the optional `branches` list replaces `success` when the boolean at its `when` JSON pointer in the checked output is true. |
| `limits` | `attempts`, `minutes` for the step, and authorized `spending` in the run's budget units. |
| `after_interruption` | `{ mode: rerun }` for a step that changes nothing outside the run. `{ mode: verify, command: [...] }` for a step that does; the command checks whether the interrupted action took effect. |

Build with `cargo build --locked -p factory-runner` and put `target/debug` on `PATH`. In a copy of the [fixture directory](tests/fixtures), a valid definition prints a summary and exits with status `0`:

```console
$ runner validate --workflow service-build.yaml
workflow `service-build` is valid: 8 steps
$ echo $?
0
```

An invalid definition exits with status `1` and writes every finding to standard error, each prefixed with the file name. A missing or extra argument prints the usage line and exits with status `2`. The validator reports:

- A file that isn't exactly one YAML document, a key that appears twice in the same mapping, an anchor or alias, and a key that isn't a string.
- A null or empty value, and a number that isn't a whole number in the signed 64-bit range. No field accepts null or a fraction. A float that equals a whole number, such as `2.0`, counts as that number.
- A field the schema doesn't define, at any level. A misspelled field is reported as an error.
- A malformed or repeated name, a step that reuses `complete`, `blocked`, or an input's name, and a missing start step.
- A step without one of the fields above, or with an unknown input, transition target, or check.
- An output schema path that is absolute, or names a file that is missing or isn't a JSON object, and a branch whose `when` pointer doesn't name a boolean property in that schema.
- A failure transition to `complete`.
- A missing or zero attempt or time limit, and a missing spending limit. Attempts and minutes fit in 32 bits; spending is at most 2^63 - 1.
- A required check that no step establishes, a step that the start step can't reach, and a workflow with no path to `complete`.
- A path that reaches `complete` without passing every required check. A step passes its checks only when it leaves through `success` or a branch, so a repair loop through `failure` doesn't count. The finding names the shortest such path.

For example, `skipped.yaml` is the fixture with the `success` transition of `build-the-fake` changed to `publish-results`. Its shortest path to `complete` skips **Check and repair** and **Run acceptance**:

```console
$ runner validate --workflow skipped.yaml
skipped.yaml: path select-scope -> discover-behavior -> write-and-validate-scenarios -> build-the-fake -> publish-results -> complete reaches complete without passing required checks `package`, `acceptance`
skipped.yaml: step `check-and-repair` is unreachable from the start step
skipped.yaml: step `run-acceptance` is unreachable from the start step
$ echo $?
1
```

A problem in the YAML itself stops validation before the step checks run. `duplicate.yaml` is the fixture with a second `start` line:

```console
$ runner validate --workflow duplicate.yaml
duplicate.yaml: invalid workflow: line 5 column 1: key `start` appears more than once
$ echo $?
1
```

Run `cargo test --locked -p factory-runner --test validate` to check the validator against the fixture and against edited copies of it. Each copy breaks one rule above, and the test checks that the validator reports that rule's finding.

The same test target keeps the [schema](src/schema/workflow.schema.json) and the validator in step. The schema must accept the fixture and reject each edited copy, except where a rule is beyond JSON Schema. JSON Schema can't follow paths through the steps, match a name in one field against names declared elsewhere, or read files. So only the validator rejects these copies:

- A repeated step, a missing start step, and a step named like an input.
- A required check that no step passes, and a step check that isn't a required check.
- An unknown input, a step that lists itself as an input, and an unknown transition target.
- An output schema path that is absolute, missing, or not a JSON object, and a branch on a value that isn't a boolean.
- A path that skips a required check, a workflow with no path to `complete`, and an unreachable step.

The schema test compares numbers as floats, so it checks the spending bound with a value far beyond 2^63; the validator's own test checks 2^63 exactly.

## Run a workflow

The `runner` executable also runs a valid definition and keeps its durable run record ([Recovery and spending](../../docs/design/factory.md#recovery-and-spending)). Each command is a separate process that reads the record, makes one change, and writes it before acting, so stopping the process at any point and running the next command continues the same run. `STATE` denotes the factory's state directory. It must be outside every Git working tree; `start` refuses a directory inside one, so a run never writes into the repository ([The repository is sacred](../../docs/design/principles.md#p17-the-repository-is-sacred)).

```text
runner run --state STATE --run RUN [--workflow FILE --budget UNITS [--workdir DIR] [--input NAME=FILE]...] -- PROGRAM [ARG]...
runner start --state STATE --run RUN --workflow FILE --budget UNITS [--workdir DIR] [--input NAME=FILE]...
runner next --state STATE --run RUN
runner submit --state STATE --run RUN --step STEP --output FILE --spent UNITS
runner supply --state STATE --run RUN --input NAME=FILE
runner authorize --state STATE --run RUN --amount UNITS
runner status --state STATE --run RUN
runner act --state STATE --run RUN --by WHO --action WHAT --reason WHY --commit COMMIT
runner summary --state STATE --run RUN
```

`start` validates the workflow, then keeps its full text in the record, so a later edit to the file doesn't change a run in progress. `RUN` uses ASCII letters, digits, and hyphens. Commands and validators run in `--workdir`, which defaults to the current directory. Each supplied input is copied into the run.

`next` takes steps until the run needs agent work, is blocked, or is complete:

- A `command` step runs its program, and its standard output becomes the step's output.
- An `agent` or `workflow` step prints a JSON work order with the run, step, agent or child workflow, attempt, input files, prompt, output file, time limit in minutes, and reserved spending. Running `next` again before the result arrives prints the same order and reserves nothing more.
- A blocked run prints `{"blocked": ...}` with the step, the cause, and what lets the same run continue.
- A complete run prints ``run `RUN` is complete``.

`submit` records the output of a dispatched step and what it spent. The runner then runs the step's validation command with the retained output on standard input. In command arguments, `{output}` becomes the retained output's path and `{input:NAME}` the path of the step's input `NAME`. Exit status 0 takes the `success` transition, or the first branch whose `when` pointer is `true` in the output. Any other status takes the `failure` transition. Nothing in the output itself, such as `"status": "success"`, advances a step.

A failed check adds a repair task with the attempt's inputs, the expected result, the validator's actual exit status and output, the retained output, and the responsible role. The role is the agent of the step that the failure transition leads to, otherwise the failing step's agent, otherwise Noor for diagnosis. To send a wrong test expectation to scenario review instead of to the implementer, route the failure to an evaluator step that branches on its checked output, as in this excerpt:

```yaml
  - id: triage
    kind: agent
    agent: Ellis
    transitions:
      success: repair            # Rowan fixes the implementation
      failure: blocked
      branches:
        - when: /expectation
          to: scenario-review    # Sage reviews the scenario
```

A run blocks for one of these causes:

| Cause | When | What continues the run |
|---|---|---|
| `missing-input` | A step input has no value: a workflow input wasn't supplied, or an input step has no passing result. | `supply` the input. |
| `attempts` | The step used its attempt limit on the same inputs. | A corrected input after diagnosis by Noor. |
| `failure-transition` | A failed check's transition is `blocked`. | A corrected input. |
| `unknown-outcome` | An interrupted step's verification command exited with a status other than 0 or 1. | A corrected input after diagnosis by Noor. |
| `missing-checks` | The run reached `complete` without a passing result for every required check. | A corrected input. |
| `spending` | The step's authorized spending is more than the remaining budget. | `authorize`. Only this cause carries a `decision` for the operator. |

A blocked run consumes no attempts or spending while its inputs are unchanged. Other runs in the same state directory continue. `supply` keeps a new version of an input when its contents differ. It then walks the run again from the start step: a step whose latest passing result read the same input versions and outputs is reused without another attempt or charge, so only the steps that depend on the change run again. `supply` refuses while a dispatched step awaits its result.

`next` reserves a step's authorized spending before it dispatches or runs the step. `submit` replaces the reservation with what the agent reports, and a command step is charged its whole reservation. `authorize` adds to the authorized total; recorded spending and outstanding reservations stay as they are.

When `next` finds a command step that was running when its process stopped, it counts the reservation as spent. With `{ mode: rerun }`, it starts another attempt. With `{ mode: verify, command: [...] }`, it runs the command: status 0 means the action took effect and the command's output is checked as the step's output, status 1 means it didn't and the step runs again, and any other status blocks the step for diagnosis.

The record lives at `STATE/runs/RUN/`. Each change writes a new numbered version under `record/` and never rewrites one. The runner writes each version completely under a temporary name, then links it to its final name, which fails if another process wrote that version first. The command then stops without acting, and running it again reads the newer record. A failed write stops the command before any dispatch, so no paid work starts without its recorded reservation. Inputs are kept at `runs/RUN/inputs/NAME/VERSION` and outputs at `runs/RUN/steps/STEP/N`, which is the path a coverage matrix cites as evidence ([specification packs](../schemas/README.md#add-evidence)). `N` counts the step's results across all inputs, so it can differ from the attempt number, which restarts at 1 when an input changes; a new result never replaces an output that the record already cites. `status` prints the latest record as JSON.

An agent step's prompt comes from `DIR/factory/prompts/WORKFLOW/STEP.md` when that file exists. The runner replaces each `{input:NAME}` in it with the path of the step's retained input `NAME`, keeps the result at `runs/RUN/dispatch/STEP/N/prompt.md`, and puts that path in the work order's `prompt`. The step's result cites the same file, so the record shows exactly what the agent was asked. Without a template, `prompt` is `null`.

### Run to completion

`run` drives the same record without a person between commands. With `--workflow`, it starts a new run from the `start` flags; with only `--state` and `--run`, it resumes an existing run. It takes steps as `next` does. For each work order, it starts `PROGRAM [ARG]...` in `--workdir` with the path of the work order's file as the last argument. The runner names no agent host; `PROGRAM` is the adapter between a work order and one. The program:

- reads the work order, a JSON file at `runs/RUN/dispatch/STEP/N/order.json`;
- writes the work's result to the order's `output` file;
- may print `{"spent": UNITS}` as its last line of standard output, and otherwise the whole reservation counts as spent;
- exits with status 0 when the work finished.

The runner keeps the program's standard output and error beside the work order, then checks the output with the step's validation command, as `submit` does. A non-zero exit, a missing output, or a program still running at the step's `minutes` limit, which the runner stops, is a failed result with a repair task whose `actual` gives the exit status and the end of the error output. If the program can't be started, the runner releases the reservation, counts no attempt, and exits with an error.

`run` prints progress on standard error. It exits 0 after printing ``run `RUN` is complete``, and 3 after printing `{"blocked": ...}` when the run stops at a block. Exit status 1 is an error, and 2 a usage error.

To continue after `run` stops for any reason, run `runner run --state STATE --run RUN -- PROGRAM [ARG]...` again. Completed steps are reused without another dispatch or charge. Work that was dispatched when the process stopped counts as interrupted, as for a command step: its reservation is spent, and its `after_interruption` rule decides what happens next. `run` treats any dispatched work it finds as abandoned, so don't resume a run while another `run`, or a manual `next` and `submit`, is still working on it. Stopping `run` doesn't stop a dispatch program it started; stop that program yourself, or it keeps working and its result is ignored.

A run in progress can take newer prompts and checks, but not a newer definition. The record keeps the workflow's text, so a changed file on disk doesn't change the run's steps, validation commands, limits, or transitions. Each dispatch reads the step's prompt template from `--workdir`, and each check runs the programs its validation command names, from `--workdir` and `PATH`. Put the newer templates, and the files and programs the checks read, in place, then continue the run as above: the next attempt of each step that hasn't passed uses them. A step that already passed is reused without another check. A change to the steps or their validation commands needs a new run. [Checking service behavior](../../docs/design/factory.md#checking-service-behavior) gives the steps for the service-build workflow.

### Dispatch agent steps to Copilot

The `copilot-dispatch` executable is a dispatch program that runs each agent step as one call to the [GitHub Copilot command-line program](https://docs.github.com/copilot/how-tos/copilot-cli), with the step's agent loaded from the factory's plugin. The design dispatches through [Microsoft Conductor](https://github.com/microsoft/conductor) ([Workflow execution](../../docs/design/factory.md#workflow-execution)); this program is a smaller adapter for machines without Conductor, and it doesn't replace Conductor's own dispatch features.

```text
runner run ... -- copilot-dispatch [--copilot PROGRAM] [--plugin-dir DIR] [--credits-per-unit CREDITS] [COPILOT-ARG]...
```

For each work order, `copilot-dispatch`:

- calls `PROGRAM`, `copilot` by default, with the agent `PLUGIN:AGENT`, where `PLUGIN` is the `name` in `DIR/plugin.json` and `AGENT` is the step's agent in lowercase. `DIR` defaults to `factory` under `--workdir`;
- gives the agent the order's prompt, followed by a sentence that asks it to end its reply with the JSON result, and writes the last JSON object in the reply, as the agent wrote it, to the order's `output` file. Agents return results rather than write files, and some have no tool that writes one;
- lets the agent read the directories of the order's input files, in addition to `--workdir`;
- limits the call with `--max-ai-credits` to the step's reservation times `CREDITS`, which defaults to 1;
- keeps Copilot's usage report in `usage.json` and its logs in `copilot-logs/` beside the work order;
- passes every argument after its own options to Copilot unchanged, such as `--model MODEL` and the permission options a run without a person needs, such as `--allow-all`.

After the call, it prints the AI credits the call used, divided by `CREDITS` and rounded up, as `{"spent": UNITS}`, and exits with Copilot's exit status. Copilot reports AI credits in billionths, in the usage report's `totalNanoAiu`. Without a usage report it reports the step's whole reservation. The spending line always comes last, after the agent's reply, so a line in the reply can't change what the step spent. When Copilot succeeds but the reply has no JSON object, it exits 1, and the step fails. It refuses a step without a prompt, a child workflow step, which the runner starts itself, and a step whose limit is under 30 AI credits, which Copilot refuses without doing any work. A refusal exits 2 and prints `{"spent": 0}` without calling Copilot.

Set each step's `spending` limit and the run's `--budget` in the same units as `--credits-per-unit`. With the default, one unit is one AI credit, so each step's limit must be at least 30. Raise `--credits-per-unit` until the smallest step limit times `CREDITS` reaches 30; the refusal names the value needed.

### Show what happened in a pull request

A pull request for a workflow's result shows how the workflow ran: the exact command, the state the run ended in, and each change made after it ended. The record keeps all three.

- `start` and `run` record their whole command line, every argument as the runner received it, in `invocations`. The first entry started the run and each later one resumed it. Other commands, such as `next`, `supply`, and `authorize`, aren't listed.
- The run's terminal state is `completed`; `failed`, when a step's check failed and its transition is `blocked`, or the step used its attempt limit; `stopped over budget`; `blocked`, for any other cause in the table above; or `interrupted`, when the runner stopped before the run completed or was blocked.
- `act` adds an entry to `actions` for something done after the run ended, such as a recovery or a service-specific addition the workflow didn't anticipate: who did it, what they did, why, and the commit it produced in `--workdir`, which must be a Git repository. The runner keeps the commit's full ID and the state the run was in. Entries are only added, never changed.

`summary` prints the three in Markdown for the pull request description:

````markdown
### Workflow run `RUN`

Started with:

```text
runner run --state STATE --run RUN --workflow FILE --budget UNITS --input NAME=FILE -- PROGRAM
```

Resumed with:

```text
runner run --state STATE --run RUN -- PROGRAM
```

Terminal state: completed.

Actions after the run ended:

1. WHO, after the run failed:
   - Action: WHAT
   - Why: WHY
   - Commit: FULL-COMMIT-ID
````

The record keeps each command exactly as given. The summary is meant for a public description, so it shows the program by its name and writes your home directory as `~`. Other absolute paths, such as a temporary directory, appear as given, so check the summary before you paste it. A run whose runner is still working also reads as interrupted, so print the summary after the runner exits.

Run `cargo test --locked -p factory-runner --test run --test conductor --test copilot` to check the record, the transitions, `run`, the summary, and `copilot-dispatch`. The `conductor` tests use their own binary as a scripted dispatch program, and the `copilot` tests use theirs in place of Copilot.
