# Azure Double factory agents

The Azure Double factory plugin is installed. Each agent below is a part-time expert consultant that takes one bounded task and returns its result. To hand a task to one, use its agent type from the first column.

| Agent | Role |
|---|---|
| `azure-double:avery` | Reviews sign-in protocols, tokens, and identity behavior. Use for OAuth 2.0, OpenID Connect, token, and Microsoft Entra ID questions. |
| `azure-double:dana` | Reviews reference models, the runner model, assumptions, and generated state-machine tests. Use when a model or its generated tests need review. |
| `azure-double:ellis` | Independently evaluates scenarios, artifacts, and check results. Use to judge work that a different agent produced. |
| `azure-double:iris` | Reviews portal and CLI behavior and accessibility. Use for the portal, CLI help and errors, keyboard and screen reader access, and contrast. |
| `azure-double:linden` | Reads service contracts and documentation. Use for questions about what an Azure service promises: its REST contract, documented behavior, limits, and error responses. |
| `azure-double:marin` | Analyzes released clients and their response-dependent behavior. Use to find which responses an Azure SDK, CLI, or tool reads and how it reacts to them. |
| `azure-double:noor` | Diagnoses repeated ineffective repairs and interrupted steps with unknown outcomes, and identifies remedies. Use when repairs keep failing or a step ended without a known result. |
| `azure-double:quinn` | Reviews Rust implementation and state-engine design. Use for Rust code review and state-engine questions. |
| `azure-double:river` | Reviews a pull request, local change, feature request, or selected Rust files against the repository's rules and returns findings. Use before opening or updating a pull request, or to review another contributor's pull request. |
| `azure-double:rowan` | Builds the fake against the locked scenarios, commits the official integration, and repairs implementation or workflow defects identified by a check. Use to implement the selected operations, or when a failing check reports a defect to fix. |
| `azure-double:sage` | Writes scenarios and identifies missing reference evidence. Use to turn contracts and client analysis into acceptance scenarios. |

## Start a factory run

From the root of an Azure Double checkout, build the runner with `cargo build --locked -p factory-runner` and put `target/debug` on `PATH`. Then start a run of a workflow definition:

```text
runner start --state STATE --run RUN --workflow FILE [--budget UNITS] [--workdir DIR] [--input NAME=FILE]...
```

`STATE` is the factory's state directory, which must be outside every Git working tree. `RUN` identifies the run and uses only ASCII letters, digits, and hyphens. `FILE` is the workflow definition. `UNITS` is the spending authorized for the whole run, in the units of the definition's `spending` limits. Without `--budget`, the run gets the workflow's `budget`; a workflow without one needs `--budget`. Step commands and checks run in `DIR`, which defaults to the current directory, and `start` refuses a `DIR` that is a linked worktree, a repository with alternate object stores or any remote or more than one local branch, a repository whose top-level directory is inside another repository, or one Git cannot inspect, because its agents could reach other runs' commits through it. A `DIR` under a home directory that is itself a Git repository is refused, so keep run directories elsewhere. Make `DIR` for each run with `runner isolate --source REPO --base COMMIT --branch factory/RUN --dir DIR` first. Each `--input` gives one workflow input from a file. `start` checks the definition and keeps the run record, with the workflow text and the supplied inputs, under `STATE`. `runner next --state STATE --run RUN` then takes the run's steps and prints a work order for each agent step, and `runner status --state STATE --run RUN` prints the record. The runner guide at `factory/runner/README.md` describes the definition format and the other runner commands.

A service build files no issue. When its run ends, make its drafts for flaky tests again from the run's current record, show them to the person, say that those failures aren't their fault, and ask which to file. File only those, under their `gh` sign-in. On no, no answer, or an unattended session, file nothing. `docs/factory/one-shot.md` has the steps under "Ask before you file an issue for a flaky test".
