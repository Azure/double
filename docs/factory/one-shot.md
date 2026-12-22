# Build a missing feature in one run

When Azure Double doesn't do something you need, you can ask a coding agent to have [the factory](README.md) build it from one request. The agent reads the factory's pages, writes the run's five input files, starts the [service build](workflows/service-build.md) without a person answering prompts, and reports what happened. This page shows the request, how to send it, the inputs, and the commands, using the first part of [running Azure Pipelines against Azure Double](https://github.com/Azure/double/issues/394) as the example.

## Write the request

The example's request, tidied from the wording the example run used:

```text
Build the first slice of Azure/double#394 (Azure Pipelines) with the latest factory.

First, read docs/factory/README.md, docs/factory/workflows/service-build.md, the open
issues that report factory defects, and the open pull requests that fix them. Merge those
pull requests onto main locally, and list the known defects that still need a workaround.

Scope: the unmodified self-hosted Azure Pipelines agent registers with Azure Double's
Azure DevOps service and runs one job with a single script step. The AzureCLI task and
YAML compilation come later.

Run the service-build workflow unattended. Don't edit anything by hand during the run,
unless a factory defect makes it unavoidable.

When the run ends:
- File an issue for each factory defect, with evidence from the run.
- Open any usable code as a draft pull request.
- Comment once on #394 with the runner summary and whether the build ran unattended.
```

| Part of the request | Why it's there |
|---|---|
| The issue number | The agent reads the need in the requester's words. |
| "First, read" | Known factory defects get a fix or a workaround before the run spends anything. |
| "Scope", with what comes later | A run builds one bounded slice. Naming later work keeps it out of this run. |
| "Unattended", with no edits by hand | The result shows what the factory builds by itself. |
| "When the run ends" | The agent has permission for those actions and no others. |

## Send the request

Start a coding agent, such as GitHub Copilot CLI or Claude Code, at the root of a checkout of this repository. Paste the request, with your own issue number and scope. The agent does the work that the rest of this page describes: it writes the inputs, runs the factory, and files and posts what the request names. Ask it for the input folder, the state folder, and the run ID, which you need to check its work.

The machine needs these, because the agent uses them:

