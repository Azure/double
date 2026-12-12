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

## Keep a run record

The `runner` executable also starts a run of a valid definition and keeps its durable run record ([Recovery and spending](../../docs/design/factory.md#recovery-and-spending)). Each command is a separate process that reads the record, makes one change, and writes it before acting, so stopping the process at any point and running the next command continues the same run. `STATE` denotes the factory's state directory. It must be outside every Git working tree; `start` resolves `..` and symbolic links in the path, then refuses a directory inside one, so a run never writes into the repository ([The repository is sacred](../../docs/design/principles.md#p17-the-repository-is-sacred)).

```text
runner start --state STATE --run RUN --workflow FILE [--input NAME=FILE]...
runner supply --state STATE --run RUN --input NAME=FILE
runner status --state STATE --run RUN
```

`start` validates the workflow, then keeps its full text in the record, so a later edit to the file doesn't change a run in progress. `RUN` uses ASCII letters, digits, and hyphens. `start` checks every input name and reads every input file before it creates the run directory, and each supplied input is copied into the run. If `start` stops after it creates `STATE/runs/RUN/` but before it writes the first record version, running `start` again with the same `RUN` takes that directory over. `supply` keeps a new version of an input when its contents differ and records that version.

The record lives at `STATE/runs/RUN/`. Each change writes a new numbered version under `record/` and never rewrites one. The runner writes each version completely under a temporary name, then links it to its final name, which fails if another process wrote that version first. The command then stops without acting, and running it again reads the newer record. Inputs are kept at `runs/RUN/inputs/NAME/VERSION` and are claimed the same way, so a kept input is never replaced. A version number that another writer, or a command that stopped early, already holds with different contents is skipped, so a record can cite version 3 of an input while version 2 holds bytes that no record cites. `status` prints the latest record as JSON.

Run `cargo test --locked -p factory-runner --test run` to check the record.
