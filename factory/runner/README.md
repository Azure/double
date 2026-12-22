# Factory runner

The `runner` executable checks a factory workflow definition before any of its steps run, as [Workflow execution](../../docs/factory/README.md#workflow-execution) describes.

If an option is not defined for the selected command, the runner prints that command's usage to standard error and exits with status `2`. Missing or extra arguments also produce this result. These invocations print nothing to standard output and leave run state unchanged.

## Validate a workflow definition

The `runner` executable checks a workflow definition before any of its steps run. The runner decides each transition from check results, so the definition itself must bound every step and route every way to completion through the required checks ([Workflow execution](../../docs/factory/README.md#workflow-execution)). A definition is a YAML file that names the workflow, lists the inputs its caller supplies, names the checks every completed run passes, and gives the start step and the steps. An optional `budget` gives the spending units a run gets when it starts without `--budget`. The [workflow schema](src/schema/workflow.schema.json) describes the format. The [service build fixture](tests/fixtures/service-build.yaml) expresses [Build one service](../../docs/factory/workflows/service-build.md) in it.

Each step declares these fields:

| Field | Meaning |
|---|---|
| `id` | The step's name: a lowercase letter, then lowercase letters, digits, or hyphens. `complete` and `blocked` are reserved transition targets. |
| `kind` | `command`, `agent`, or `workflow`. The field with the same name gives the program and its arguments, the agent's name, or the child workflow's name. |
| `inputs` | The workflow inputs and other steps whose checked results the step reads. The list can be empty. A step input reads the passing result of that step that the current walk ran or reused, or else its latest passing result. |
| `optional_inputs` | Other steps whose passing results the step reads when the run took them. Optional. The run took a step when the current walk from the start step ran it or reused its result; `supply` of a changed input starts a new walk. A step the walk didn't take, or that hasn't passed on it, gives the step no file: its work order omits it, and its `{input:NAME}` becomes empty in the prompt and in command arguments. A result that read an optional input is reused only on a walk that gives it the same file, so an answer to a route back from a step it reads as optional isn't reused until that step passes on the current walk. |
| `ask_again_after_commit` | Optional, and only for an agent step. `true` makes a validation command's exit status 3 after the attempt moved `HEAD` ask the step once more for its result, as described under `submit`, instead of taking the `failure` transition. Without it, status 3 is an ordinary failure. `validate` rejects the field on a command or workflow step and a value that isn't a boolean. |
| `reads_own_output` | Optional. `true` for a step that reads its own latest passing output, when it has one, as an input named after itself, so a step that runs again can compare its new output with the one it replaces. A question result, the output `copilot-dispatch` writes with `reply_question` when the agent asked a question instead, isn't such an output, so the step reads the last output it produced. Its `{input:STEP}` for itself is `none` until it first passes with one. That output doesn't count when a walk decides whether to reuse the step, so only a changed input runs the step again. |
| `output_schema` | The JSON Schema file for the step's output, relative to the workflow file and inside its directory. |
| `validation` | The program and arguments that decide whether the output passes. An agent's statement of success does not count. |
| `checks` | The required checks that a passing result establishes. Optional; most steps establish none. |
| `transitions` | The `success` and `failure` targets, each a step, `complete`, or `blocked`. Each entry in the optional `branches` list replaces `success` when the value at its `when` JSON pointer in the checked output is `true` or a non-empty array. A branch with `route_back: N` is a route back, described below. A branch to `blocked` can name a `hold` JSON pointer, through object properties only, to the output's block, an object with the `cause`, what `clears` it, the `input` whose new version resumes the run if one does, which must be a workflow input that the step reads, and any other fields, such as the `items` that need a decision. A pointer writes `~` as `~0` and `/` as `~1` in a property name, as JSON Pointer does. An output that passes its check but isn't JSON the runner can read, such as one with a byte-order mark, a second value, a number past the range of a double, or a lone surrogate, takes no branch, no route back, and no `success`: a step with branches blocks the run on a corrected output instead. |
| `limits` | `attempts`, `minutes` for the step, and authorized `spending` in the run's budget units. |
| `after_interruption` | `{ mode: rerun }` for a step that changes nothing outside the run. `{ mode: verify, command: [...] }` for a step that does; the command checks whether the interrupted action took effect. |

Build with `cargo build --locked -p factory-runner` and put `target/debug` on `PATH`. On Windows, [cargo xtask factory-windows](../../docs/xtask.md#cargo-xtask-factory-windows) builds `runner.exe` and the other factory programs in the dev container image instead, so the machine needs no Windows linker. In a copy of the [fixture directory](tests/fixtures), a valid definition prints a summary and exits with status `0`:

```console
$ runner validate --workflow service-build.yaml
workflow `service-build` is valid: 9 steps
$ echo $?
0
```

An invalid definition exits with status `1` and writes every finding to standard error, each prefixed with the file name. The validator reports:

- A file that isn't exactly one YAML document, a key that appears twice in the same mapping, an anchor or alias, and a key that isn't a string.
- A null or empty value, and a number that isn't a whole number in the signed 64-bit range. No field accepts null or a fraction. A float that equals a whole number, such as `2.0`, counts as that number.
- A field the schema doesn't define, at any level. A misspelled field is reported as an error.
- A malformed or repeated name, a step that reuses `complete`, `blocked`, or an input's name, and a missing start step.
- A step without one of the fields above, or with an unknown input, transition target, or check.
- An optional input that isn't another step, or that the step's `inputs` also list.
- An output schema path that is absolute, that uses `..`, or whose file, its links resolved, is outside the workflow's directory, which is refused before the file is read, or that names a file that is missing or isn't a JSON object, a branch whose `when` pointer doesn't name a boolean property in that schema, a route back whose `when` pointer doesn't name an array property, or that goes to `complete`, `blocked`, its own step, or a step that isn't among its inputs, route backs on one step that set different `route_back` limits, and a `hold` pointer that sits on a branch that doesn't lead to `blocked`, names no property in that schema that can hold a block, or names one that no output the schema allows can have. A property can hold a block when its schema, after any `$ref`, allows a block that holds the run: an object whose `cause` and `clears` are strings and whose `input` is absent, null, or a workflow input that the step reads. When the block has a `const` or an `enum`, [boon](https://docs.rs/boon), a JSON Schema evaluator, tests each value listed against the block, and one of them has to be such an object. Otherwise the block allows an object, and, if it closes its properties, declares `cause`, `clears`, and every property it requires; each of `cause` and `clears` that it declares allows a string; an `input` that it requires allows null or the name of a workflow input that the step reads, so a step that reads no workflow input holds only with an `input` that may be null; and each other property that it requires and declares has a schema that allows a value. The block's properties constrain separate values, so such a block exists exactly when each of them does. No output can have the property a hold names when a schema on the way to it requires a property that it closes out or whose schema allows no value, or when its conditions refuse every object that has the next property on the way. Values compare as JSON Schema compares them, inside arrays and objects too: numbers by their exact value, so `1` equals `1.0` and `9007199254740992` equals `9007199254740992.0`, and a whole number never passes through a double, which would round one beyond 2^53. boon compares numbers as doubles, so the check reads a number in a `const`, an `enum`, a `minimum`, `maximum`, `exclusiveMinimum`, or `exclusiveMaximum`, or a `multipleOf` of a schema it decides only when it is zero, or between 2^-53 and 2^53 in size and written as the shortest decimal that reads back as the same double, so that it compares as its double does; a `multipleOf` must also be a whole number. It refuses any other such number, such as `9007199254740993`, `9007199254740993.0`, which reads back as 2^53, or `0.10000000000000001`, which reads back as `0.1`, and any other `multipleOf`, such as `0.5`, with the number as the file writes it and where it is, because it can't compare those numbers exactly and never guesses whether they are equal. It reads those keywords in that schema, in each schema it applies to a value, such as an `allOf` branch, a property's schema, or `items`, and in each definition that a `$ref` leads to, and nowhere else: a definition that nothing references and the value of a keyword that applies no schema, such as `title`, `default`, or a keyword that JSON Schema doesn't define, can hold any number. A reference that it can't follow to a JSON pointer, such as an anchor or a `$dynamicRef`, may lead to any schema or definition in a file, so from then on it reads each file it has read whole, its definitions too. Whether the schema of a property beside the way or in the block allows a value, the check decides whatever keywords it uses: it allows one when the check builds a value that boon accepts, from the schema's `const` or `enum` or from its types, bounds, lengths, patterns, formats, required properties, and items, through its references and its `allOf`, `anyOf`, `oneOf`, and `if` branches; it allows none when rules that hold for every schema prove it, such as `false`, a `minLength` above its `maxLength`, a required property whose schema allows no value, or bounds that no number meets. Under [Support only proven behavior](../../docs/design/principles.md#p3-support-only-proven-behavior) it refuses a schema it can do neither for, with where it is, because it can't show that an output with the block passes that schema. For the way to the block and the block itself, this check reads a stated subset of JSON Schema, because a full evaluator of conditions is out of proportion to one block. A hold path reads only object properties, never an array item, because JSON Schema applies `properties` only to objects: each schema on the way to the block has a `type` that allows `object` and not `array`. On the way to the block it reads `type`, `properties`, `required`, and `additionalProperties` as a boolean, and decides exactly the conditions `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, and `else` that are made of `true`, `false`, `required`, those keywords, and `properties` that give each property `true` or `false` or, except the next property, only a `const` or `enum` of booleans, strings, and null. Each property whose value such a condition compares has only `type`, `const`, and `enum`. The check tries every case of the properties the schema requires or its conditions name, up to 4096 cases: each absent unless required, or present with each value a condition compares it to or with another value. It refuses any other keyword in a condition, such as `type`, and a compared property with a keyword such as `$ref`, as well as `dependentRequired`, `dependentSchemas`, and `propertyNames` on the way, with the keyword and where it is, because it can't show that an output with the block passes a condition it doesn't decide. In the block it reads those four keywords, `const`, `enum`, and `$ref`; in its `cause`, `clears`, and `input` it reads `type`, `const`, `enum`, and `$ref`. It accepts `pattern`, `minLength`, `maxLength`, and `format` only in a `cause` or `clears` that is free text, with no `const` or `enum` on it or on the block, and decides whether a string fits them as it does for any other property; it refuses them in `input`, whose value is null or a workflow input's name, and beside a `const` or an `enum`. A `$ref` stands with only annotations beside it and points to a JSON pointer, not an anchor or a percent-encoded name. A `$ref` to another file has a file part that is a plain relative path, `/`-separated names of letters, digits, `.`, `_`, and `-`, read from the referring file's folder, and that file, its links resolved, is in the folder that holds the workflow's folder, so a workflow in `factory/workflows` reads schemas anywhere under `factory`; any other file reference is refused, with the reference and where it is, before anything is read. The check reads only files that follow JSON Schema 2020-12 and give no node an `$id`, either of which would change what their keywords and references mean. Annotations such as `title`, `description`, and `$defs`, and keywords that JSON Schema doesn't define, are ignored. Any other keyword on the way to the block or in it, such as `unevaluatedProperties`, `patternProperties`, `propertyNames`, `maxProperties`, `additionalProperties` as a schema, or a `$ref` before the end of the pointer, is refused with the pointer, the keyword, and where it is.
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
- An unknown input, a step that lists itself as an input, an optional input that isn't another step or that the step's `inputs` also list, and an unknown transition target.
- An `{input:NAME}` argument, in a command, a validation command, or an interruption check, that names neither an input nor an optional input of the step.
- An output schema path that is absolute, missing, or not a JSON object, a branch on a value that isn't a boolean, a `hold` pointer that names no property or a boolean property, and a block whose `cause` is an integer, a constant number, or a string with a `minLength` above its `maxLength`, or whose `clears` lists no string, a block that closes its properties and requires one it doesn't declare, a block whose required `input` can be neither null nor a workflow input that the step reads, a block whose `const` or `enum` lists only blocks whose `input` isn't a workflow input that the step reads, a hold path through a schema that allows an array or can't be an object, and a hold schema that uses a keyword outside the subset the validator reads.
- A path that skips a required check, a workflow with no path to `complete`, and an unreachable step.

The schema test compares numbers as floats, so it checks the spending bound with a value far beyond 2^63; the validator's own test checks 2^63 exactly.

## Run a workflow

The `runner` executable also runs a valid definition and keeps its durable run record ([Recovery and spending](../../docs/factory/README.md#recovery-and-spending)). Each command is a separate process that reads the record, makes one change, and writes it before acting, so stopping the process at any point and running the next command continues the same run. `STATE` denotes the factory's state directory. It must be outside every Git working tree; `start` resolves `..` and symbolic links in the path, then refuses a directory inside one, so a run never writes into the repository ([The repository is sacred](../../docs/design/principles.md#p17-the-repository-is-sacred)).

```text
runner run --state STATE --run RUN [--workflow FILE [--budget UNITS] [--workdir DIR] [--input NAME=FILE]...] [--stop-before STEP] -- PROGRAM [ARG]...
runner start --state STATE --run RUN --workflow FILE [--budget UNITS] [--workdir DIR] [--input NAME=FILE]...
runner next --state STATE --run RUN
runner submit --state STATE --run RUN --step STEP --output FILE --spent UNITS
runner supply --state STATE --run RUN --input NAME=FILE
runner authorize --state STATE --run RUN --amount UNITS
runner settle --state STATE --run RUN
runner revalidate --state STATE --run RUN [--step STEP]
runner pin --state STATE --run RUN
runner status --state STATE --run RUN
runner act --state STATE --run RUN --by WHO --action WHAT --reason WHY --commit COMMIT
runner summary --state STATE --run RUN
runner isolate --source REPO --base COMMIT --branch NAME --dir DIR
```

`start` validates the workflow, then keeps its full text in the record, so a later edit to the file doesn't change a run in progress. It does the same for each workflow a `workflow` step calls, directly or through another call, which it reads from `<name>.yaml` beside the definition and keeps in the record's `children` by name. It refuses the run when a called workflow is missing, invalid, defines a workflow with another name, or calls a workflow that is already running. `RUN` uses ASCII letters, digits, and hyphens. `--budget` defaults to the workflow's `budget`; a workflow without one needs `--budget`. Commands and validators run in `--workdir`, which defaults to the current directory. `start` checks every input name and reads every input file before it creates the run directory, and each supplied input is copied into the run. A run takes the workflow's inputs and each input of a called workflow that its call step doesn't pass, such as the decisions an official integration reads, so `start` and `supply` accept those as well. If `start` stops after it creates `STATE/runs/RUN/` but before it writes the first record version, running `start` again with the same `RUN` takes that directory over.

The runner finds each command, validator, and verification program the way the platform does, then starts that file in `--workdir`. A program with a folder part, such as `./check`, is found from `--workdir`. An absolute path is used as given. On Windows the runner tries either with `.exe` added first. A bare name such as `prompts` is searched for: on Windows in the runner's own directory, the Windows system directories, and then each `PATH` entry, with `.exe` added when the name has no extension; on Linux and macOS in each `PATH` entry, for an executable file, with an empty or relative entry taken from `--workdir`.

`start` also pins each check program, including those of called workflows. A step's check program is the first word of its `validation` command. The record's `checks` keeps the `path` of the file the runner found and that file's `sha256`. A first word that is an input placeholder, such as `{input:NAME}`, isn't pinned: it names one of the run's kept inputs, which the runner never replaces, and only `supply` adds a new version of it. Before a step begins an attempt, and before its result is checked, the runner finds the program again. When the file's SHA-256 differs from the pin, such as a stale `prompts.exe` left beside `runner.exe`, the run blocks with cause `check-binary-changed` and runs nothing; the block's `check` gives the `pinned` file and the file `found`, each with its path and SHA-256. The same contents at another path count as unchanged. The runner starts the check from the file it compared with the pin, not from a file it finds again by name. On Windows it keeps that file open, so no other program can change it, until the check has started. On Linux and macOS a file replaced between that read and the start isn't detected. A program that isn't found when the run starts is pinned when a step first needs it. To use a changed program on purpose, see [Upgrade a check program](#upgrade-a-check-program).

`next` takes steps until the run needs agent work, is blocked, or is complete:

- A `command` step runs its program, and its standard output becomes the step's output.
- An `agent` or `workflow` step prints a JSON work order with the run, step, agent or child workflow, attempt, input files, prompt, repair tasks, output file, time limit in minutes, reserved spending, and in `route_back` the step's route backs, each as `{"to": STEP, "when": POINTER}` in the workflow order of their targets. Running `next` again before the result arrives prints the same order and reserves nothing more.
- A blocked run prints `{"blocked": ...}` with the step, the cause, and what lets the same run continue. When a branch with a `hold` pointer blocked it, `hold` repeats the whole block exactly as the step's checked output wrote it, with every field it has in the order written, an `input` of null included, and every digit of its numbers, also past what a 64-bit integer or a double holds. Only the whitespace between its tokens is taken out, so the line stays one line, and the record keeps the block the same way. The operator reads the cause, the items, the input to supply, and what clears it without opening the output. Routing and the block come from the same branch: the first one taken. A walk that reuses a result that answered a route back no longer active takes the first branch that isn't a route back, and its block comes from that branch.
- A complete run prints ``run `RUN` is complete``.

`submit` records the output of a dispatched step and what it spent. The runner then runs the step's validation command with the retained output on standard input. In command arguments, `{output}` becomes the retained output's path and `{input:NAME}` the path of the step's input `NAME`, or an empty argument for an optional input the run hasn't produced. Exit status 0 takes the `success` transition, or the first branch whose `when` pointer is `true` in the output. A [route back](#route-back-to-an-earlier-step) differs in two ways: its branch is taken when its `when` pointer names a non-empty array, and a passing answer to an active route back goes on to the next step asked or returns to the step that routed back instead of taking the answering step's own `success` transition or branches. Any other status takes the `failure` transition, except that an agent step with `ask_again_after_commit` whose check exits 3 after it committed work is asked once more, as described below. Nothing in the output itself, such as `"status": "success"`, advances a step. When the step's check program differs from its pin, `submit` keeps the result unchecked, prints `{"blocked": ...}` with cause `check-binary-changed`, and exits 3.

A step's `minutes` limit bounds each program the runner starts for the step: its command and its validation command. A program runs until it exits and its standard output closes, so a background process that keeps that output open is part of it. The runner stops a program that is still running at the limit, and the step takes its `failure` transition. On Unix each program starts in its own process group, and stopping it stops every process in the group.

A failed check adds a repair task with the attempt's inputs, the expected result, the validator's actual exit status and output or the time limit it ran past, the retained output, and the responsible role. The role is the agent of the step that the failure transition leads to, otherwise the failing step's agent, otherwise Noor for diagnosis.

An agent step's attempt can commit work that passes its own checks and still return an output that leaves out a list describing that work. A step opts in with `ask_again_after_commit: true`, and its validation command then says so by exiting with status 3. When it does, and the working directory's Git `HEAD` names a different commit than when the attempt began, the runner doesn't take the `failure` transition or count the attempt toward the step's limit. It records the result as `asked_again`, adds a repair task whose expected result names the commit `HEAD` now names, and dispatches the same step again on the same inputs, so the agent returns the list for the work that stands. The new output is checked as usual. When `HEAD` didn't move, when the attempt answers an earlier ask, or for a step without the opt-in, status 3 is an ordinary failure and takes the `failure` transition. Each pending attempt of a step that opts in records the commit `HEAD` named when it began as `head`, and sets `answers` when the step's latest result on the same inputs, passing over interrupted attempts, was asked again. An interrupted answer that runs again is therefore still asked only once.

A step's repair tasks are those from its own failed attempts that read exactly its current inputs, an optional or route-back input included, and those from each step whose `failure` transition leads to it, as long as the output that step rejected came from the current inputs. A changed input starts a new count of attempts, so the tasks from earlier inputs no longer apply. Its work order lists them in `repairs`, with each task's step, attempt, expected and actual results, artifact paths, and role, so a retried agent learns why the last attempt failed. A step that another step's failure leads to runs again to act on the repair task, even when its inputs are unchanged; it doesn't reuse the output the failing check rejected. To send a wrong test expectation to scenario review instead of to the implementer, route the failure to an evaluator step that branches on its checked output, as in this excerpt:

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

### Route back to an earlier step

A step that finds information missing that an earlier step should have produced routes back to that step instead of stopping. A branch with `route_back: N` names the earlier step in `to` and an array in the checked output at `when`, such as the questions the step asks. The earlier step must be one of the step's inputs, so it has passed before the step runs and the step reads its answer. When the array has something in it, the earlier step runs again and reads the routing step's output as an input named after that step, and the output of its own that the routing step read as an input named after itself; in its prompt, `{input:STEP}` is the path of each, or `none` when no route back to it is active. A validation command's `{input:STEP}` for such a step is `none` in the same way. A step that declares the routing step in `optional_inputs` reads it as an optional input instead: its prompt and argument are empty until that step passes, also on the step it routes back to. When one result asks more than one earlier step, each runs in turn, in workflow order, reading the routing step's output and answering its own questions. When the last of them passes, the run returns to the step that routed back, which runs again with every answer in its inputs. The steps between them don't run again. A changed input from `supply` ends every route back: its walk from the start step reuses the earlier step's answered result but takes that step's ordinary transitions, so the steps between run again when their inputs changed, and an earlier step that runs again on the changed input reads `none` for the routing step's output and continues in normal step order. An answer that read the routing step as an optional input is the exception: the walk doesn't reuse it until the routing step passes on the new walk, so it reuses the earlier step's result from before the route back, or runs that step again. The steps after it read the result the walk reused, so a question that a reused result asked routes back again and the step it asked answers it again, reading that question and the output of its own that the question's step read, both from the earlier walk. The record marks each transition that took a route back, went on to the next step asked, or returned in `route`, as `back`, `next`, or `return`, so an ordinary `success` that happens to lead to the same step is neither returned from nor counted. Because the run returns to the step that routed back, the workflow check doesn't count a route back as a path onward from its target, so a workflow must reach `complete` without one. A route back does count as a path to its target, though, so the check refuses a route back whose target reads the output of a step that may not have passed by the time the routing step runs. The step may route back `N` times in a run, all its route backs counted together, and a result that asks several steps counts once. The limit belongs to the step, so every route back branch on a step sets the same `N`, and the workflow check refuses a step whose route backs set different limits. The next time it asks, the run blocks on `attempts` and names, in `resume_when`, the questions from every route back branch the result takes:

```yaml
  - id: build
    kind: agent
    agent: Rowan
    transitions:
      success: check
      failure: build
      branches:
        - when: /needs_evidence/discover
          to: discover           # Marin answers, then the build runs again
          route_back: 3
```

### Blocked runs and the run record

A run blocks for one of these causes:

| Cause | When | What continues the run |
|---|---|---|
| `missing-input` | A workflow input wasn't supplied. A step's output can't be missing, because `start` refuses a definition in which a step reads it before that step passes. | `supply` the input. |
| `attempts` | The step used its attempt limit on the same inputs, or asked to route back once more than its `route_back` limit allows. A walk that reuses that result after a changed input blocks the same way, with the same questions. Interrupted attempts that were charged something don't count toward the limit; ones charged nothing do. A result asked again for a list its output left out doesn't count either. | A corrected input after diagnosis by Noor. |
| `failure-transition` | A failed check's transition is `blocked`, a passing result's branch leads to `blocked`, or a passing result of a step with branches isn't JSON. | A corrected input. When the branch names a `hold` whose block names an input, `resume_when` names that input and `supply` of a new version of it runs the step again. When a step with branches has a checked output that isn't JSON, the output has no block at the `hold` pointer, the block isn't an object whose `cause` and `clears` are strings and whose `input`, if any, is a string or null, or it names an input that isn't a workflow input the step reads, `resume_when` asks for a corrected output and says what is wrong with the output or its block. When a program of the step couldn't start, the block names the start error, and a new run whose step programs start. |
| `unknown-outcome` | An interrupted step's verification command exited with a status other than 0 or 1, or ran past the step's time limit. | A corrected input after diagnosis by Noor. The step runs again on the changed input, so the diagnosis must settle that running it again is safe. |
| `missing-checks` | The run reached `complete` without a passing result for every required check. | A corrected input. |
| `spending` | The step's authorized spending is more than the remaining budget. | `authorize`. Only this cause carries a `decision` for the operator. |
| `check-binary-changed` | The step's check program is no longer the file the run pinned. | `pin`, after confirming that the file found now is the one to use. |

A blocked run consumes no attempts or spending while its inputs are unchanged. Other runs in the same state directory continue. `supply` keeps a new version of an input when its contents differ. It then sets the run's current step back to the start step and dispatches nothing, so `status` shows the start step as current. The next `run` or `next` walks the run from there: a step with a passing result that read the same input versions and outputs reuses the latest such result without another attempt or charge, so only the steps that depend on the change run again. `supply` refuses while a dispatched step awaits its result; submit the result, or end the work with `settle` if no process will submit it. When the work finished and its result waits for a changed check program, `supply` names `runner pin` instead ([Upgrade a check program](#upgrade-a-check-program)).

`next` reserves a step's authorized spending before it dispatches or runs the step. `submit` replaces the reservation with what the agent reports, and a command step is charged its whole reservation. `authorize` adds to the authorized total; recorded spending and outstanding reservations stay as they are.

When `next` finds a command step that was running when its process stopped, it counts the reservation as spent. With `{ mode: rerun }`, it starts another attempt. With `{ mode: verify, command: [...] }`, it runs the command: status 0 means the action took effect and the command's output is checked as the step's output, status 1 means it didn't and the step runs again, and any other status, or running past the step's time limit, blocks the step for diagnosis. An attempt that runs again is recorded as interrupted: it keeps its number and its charge. When it was charged something, it doesn't count toward the step's attempt limit, so a run killed repeatedly doesn't block on attempts; the budget bounds those reruns instead. The budget can't bound an interruption charged nothing, so that one counts toward the limit, and a step that costs nothing blocks on `attempts` once its interruptions and failures reach it.

The record lives at `STATE/runs/RUN/`. The folder may exist before the run starts, for example with an operator's notes or prepared input files; the runner keeps what is there, and refuses to start when the folder holds `steps`, `inputs`, or `dispatch` but no `record`, because the runner writes those names. Each change writes a new numbered version under `record/` and never rewrites one. The runner writes each version completely under a temporary name, then links it to its final name, which fails if another process wrote that version first. The command then stops without acting, and running it again reads the newer record. A failed write stops the command before any dispatch, so no paid work starts without its recorded reservation. Inputs are kept at `runs/RUN/inputs/NAME/VERSION` and outputs at `runs/RUN/steps/STEP/N`, which is the path a coverage matrix cites as evidence ([specification packs](../schemas/README.md#add-evidence)). `N` follows the step's results across all inputs and the highest number they cite, so it can differ from the attempt number, which restarts at 1 when an input changes; the path in the record is the one to use. Outputs and inputs are both linked to their final name only if that name is free, so a kept file is never replaced. A number that another writer, or a command that stopped early, already holds with different contents is skipped, so a record can cite output 3 of a step, or version 3 of an input, while number 2 holds bytes that no record cites. `status` prints the latest record as JSON.

`next` prints the work order for the agent host, which applies the time limit to agent work.

An agent step's prompt comes from `DIR/factory/prompts/WORKFLOW/STEP.md` when that file exists. The runner keeps the part of each section that applies to the step in the run's own workflow, replaces each `{input:NAME}` in it with the path of the step's retained input `NAME`, or with nothing for an optional input the run didn't take, and leaves out each line that cites an input the step neither has, lists in `optional_inputs`, nor reads during a route back, so a run pinned to an older workflow gets a newer template without the instructions that need what its workflow doesn't pass. The step's contract is the number its `validation` passes after `--contract`, which a run keeps with its workflow. A line that cites `{contract:N}` stays only for contract `N` or later, and a line that cites `{contract:<N}` only for a contract before `N` or a step without one; the runner removes those citations from the lines it keeps. Each `{contract}` becomes the step's contract, and a line that cites it is left out of a step without one. A line that cites `{check}` becomes the step's `validation` command as an agent runs it on a draft: its arguments with the program at the file the runner starts for it, every `{input:NAME}` resolved, `{output}` replaced by the draft's path, and `--draft` added, each word quoted for a POSIX shell. The runner creates the draft's folder only when a kept line cites `{check}` or `{draft}`, and fails the dispatch with the error when it can't. `{draft}` becomes that path, `target/factory-draft/STEP.json` under the working directory, which Git ignores. A step without a `validation` leaves out a line that cites `{check}`. So a run pinned to an older contract gets that contract's instructions, even when both contracts pass the same inputs, and a prompt two workflows share names each run's own contract. It keeps the result at `runs/RUN/dispatch/STEP/N/prompt.md`, and puts that path in the work order's `prompt`. When the step has repair tasks, the prompt ends with a section that gives each task's step, attempt, expected result, artifacts, and actual result. The step's result cites the same file, so the record shows exactly what the agent was asked. Without a template, `prompt` is `null`. A section lets one template serve runs pinned to different definitions of the workflow:

```markdown
<!-- if branch /outcome_needed -->
Instructions for a workflow whose step branches on `/outcome_needed`.
<!-- else -->
Instructions for a workflow whose step doesn't.
<!-- end if -->
<!-- if input integrate-before-double -->
Instructions for a step that reads input `integrate-before-double`: {input:integrate-before-double}
<!-- end if -->
```

Each marker is a line of its own. A `branch` section's first part applies when the step has a `branches` entry whose `when` is the pointer in the run's own workflow. An `input` section's first part applies when the step lists the input in `inputs` or `optional_inputs` there, so a run pinned to a step that doesn't read it gets neither its placeholder nor its instructions. The `else` part, which is optional, applies otherwise. The marker lines don't reach the agent. Sections don't nest, and a nested, stray, repeated, or unclosed marker, an opening, `else`, or `end if` marker without its closing ` -->`, a comment line that starts as a marker (`<!-- if`, `<!-- else`, `<!-- end`) but is none of the three forms, an opening marker whose condition is neither `branch POINTER` nor `input NAME`, or one whose `POINTER` doesn't start with `/`, as a branch's `when` must, or whose `NAME` isn't an input name (lowercase ASCII letters, digits, and hyphens, starting with a letter), fails `next` and `run` with an error that names the line, before any reservation. A dispatch program that gave the agent its prompt in a file instead, because it was too long for a command line, may report `"prompt": FILE` on standard output; the attempt's result, checked or interrupted, then names that file as `prompt_file`, cited the same way when it lies under the state directory and as reported otherwise.

### Run to completion

`run` drives the same record without a person between commands. With `--workflow`, it starts a new run from the `start` flags; with only `--state` and `--run`, it resumes an existing run. It takes steps as `next` does. For each work order, it starts `PROGRAM [ARG]...` in `--workdir` with the path of the work order's file as the last argument. The runner names no agent host. `PROGRAM` passes the work order to an agent host and returns its result. The program:

- reads the work order, a JSON file at `runs/RUN/dispatch/STEP/N/order.json`;
- prints `{"started": true}` on a line of standard output before it starts anything that can spend;
- writes the work's result to the order's `output` file;
- may print `{"spent": UNITS}` on a line of standard output; the runner takes the last line that holds `spent`, and without one the whole reservation counts as spent;
- may print `{"spending": UNITS}` on a line of standard output while it works, with what the work has spent so far. When the runner stops the program at the step's `minutes` limit together with every process it started, and the program printed no `spent`, the last `spending` counts as spent in place of the whole reservation, because nothing it started can spend any more. That is what the work had spent when the program last said, which can be less than it spent by the stop: whatever it spent after that last report isn't charged. `{"spending": null}` withdraws the earlier reports, so a stop with no `spending` after it is charged the whole reservation. Otherwise `spending` changes nothing;
- may print `{"started": false, "reason": "..."}` instead when it couldn't start the work at all, for example because the agent host is missing;
- exits with status 0 when the work finished.

A dispatch program's time limit doesn't count the time its work spends waiting its turn for a resource that several runs share, such as a slot on a container engine. The runner names a file beside the work order, `waits.log`, in the environment variable `FACTORY_RUNNER_WAITS`, which the program and every process it starts inherit. When a wait ends, whatever waited appends a line to that file with the wait's length in seconds, such as `1325.4`. The runner reads the file as the program runs and extends the limit by the complete lines it finds, with two caps. Each new report counts for no more than the time the program has run when the runner reads it, so a report of more waiting than there was time for doesn't count in full. The runner caps the sum of the reported waits and does not detect overlapping waits, because a line has no start or end time; waits that overlapped count in full while their sum fits under both caps. The extension totals at most the limit itself, so a step never runs past twice its `minutes`. The runner stops the program once the time it ran, less the waits it counted, reaches the limit. A wait still in progress counts until it ends and is reported, so a program that never gets its turn is still stopped. Any process the program starts, the agent included, can write to the file, which is why the caps hold whatever the file says. The repair task for a program stopped at its limit gives the seconds of waiting the limit didn't count, and, when a cap applied, how much was reported.

The runner keeps the program's standard output and error beside the work order, then checks the output with the step's validation command, as `submit` does. A non-zero exit, a missing output, or a program still running at the step's `minutes` limit is a failed result with a repair task whose `actual` gives the exit status and the end of the error output. At the limit the runner stops the program together with every process it started, so an agent host doesn't keep working or spending: on Linux and macOS the program leads its own process group and the runner stops the group with `kill`, and on Windows the runner stops the process tree with `taskkill /T`. If that fails, the repair task says the started processes may still run, and why. When `taskkill` fails only because some of those processes exited while it walked the tree, the repair task says they had already exited. If the program can't be started, or it exits after reporting `"started": false` with no spending, the runner releases the reservation, counts no attempt, and exits with an error that gives the reason. A program named without a folder is looked up on PATH, and the error for one that isn't found says so. A program that exits without reporting `"started": true` or spending, and without writing the output, failed before it started anything that can spend, such as a wrapper script that can't find the program it calls; the runner treats it the same way, with the end of its error output as the reason. A program that reports spending did start work, so its attempt counts whatever else it reports. Because the runner trusts the report, a dispatch program prints only its own report on standard output, never the agent's.

`run` prints progress on standard error. It exits 0 after printing ``run `RUN` is complete``, and 3 after printing `{"blocked": ...}` when the run stops at a block. Exit status 1 is an error, and 2 a usage error.

`--stop-before STEP` holds the run where `STEP` would begin a new attempt, for example while that step's contract is still being written. The runner reserves and dispatches nothing for the step, prints `{"stopped":{"before":"STEP"}}`, and exits 4. The run stays running with `STEP` current, so the next `runner run` continues from it. A step whose earlier passing result is reused doesn't stop the run, because no attempt begins. `STEP` must be a step of the workflow. When the command also starts the run, a step the workflow doesn't define is refused before the run is created, so the run ID stays free for a corrected command.

To continue after `run` stops for any reason, run `runner run --state STATE --run RUN -- PROGRAM [ARG]...` again. Completed steps are reused without another dispatch or charge. Work that was dispatched when the process stopped counts as interrupted, as for a command step, and its `after_interruption` rule decides what happens next. It is charged what its dispatch program reported in the standard output saved beside the work order. When the program said it never started, the work is released as if the runner had watched it not start: nothing is charged, no attempt is counted, and the same attempt is dispatched again. Without a report, such as when the program was stopped before it reported, its whole reservation counts as spent, because the factory can't tell how much a lost attempt cost. `run` treats any dispatched work it finds as abandoned, so don't resume a run while another `run`, or a manual `next` and `submit`, is still working on it. Stopping `run` doesn't stop a dispatch program it started; stop that program yourself, or it keeps working and its result is ignored. On Linux and macOS, Ctrl+C at the terminal doesn't reach the program either, because it runs in its own process group.

`settle` ends that interrupted work the same way, without dispatching anything, so you can `supply` a changed input before you resume. It prints `{"settled":{"step":"STEP","attempt":N,"spent":UNITS}}` with the charge, and fails when nothing is pending. Like `run`, it treats the pending work as abandoned, so use it only when no process can still submit the work's result.

A run in progress can take newer prompts and checks, but not a newer definition. The record keeps the text of the workflow and of each workflow it calls, so a changed file on disk doesn't change the run's steps, validation commands, limits, or transitions. Each dispatch reads the step's prompt template from `--workdir`, and each check runs the programs its validation command names, from `--workdir` and `PATH`; on Windows a bare name is searched for in the runner's own directory first, then the Windows system directories, then `PATH`, so a stale copy beside `runner.exe` stays in use until it is replaced there and `pin` records the new file. Put the newer templates, the files the checks read, and the check READMEs the templates cite in place, and pin any newer check program, as described in [Upgrade a check program](#upgrade-a-check-program); then continue the run as above. The next attempt of each step that hasn't passed uses them. When a newer template changes instructions that depend on how the step routes, keep the older instructions in a section's `else` part, so a run whose definition routes the older way still gets instructions its own routing and checks accept. A step that already passed is reused without another check; to check it again with the newer programs, use `revalidate`, described next, after `pin`. A change to the steps, their validation commands, limits, or transitions needs a new run. [Checking service behavior](../../docs/factory/README.md#checking-service-behavior) gives the steps for the service-build workflow.

### Check passed steps again

When a check program changes, such as a stricter `prompts`, `revalidate` runs the checks of a run's passed steps again with the pinned programs, without repeating any work. Pin the changed program first, as described in [Upgrade a check program](#upgrade-a-check-program); until then `revalidate` refuses it:

```text
runner revalidate --state STATE --run RUN [--step STEP]
```

For each step, or only for `STEP`, it takes the result that the current walk ran or reused, which the steps after it read, or, when the walk hasn't reached the step, its latest result, and only when that result passed. It takes them in the order the results were recorded. For each, it runs the step's validation command from the run's workflow on the retained output, as `submit` does, with the pinned program file. It reads that file again as it starts the check. When the file changed after `revalidate` read it, for example because an earlier check replaced it, `revalidate` stops without recording anything and names `runner pin`. It stops at the first check that fails.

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
| `1` | An error, and the record is unchanged: `STEP` isn't a step of the workflow or has no passed result, a check program can't be found, differs from its pin, or changes before its check starts, or a dispatched step awaits its result. |
| `2` | A usage error. |

The record keeps the command in `invocations` with `changed.revalidate`. Its `steps` list has one entry for each step checked, with these fields:

| Field | Meaning |
|---|---|
| `step` | The step checked. |
| `attempt` | The attempt whose result was checked. |
| `output` | The retained output that was checked. |
| `check.program` | The program's name in the workflow. |
| `check.path` | The file the runner started for it. |
| `check.sha256` | That file's SHA-256. |
| `passed` | Whether the check passed. |
| `next` | For a failure, where the step's `failure` transition sent the run. |

`reset` lists the steps that went back to pending.

### Upgrade a check program

A run checks its steps only with the check program files it pinned. To check a run with a newer program, put it where the runner finds it, then pin it:

```text
runner pin --state STATE --run RUN
```

`pin` finds each check program again and pins each one whose file now differs from its pin, or that has no pin, to the file found now. A program that can't be found keeps its pin. It lifts a `check-binary-changed` block and prints `{"pin":{"checks":[...]}}`, each entry with the earlier pin as `from` and the new one as `to`, each a `program`, `path`, and `sha256`; an empty list means every pin already matched.

When the block came from finished work, the run keeps that attempt's result and reported spending, and holds its reservation. The next `runner run` or `next` checks the kept result with the newly pinned program, without dispatching the step again. Until then `settle` and `supply` refuse. Steps that passed under the earlier program keep their results; `revalidate` checks them with the new one, and it refuses a program that differs from its pin, so pin first.

### Dispatch agent steps to Copilot

The `copilot-dispatch` executable is a dispatch program that runs each agent step as one call to the [GitHub Copilot command-line program](https://docs.github.com/copilot/how-tos/copilot-cli), with the step's agent loaded from the factory's plugin. Give it after `--`, as in `runner run ... -- copilot-dispatch --model MODEL --allow-all`. [Dispatch agent steps to Copilot](../../docs/factory/copilot-dispatch.md) describes its options, what it gives the agent, how it chooses each agent's model, and what it reports as the step's spending.

### Give a run its own repository

`runner isolate --source REPO --base COMMIT --branch NAME --dir DIR` creates `DIR`, which must not exist, as a new repository that holds `COMMIT` and its history, checked out on the new branch `NAME`, and prints the commit's full ID. Use it to make the `--workdir` of each run.

Worktrees of one repository share its object store and its branches, so an agent in one run's worktree can `git log`, `git show`, or `git cherry-pick` a branch another run parked there and reuse work it was never given. The new repository is filled by a fetch of the base alone, so it holds only the objects the base reaches. Another run's branch isn't in it, and neither is another run's commit by ID, because Git has no copy to find. It has no remote, no alternates, and no recorded path to the source, so an agent cannot find another run's commit through it. This is not a file-system boundary: an agent that knows the source's path on disk can still fetch from it. Object-level isolation is part of the design because a shared store would keep every commit reachable by ID. `isolate` refuses a `--dir` inside a Git repository, and the runner removes `GIT_DIR`, `GIT_COMMON_DIR`, `GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_WORK_TREE`, and `GIT_INDEX_FILE` from every command it launches, so the repository that is checked is the repository the agents use. `start` and `run --workflow` refuse a `--workdir` that is a linked worktree, a repository with alternates, any remote, a ref beyond one local branch, an object in its store that its branch or index does not reach (such as the commit of a deleted branch), a repository whose top-level directory is inside another repository, or a directory Git fails to inspect; Git's message is part of the error. Only `start` checks the directory: a resumed run isn't checked again, because its agents create objects as they work. A run directory under a home directory that is itself a Git repository is refused, so put run directories elsewhere. The run's commits stay on `NAME`, and the operator publishes them with `git fetch DIR NAME:NAME` in the source repository. The command takes no lock: it creates `DIR` itself, so when two invocations name one path exactly one succeeds, and a failed invocation removes only the directory it claimed. Empty parent directories it made may remain, because removing one could fail a sibling invocation that is about to claim its own directory there. The fetch writes no `FETCH_HEAD`, so nothing records the source. `start` and `run --workflow` refuse a `--workdir` that does not exist or that can't be inspected, before they record the run. Runs don't wait for each other.

The error that `runner start` and `runner run --workflow` give for a refused `--workdir` names this command. A directory outside every Git repository, or one that is a repository with no remote and a single local branch whose top-level directory is outside every other repository, such as one this command made, starts the run.

### Show what happened in a pull request

A pull request for a workflow's result shows how the workflow ran: the exact command, the state the run ended in, and each change made after it ended. The record keeps all three.

- Every command that starts, resumes, or changes the run is recorded in `invocations`, in the order the runner received it: `start` and `run`; `next`, which resumes the run one step at a time; and `supply`, `authorize`, `settle`, `submit`, `act`, `revalidate`, and `pin`, which change the run from outside it. Each entry keeps the whole command line, every argument as the runner received it, and `at`, the time in UTC to the second. The first entry of a run this runner started is its `start`, or its `run` that names the workflow; a record from before commands were kept can begin with a resumption, and the summary labels a `run` without a workflow as resumed. A `supply` entry also keeps `changed.input`: the input's `name`, its latest version before the command as `from` (absent when it had none), and after it as `to`; `from` equals `to` when the file matched the latest version. An `authorize` entry keeps `changed.budget`, the authorized total before and after. A `settle` entry keeps `changed.settled`: the `step`, the `attempt` it ended, and what it charged as `spent`. A `submit` entry keeps `changed.submitted`: the `step`, the `attempt` it ended, and the spending it reported as `spent`. An `act` entry keeps `changed.acted.action`, the number of the action it added to `actions`, counting from 1. A `revalidate` entry keeps `changed.revalidate`, described in [Check passed steps again](#check-passed-steps-again). A `pin` entry keeps `changed.pin`, described in [Upgrade a check program](#upgrade-a-check-program). A command the runner rejects isn't recorded, and `status` and `summary`, which only read the run, aren't listed.
- The run's terminal state is `completed`; `failed`, when a step's check failed and its transition is `blocked`, or the step used its attempt limit; `stopped over budget`; `blocked`, for any other cause in the table above; or `interrupted`, when the runner stopped before the run completed or was blocked with work pending; or `not finished`, when the run was started or paused and no work is pending.
- `act` adds an entry to `actions` for something done after the run ended, such as a recovery or a service-specific addition the workflow didn't anticipate: who did it, what they did, why, and the commit it produced in `--workdir`, which must be a Git repository. The runner keeps the commit's full ID and the state the run was in. Entries are only added, never changed.

`summary` prints the three in Markdown for the pull request description. Each command is labeled with what it did: started or resumed the run, supplied or changed an input, raised the spending authorization, settled or submitted an attempt, recorded an action, checked passing steps again, or pinned check programs. Under a `revalidate` command, a line for each step checked gives its attempt, whether its check passed, the check program, the file the runner ran, and that file's SHA-256, and where a failure sent the run; a last line names the steps that went back to pending. Here is the summary of a one-step run that stopped on its budget, got a larger authorization and a changed input, completed, had its check run again, and then got a commit that the workflow didn't make. `host.ps1` is its dispatch program:

````markdown
### Workflow run `notes-1`

Commands, in the order they ran:

1. Started the run at 2026-01-05T09:00:00Z:
   `runner run --state STATE --run notes-1 --workflow notes.yaml --budget 5 --input scope=scope.txt -- pwsh -NoProfile -File <path>`
2. Raised the spending authorization from 5 to 20 units at 2026-01-05T09:20:00Z:
   `runner authorize --state STATE --run notes-1 --amount 15`
3. Changed input `scope` from version 1 to version 2 at 2026-01-05T09:25:00Z:
   `runner supply --state STATE --run notes-1 --input scope=scope.txt`
4. Resumed the run at 2026-01-05T09:30:00Z:
   `runner run --state STATE --run notes-1 -- pwsh -NoProfile -File <path>`
5. Checked 1 passing step again at 2026-01-05T09:45:00Z:
   `runner revalidate --state STATE --run notes-1`
   - `draft`, attempt 1: passed with `git` at `<path>`, SHA-256 `eb67dcd0f977339831558d5cbd0e8896c3b3b78eef50f707df403830e2c6e696`
6. Recorded action 1 at 2026-01-05T10:00:00Z:
   `runner act --state STATE --run notes-1 --by Operator --action "Described the notes in the README" --reason "The workflow has no step for the README" --commit HEAD`

Terminal state: completed.

Actions after the run ended:

1. Operator, after the run completed:
   - Action: Described the notes in the README
   - Why: The workflow has no step for the README
   - Commit: fbadaa0b71bef0ffd57402a89a6a51ada0e8d1d1
````

Each time is the host's clock in UTC. When `FACTORY_RUNNER_CLOCK` holds a time in the same form, such as `2026-01-05T09:00:00Z`, the runner records that time instead, so a test or a sample like this one gets the times it chose. The runner refuses any other value and records nothing for the command. A record written by a runner that kept no times still loads, and the summary lists those commands without one.

A step's time limit counts minutes of 60 seconds. When `FACTORY_RUNNER_MINUTE` holds a whole number of seconds from 1 to 60, a minute of every limit lasts that long instead, so a test of the limit waits seconds. The variable can only shorten a limit. Any other value is an error. Every runner command checks the variable before it reads or changes a run. A command with a value outside the range prints the range and exits with status 1. It creates no run, changes no record, and starts no program. After the value is corrected or unset, the same command works with the same run ID.

The record keeps each command exactly as given. `runner summary` shows the program name without its folder or final extension, using the recorded text rather than the platform that prints it. An ASCII drive letter followed by `:` takes precedence: the summary drops that prefix and treats `/` and `\` as separators, so both `D:\build\tools\runner.exe` and `D:runner.exe` appear as `runner`. With a leading `/`, `./`, or `../`, only `/` separates folders, so `/example/bin/run\jobs.exe` appears as `run\jobs`. Otherwise the summary treats either slash as a separator, even when both occur. For example, `tools\runner.exe` appears as `runner`; a relative Unix filename with a literal backslash needs a prefix such as `./` to keep it.

The summary shows the value of `--state` as `STATE` and of `--workdir` as `WORKDIR`, and any path in those folders starting with `STATE` or `WORKDIR`, such as `--input scope=WORKDIR/scope.txt`. It writes any other absolute path, or a path starting with `~`, as `<path>`. That covers an argument that is a path, the value after `=` in an argument such as `--input scope=/srv/scope.txt`, and the check program file under `revalidate` and `pin`, such as the path of `git` above. It knows the two folders from the record alone, so the summary is the same whoever prints it, from wherever. It tells any other path by its form, so on any platform an argument such as `/c` or `C:\notes` also reads as `<path>`. A path inside a longer argument, such as in an action's text, appears as written, so check the summary before you paste it. A run whose runner is still working also reads as interrupted, so print the summary after the runner exits. The [evidence check](../checks/evidence/README.md) compares a pull request description with the run's record and the pull request's commits.

Run `cargo test --locked -p factory-runner --test run --test dispatch --test copilot` to check the record, the transitions, `run`, `revalidate`, `pin`, the summary, and `copilot-dispatch`. The `dispatch` tests use their own binary as a scripted dispatch program and, for `revalidate` and `pin`, as two versions of a check program on `PATH`; the `copilot` tests use theirs in place of Copilot.
