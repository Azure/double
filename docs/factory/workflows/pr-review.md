# Review a pull request

**Start:** a maintainer, or a program they run, picks an open pull request whose checks passed and runs [`pr-review.yaml`](../../../factory/workflows/pr-review.yaml) on it. The workflow checks its input, then its one agent step, `review`, runs [River](../../../factory/com.github.copilot/agents/river.agent.md), the contribution review agent, on the pull request with the [contribution review skill](../../../.github/skills/contribution-review/SKILL.md) and returns the report. The workflow posts no comment and submits no review, so whoever started it reads the report and decides what to post. It doesn't confine the agent: [Run untrusted pull requests in isolation](#run-untrusted-pull-requests-in-isolation) says how to.

| Step | Check and next action |
|---|---|
| Check the input | A command step copies the `pull-request` input, and the [`prompts` check](../../../factory/checks/prompts/src/main.rs) holds it to [pull-request.schema.json](../../../factory/workflows/schemas/pull-request.schema.json). A malformed input blocks the run before an agent runs, so it spends nothing. |
| Review the pull request | The agent fetches the pull request's commits from the `commits` bundle into the run's repository, reads the rules from the trusted branch's files, reviews the diff from the input's merge base to its head, and returns the report in the skill's format. It reads the repository with `git` and doesn't build or run the pull request's code. The [`prompts` check](../../../factory/checks/prompts/src/review.rs) holds the output to [review.schema.json](../../../factory/workflows/schemas/review.schema.json) and checks that the report names the input's head and base, that the report's heading gives its result, that a report whose result is `ready for maintainer review` has the maintainer line and one whose result is `no problems found` doesn't, that a re-review's report names the earlier head, and that a first review's report has no sentence directly after its revision line that names an earlier head. A failed check runs the step once more with the repair task; a second failure blocks the run. |

## Inputs

The run takes two inputs. `pull-request` is a JSON file that [pull-request.schema.json](../../../factory/workflows/schemas/pull-request.schema.json) describes:

