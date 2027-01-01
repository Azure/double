# Runner report

`runner report` shows every run in a state directory on one screen. [`runner status`](../../factory/runner/README.md) and `runner summary` describe one run in detail; the report answers the questions that come before them: which runs exist, how far each has come, what each has cost, and roughly what is left.

![The first columns of the report on a state directory with 31 runs: service, run, status, a progress bar, the current step, AI credits, and attempts.](../images/runner-report-progress.png)

![The last columns: start time, the estimate of what is left, and notes, then the footer that says how the estimate is computed.](../images/runner-report-estimate.png)

The screenshots are the command run on a copy of a real state directory, from a folder outside it, with a relative `--state`. The command prints one table; the columns are split across two images so the text is readable. No run's row shows a path or an agent name.

## Usage

```text
runner report --state STATE [--json]
```

The command reads `STATE/runs` and never writes to it. It prints a Markdown table, or with `--json` one JSON document with the same values. It exits 0 when it can read the `runs` folder, even if a run in it is unreadable.

## What a row shows

| Column | Meaning |
|---|---|
| Service | The run's name without its trailing number and without a `-docs` suffix, such as `key-vault-keys` for `key-vault-keys-1`. |
| Run | The run's ID, which is its folder name. |
| Status | `running`, `blocked`, `complete`, `abandoned`, or `unreadable`. |
| Progress | A bar with one mark for each step the run takes. `#` is a passed step, `>` is the step the run is at, and `.` is a step still to come. The numbers are passed steps of total steps. A step on a branch the run does not take is not counted. The run's steps are those reached from the workflow's start, following each step's recorded next step where it has a passing result and its success transition otherwise, plus the step the run is at, any pending step, every step that has a result, and every step the current walk's transitions went to. A branch that has just been taken counts at once, before its target has a result. After `supply` restarts the run from its start step, only the current walk counts: a step that has run or been reused since the restart follows the route it took, and a step that has not run again follows its success transition, so a target that only an earlier walk chose, and that never ran, is not counted. A complete run counts every one of its steps as passed. A call step counts as one step, and the steps of the workflow it calls are not counted. |
| Step | The step the run is at. Inside a called workflow it is `CALL/STEP`: the call step, then the step of the workflow it calls, with one more part for each further call. It is `-` for a complete or abandoned run, and when the record names a step that the run's workflows do not declare at that path or an id that is not a valid identifier. |
| AI credits | The sum of `totalNanoAiu / 1e9` over each dispatch's `usage.json`. A dispatch without one counts as 0. |
| Attempts | The number of dispatches, which is the number of attempt folders. |
| Started (UTC) | The earliest of the `at` entries in the run's `guard-ledger.jsonl`, each recorded command's time, and each dispatch's session start time. A ledger that begins after the run did does not move the start. `-` when the run has none. |
| Estimate left | See [the estimate](#the-estimate). |
| Note | Anything the report could not summarize, in words that never repeat a path. |

A step has passed when its latest result passed and a later `revalidate` has not turned it into a failure. An attempt that a stopped process interrupted, or that was asked again for a missing list, says nothing about its step and is ignored.

## The estimate

The estimate is a rough projection, not a promise. For a run with `P` passed steps out of the `N` steps it takes:

- remaining steps = `N - P`;
- credits per passed step = all AI credits spent so far ÷ `P`;
- time per passed step = the time from the run's start to its last recorded activity ÷ `P`;
- the estimate is the remaining steps times each of those two means.

The means include retries, repair loops, the step in progress, and any time the run sat idle, so a run that has been stuck for a day projects a long time. A run with no passed step, or with no known start, has no estimate (`-`). A complete or abandoned run shows `none left`. The last recorded activity is the latest of the ledger entries, dispatch session start times, and recorded command times.

## Which folders count

Only the real dispatch tree counts: `runs/RUN/dispatch/STEP/ATTEMPT`, where `ATTEMPT` is a number. A step of a called workflow is at `dispatch/CALL/STEP/ATTEMPT`, with one more folder for each further call, and its attempts count toward the run's row. `STEP` and `CALL` are step IDs: lowercase ASCII letters, digits, and hyphens, starting with a letter. A folder directly under `dispatch` that is not a step ID is skipped, as is a folder under a step's folder that is neither a number nor a step ID, and nothing inside an attempt folder is counted as another attempt. Nothing else in a run's folder is read for credits or attempts. A copy of the run made before a restore, such as `state-before-restore-*`, a rehearsal, or operator evidence has its own `dispatch` folders deeper in the run folder, and those never count. Symbolic links in `runs` are not followed. A linked `dispatch`, `CALL`, `STEP`, or `ATTEMPT` folder counts no attempts, credits, or start times. A linked `usage.json` counts no credits or start time, and a linked `guard-ledger.jsonl` counts no times. A linked run folder is not listed or counted in the footer.

A folder under `runs` is a run when its name is a valid run ID and it has a `record` folder. Other folders, such as one that holds only notes, are not listed; the footer counts them.

## Records the report does not summarize

The report reads every run, including runs whose records come from other tools. A `restore` change, which another tool can write into a record, is understood, and `status`, `summary`, and `report` all read it. The runner has no command that writes one.

A change of a kind this version of the runner does not know is read and skipped. The row's note says `skipped record kinds:` and names them, and the rest of the row is unaffected. The commands that change a run, such as `next`, `submit`, `supply`, `authorize`, `settle`, `revalidate`, `pin`, `act`, and `run`, refuse a record that holds such a change, and write nothing. A known kind that is malformed is rejected everywhere. A run that was abandoned is read the same way: `status`, `summary`, and `report` show it, and every command that changes a run refuses it. A workflow or record that cannot be read at all shows the run as `unreadable` with one of three fixed notes: `the record is not valid`, `the workflow is not valid`, or `the record cannot be read`. The note never quotes the record or the workflow, so it cannot carry a path or a user name. The run's credits and attempts still count.

## Paths

The report prints no absolute path. Every identifier it prints is checked: a step is shown only when the run's workflow, or the workflow a call step names, declares it and each id in its path is a valid identifier (lowercase letters, digits and hyphens, starting with a letter), and the workflow name in the JSON is shown only when it is a valid workflow name of the same form. Otherwise the step shows as `-`, the workflow is `null`, and the row's note says `the step the record names is not in the workflow` or `the workflow name is not valid`. The notes hold no value from the record. The run's working directory, validation commands, inputs, and outputs stay in the record. The report does not read free text such as a restore's reason.

## JSON

`--json` prints:

```json
{
  "runs": [
    {
      "service": "key-vault-keys",
      "run": "key-vault-keys-1",
      "status": "running",
      "workflow": "service-build",
      "steps_total": 10,
      "steps_passed": 1,
      "current_step": "discover-behavior",
      "credits": 70.153368,
      "attempts": 18,
      "started": "2026-12-13T17:54:03Z",
      "elapsed_seconds": 11929,
      "estimate": { "credits": 631.380312, "seconds": 107361 },
      "notes": []
    }
  ],
  "folders_without_a_record": 3,
  "estimate_rule": "Estimate: the steps that have not passed, times ..."
}
```

The values are the ones the table shows. Credits are unrounded numbers in the JSON and two decimals in the table.

## Where it lives

The command is in [`factory/runner/src/runs_report.rs`](../../factory/runner/src/runs_report.rs). The tests run the `runner` program on state folders they build, in [`factory/runner/tests/report.rs`](../../factory/runner/tests/report.rs).
