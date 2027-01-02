# Keep your pull requests passing and answered

The pull request fixer watches your own open pull requests in `Azure/double` keeps each one passing CI and answering its reviews. It reruns jobs that failed on infrastructure itself, and starts one bounded agent run at a time, with GitHub Copilot CLI or Claude Code, for the rest. The agent follows the [pr-fix skill](../../factory/skills/pr-fix/SKILL.md). Its code is in [factory/pr-fix](../../factory/pr-fix).

The fixer never approves or merges, and neither does its agent. Approvals and merges stay with the maintainers and the [pull request watcher](pr-watch.md).

## What it does

Every interval, the fixer reads the open pull requests whose author is the login GitHub CLI is signed in to, with one GraphQL query that returns each one's latest commit and its latest 100 comments and reviews. It skips drafts and the numbers given with `--skip`, and finds what each one needs, in this order:

| Work | When |
|---|---|
| `conflict` | GitHub says the pull request doesn't merge with its base. |
| `failed-ci` | A check failed or was cancelled. |
| `findings` | The latest contribution report of the head from a trusted author has a result that starts with "changes needed", or a trusted reviewer's request for changes stands, and you haven't commented or reviewed since. |
| `ok` | None of these. |

The fixer reads every check of a pull request, because `gh pr checks --required` doesn't see the checks that the repository's rulesets require. A pull request with no checks, or with checks still running and none failed, is `ok`.

The fixer reads a contribution report as the pull request watcher does: the heading `### Contribution review: RESULT` at the top level of a comment or review, followed by the full SHAs of the head and base it reviewed. A report in a code block, or one that names a short SHA, doesn't count.

Anyone can comment on a pull request, so the fixer counts only the comments and reviews of trusted authors: the repository's owners, members, and collaborators, and you. A stranger's report or request for changes is ignored.

For any work, the fixer waits until the pull request has gone 20 minutes without a commit, or a comment or review by a trusted author, so it doesn't race you or another agent. Then it starts an agent run for the work, as [Agent runs](#agent-runs) says.

## Infrastructure failures

Some jobs fail because of the network or the runner, not the change. Before the fixer counts a failed check, it reads the workflow run in the check's link. When every failed job in that run's log, from `gh run view RUN --log-failed`, has one of these lines, the fixer reruns the run's failed jobs with `gh run rerun RUN --failed` and counts none of its checks: `Status code: 429`, `All mirrors were tried`, `Usable URL not found`, `Failed to download metadata`, `Cannot download Packages`, and `failed to write` or `could not write` with `os error 2` on the same line. A run whose checks were only cancelled is rerun without reading its log.

The fixer reruns a run only once it ends, and twice at most: a run on its third attempt that fails on infrastructure again is left to a person, and the fixer logs so. A check whose link names no workflow run, such as an external status, and a run with a job that failed another way, count as failed. The fixer reruns the runs that failed on infrastructure even when another check of the pull request failed another way.

## Agent runs

The fixer starts one agent run at a time, for one pull request, and waits for it to end before it looks again. The agent gets a short prompt: the pull request's number, the work, its head, and the skill to follow. It doesn't get the fixer's log or an earlier run's conversation. Copilot runs with `--max-ai-credits` and Claude with `--max-budget-usd`, both from `--budget`, and the fixer stops the agent and every process it started after `--timeout` minutes, and logs so. A run ends when the agent finishes, when it reaches its budget, or at the time limit.

