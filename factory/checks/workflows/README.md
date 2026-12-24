# Check workflow behavior

The workflows check runs fixture cases against the factory runner. Each case starts a run, takes a series of actions, and states what the runner must do at each one. The check fails when the runner does anything else, so use it after changing the runner or a workflow's recovery rules.

## Run the check

You need Git on your `PATH`. From the workspace root, build the runner and the check, then run the check on the delivery fixtures:

```powershell
cargo build --locked -p factory-runner -p factory-workflows-check --bin runner --bin workflows
target/debug/workflows --workflow factory/fixtures/workflows/delivery.yaml --fixtures factory/fixtures/workflows/delivery
```

By default the check uses the `runner` executable in its own directory. To test a different build, pass `--runner <file>`.

A workflow whose steps run other programs, such as the `prompts` check, needs files from the repository in each case's working directory. Each `--with <path>` copies a file or directory, given relative to the current directory, to the same place in the working directory. The path must stay below the current directory: an empty or absolute path, or one with a `.` or `..` part anywhere, such as `factory/./checks` or `factory/.`, is a usage error, and the check names the path and says to write it below the current directory without those parts. The copy stays below it too. The check copies what each file and directory resolves to, and refuses the path, or any file or directory inside it, that resolves outside the current directory, such as through a symbolic link, without reading it; a symbolic link that resolves below the current directory is copied as the file or directory it points to. A `--with` path that doesn't exist or is refused fails each case before it starts, with `cannot copy`, the path, and the reason. To play the official integration cases, also build the `prompts` check and this crate's `acceptance` example, put their directories on `PATH`, and copy the workflow, its schemas, and its prompts. The example stands in for the acceptance check, so the `run-client-tests` step runs without a container engine: it answers each suite from the `<suite>.stand-in.json` file in the cases' `workdir`, writes that report with the image it was given, exits with the file's code, and exits 2 for a suite with no such file, as the acceptance check does when it can't run the clients. The `workdir` also holds each suite file and the specification pack the suites cite, because the expose-controls check reads them before the step passes. The examples directory comes first on `PATH`, so `acceptance` names the example rather than the acceptance check:

```powershell
cargo build --locked -p factory-prompts-check --bin prompts
cargo build --locked -p factory-workflows-check --example acceptance
$sep = [IO.Path]::PathSeparator
$env:PATH = "$PWD/target/debug/examples$sep$PWD/target/debug$sep$env:PATH"
target/debug/workflows --workflow factory/workflows/official-integration.yaml --fixtures factory/fixtures/workflows/official-integration --with factory/workflows/official-integration.yaml --with factory/workflows/schemas --with factory/schemas/matrix.schema.json --with factory/schemas/pack.schema.json --with factory/prompts/official-integration
```

The check prints a JSON report on standard output. For each case, the report lists the transitions the run recorded, in the form `plan -> write`. A transition is marked `(failed)` when the step's check failed and `(reused)` when the runner reused an earlier passing result instead of running the step again. Each reused result is also listed with its attempt number and the spending it cost. Each failed case adds one line to standard error that names the case and the first action that went wrong. For a `next` action, the line shows what the runner printed and what the case expected, in the case file's notation.

The check exits with 0 when every case passes. It exits with 1 when a case fails or the fixtures directory has no case files, and with 2 when the arguments are wrong.