- [GitHub Copilot CLI](https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-cli), signed in. The factory runs its steps with it, whichever agent you paste the request into.
- [Podman](https://podman.io/docs/installation), running rootless.
- A local toolchain image and a package source for the factory's build image, as [Build image](../../factory/checks/acceptance/README.md#build-image) describes.
- The Rust toolchain that the repository pins.
- [GitHub CLI](https://cli.github.com), signed in to an account that can file issues and open pull requests.

Keep the machine awake until the agent reports the result, because a build can run for hours.

## Check the inputs

A service build reads five files. The agent writes them from the request and its research. They decide what gets built, so read them when the result differs from what you asked for.

| Input | What it holds | In the example |
|---|---|---|
| `service` | The service's name | `Azure DevOps` |
| `use-case` | What must work, as Markdown | The file below |
| `versions` | The released clients and their versions | The file below |
| `references` | Which runs against real Azure you authorize | The file below |
| `target-base` | The commit the change builds on | A full commit ID |

The use case decides what gets built. The [select-scope step](../../factory/prompts/service-build/select-scope.md) turns each paragraph, list item, table row, and code block into a requirement, or sets it aside with a reason, and each requirement needs a scenario or a sourced reason for having none. Write one item for each behavior you want tested, include a failure case, and say what belongs to later work.

```markdown
# Run one Azure Pipelines job on a self-hosted agent against Azure Double

This is the first unit of https://github.com/Azure/double/issues/394. It extends the Azure DevOps service that Azure Double already has.

## Required

- Configure the unmodified Azure Pipelines agent 5.282.0 as a self-hosted agent with its released `config.sh --unattended` command, against a local Azure Double organization URL, with personal access token authentication and fictional credentials, so that it registers in an agent pool.
- Read the registered agent back from the organization's agent pool, with its name, version, and online status once it listens.
- Run the configured agent with its released `run.sh --once` command, so that it takes one queued job from Azure Double and exits when the job completes.
- The job has a single script step, the `CmdLine@2` task that a `script:` step stands for. The agent gets the task from Azure Double, runs the script on the machine that hosts the agent, and reports the result to Azure Double.
- After the job completes, read its result as `succeeded`, its timeline records, and the script's log output from Azure Double.
- A script that exits with a nonzero code makes the step and the job report `failed`.
- Queue the job through a documented Azure Double request that takes the script text, because no pipeline YAML is compiled yet.

## Where it runs

The agent and Azure Double run on the same machine, offline, with network egress denied. No Azure DevOps organization or Azure subscription is used.

## Later units

The `AzureCLI` task against Azure Double's Resource Manager, pipeline YAML compilation with templates, expressions, conditions, and matrices, and Portal pages for tasks and runs are later work and are not part of this build.
```

The `versions` file pins each client to one release:

```text
Azure Pipelines agent 5.282.0, the released package from https://github.com/microsoft/azure-pipelines-agent/releases/tag/v5.282.0, unmodified.
The CmdLine@2 task from https://github.com/microsoft/azure-pipelines-tasks, at the latest released 2.x version.
```

The `references` file says that no run against Azure DevOps is authorized, so the scenarios come from documentation and the released client, and their validation against Azure DevOps stays open:

```json
{
  "decision": "The maintainer has authorized no reference run against Azure DevOps for this build. Scenarios lock from public documentation, the agent's public source, and released-client analysis, and Azure DevOps validation is reported as open.",
  "authorizations": []
}
```

## Run the factory yourself

The agent runs these commands for you. Run them yourself only when you want to drive the factory without an agent.

1. Build the factory's four programs and copy them to a folder outside the checkout, so a later build doesn't replace a check the run has pinned. Then put that folder on `PATH`.

   ```shell
   cargo build --locked -p factory-runner -p factory-prompts-check -p factory-acceptance-check
   mkdir ../factory-bin
   cp target/debug/runner target/debug/prompts target/debug/acceptance target/debug/copilot-dispatch ../factory-bin/
   export PATH="$(cd ../factory-bin && pwd):$PATH"
   ```

2. Create a folder for the inputs beside the checkout, and save the files from [Check the inputs](#check-the-inputs) there as `service.txt`, `use-case.md`, `versions.txt`, and `references.json`.

   ```shell
   mkdir ../inputs
   ```

3. Create the run's working directory, a separate repository that holds the base commit, and write that commit's full ID to `target-base.txt`.

   ```shell
   runner isolate --source . --base "$(git rev-parse HEAD)" --branch factory/my-feature --dir ../factory-work
   git -C ../factory-work rev-parse HEAD > ../inputs/target-base.txt
   ```

4. From the working directory, start the run. Replace `MODEL` with a Copilot model name, which [`copilot-dispatch`](copilot-dispatch.md#run-it) passes to Copilot. `--allow-all` lets Copilot work without asking for permission, so use it only where you accept that.

   ```shell
   cd ../factory-work
   runner run --state ../factory-state --run my-feature-1 --workflow factory/workflows/service-build.yaml --budget 1000 --workdir "$PWD" --input service=../inputs/service.txt --input use-case=../inputs/use-case.md --input target-base=../inputs/target-base.txt --input versions=../inputs/versions.txt --input references=../inputs/references.json -- copilot-dispatch --model MODEL --allow-all
   ```

`--budget` caps the run's spending in units. The example allows 1000, more than the workflow's default, for the reason [the service build's budget](copilot-dispatch.md#the-service-builds-budget) gives.

The run stops when it completes, blocks, or fails. `runner status --state ../factory-state --run my-feature-1` shows where it is, and [blocked runs and the run record](../../factory/runner/README.md#blocked-runs-and-the-run-record) says what each block needs. A run you changed by hand is no longer unattended. Say so in the pull request description, and record each commit you made with `runner act --state ../factory-state --run my-feature-1 --by WHO --action WHAT --reason WHY --commit COMMIT`.

## Read the result

`runner summary --state ../factory-state --run my-feature-1` prints the commands, how the run ended, and the actions recorded afterwards. It replaces most host paths with placeholders, so check it for other paths before you paste it. A completed run leaves its commits on the working directory's branch. Fetch them into your checkout with `git fetch ../factory-work factory/my-feature:factory/my-feature`, review them, and open a draft pull request. The [pull request instructions](../../.github/instructions/pull-requests.instructions.md) say what a factory-built change needs in its description.

## The example run

The example run failed at `build-the-fake` after the step used its attempt limit, so it didn't build the change unattended. It ran on `main` with a local merge of [#544](https://github.com/Azure/double/pull/544), [#549](https://github.com/Azure/double/pull/549), [#546](https://github.com/Azure/double/pull/546), and [#526](https://github.com/Azure/double/pull/526), and spent 204 units.

The code it built registers the released agent and runs the script step, and is in [draft pull request #568](https://github.com/Azure/double/pull/568). Its five released-agent tests pass on one arm64 Mac with the commits replayed onto `main`. CI skips them, and the factory's acceptance step never ran. The step failed because the service's registered paths had no acceptance folder ([#565](https://github.com/Azure/double/issues/565)). The run also found two other factory defects: a check that matches a generated value inside unrelated text ([#566](https://github.com/Azure/double/issues/566)), and failures on an arm64 Mac ([#567](https://github.com/Azure/double/issues/567)).

`runner summary` for the run, with the actions taken after it ended:

```markdown
### Workflow run `azure-devops-agent-1`

Commands, in the order they ran:

1. Started the run at 2026-12-22T00:59:18Z:
   `runner run --state STATE --run azure-devops-agent-1 --workflow factory/workflows/service-build.yaml --budget 1000 --workdir WORKDIR --input service=<path> --input use-case=<path> --input target-base=<path> --input versions=<path> --input references=<path> -- copilot-dispatch (3 arguments not shown)`
2. Recorded action 1 at 2026-12-22T02:30:07Z:
   `runner act --state STATE --run azure-devops-agent-1 --by Claude --action "Replayed a run commit onto main" --reason "The run's base held local merges of unmerged factory fixes" --commit 4708238455e33c530ffbe42677b74af9e8c6755f`
3. Recorded action 2 at 2026-12-22T02:30:07Z:
   `runner act --state STATE --run azure-devops-agent-1 --by Claude --action "Replayed a run commit onto main" --reason "The run's base held local merges of unmerged factory fixes" --commit ca4fa7fd308998932f2ec3b196558e5fd17376b0`
4. Recorded action 3 at 2026-12-22T02:30:07Z:
   `runner act --state STATE --run azure-devops-agent-1 --by Claude --action "Replayed a run commit onto main" --reason "The run's base held local merges of unmerged factory fixes" --commit 5b1b385f20e5c9c29723c2b7415bf8bf78c1201e`

Terminal state: failed at step `build-the-fake` (`attempts`). The run continues after a corrected input after diagnosis.

Actions after the run ended:

1. Claude, after the run failed:
   - Action: Replayed a run commit onto main
   - Why: The run's base held local merges of unmerged factory fixes
   - Commit: 4708238455e33c530ffbe42677b74af9e8c6755f
2. Claude, after the run failed:
   - Action: Replayed a run commit onto main
   - Why: The run's base held local merges of unmerged factory fixes
   - Commit: ca4fa7fd308998932f2ec3b196558e5fd17376b0
3. Claude, after the run failed:
   - Action: Replayed a run commit onto main
   - Why: The run's base held local merges of unmerged factory fixes
   - Commit: 5b1b385f20e5c9c29723c2b7415bf8bf78c1201e
```
