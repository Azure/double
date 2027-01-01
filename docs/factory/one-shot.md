# Build a missing feature in one run

When Azure Double doesn't do something you need, you can ask a coding agent to have [the factory](README.md) build it from one request. The agent reads the factory's pages, writes the run's input files, starts the [service build](workflows/service-build.md) without a person answering prompts, and reports what happened. This page shows the request, how to send it, the inputs, and the commands, using the first part of [running Azure Pipelines against Azure Double](https://github.com/Azure/double/issues/394) as the example.

## Write the request

The example's request, tidied from the wording the example run used. The lines about fix pull requests for factory defects, flaky tests, publishing a stack, and fixing findings by hand were added after that run:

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
- For each factory defect that stopped or failed the run, first open a pull request that fixes it,
  with evidence from the run. An issue for it is optional.
- File an issue for each other factory defect, with evidence from the run.
- Show me the drafts of issues for flaky tests and ask which to file, following "Ask before you
  file an issue for a flaky test" in docs/factory/one-shot.md. File only those.
- Publish any usable code as a stack of pull requests, following "Publish the result as a stack" in
  docs/factory/one-shot.md. You may fix review findings by hand for this.
- Comment once on #394 with the runner summary, whether the build ran unattended, and links to the stack.
```

| Part of the request | Why it's there |
|---|---|
| The issue number | The agent reads the need in the requester's words. |
| "First, read" | Known factory defects get a fix or a workaround before the run spends anything. |
| "Scope", with what comes later | A run builds one bounded slice. Naming later work keeps it out of this run. |
| "Unattended", with no edits by hand | The result shows what the factory builds by itself. |
| "When the run ends" | The agent has permission for those actions and no others. |

## Send the request

Start a coding agent, such as GitHub Copilot CLI or Claude Code, at the root of a checkout of this repository. Paste the request, with your own issue number and scope. The factory runs its steps with GitHub Copilot CLI unless the request names Claude Code, so add a line such as "Run the factory's steps with Claude Code." to use it. The agent does the work that the rest of this page describes: it writes the inputs, runs the factory, and files and posts what the request names. Ask it for the input folder, the state folder, and the run ID, which you need to check its work.

The machine needs these, because the agent uses them:

- The agent program that the factory runs its steps with, signed in: [GitHub Copilot CLI](https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-cli) or [Claude Code](https://code.claude.com/docs/en/overview). The factory needs only the one it runs, whichever agent you paste the request into.
- [Podman](https://podman.io/docs/installation), running rootless.
- A local toolchain image and a package source for the factory's build image, as [Build image](../../factory/checks/acceptance/README.md#build-image) describes.
- The Rust toolchain that the repository pins.
- [GitHub CLI](https://cli.github.com), signed in to an account that can file issues and open pull requests, with the [gh-stack extension](https://github.com/github/gh-stack). Opening the pull requests as a stack needs push access to this repository. From a fork, open them against `main`, as the [contribution guide](../../CONTRIBUTING.md#submitting-a-pull-request) says.

Keep the machine awake until the agent reports the result, because a build can run for hours.

## Check the inputs

A service build reads five files. A run that integrates an official implementation, under the `official` or `both` outcome or for a local runtime, reads two more. The agent writes them from the request and its research. They decide what gets built, so read them when the result differs from what you asked for.

| Input | What it holds | In the example |
|---|---|---|
| `service` | The service's plain name, without a namespace or an abbreviation in parentheses. For a service with an official emulator, also an `Outcome:` line of its own, such as `Outcome: both`, that names the outcome the [service build](workflows/service-build.md) takes: `official`, `double`, or `both`. Without one, the run holds at `select-scope`. | `Azure DevOps` |
| `use-case` | What must work, as Markdown | The file below |
| `versions` | The released clients and their versions | The file below |
| `references` | Which runs against real Azure you authorize | The file below |
| `target-base` | The commit the change builds on | A full commit ID |
| `package-decisions` and `test-decisions` | For a run that integrates an official implementation, the decisions that [official integration](workflows/official-integration.md#inputs-and-decisions) reads, each `{"decisions": []}` when the run starts. Without them, the run holds at the first step that reads one. | Not used |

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
   cp target/debug/runner target/debug/prompts target/debug/acceptance target/debug/agent-dispatch ../factory-bin/
   export PATH="$(cd ../factory-bin && pwd):$PATH"
   ```

