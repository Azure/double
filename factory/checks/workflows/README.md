# Check workflow behavior

The workflows check runs fixture cases against the factory runner. Each case starts a run, takes a series of actions, and states what the runner must do at each one. The check fails when the runner does anything else, so use it after changing the runner or a workflow's recovery rules.

## Run the check

You need Git on your `PATH`. From the workspace root, build the runner and the check, then run the check on the delivery fixtures:

```powershell
cargo build --locked -p factory-runner -p factory-workflows-check --bin runner --bin workflows
target/debug/workflows --workflow factory/fixtures/workflows/delivery.yaml --fixtures factory/fixtures/workflows/delivery
```

By default the check uses the `runner` executable in its own directory. To test a different build, pass `--runner <file>`.

The check prints a JSON report on standard output. For each case, the report lists the transitions the run recorded, in the form `plan -> write`. A transition is marked `(failed)` when the step's check failed and `(reused)` when the runner reused an earlier passing result instead of running the step again. Each reused result is also listed with its attempt number and the spending it cost. Each failed case adds one line to standard error that names the case and the first action that went wrong. For a `next` action, the line shows what the runner printed and what the case expected, in the case file's notation.

The check exits with 0 when every case passes. It exits with 1 when a case fails or the fixtures directory has no case files, and with 2 when the arguments are wrong.

`cargo test --locked -p factory-workflows-check` builds the workspace runner and runs the check twice. The first run plays the delivery fixtures, and every case must pass. The second run plays the `success` case beside two copies of it whose expectations the runner doesn't meet: one expects the run to start at `write`, and one expects transitions that skip `write`. The check must exit with 1, pass `success`, and name each of the other two cases with the action or transition that differed.

## Write a case

A fixtures directory holds one JSON file per case, and the file name is the case name. Paths inside a case are relative to the fixtures directory. Before each case starts, the check copies the directory's `workdir` folder into a new working directory for the run. Each case runs in its own directory under the system temporary directory, outside every Git working tree, and the check deletes that directory afterward. A case file has these fields:

| Field | Meaning |
|---|---|
| `description` | What the case shows. The report repeats it. |
| `budget` | The spending the run starts with. |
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
| `{"submit": {"step": "plan", "output": "file", "spent": 2, "passed": true}}` | Submits an agent step's output. The runner's check must pass or fail as `passed` says. |
| `{"supply": {"input": "style", "file": "file", "changed": true}}` | Supplies an input. The runner must report whether the input changed. |
| `{"authorize": 4}` | Adds spending authorization. |
| `{"budget": {"authorized": 8, "spent": 6, "reserved": 0}}` | Compares the run's budget with each amount given. |
| `{"interrupt": "publish"}` | Stops the runner while it runs a command step, after the command takes effect. |

The `interrupt` action works only when the run is about to start the named command step. The step must have no kept output yet. The check creates a file where the runner keeps the step's outputs, `runs/<run>/steps/<step>` under the state directory. The command runs, but the runner can't save its output and exits with an error, which leaves the attempt pending as a crash would. The check then removes the file, so the next `next` recovers the step by following its `after_interruption` rule.

After every runner command, the check also reads the run record. It fails the case if a retained output changed after the runner recorded it, or if the runner reused a step without a passing result for the step's current inputs.