`cargo test --locked -p factory-workflows-check` builds the workspace runner and the `prompts` check. The first run plays the delivery fixtures, and every case must pass. The second run plays the `success` case beside two copies of it whose expectations the runner doesn't meet: one expects the run to start at `write`, and one expects transitions that skip `write`. The check must exit with 1, pass `success`, and name each of the other two cases with the action or transition that differed. Four more runs play two copies of the `success` case from a fixtures directory without `workdir`, with a workflow whose plan step reads `plan.json` and whose write step reads `change.json`: both cases fail with neither file, with only `--with plan.json`, and with only `--with change.json`, and both pass with both. Two runs play the `success` case with a workflow whose plan step reads `plans/plan.json`: the case passes only with `--with plans`, which copies the directory whole. A run with a `--with` path that doesn't exist fails the case with `cannot copy`. A `--with` path that is a symbolic link to a file outside the current directory fails the case with `cannot copy` and names the link, and so does a copied directory that holds one; the same directory passes while its only link resolves inside. Each empty or absolute path, and each path with a `.` or `..` part, including `factory/./checks` and `factory/.`, makes the check exit with 2 and name the path. Another run plays the [official integration cases](../../fixtures/workflows/official-integration/) with the `prompts` check and the `acceptance` example on `PATH`, and every case must pass, including the one whose client tests can't run and return the run to `expose-controls`. When a case resumes after a decision, the runner can reuse a passing result whose inputs are unchanged, and the test checks which results each case reuses.

## Write a case

A fixtures directory holds one JSON file per case, and the file name is the case name. Paths inside a case are relative to the fixtures directory. Before each case starts, the check copies the directory's `workdir` folder and each `--with` path into a new working directory for the run. Each case runs in its own directory under the system temporary directory, outside every Git working tree, and the check deletes that directory afterward. A case file has these fields:

| Field | Meaning |
|---|---|
| `description` | What the case shows. The report repeats it. |
| `budget` | The spending the run starts with. |
| `run` | Optional. The run ID, `fixture` when the case names none. A step's output cites files under the run's folder, `runs/<run>/`, so the ID decides where cited files must be. |
| `inputs` | The workflow inputs the run starts with, as `{"name": "file"}`. |
| `actions` | The actions to take, in order. The case stops at the first action that does not behave as expected. |
| `transitions` | Every transition the run must record, in order, in the report's form. |
| `repairs` | Optional. Every repair task the run must record, as `step#attempt -> role`. |

Each action is a JSON object with one key, the action's name.

| Action | What the check does |
|---|---|
| `{"run": {"argv": [...], "stdout": "1", "exit": 0}}` | Runs a program in the working directory. The exit status must match `exit`, which defaults to 0. When `stdout` is given, the trimmed output must match it. |
| `{"next": {"dispatch": {"step": "plan", "attempt": 1, "reserved": 2}}}` | Asks the runner for the next step. The runner must return a work order for the step; `attempt` and `reserved` are compared when given. |
| `{"next": {"blocked": {"cause": "attempts", "step": "plan", "role": "Noor"}}}` | Asks for the next step. The run must be blocked for `cause`; `step` and `role` are compared when given. |
| `{"next": "complete"}` | Asks for the next step. The run must be complete. |
| `{"submit": {"step": "plan", "output": "file", "spent": 2, "passed": true}}` | Submits an agent step's output. The runner's check must pass or fail as `passed` says. An optional `writes` list names files relative to the run's folder, such as `"writes": ["client-view/list.json"]`. The check writes each one empty just before it submits, as an agent writes the files its output cites during its attempt. Each name is `/`-separated parts. An absolute name, one with an empty, `.`, or `..` part, or one with a backslash, such as `client-view//list.json`, `client-view/./list.json`, or `client-view\list.json`, fails the action. |
| `{"supply": {"input": "style", "file": "file", "changed": true}}` | Supplies an input. The runner must report whether the input changed. |
| `{"authorize": 4}` | Adds spending authorization. |
| `{"budget": {"authorized": 8, "spent": 6, "reserved": 0}}` | Compares the run's budget with each amount given. |
| `{"interrupt": "publish"}` | Stops the runner while it runs a command step, after the command takes effect. |

The `interrupt` action works only when the run is about to start the named command step. The step must have no kept output. The check creates a file where the runner keeps the step's outputs, `runs/<run>/steps/<step>` under the state directory. The command runs, but the runner can't save its output and exits with an error, which leaves the attempt pending as a crash would. The check then removes the file, so the next `next` recovers the step by following its `after_interruption` rule.

After every runner command, the check also reads the run record. It fails the case if a retained output changed after the runner recorded it, or if the runner reused a step without a passing result for the step's current inputs.