2. Create a folder for the inputs beside the checkout, and save the files from [Check the inputs](#check-the-inputs) there as `service.txt`, `use-case.md`, `versions.txt`, and `references.json`. For a run that integrates an official implementation, also save `{"decisions": []}` as `package-decisions.json` and as `test-decisions.json`.

   ```shell
   mkdir ../inputs
   ```

3. Create the run's working directory, a separate repository that holds the base commit, and write that commit's full ID to `target-base.txt`.

   ```shell
   runner isolate --source . --base "$(git rev-parse HEAD)" --branch factory/my-feature --dir ../factory-work
   git -C ../factory-work rev-parse HEAD > ../inputs/target-base.txt
   ```

4. From the working directory, start the run. What follows `--` names the agent program that carries out the steps. The example uses Copilot: replace `MODEL` with a Copilot model name, which [`agent-dispatch copilot`](agent-dispatch/copilot.md#run-it) passes to Copilot. `--allow-all` approves tools, paths, and URLs broadly, so use it only where you accept that.

   ```shell
   cd ../factory-work
   runner run --state ../factory-state --run my-feature-1 --workflow factory/workflows/service-build.yaml --budget 1000 --workdir "$PWD" --input service=../inputs/service.txt --input use-case=../inputs/use-case.md --input target-base=../inputs/target-base.txt --input versions=../inputs/versions.txt --input references=../inputs/references.json -- agent-dispatch copilot --model MODEL --allow-all
   ```

   To run the steps with Claude Code, end the command with `-- agent-dispatch claude --model MODEL`, where `MODEL` is a Claude Code model name. The steps have [the permissions your Claude Code settings give them](agent-dispatch/claude.md#run-it), and Claude Code denies the rest. A service build edits files, reads the web with `WebFetch` and `WebSearch`, and runs `cargo`, `git`, `prompts`, `podman`, `curl`, and the commands of the service's released clients, such as `npm`. If your settings don't approve these, add them there or as options at the end of the command. A write to a [protected path](agent-dispatch/claude.md#run-it) needs more than a rule.

   For a run that integrates an official implementation, add `--input package-decisions=../inputs/package-decisions.json --input test-decisions=../inputs/test-decisions.json` before `--`.

`--budget` is the run's budget in units. The runner starts no paid step that would reserve more than the budget has left, but a call can cost more than its reservation, so a run can spend past its budget by what its calls went over, as [Reference models and generated tests](README.md#reference-models-and-generated-tests) explains. The example allows 1000, more than the workflow's default, for the reason [the service build's budget](agent-dispatch/copilot.md#the-service-builds-budget) gives. That measurement is of Copilot runs. Claude Code charges each step [its cost at list prices](agent-dispatch/claude.md#spending-it-reports), and no service build has run with it, so its budget is unmeasured.

The run stops when it completes, blocks, or fails. `runner status --state ../factory-state --run my-feature-1` shows where it is, and [blocked runs and the run record](../../factory/runner/README.md#blocked-runs-and-the-run-record) says what each block needs. A run you changed by hand is no longer unattended. Say so in the pull request description, and record each commit you made with `runner act --state ../factory-state --run my-feature-1 --by WHO --action WHAT --reason WHY --commit COMMIT`. When the commit replaces one you recorded before, add `--supersedes` with the earlier commit.

Start the run where nothing stops `runner run` before the run ends, such as a terminal you keep open or a background process that outlives the command that started it. A service build takes hours, longer than many agents' command tools allow. When something does stop `runner run`, such as a command tool's time limit or a closed terminal, `runner summary` says the run is `interrupted` at the step that was working, or `not finished` when it stopped between steps. Don't finish its steps by hand. Stopping `runner run` doesn't stop the agent program it started, so stop that program first. Then run `runner run --state ../factory-state --run my-feature-1` from the working directory again, with the same program after `--` and without `--workflow` or the inputs, and the run continues where it stopped, as [run to completion](../../factory/runner/README.md#run-to-completion) describes.

## Read the result

`runner summary --state ../factory-state --run my-feature-1` prints the commands, how the run ended, and the actions recorded afterwards. It replaces most host paths with placeholders, so check it for other paths before you paste it. When it lists a flaky test under `Reported by the run's checks:`, keep that line in the pull request description, and [ask before you file an issue for it](#ask-before-you-file-an-issue-for-a-flaky-test). A completed run leaves its commits on the working directory's branch. Fetch them into your checkout with `git fetch ../factory-work factory/my-feature:factory/my-feature`, review them, and publish them.

## Ask before you file an issue for a flaky test

A flaky test here is one that failed and then passed in the build's check, and that the run hadn't added or changed when it failed. The run drafts an issue for each one and files none, so nobody finds an issue under their name that they didn't agree to. These steps are for the agent that runs the factory, whichever agent that is, and for a person who runs it without one:

1. When the run ends, look in the folder of its steps in the state folder, `../factory-state/runs/RUN/steps`, where `RUN` is the run's ID. When another workflow called the service build, look in the calling step's folder there instead, such as `resolve-difference` for a [version check](workflows/version-update.md). When the folder has no `draft-flaky-test-issues` folder, the run drafted nothing, so stop here. Otherwise make the drafts again from the run's current record, because `runner revalidate` can report a flaky test after the run made its own. From the run's working directory, run `prompts --draft-flaky-test-issues --input build-the-fake FILE`, where `FILE` is the highest-numbered file in the `build-the-fake` folder beside it. It files nothing, and prints an `issues` list with a `title` and a `body` for each flaky test. When the list is empty, stop here. After a later `runner revalidate`, start again from this step.
2. Look for an open issue with the same title. When one exists, leave that draft out and give the person the link.
3. Show the person each remaining draft. Say that the run hadn't changed the test when it failed, so the failure isn't their fault, and that an issue is filed under their own `gh` sign-in. Ask which drafts to file, if any.
4. File only the drafts the person chooses, with the draft's title and body as they are. A shell runs text between backticks, so put the title in single quotes, and write the body to a file outside the repository: `gh issue create --repo Azure/double --title 'TITLE' --body-file FILE`. Link each issue on its own line below the test's report in the pull request description.

When the person says no or doesn't answer, file nothing. An unattended session has nobody to answer, so it files nothing either. Permission given before the run, such as a request to file an issue for each factory defect, isn't an answer to this question. The pull request description still reports the flaky test, and a maintainer can file the issue.

Don't fix the flaky test in the same change, because a contribution stays about one thing. A failing test that the build added or changed is the build's to fix, and the build's check fails until it passes.

## Publish the result as a stack

A run builds its whole slice as one change. Split it into a [stack](README.md#delivering-services-in-a-pull-request-stack) before you fix or open anything, because a split made during review repeats the review of every layer. Give each service layer a set of operations a client can use and test together, and put code that layers share at the bottom. The example split into three service layers and a layer of released-agent tests, numbered here from the bottom:

| Layer | What it holds |
|---|---|
| 1 | Agent registration and the listener token |
| 2 | Sessions, job messages, task download, and the commands that queue a job |
| 3 | The worker's timeline, feed, log, and completion reports |
| 4 | The released-agent tests and the walkthrough |

The example's lower three layers weren't run with the released agent on their own, and a maintainer accepted that. The [evidence instructions](../../.github/instructions/evidence.md) require a released-client test for new emulator behavior, so run the client on each layer where you can, and ask a maintainer where you can't.

Each layer must pass on its own. A layer that adds service behavior has:

- A test that CI runs for every route and command it adds, and that fails without the layer. CI skips released-client tests that need extra setup, so they don't count.
- Tokens and secrets from the operating system's random source, and tokens that expire.
- A refusal when one caller reads or changes what belongs to another, and when a request changes something finished.
- Every input either stored or refused. Compressed input has a limit on its expanded size.
- Its own coverage rows. A row says Client-tested only when CI runs that client.

The layer with the released-client tests keeps TLS certificate validation on, has locked scenarios that match what ran, and takes its walkthrough output from one real run. Before you push any layer, review it against the layer below, as the [pull request instructions](../../.github/instructions/pull-requests.instructions.md) say.

With push access, open each pull request against the branch below it, then register the stack with `gh stack link --base main`, listing the pull requests from bottom to top. From a fork, don't run `gh stack link`; follow the [contribution guide](../../CONTRIBUTING.md#submitting-a-pull-request) instead. Fix a finding in the lowest layer that has the code and rebase the layers above it. Each layer merges by squash, so after a lower layer merges, rebase the layers above onto the new target as [Delivering services in a pull request stack](README.md#delivering-services-in-a-pull-request-stack) describes. Collect the fixes from one round of review and push them together, because each push to a lower layer sends the layers above back to review.

Record each commit made by hand with `runner act`. When a split, a fix, or a rebase replaces a recorded commit, record the new commit and name the old one with `--supersedes`. Run the [evidence check](../../factory/checks/evidence/README.md) for each pull request against its base and head, with `--stack-head` naming the top layer's head and `--trunk` naming the branch the bottom layer targets, and put its report in the description. It accepts a recorded commit that another layer adds, or that a later action replaced with one that passes. When a split moves part of the run into a pull request outside the stack, give that pull request's head as `--other-head`, and run that pull request's check with this one's head in turn, as the [evidence check](../../factory/checks/evidence/README.md#usage) describes. When that pull request lands first, check this one again on the new trunk with `--other-base`, the commit that pull request's base pointed to when it merged, as the [evidence check](../../factory/checks/evidence/README.md#usage) says. If the check still fails for a pull request, name the action and commit, and ask a maintainer to accept it. Each pull request also lists the decisions it needs. Explain a decision that the whole stack shares once, and link to it from the others. The [pull request instructions](../../.github/instructions/pull-requests.instructions.md) say what else a factory-built change needs in its description, and how to say what a draft waits on. Leave a pull request as a draft only while it waits on something.

## The example run

The example run failed at `build-the-fake` after the step used its attempt limit, so it didn't build the change unattended. It ran on `main` with local merges of four changes that main lacked: one that leaves reported shared-resource waits out of a step's time limit, one that reads a step's output from a file the agent writes, one that stops retrying a step that another attempt can't fix, and one that gives each service's HTTP test files an owner in the service registry. It spent 204 units.

The code it built registers the released agent and runs the script step. It merged as the four pull requests in [Publish the result as a stack](#publish-the-result-as-a-stack), after review findings were fixed by hand. Before those fixes, the run's five released-agent tests passed on one arm64 Mac, with the commits replayed onto `main`. The merged tests passed on arm64 Linux and fail on macOS. CI skips them, and the factory's acceptance step never ran. The step failed because the service's registered paths had no acceptance folder ([#565](https://github.com/Azure/double/issues/565)). The run also found two other factory defects: a check that matches a generated value inside unrelated text ([#566](https://github.com/Azure/double/issues/566)), and failures on an arm64 Mac ([#567](https://github.com/Azure/double/issues/567)).

The block below is an excerpt of `runner summary` for the run. It leaves out the three `runner act` commands and the matching list of actions after the run ended. Those actions replayed the run's commits onto `main`. The run's dispatch program was named `copilot-dispatch`, and it did what `agent-dispatch copilot` does. The [run's account on #394](https://github.com/Azure/double/issues/394#issuecomment-7934453746) has the full summary.

```markdown
### Workflow run `azure-devops-agent-1`

Commands, in the order they ran:

1. Started the run at 2026-12-22T00:59:18Z:
   `runner run --state STATE --run azure-devops-agent-1 --workflow factory/workflows/service-build.yaml --budget 1000 --workdir WORKDIR --input service=<path> --input use-case=<path> --input target-base=<path> --input versions=<path> --input references=<path> -- copilot-dispatch (3 arguments not shown)`
...

Terminal state: failed at step `build-the-fake` (`attempts`). The run continues after a corrected input after diagnosis.
...
```
