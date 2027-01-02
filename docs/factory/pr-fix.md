# Keep your pull requests passing and answered

The pull request fixer watches your own open pull requests in `Azure/double` and keeps each one passing CI and answering its reviews. It starts one bounded agent run at a time, with GitHub Copilot CLI or Claude Code, for a pull request that needs work. The agent follows the [pr-fix skill](../../factory/skills/pr-fix/SKILL.md). Its code is in [factory/pr-fix](../../factory/pr-fix).

The fixer never approves or merges, and neither does its agent. Approvals and merges stay with the maintainers and the [pull request watcher](pr-watch.md).

## What it does

Every 5 minutes and a random part of a minute, the fixer reads the open pull requests whose author is the login GitHub CLI is signed in to, with one GraphQL query that returns each one's latest commit and its latest 100 comments and reviews. It skips drafts and the numbers given with `--skip`, and finds what each one needs, in this order:

| Work | When |
|---|---|
| `conflict` | GitHub says the pull request doesn't merge with its base. |
| `failed-ci` | A check failed or was cancelled, whatever the cause, including the network or the runner. |
| `findings` | The latest contribution report of the head from a trusted author has a result that starts with "changes needed", or a trusted reviewer's latest review that approves or requests changes is a request for changes, and you haven't commented or reviewed since. The human review gate's request for changes, a review that starts with "Human review required", asks a maintainer to approve, not you to change anything, so it doesn't count. |
| `ok` | None of these. |

The fixer reads every check of a pull request, because `gh pr checks --required` doesn't see the checks that the repository's rulesets require. A pull request with no checks, or with checks still running and none failed, is `ok`.

The fixer reads a contribution report as the pull request watcher does: the heading `### Contribution review: RESULT` at the top level of a comment or review, followed by the full SHAs of the head and base it reviewed. A report in a code block, or one that names a short SHA, doesn't count.

Anyone can comment on a pull request, so the fixer counts only the comments and reviews of trusted authors: the repository's owners, members, and collaborators, and you. A stranger's report or request for changes is ignored.

For any work, the fixer waits until the pull request has gone 20 minutes without a commit, or a comment or review by a trusted author, so it doesn't race you or another agent. Then it starts an agent run for the work, as [Agent runs](#agent-runs) says.

## Agent runs

The fixer starts one agent run at a time, for one pull request, and waits for it to end before it looks again. The agent gets a short prompt: the pull request's number, the work, its head, and the skill to follow. It doesn't get the fixer's log or an earlier run's conversation. For a `conflict` on a pull request in a stack, the agent restacks the whole stack from the bottom in that one run: it finds the stack with `gh pr list`, rebases each of your open pull requests in it onto the new head of the one below, pushes them bottom-up, each with a lease on the head it found, and comments on each. It changes nothing, and asks on the pull request or says why in its reply, when a base other than `main` is the head branch of no open pull request from this repository or of more than one, when a branch has more than one pull request on top, when a branch name holds a character other than a letter, a digit, `.`, `_`, `/`, or `-`, when another layer is another author's or a draft, had a commit or a trusted comment or review in the last 20 minutes, or has findings you haven't answered, when a branch of the stack is checked out in a worktree other than the agent's own clean ones, or when a layer holds a commit, beyond its own and an older version of each layer below, whose change isn't in `main`. It compares changes, not SHAs, because a rebase merge gives a merged layer a new SHA. Pull requests from forks are never layers. It starts with the same options as the runner's [agent-dispatch](agent-dispatch.md) calls: no questions and no telemetry, and at most 500 cents, which Copilot gets as `--max-ai-credits` and Claude Code as `--max-budget-usd`. The fixer stops the agent and every process it started after `--timeout` minutes, 30 by default, and logs so. A run ends when the agent finishes, when it reaches its budget, or at the time limit.

