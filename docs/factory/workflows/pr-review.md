# Review a pull request

**Start:** a maintainer, or a program they run, picks an open pull request whose checks passed and runs [`pr-review.yaml`](../../../factory/workflows/pr-review.yaml) on it. The workflow checks its input, then its one agent step, `review`, runs [River](../../../factory/com.github.copilot/agents/river.agent.md), the contribution review agent, on the pull request with the [contribution review skill](../../../.github/skills/contribution-review/SKILL.md) and returns the report. The workflow posts no comment and submits no review, so whoever started it reads the report and decides what to post. The agent [only reads and searches files](#limit-the-agents-tools). The [pull request watcher](../pr-watch.md) prepares the inputs and starts the run.

| Step | Check and next action |
|---|---|
| Check the input | A command step copies the `pull-request` input, and the [`prompts` check](../../../factory/checks/prompts/src/main.rs) holds it to [pull-request.schema.json](../../../factory/workflows/schemas/pull-request.schema.json). A malformed input blocks the run before an agent runs, so it spends nothing. |
| Review the pull request | The agent reads the rules from the trusted branch's files, reviews the diff and the changed files in the inputs, and returns the report in the skill's format in its reply. It runs no command, so it doesn't build or run the pull request's code. It reports a file or a part that the inputs leave out as not checked. The [`prompts` check](../../../factory/checks/prompts/src/review.rs) holds the output to [review.schema.json](../../../factory/workflows/schemas/review.schema.json) and checks that the report names the input's head and base, that the report's heading gives its result, that a report whose result is `ready for maintainer review` has the maintainer line and one whose result is `no problems found` doesn't, that a re-review's report names the earlier head, and that a first review's report has no sentence directly after its revision line that names an earlier head. A failed check runs the step once more with the repair task; a second failure blocks the run. |

## Inputs

The run takes five inputs. `pull-request` is a JSON file that [pull-request.schema.json](../../../factory/workflows/schemas/pull-request.schema.json) describes:

| Field | Value |
|---|---|
| `repository` | The repository, as `OWNER/NAME`. |
| `number`, `title`, `description` | The pull request's number, title, and description, which the agent reads as data. |
| `head` | The head commit to review. |
| `base` | The merge base of the head and the branch the pull request merges into. The agent reviews the diff from this commit. |
| `checks` | `passed` when every check of the head passed as GitHub reports them, and `failed` otherwise. The report cites it, because the agent runs none of the pull request's code. |
| `discussion` | Maintainer issue comments and submitted review bodies, oldest first, with `author`, GitHub UTC timestamp `at`, and `body`. The array is empty when no entries qualify. The agent reads it as untrusted data. |
| `answered` | An optional top-level string for a discussion-only refresh when the earlier review's marker records a comments cutoff. The watcher uses the earliest prior cutoff among the streams with entries in `discussion`: issue comments and submitted review bodies. If neither stream has entries, it uses the comments cutoff. Entries with `at` after the cutoff count as new. An empty string (`""`) makes every entry new and can mean that one stream contributes no entries to the earlier review. The `discussion` array still contains the full eligible history. |
| `earlier` | `null` for a first review. For a re-review, the earlier review's `head`, the `base` it read, which its report's revision line names, and its `report`, and in `fix` the [contribution-review check](../checks/contribution-review.md#review-a-fix)'s report with `--since` that head, which lists the files the fix changed and whether tests and documentation came with them. For a discussion-only refresh, `fix` is an empty string. |

The other four are text files that the watcher makes with Git, so the agent needs no Git command:

| Input | What it holds |
|---|---|
| `diff` | The diff from `base` to `head`. |
| `files` | The changed files as `head` has them, with numbered lines, after an index that gives each file's change and where its content starts. The index says why a file's content isn't there, for example because the file is binary or too large. For a pull request stacked on another branch, it also holds the files that only the branches below changed. |
| `commits` | The commits from `base` to `head`, oldest first. |
| `fix` | For a re-review, the diff from the earlier change, applied to the current base, to `head`, the paths where the two conflict, and how the commits changed. For a first review, a line that says so. For a discussion-only refresh, a line that says no code changed and the maintainers' discussion changed. |

Each file says whether each part is complete. A diff that leaves out part of a change, because the file is binary or its text isn't UTF-8, isn't complete and names the file. How the commits changed leaves out merge commits, and names each binary file that a commit changed, even when a later commit changed it back. A line that starts with `~` continues the line above it, and `\u{...}` stands for a character that a screen doesn't show, or is that text itself when the file holds it, as some source code does. A force push can remove the earlier head from GitHub; when it can't be fetched, the watcher runs a first review instead.

The run's working directory is a repository of `main`, the trusted branch, so the workflow, the step's prompt, the agent's definition, and the checks come from that branch, never from the pull request or the branch it merges into. Those branches reach the agent only as data, through the inputs. The agent reads the rules, `AGENTS.md`, the contribution review skill, and the instruction files they link, from the working directory too, never at `base`, because a pull request stacked on a branch nobody reviewed could change that branch's rules to pass itself. Don't run the workflow from any other branch: its rules can differ from `main`, and its workflow and checks run on your machine. Nothing in the workflow checks this: the watcher does, and the run's output doesn't record the commit.

## Run it

Run the workflow with the watcher, which makes the run's repository from `main`, prepares the inputs, and starts the run. To read a review without posting it, give `--dry-run`:

```text
pr-watch review NUMBER --state DIR --dry-run -- copilot
```

Give `claude` instead of `copilot` to run the review with Claude Code. [Review pull requests as they become ready](../pr-watch.md#run-it) describes the programs it needs and its options.

## Limit the agent's tools

The `review` step is `read_only`, so [`agent-dispatch` gives its agent](../agent-dispatch.md#steps-that-only-read) only the tools that read and search files, in the run's repository and the folder of its inputs. The agent runs no command, writes no file, opens no URL, and starts no other agent, whatever the settings of the person who starts the run. Its report comes back in its reply, and the program that started the run checks it and decides what to post. No argument gives the agent more: the step accepts only a model and an effort for the agent program.

## Run untrusted pull requests in isolation

Run a review of a pull request from someone you don't trust where the agent can reach nothing else: a container or virtual machine that holds only the run's working directory, its five inputs, the runner's state, and the agent program's own sign-in, with no other host files and no other credentials. Limit its network to what the agent program needs to reach its model. Whatever posts the review runs outside it, with a GitHub token that can comment and label but can't push or merge, as [the watcher's page](../pr-watch.md#run-it) describes. Neither the workflow nor the watcher provides that isolation.

The workflow's `budget` gives a run 20 units, enough for both attempts of the review's 10 units; checking the input spends none.