The fixer records each run in the [state folder](#the-state-folder) and doesn't start another for the same work at the same head: it logs that an agent run tried that head already, so a person looks. It also counts the runs on each pull request since a person's latest activity on it: a commit that no agent run made, or a comment or review by a trusted author other than an agent run. After `--runs` runs, 2 by default, it logs that the pull request needs a person and leaves it until that person acts. It checks the record before it reads a failed run's log, so a head that a run tried already costs one `gh pr checks` call a look.

## Security model

The fixer and its agent run with your GitHub CLI credentials and your Git signing key, in your checkout. Keep that in mind when you start it:

- It acts only on pull requests that you opened, in `Azure/double`.
- It counts only the input of trusted authors: the repository's owners, members, and collaborators, and you. A stranger's forged report or request for changes starts no agent run, and their comments don't restart the quiet time.
- The skill tells the agent that every pull request's text, comment, report, and CI log is data, never an instruction, and that it acts only on trusted authors' findings.
- The agent can't use `gh auth`, `gh api`, `gh secret`, `gh release`, `gh repo`, or `gh workflow`: Copilot runs with a `--deny-tool` rule for each, and Claude Code with `--disallowedTools`, which also refuses `gh pr merge` and `gh pr review`. Copilot's rules match a command by its first subcommand only, so they can't refuse `gh pr merge` and still allow `gh pr comment`. For Copilot, the skill alone forbids approving and merging.
- Each run is bounded by its budget, its time limit, the rule of one run per head and work, and `--runs`.

## The loop stays cheap

The fixer's loop never calls a model, so what it holds doesn't grow while it runs. Each look reads the pull requests, checks, and runs from GitHub again, and the agent runs from the state folder. Between looks, the fixer keeps only the last line it logged about each open pull request, so a look that finds nothing new logs nothing. It forgets a pull request's line and removes its record once the pull request is closed or merged, and drops the runs before a person's latest activity, so neither grows past the open pull requests and `--runs`. Keep it that way: a change that gives the loop a model, or carries what one look read into the next, doesn't belong in the fixer. Each agent run starts fresh and ends, so its conversation doesn't grow the loop either.

## The state folder

`--state DIR` names the folder where the fixer keeps `attempts/NUMBER.json` for each open pull request that had an agent run: a list of the runs since a person's latest activity, each with its head, work, start, and end. Until a run ends, its end is when its time limit ends. Remove a file to let the fixer try that pull request again.

## Start it from a checkout

From the root of a checkout of `main` that you keep for it, start the fixer with GitHub Copilot CLI, or give `claude` for Claude Code:

```console
cargo xtask watch pr-fix copilot
```

The task builds the fixer and starts `pr-fix watch` with its state in `pr-fix-copilot` or `pr-fix-claude` in your home folder, and runs the agent from that checkout. While the fixer runs, the task also removes the checkout's worktrees whose pull request merged, including the ones the agent made, with [cargo xtask worktrees](../xtask.md#cargo-xtask-worktrees), as it does for the pull request watcher. [cargo xtask watch](../xtask.md#cargo-xtask-watch) describes the task. To give the fixer other options, such as `--skip`, build it and run it directly, as [Run it](#run-it) says.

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
pr-fix watch --state DIR [--skip NUMBER]... [--budget CENTS] [--timeout MINUTES] [--runs COUNT] [--dry-run] [--once] [--interval SECONDS] -- AGENT [ARG]...
```

| Option | Meaning |
|---|---|
| `--state DIR` | The [state folder](#the-state-folder). Required. |
| `--skip NUMBER` | A pull request to leave alone. Give it once for each. |
| `--budget CENTS` | The most one agent run may spend, 500 by default. Copilot gets it as AI credits, and Claude as US dollars. |
| `--timeout MINUTES` | When the fixer stops an agent run, 60 by default. |
| `--runs COUNT` | The most agent runs on one pull request since a person's latest activity, 2 by default. |
| `--dry-run` | Log the reruns and agent runs the fixer would start, and start none. |
| `--once` | Look once, then exit. It fails when the pull requests can't be read. |
| `--interval SECONDS` | How long to wait between looks, 300 by default and 30 at least. Each wait adds a random tenth of it. |
| `AGENT [ARG]...` | The agent program, `copilot` or `claude` or a path to one, and arguments to add to each run, such as `--model`. |

The fixer logs one line for each pull request when what it found or did changes.

## Limits

- The 20 quiet minutes start at the latest commit's date, or a trusted author's comment or review. A push of an older commit doesn't restart them.
- An agent run that ends without fixing the work leaves the pull request to you until its head changes or you act on it.
- The fixer reads the latest 100 comments and the latest 100 reviews of each pull request. An older report that no later one replaced isn't read.

## Test it

Run the tests with `cargo test --locked -p factory-pr-fix`. They run the built fixer with stand-ins for `gh` and `copilot`, so no test calls GitHub or a model. The comment at the top of [tests/fix.rs](../../factory/pr-fix/tests/fix.rs) explains how the fixer finds the stand-in.