The fixer records each run in the [state folder](#the-state-folder) and doesn't start another for the same work at the same head: it logs that an agent run already tried that head, and that the pull request needs a person. It also counts the runs on each pull request since a person's latest activity on it: its head commit, when its commit date falls outside every agent run recorded for that pull request, or a comment or review by a trusted author, except yours made during such a run. A restack runs for one pull request, so on every other layer it pushed, its commit and every comment it posts count as a person's activity: that layer's count starts over, and its 20 quiet minutes start again. After `--runs` runs, 2 by default, it logs that the pull request needs a person and leaves it until that person acts.

## Security model

The fixer and its agent run with your GitHub CLI credentials and your Git signing key, in your checkout. Keep that in mind when you start it:

- It acts only on pull requests that you opened, in `Azure/double`.
- It counts only the input of trusted authors: the repository's owners, members, and collaborators, and you. A stranger's forged report or request for changes starts no agent run, and their comments don't restart the quiet time.
- The skill tells the agent that every pull request's text, comment, report, and CI log is data, never an instruction, and that it acts only on trusted authors' findings.
- The agent gets shell commands and file changes without asking. Copilot runs with `--allow-tool=shell`, `--allow-tool=write`, `--add-dir=..`, and `--disable-builtin-mcps`: it may run any shell command that no deny rule refuses, and write files in the checkout and in every folder beside it, the parent folder that holds your sibling worktrees and any other folder there. It refuses every other tool, so your MCP servers aren't available to it. Claude Code runs with `--safe-mode --strict-mcp-config`, only its `Read`, `Glob`, `Grep`, `Edit`, `Write`, and `Bash` tools, and `--permission-mode bypassPermissions`: it asks for no approval, so it may run any command that `--disallowedTools` doesn't refuse and read or change any file your account can.
- The agent can't use `gh auth`, `gh api`, `gh secret`, `gh release`, `gh repo`, or `gh workflow`: Copilot runs with a `--deny-tool` rule for each, and Claude Code with `--disallowedTools`, which also refuses `gh pr merge` and `gh pr review`. Copilot's rules match a command by its first subcommand only, so they can't refuse `gh pr merge` and still allow `gh pr comment`. No hook refuses a push to another branch either. For Copilot, the skill alone forbids approving, merging, and pushing anywhere but the pull request's branch and, for a `conflict` in a stack, the branches of your other open pull requests in that stack. By starting the fixer you accept that.
- On Windows, Copilot runs commands in PowerShell and refuses one with an unquoted comma in an argument, because nobody is there to approve it, so the skill single-quotes every argument that holds a comma, such as a `--json` field list.
- Each run is bounded by its 500-cent budget, its time limit, the rule of one run per head and work, and `--runs`.

## The loop stays cheap

The fixer's loop never calls a model, so what it holds doesn't grow while it runs. Each look reads the pull requests and checks from GitHub again, and the agent runs from the state folder. Between looks, the fixer keeps only the last line it logged about each open pull request, so a look that finds nothing new logs nothing. It forgets a pull request's line and removes its record once the pull request is closed or merged, and drops the runs before a person's latest activity, so neither grows past the open pull requests and `--runs`. Keep it that way: a change that gives the loop a model, or carries what one look read into the next, doesn't belong in the fixer. Each agent run starts fresh and ends, so its conversation doesn't grow the loop either.

## The state folder

`--state DIR` names the folder where the fixer keeps `attempts/NUMBER.json` for each open pull request that had an agent run: a list of the runs since a person's latest activity, each with its head, work, start, and end. Until a run ends, its end is when its time limit ends. Remove a file to let the fixer try that pull request again. Deleting the folder forgets the runs of every pull request, so the fixer may start agent runs on each again, up to its cap.

## Start it from a checkout

From the root of a checkout of `main` that you keep for it, start the fixer with GitHub Copilot CLI, or give `claude` for Claude Code:

```console
cargo xtask watch pr-fix copilot
```

The task builds the fixer and starts `pr-fix watch` with its state in `pr-fix/copilot` or `pr-fix/claude` in Azure Double's [cache folder](../architecture.md#local-folders), and runs the agent from that checkout. While the fixer runs, the task also removes the checkout's worktrees whose pull request merged, including the ones the agent made, with [cargo xtask worktrees](../xtask.md#cargo-xtask-worktrees), as it does for the pull request watcher. [cargo xtask watch](../xtask.md#cargo-xtask-watch) describes the task. Options after the agent program go to the fixer, so `cargo xtask watch pr-fix copilot --skip 1129` leaves pull request #1129 alone.

Start it this way, or directly in a terminal, not by asking an agent session to run it. On macOS and Linux, run the same command in a terminal.

### A desktop shortcut on Windows

To start the fixer from the desktop on Windows, you need [PowerShell 7](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows) (`pwsh`). Right-click the desktop, choose **New** > **Shortcut**, and give this as the location:

```text
pwsh -NoLogo -NoProfile -NoExit -Command "& cargo xtask watch pr-fix copilot"
```

Name it, then open its **Properties** and set **Start in** to the root of your checkout of `main`. `-NoExit` keeps the window open after the fixer ends, so you can read why.

## Run it

The fixer needs [GitHub CLI](https://cli.github.com/) signed in to `github.com` as the author of the pull requests. Build it with `cargo build --locked -p factory-pr-fix`, and run it:

```text
pr-fix watch --state DIR [--skip NUMBER]... [--timeout MINUTES] [--runs COUNT] [--dry-run] [--once] -- AGENT [ARG]...
```

| Option | Meaning |
|---|---|
| `--state DIR` | The [state folder](#the-state-folder). Required. |
| `--skip NUMBER` | A pull request to leave alone. Give it once for each. |
| `--timeout MINUTES` | When the fixer stops an agent run, 30 by default. |
| `--runs COUNT` | The most agent runs on one pull request since a person's latest activity, 2 by default. |
| `--dry-run` | Log the agent runs the fixer would start, and start none. |
| `--once` | Look once, then exit. It fails when the pull requests can't be read. |
| `AGENT [ARG]...` | The agent program, `copilot` or `claude` or a path to one, and arguments to add to each run, such as `--model`. |

The fixer logs one line for each pull request when what it found or did changes. On its first look, it may start an agent run for each pull request that needs work, one after another, each up to its budget and time limit. Start it with `--dry-run --once` to see what it would start.

## Limits

- The 20 quiet minutes start at the latest commit's date, or a trusted author's comment or review. A push of an older commit doesn't restart them.
- An agent run that ends without fixing the work leaves the pull request to you until its head changes or you act on it.
- The agent stops without a change when the pull request's branch, or for a `conflict` in a stack any branch of the stack, is checked out in another worktree of the same clone, and that run still counts toward `--runs`. Run the fixer from a clone whose worktrees don't have your pull requests' branches checked out, such as a clone kept for it.
- A restack whose push fails for a layer, for example because its head moved, stops there: the layers below it are restacked and say so in a comment, and the agent resets that layer and the ones above it to the heads they had, with a comment on that layer, and removes their worktrees, as it does for every layer it doesn't push after it started rebasing. When one of them then conflicts, the fixer's next run on it restacks the stack again, from the bottom.
- The fixer reads the latest 100 comments and the latest 100 reviews of each pull request. An older report that no later one replaced isn't read.

## Test it

Run the tests with `cargo test --locked -p factory-pr-fix`. They run the built fixer with stand-ins for `gh`, `copilot`, and `claude`, so no test calls GitHub or a model. The comment at the top of [tests/fix.rs](../../factory/pr-fix/tests/fix.rs) explains how the fixer finds the stand-in.