| Field | Value |
|---|---|
| `repository` | The repository, as `OWNER/NAME`. |
| `number`, `title`, `description` | The pull request's number, title, and description, which the agent reads as data. |
| `head` | The head commit to review. |
| `base` | The merge base of the head and the branch the pull request merges into. The agent reviews the diff from this commit. |
| `checks` | `passed` when every check of the head passed as GitHub reports them, and `failed` otherwise. The report cites it, because the agent runs none of the pull request's code. |
| `decisions` | What maintainers said in the pull request's comments and reviews, oldest first: each one's `author`, time `at`, `body` without quoted text, and `by_author`. Absent when none counts, and in an update of an answered review, which has `earlier.answers`. The author's own settle nothing on a change to workflows or agent rules. |
| `earlier` | `null` for a first review. For a re-review, the earlier review's `head`, the `base` it read, which its report's revision line names, and its `report`, and in `fix` the [contribution-review check](../checks/contribution-review.md#review-a-fix)'s report with `--since` that head, which lists the files the fix changed and whether tests and documentation came with them. When a maintainer comments on a review and the head hasn't changed, `earlier` is the review of `head` and also has `answers`, each comment's `author`, time `at`, `body`, and `by_author`; the review then changes only what those comments settle or answer. |

`commits` is a [Git bundle](https://git-scm.com/docs/git-bundle) of the commits from where the head leaves the trusted branch to `head`, which are the pull request's commits and, for a pull request stacked on another branch, that branch's commits the trusted branch lacks, and for a re-review to the earlier head too, so the agent compares the commits the earlier head added on its base with those the head adds on `base`. A force push can remove the earlier head from GitHub; when it can't be fetched, run a first review instead.

The run's working directory is a repository of `main`, the trusted branch, so the workflow, the step's prompt, the agent's definition, and the checks come from that branch, never from the pull request or the branch it merges into. Those branches reach the agent only as data, through the bundle. The agent reads the rules, `AGENTS.md`, the contribution review skill, and the instruction files they link, from the working directory too, never at `base`, because a pull request stacked on a branch nobody reviewed could change that branch's rules to pass itself. Don't run the workflow from any other branch: its rules can differ from `main`, and its workflow and checks run on your machine. Nothing in the workflow checks this: the commands in [Run it](#run-it) do, and the run's output doesn't record the commit.

## Run it

Do steps 1 to 4 on the host, before you start the container that [isolates the run](#run-untrusted-pull-requests-in-isolation). `CLONE` is a clone of `https://github.com/Azure/double`, `WORKDIR` is a path outside any Git repository where nothing exists, and `TARGET_BRANCH` is the branch the pull request merges into: `main`, or the branch below it in a stack.

1. Make the run's repository from the official repository's current `main`:

   ```bash
   (
     set -e
     git -C CLONE fetch --quiet --no-tags https://github.com/Azure/double +refs/heads/main:refs/review/main
     trusted=$(git -C CLONE rev-parse --verify 'refs/review/main^{commit}')
     runner isolate --source CLONE --base "$trusted" --branch review --dir WORKDIR
     test "$(git -C WORKDIR rev-parse HEAD)" = "$trusted"
     echo "WORKDIR is main at $trusted"
   )
   ```

   Go on only when the last line says `WORKDIR is main at` and a full commit ID. The commands stop before that line when the fetch fails, when `WORKDIR` already exists, or when it isn't at the commit that was fetched. Your own branches and changes in `CLONE` don't reach `WORKDIR`. [Give a run its own repository](../../../factory/runner/README.md#give-a-run-its-own-repository) describes `runner isolate`. `runner`, `agent-dispatch`, and `prompts` come from your `PATH`, not from `WORKDIR`, so build them from `main` too.
2. In `CLONE`, fetch the target branch and the pull request's head with `git fetch https://github.com/Azure/double +refs/heads/TARGET_BRANCH:refs/review/target +pull/NUMBER/head:review-NUMBER`, whose `+` moves `review-NUMBER` after a force push. Find the merge base, the input's `base`, with `git merge-base review-NUMBER refs/review/target`.
3. Write the bundle with `git bundle create commits.bundle review-NUMBER ^TRUSTED_BASE`, with `TRUSTED_BASE` the output of `git merge-base review-NUMBER refs/review/main`. For a re-review, fetch the earlier head too, with `git fetch https://github.com/Azure/double +EARLIER:earlier-NUMBER`, with `EARLIER` the full SHA of the head the earlier review read, and add `earlier-NUMBER` before `^TRUSTED_BASE`.
4. Write the `pull-request` file with the fields above.
5. Run the workflow with an agent program, as [Dispatch agent steps to an agent program](../agent-dispatch.md) describes, with the agent's tools limited as [Limit the agent's tools](#limit-the-agents-tools) says:

   ```text
   runner run --state STATE --run RUN --workflow WORKDIR/factory/workflows/pr-review.yaml --workdir WORKDIR --input pull-request=FILE --input commits=commits.bundle -- agent-dispatch copilot '--allow-tool=shell(git:*)' --allow-tool=write '--deny-tool=shell(git push)' '--deny-tool=shell(git credential)' '--deny-tool=shell(git config)'
   ```

   Give `agent-dispatch claude` and arguments that limit its tools the same way to run the review with Claude Code instead. The run prints ``run `RUN` is complete`` when the review passed its check, and `runner status` gives the path of the review's output.

## Limit the agent's tools

The agent reads text and files that the pull request's author wrote, and an instruction hidden in them can ask it to do something else. The prompt tells it to treat them as data, but only the agent program's permissions stop it. Don't give the agent program `--allow-all` for this workflow. Allow it Git commands and writing its result, and deny `git push`, `git credential`, and `git config`, as the command above does.

These limits narrow what the agent asks for; they aren't a boundary. Other Git commands, such as `git fetch` with a URL, can still reach the network, and a Git command can still run a program the agent names, with the files and credentials of the account that runs it. The run's repository is a folder, not a sandbox.

## Run untrusted pull requests in isolation

Run a review of a pull request from someone you don't trust where the agent can reach nothing else: a container or virtual machine that holds only the run's working directory, its two inputs, the runner's state, and the agent program's own sign-in, with no other host files and no other credentials. Limit its network to what the agent program needs to reach its model. Whatever posts the review runs outside it, with a GitHub token that can comment and label but can't push or merge, as [the watcher's page](../pr-watch.md#run-it) describes. The workflow itself doesn't provide that isolation.

The workflow's `budget` gives a run 20 units, enough for both attempts of the review's 10 units; checking the input spends none.
