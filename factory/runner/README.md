# Factory runner

The `runner` executable checks a factory workflow definition before any of its steps run, as [Workflow execution](../../docs/design/factory.md#workflow-execution) describes.

If an option is not defined for the selected command, the runner prints that command's usage to standard error and exits with status `2`. Missing or extra arguments also produce this result. These invocations print nothing to standard output and leave run state unchanged.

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

An invalid definition exits with status `1` and writes every finding to standard error, each prefixed with the file name. The validator reports:

- A file that isn't exactly one YAML document, a key that appears twice in the same mapping, an anchor or alias, and a key that isn't a string.
- A null or empty value, and a number that isn't a whole number in the signed 64-bit range. No field accepts null or a fraction. A float that equals a whole number, such as `2.0`, counts as that number.
- A field the schema doesn't define, at any level. A misspelled field is reported as an error.
- A malformed or repeated name, a step that reuses `complete`, `blocked`, or an input's name, and a missing start step.
- A step without one of the fields above, or with an unknown input, transition target, or check.
- An output schema path that is absolute, or names a file that is missing or isn't a JSON object, and a branch whose `when` pointer doesn't name a boolean property in that schema.
- A failure transition to `complete`.
- A missing or zero attempt or time limit, and a missing spending limit. Attempts and minutes fit in 32 bits; spending is at most 2^63 - 1.
- A required check that no step establishes, a step that the start step can't reach, and a workflow with no path to `complete`.
- A step that reads another step's output on a path from the start step where that step hasn't passed. No run of such a definition could supply the output.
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

The `runner` executable also runs a valid definition and keeps its durable run record ([Recovery and spending](../../docs/design/factory.md#recovery-and-spending)). Each command is a separate process that reads the record, makes one change, and writes it before acting, so stopping the process at any point and running the next command continues the same run. `STATE` denotes the factory's state directory. It must be outside every Git working tree; `start` resolves `..` and symbolic links in the path, then refuses a directory inside one, so a run never writes into the repository ([The repository is sacred](../../docs/design/principles.md#p17-the-repository-is-sacred)).

```text
runner run --state STATE --run RUN [--workflow FILE --budget UNITS [--workdir DIR] [--input NAME=FILE]...] [--stop-before STEP] -- PROGRAM [ARG]...
runner start --state STATE --run RUN --workflow FILE --budget UNITS [--workdir DIR] [--input NAME=FILE]...
runner next --state STATE --run RUN
runner submit --state STATE --run RUN --step STEP --output FILE --spent UNITS
runner supply --state STATE --run RUN --input NAME=FILE
runner authorize --state STATE --run RUN --amount UNITS
runner settle --state STATE --run RUN
runner revalidate --state STATE --run RUN [--step STEP]
runner status --state STATE --run RUN
runner act --state STATE --run RUN --by WHO --action WHAT --reason WHY --commit COMMIT
runner summary --state STATE --run RUN
```

`start` validates the workflow, then keeps its full text in the record, so a later edit to the file doesn't change a run in progress. `RUN` uses ASCII letters, digits, and hyphens. Commands and validators run in `--workdir`, which defaults to the current directory. `start` checks every input name and reads every input file before it creates the run directory, and each supplied input is copied into the run. If `start` stops after it creates `STATE/runs/RUN/` but before it writes the first record version, running `start` again with the same `RUN` takes that directory over.

The runner finds each command, validator, and verification program the way the platform does, then starts that file in `--workdir`. A program with a folder part, such as `./check`, is found from `--workdir`. An absolute path is used as given. On Windows the runner tries either with `.exe` added first. A bare name such as `prompts` is searched for: on Windows in the runner's own directory, the Windows system directories, and then each `PATH` entry, with `.exe` added when the name has no extension; on Linux and macOS in each `PATH` entry, for an executable file, with an empty or relative entry taken from `--workdir`.

`next` takes steps until the run needs agent work, is blocked, or is complete:

- A `command` step runs its program, and its standard output becomes the step's output.
- An `agent` or `workflow` step prints a JSON work order with the run, step, agent or child workflow, attempt, input files, prompt, repair tasks, output file, time limit in minutes, and reserved spending. Running `next` again before the result arrives prints the same order and reserves nothing more.
- A blocked run prints `{"blocked": ...}` with the step, the cause, and what lets the same run continue.
- A complete run prints ``run `RUN` is complete``.

`submit` records the output of a dispatched step and what it spent. The runner then runs the step's validation command with the retained output on standard input. In command arguments, `{output}` becomes the retained output's path and `{input:NAME}` the path of the step's input `NAME`. Exit status 0 takes the `success` transition, or the first branch whose `when` pointer is `true` in the output. Any other status takes the `failure` transition. Nothing in the output itself, such as `"status": "success"`, advances a step.

A step's `minutes` limit bounds each program the runner starts for the step: its command and its validation command. A program runs until it exits and its standard output closes, so a background process that keeps that output open is part of it. The runner stops a program that is still running at the limit, and the step takes its `failure` transition. On Unix each program starts in its own process group, and stopping it stops every process in the group.

A failed check adds a repair task with the attempt's inputs, the expected result, the validator's actual exit status and output or the time limit it ran past, the retained output, and the responsible role. The role is the agent of the step that the failure transition leads to, otherwise the failing step's agent, otherwise Noor for diagnosis.

A step's repair tasks are those from its own failed attempts on its current inputs, and those from each step whose `failure` transition leads to it, as long as the output that step rejected came from the current inputs. A changed input starts a new count of attempts, so the tasks from earlier inputs no longer apply. Its work order lists them in `repairs`, with each task's step, attempt, expected and actual results, artifact paths, and role, so a retried agent learns why the last attempt failed. A step that another step's failure leads to runs again to act on the repair task, even when its inputs are unchanged; it doesn't reuse the output the failing check rejected. To send a wrong test expectation to scenario review instead of to the implementer, route the failure to an evaluator step that branches on its checked output, as in this excerpt:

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
| `missing-input` | A workflow input wasn't supplied. A step's output can't be missing, because `start` refuses a definition in which a step reads it before that step passes. | `supply` the input. |
| `attempts` | The step used its attempt limit on the same inputs. Interrupted attempts that were charged something don't count toward the limit; ones charged nothing do. | A corrected input after diagnosis by Noor. |
| `failure-transition` | A failed check's transition is `blocked`. | A corrected input. When a program of the step couldn't start, the block names the start error, and a new run whose step programs start. |
| `unknown-outcome` | An interrupted step's verification command exited with a status other than 0 or 1, or ran past the step's time limit. | A corrected input after diagnosis by Noor. The step runs again on the changed input, so the diagnosis must settle that running it again is safe. |
| `missing-checks` | The run reached `complete` without a passing result for every required check. | A corrected input. |
| `spending` | The step's authorized spending is more than the remaining budget. | `authorize`. Only this cause carries a `decision` for the operator. |

A blocked run consumes no attempts or spending while its inputs are unchanged. Other runs in the same state directory continue. `supply` keeps a new version of an input when its contents differ. It then walks the run again from the start step: a step whose latest passing result read the same input versions and outputs is reused without another attempt or charge, so only the steps that depend on the change run again. `supply` refuses while a dispatched step awaits its result; submit the result, or end the work with `settle` if no process will submit it.

`next` reserves a step's authorized spending before it dispatches or runs the step. `submit` replaces the reservation with what the agent reports, and a command step is charged its whole reservation. `authorize` adds to the authorized total; recorded spending and outstanding reservations stay as they are.

When `next` finds a command step that was running when its process stopped, it counts the reservation as spent. With `{ mode: rerun }`, it starts another attempt. With `{ mode: verify, command: [...] }`, it runs the command: status 0 means the action took effect and the command's output is checked as the step's output, status 1 means it didn't and the step runs again, and any other status, or running past the step's time limit, blocks the step for diagnosis. An attempt that runs again is recorded as interrupted: it keeps its number and its charge. When it was charged something, it doesn't count toward the step's attempt limit, so a run killed repeatedly doesn't block on attempts; the budget bounds those reruns instead. The budget can't bound an interruption charged nothing, so that one counts toward the limit, and a step that costs nothing blocks on `attempts` once its interruptions and failures reach it.

The record lives at `STATE/runs/RUN/`. The folder may exist before the run starts, for example with an operator's notes or prepared input files; the runner keeps what is there, and refuses to start when the folder holds `steps`, `inputs`, or `dispatch` but no `record`, because the runner writes those names. Each change writes a new numbered version under `record/` and never rewrites one. The runner writes each version completely under a temporary name, then links it to its final name, which fails if another process wrote that version first. The command then stops without acting, and running it again reads the newer record. A failed write stops the command before any dispatch, so no paid work starts without its recorded reservation. Inputs are kept at `runs/RUN/inputs/NAME/VERSION` and outputs at `runs/RUN/steps/STEP/N`, which is the path a coverage matrix cites as evidence ([specification packs](../schemas/README.md#add-evidence)). `N` follows the step's results across all inputs and the highest number they cite, so it can differ from the attempt number, which restarts at 1 when an input changes; the path in the record is the one to use. Outputs and inputs are both linked to their final name only if that name is free, so a kept file is never replaced. A number that another writer, or a command that stopped early, already holds with different contents is skipped, so a record can cite output 3 of a step, or version 3 of an input, while number 2 holds bytes that no record cites. `status` prints the latest record as JSON.

`next` prints the work order for the agent host, which applies the time limit to agent work.

An agent step's prompt comes from `DIR/factory/prompts/WORKFLOW/STEP.md` when that file exists. The runner replaces each `{input:NAME}` in it with the path of the step's retained input `NAME`, keeps the result at `runs/RUN/dispatch/STEP/N/prompt.md`, and puts that path in the work order's `prompt`. When the step has repair tasks, the prompt ends with a section that gives each task's step, attempt, expected result, artifacts, and actual result. The step's result cites the same file, so the record shows exactly what the agent was asked. Without a template, `prompt` is `null`. A dispatch program that gave the agent its prompt in a file instead, because it was too long for a command line, may report `"prompt": FILE` on standard output; the attempt's result, checked or interrupted, then names that file as `prompt_file`, cited the same way when it lies under the state directory and as reported otherwise.

### Run to completion

`run` drives the same record without a person between commands. With `--workflow`, it starts a new run from the `start` flags; with only `--state` and `--run`, it resumes an existing run. It takes steps as `next` does. For each work order, it starts `PROGRAM [ARG]...` in `--workdir` with the path of the work order's file as the last argument. The runner names no agent host. `PROGRAM` passes the work order to an agent host and returns its result. The program:

- reads the work order, a JSON file at `runs/RUN/dispatch/STEP/N/order.json`;
- writes the work's result to the order's `output` file;
- may print `{"spent": UNITS}` on a line of standard output; the runner takes the last line that holds `spent`, and without one the whole reservation counts as spent;
- may print `{"started": false, "reason": "..."}` instead when it couldn't start the work at all, for example because the agent host is missing;
- exits with status 0 when the work finished.

The runner keeps the program's standard output and error beside the work order, then checks the output with the step's validation command, as `submit` does. A non-zero exit, a missing output, or a program still running at the step's `minutes` limit is a failed result with a repair task whose `actual` gives the exit status and the end of the error output. At the limit the runner stops the program together with every process it started, so an agent host doesn't keep working or spending: on Linux and macOS the program leads its own process group and the runner stops the group with `kill`, and on Windows the runner stops the process tree with `taskkill /T`. If that fails, the repair task says the started processes may still run, and why. If the program can't be started, or it exits after reporting `"started": false` with no spending, the runner releases the reservation, counts no attempt, and exits with an error that gives the reason. A program that reports spending did start work, so its attempt counts whatever else it reports. Because the runner trusts the report, a dispatch program prints only its own report on standard output, never the agent's.

`run` prints progress on standard error. It exits 0 after printing ``run `RUN` is complete``, and 3 after printing `{"blocked": ...}` when the run stops at a block. Exit status 1 is an error, and 2 a usage error.

`--stop-before STEP` holds the run where `STEP` would begin a new attempt, for example while that step's contract is still being written. The runner reserves and dispatches nothing for the step, prints `{"stopped":{"before":"STEP"}}`, and exits 4. The run stays running with `STEP` current, so the next `runner run` continues from it. A step whose earlier passing result is reused doesn't stop the run, because no attempt begins. `STEP` must be a step of the workflow. When the command also starts the run, a step the workflow doesn't define is refused before the run is created, so the run ID stays free for a corrected command.

To continue after `run` stops for any reason, run `runner run --state STATE --run RUN -- PROGRAM [ARG]...` again. Completed steps are reused without another dispatch or charge. Work that was dispatched when the process stopped counts as interrupted, as for a command step, and its `after_interruption` rule decides what happens next. It is charged what its dispatch program reported in the standard output saved beside the work order. When the program said it never started, the work is released as if the runner had watched it not start: nothing is charged, no attempt is counted, and the same attempt is dispatched again. Without a report, such as when the program was stopped before it reported, its whole reservation counts as spent, because the factory can't tell how much a lost attempt cost. `run` treats any dispatched work it finds as abandoned, so don't resume a run while another `run`, or a manual `next` and `submit`, is still working on it. Stopping `run` doesn't stop a dispatch program it started; stop that program yourself, or it keeps working and its result is ignored. On Linux and macOS, Ctrl+C at the terminal doesn't reach the program either, because it runs in its own process group.

`settle` ends that interrupted work the same way, without dispatching anything, so you can `supply` a changed input before you resume. It prints `{"settled":{"step":"STEP","attempt":N,"spent":UNITS}}` with the charge, and fails when nothing is pending. Like `run`, it treats the pending work as abandoned, so use it only when no process can still submit the work's result.

### Check passed steps again

When a check program changes, such as a stricter `prompts`, `revalidate` runs the checks of a run's passed steps again with the programs found now, without repeating any work:

```text
runner revalidate --state STATE --run RUN [--step STEP]
```

It takes each step's latest result that passed, in the order the results were recorded, or only `STEP`'s. For each, it runs the step's validation command from the run's workflow on the retained output, as `submit` does, with the program found as described above. It stops at the first check that fails.

- A step whose check passes stays passed, and nothing in the run changes except the record of the command.
- A step whose check fails goes to repair exactly as if its first check had failed:
  - The runner adds a repair task with the attempt's number, the failing check's output, and the retained output.
  - It marks the result failed with `"revalidated": "failed"`.
  - It takes the step's `failure` transition. When that transition is `blocked`, the run blocks, as after a first failed check.
  - Otherwise the next `runner run` dispatches the repair as the step's next attempt, under the step's attempt, time, and spending limits. The work order carries the repair task.
  - Steps before it keep their results and don't run again.
  - Each later passed result that read the rejected output, directly or through another such result, is marked `"revalidated": "reset"`. It goes back to pending, so its step runs again on the repaired output.
  - The budget doesn't change until the repair is dispatched.

`revalidate` prints `{"revalidate": ...}`, the entry it recorded, and exits:

| Status | Meaning |
|---|---|
| `0` | Every check passed. |
| `5` | A check failed and its step went to repair. Run `runner run --state STATE --run RUN -- PROGRAM [ARG]...` to carry out the repair. |
| `3` | A check failed and its step's `failure` transition is `blocked`, so the run is blocked with cause `failure-transition`, as after a first failed check, and nothing goes to repair. |
| `1` | An error, and the record is unchanged: `STEP` isn't a step of the workflow or has no passed result, a check program can't be found, or a dispatched step awaits its result. |
| `2` | A usage error. |

The record keeps the command in `invocations` with `changed.revalidate`. Its `steps` list has one entry for each step checked, with these fields:

| Field | Meaning |
|---|---|
| `step` | The step checked. |
| `attempt` | The attempt whose result was checked. |
| `output` | The retained output that was checked. |
| `check.program` | The program's name in the workflow. |
| `check.path` | The file the runner found for it. |
| `check.sha256` | That file's SHA-256. |
| `passed` | Whether the check passed. |
| `next` | For a failure, where the step's `failure` transition sent the run. |

`reset` lists the steps that went back to pending.

### Dispatch agent steps to Copilot

The `copilot-dispatch` executable is a dispatch program that runs each agent step as one call to the [GitHub Copilot command-line program](https://docs.github.com/copilot/how-tos/copilot-cli), with the step's agent loaded from the factory's plugin. The design dispatches through [Microsoft Conductor](https://github.com/microsoft/conductor) ([Workflow execution](../../docs/design/factory.md#workflow-execution)); this program is a smaller adapter for machines without Conductor, and it doesn't replace Conductor's own dispatch features.

```text
runner run ... -- copilot-dispatch [--copilot PROGRAM] [--plugin-dir DIR] [--credits-per-unit CREDITS] [--model-for AGENT=MODEL]... [--repair-model MODEL] [COPILOT-ARG]...
```

For each work order, `copilot-dispatch`:

- calls `PROGRAM`, `copilot` by default, with the agent `PLUGIN:AGENT`, where `PLUGIN` is the `name` in `DIR/plugin.json` and `AGENT` is the step's agent in lowercase. `DIR` defaults to `factory` under `--workdir`;
- gives the agent the order's prompt, followed by a sentence that asks it to end its reply with the JSON result, and writes the JSON object that ends the reply, as the agent wrote it, to the order's `output` file. That object starts at the reply's last `{` outside every other pair of braces, so an example object in the agent's notes, or a fenced block, doesn't change it. Agents return results rather than write files, and some have no tool that writes one. Windows limits a command line to 32,767 characters, and a prompt with its repair tasks can be longer, so a prompt over 12,000 characters goes to `prompt/prompt.md` beside the work order. The agent may read that directory, and gets a short prompt that points to the file;
- lets the agent read the directories of the order's input files, in addition to `--workdir`;
- limits the call with `--max-ai-credits` to the step's reservation times `CREDITS`, which defaults to 1;
- keeps Copilot's usage report in `usage.json` and its logs in `copilot-logs/` beside the work order;
- passes every argument after its own options to Copilot unchanged, such as `--model MODEL` and the permission options a run without a person needs, such as `--allow-all`;
- for an agent named in `--model-for AGENT=MODEL`, in any letter case, passes `--model MODEL` in place of every `--model` among those arguments;
- for a repair attempt, passes `--model MODEL` from `--repair-model MODEL` in the same way, whatever the agent. A repair attempt is an order whose `attempt` is above 1, or one that carries repair tasks because a check failed. When this changes the model, it writes a `repair escalation` line to standard error naming the step, the attempt, the agent, both models, and the failing check output, and the runner keeps that line in the dispatch's `stderr.log`.

`--model-for` lets agents that produce work use a cheaper model while agents that judge work keep a stronger one. Agents that judge work include those that check results, diagnose failed repairs, and review designs; in the factory plugin those are Ellis, Noor, Dana, Quinn, Avery, and Iris. Agents that produce work include Rowan, which builds and fixes the fake, Sage, which writes scenarios, and Linden and Marin, which read contracts and released clients. Give the stronger model as the shared `--model`, and name only the producers in `--model-for`:

```text
runner run ... -- copilot-dispatch --credits-per-unit 6 --model-for rowan=CHEAPER-MODEL --repair-model STRONGER-MODEL --model STRONGER-MODEL --allow-all
```

That way an agent without its own entry, including a reviewer added later, gets the stronger model. Add `--repair-model STRONGER-MODEL` so that work sent back by a failed check gets its repair on the stronger model, not another try on the cheaper one. `copilot-dispatch` doesn't know what models cost; which model is cheaper is the operator's choice.

After the call, it prints the AI credits the call used, divided by `CREDITS` and rounded up, as `{"spent": UNITS}`, with `"prompt": FILE` when the prompt went to a file, which the runner records as the attempt's `prompt_file`, and exits with Copilot's exit status. Copilot reports AI credits in billionths, in the usage report's `totalNanoAiu`. Without a usage report it reports the step's whole reservation. The spending line is all it prints on standard output; the agent's whole reply goes to `reply.md` beside the work order, so nothing the agent writes can change what the step spent or whether it started. When Copilot succeeds but the reply has no JSON object, or the JSON that ends it doesn't parse, it exits 1 and says `reply-not-json` on standard error, with the parse error, its line and column in `reply.md`, and that line, so the step fails at once rather than keeping an object nested inside the broken one. It refuses a step without a prompt, a child workflow step, which needs a dispatch program that runs workflows, a step whose limit is under 30 AI credits, which Copilot refuses without doing any work, malformed options, and a Copilot program it can't start. A refusal exits 2 and prints `{"started": false, "reason": "..."}` without calling Copilot, so the runner counts no attempt and stops with the reason.

Set each step's `spending` limit and the run's `--budget` in the same units as `--credits-per-unit`. With the default, one unit is one AI credit, so each step's limit must be at least 30. Raise `--credits-per-unit` until the smallest step limit times `CREDITS` reaches 30; the refusal names the value needed.

### Show what happened in a pull request

A pull request for a workflow's result shows how the workflow ran: the exact command, the state the run ended in, and each change made after it ended. The record keeps all three.

- Every command that starts, resumes, or changes the run is recorded in `invocations`, in the order the runner received it: `start` and `run`; `next`, which resumes the run one step at a time; and `supply`, `authorize`, `settle`, `submit`, `act`, and `revalidate`, which change the run from outside it. Each entry keeps the whole command line, every argument as the runner received it, and `at`, the time in UTC to the second. The first entry of a run this runner started is its `start`, or its `run` that names the workflow; a record from before commands were kept can begin with a resumption, and the summary labels a `run` without a workflow as resumed. A `supply` entry also keeps `changed.input`: the input's `name`, its latest version before the command as `from` (absent when it had none), and after it as `to`; `from` equals `to` when the file matched the latest version. An `authorize` entry keeps `changed.budget`, the authorized total before and after. A `settle` entry keeps `changed.settled`: the `step`, the `attempt` it ended, and what it charged as `spent`. A `submit` entry keeps `changed.submitted`: the `step`, the `attempt` it ended, and the spending it reported as `spent`. An `act` entry keeps `changed.acted.action`, the number of the action it added to `actions`, counting from 1. A `revalidate` entry keeps `changed.revalidate`, described in [Check passed steps again](#check-passed-steps-again). A command the runner rejects isn't recorded, and `status` and `summary`, which only read the run, aren't listed.
- The run's terminal state is `completed`; `failed`, when a step's check failed and its transition is `blocked`, or the step used its attempt limit; `stopped over budget`; `blocked`, for any other cause in the table above; or `interrupted`, when the runner stopped before the run completed or was blocked with work pending; or `not finished`, when the run was started or paused and no work is pending.
- `act` adds an entry to `actions` for something done after the run ended, such as a recovery or a service-specific addition the workflow didn't anticipate: who did it, what they did, why, and the commit it produced in `--workdir`, which must be a Git repository. The runner keeps the commit's full ID and the state the run was in. Entries are only added, never changed.

`summary` prints the three in Markdown for the pull request description. Each command is labeled with what it did: started or resumed the run, supplied or changed an input, raised the spending authorization, settled or submitted an attempt, recorded an action, or checked passing steps again. Under a `revalidate` command, a line for each step checked gives its attempt, whether its check passed, the check program, the file the runner ran, and that file's SHA-256, and where a failure sent the run; a last line names the steps that went back to pending. Here is the summary of a one-step run that stopped on its budget, got a larger authorization and a changed input, completed, had its check run again, and then got a commit that the workflow didn't make. `host.ps1` is its dispatch program:

````markdown
### Workflow run `notes-1`

Commands, in the order they ran:

1. Started the run at 2026-01-05T09:00:00Z:
   `runner run --state ~/state --run notes-1 --workflow notes.yaml --budget 5 --input scope=scope.txt -- pwsh -NoProfile -File ~/host.ps1`
2. Raised the spending authorization from 5 to 20 units at 2026-01-05T09:20:00Z:
   `runner authorize --state ~/state --run notes-1 --amount 15`
3. Changed input `scope` from version 1 to version 2 at 2026-01-05T09:25:00Z:
   `runner supply --state ~/state --run notes-1 --input scope=scope.txt`
4. Resumed the run at 2026-01-05T09:30:00Z:
   `runner run --state ~/state --run notes-1 -- pwsh -NoProfile -File ~/host.ps1`
5. Checked 1 passing step again at 2026-01-05T09:45:00Z:
   `runner revalidate --state ~/state --run notes-1`
   - `draft`, attempt 1: passed with `git` at `C:\Program Files\Git\cmd\git.exe`, SHA-256 `eb67dcd0f977339831558d5cbd0e8896c3b3b78eef50f707df403830e2c6e696`
6. Recorded action 1 at 2026-01-05T10:00:00Z:
   `runner act --state ~/state --run notes-1 --by Operator --action "Described the notes in the README" --reason "The workflow has no step for the README" --commit HEAD`

Terminal state: completed.

Actions after the run ended:

1. Operator, after the run completed:
   - Action: Described the notes in the README
   - Why: The workflow has no step for the README
   - Commit: fbadaa0b71bef0ffd57402a89a6a51ada0e8d1d1
````

Each time is the host's clock in UTC. When `FACTORY_RUNNER_CLOCK` holds a time in the same form, such as `2026-01-05T09:00:00Z`, the runner records that time instead, so a test or a sample like this one gets the times it chose. The runner refuses any other value and records nothing for the command. A record written by a runner that kept no times still loads, and the summary lists those commands without one.

The record keeps each command exactly as given. The summary is meant for a public description, so it shows the program by its name and writes your home directory as `~`. Other absolute paths, such as the path of `git` above, appear as given, so check the summary before you paste it. A run whose runner is still working also reads as interrupted, so print the summary after the runner exits.

Run `cargo test --locked -p factory-runner --test run --test dispatch --test copilot` to check the record, the transitions, `run`, `revalidate`, the summary, and `copilot-dispatch`. The `dispatch` tests use their own binary as a scripted dispatch program and, for `revalidate`, as two versions of a check program on `PATH`; the `copilot` tests use theirs in place of Copilot.
