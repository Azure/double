# Review pull requests as they become ready

The pull request watcher reviews each open pull request in `Azure/double` whose checks passed, once for each head, posts the review as a comment, and labels the pull request when the review needs a maintainer. It finds the pull requests with the [pull request dispatcher](checks/pr-dispatch.md), reviews each with the [pr-review workflow](workflows/pr-review.md), and runs the review agent with [agent-dispatch](agent-dispatch.md), so it works with GitHub Copilot CLI or Claude Code. Its code is in [factory/pr-watch](../../factory/pr-watch).

Several people can run a watcher at the same time, and nobody has to. A watcher claims a head before it reviews it, and other watchers skip a claimed head, so reviews seldom repeat. When two watchers do review the same head, the pull request gets two reviews, which does no harm.

## Run it

The watcher needs [GitHub CLI](https://cli.github.com/) signed in to `github.com`, Git (2.40 or later for re-reviews), the agent program, and the factory programs on `PATH`. From the checkout root, build them with `cargo build --locked -p factory-pr-watch -p factory-pr-dispatch -p factory-runner -p factory-prompts-check -p factory-contribution-review-check`, and put `target/debug` on `PATH`. On Windows, `pr-watch` finds the other programs beside it in `target\debug`, so only `pr-watch` needs a full path.

Review one pull request:

```text
pr-watch review NUMBER --state DIR [--source URL] [--trust LOGIN]... [--dry-run] -- AGENT [ARG]...
```

Watch for pull requests and review each as it becomes ready:

```text
pr-watch watch --state DIR [--source URL] [--trust LOGIN]... [--dry-run] [--once] [--interval SECONDS] [--wait SECONDS] -- AGENT [ARG]...
```

The arguments after `--` go to `agent-dispatch`: the agent program, `copilot` or `claude`, and its arguments. Limit the agent's tools as [Limit the agent's tools](workflows/pr-review.md#limit-the-agents-tools) says, for example:

```text
pr-watch watch --state ~/pr-watch -- copilot '--allow-tool=shell(git:*)' --allow-tool=write '--deny-tool=shell(git push)' '--deny-tool=shell(git credential)' '--deny-tool=shell(git config)'
```

The agent runs on your machine, under your account, beside the GitHub CLI sign-in the watcher posts with, and those tool limits only narrow what it asks for. Run the watcher this way only for pull requests whose authors you trust. `review` runs for the pull request you name, so name only one whose author you trust. `watch` reviews only the pull requests of the repository's owners, members, and collaborators, as GitHub reports the author's association, and of logins given with `--trust`, and logs and skips the rest. A pull request from someone you don't trust needs the separation that [Run untrusted pull requests in isolation](workflows/pr-review.md#run-untrusted-pull-requests-in-isolation) describes, with the agent in a container or virtual machine and the posting token outside it, which the watcher doesn't set up. Sign GitHub CLI in to an account of its own that has the triage role on the repository and no more, with a fine-grained token whose only write permission is `Pull requests` on `Azure/double`. That permission covers comments and labels, and also other changes to a pull request, such as closing it. Neither the token nor the role can push or merge, so an agent that misbehaves and reaches the token can't either. [Set the label](#set-the-label) says what the watcher does without the triage role. The watcher never approves workflow runs that wait for a maintainer. [Approve waiting workflow runs](../../.github/skills/contribution-review/SKILL.md#approve-waiting-workflow-runs) says who approves and records them. The watcher doesn't add the `modifies workflows` label either. When its review has the workflow warning, a maintainer adds it, as [the contribution review skill](../../.github/skills/contribution-review/SKILL.md#set-the-label) says.

| Option | Meaning |
|---|---|
| `--state DIR` | Required. The folder where the watcher keeps its repository, its runs, and its failure counts. A relative path is resolved against the folder the watcher starts in. It must be outside any Git repository, because the runner keeps its records there. |
| `--source URL` | Where the watcher fetches the pull requests, their target branches, and `main`, the trusted branch, from. The default is `https://github.com/Azure/double.git`. Name another repository only if you trust its `main`, because the review runs that branch's workflow and checks. When that branch's workflow passes a contract below 44, the watcher posts the review and [leaves the label alone](#set-the-label). |
| `--trust LOGIN` | Also trust `LOGIN` when it isn't an owner, member, or collaborator of the repository: read the markers it posts, for example as the account another person's watcher runs as, and have `watch` review its pull requests. Repeat it for each login. |
| `--dry-run` | Post nothing and leave the label alone: print each review on standard output instead. A failed dry run doesn't count toward the failures that stop a head being tried. A dry run posts no marker, so `watch` without `--once` reviews the same head again on each look. |
| `--once` | `watch` only. Look at the ready pull requests once, then exit, so a scheduler can start the watcher. |
| `--interval SECONDS` | `watch` only. How long to wait between looks, plus up to a quarter more at random. The default is 120, and the shortest is 30, so a watcher doesn't call GitHub in a tight loop. |
| `--wait SECONDS` | `watch` only. The longest random wait before claiming a head; the shortest is a sixth of it. The default is 180, and 0 claims at once. |

`review` reviews a pull request only when the dispatcher lists it, so it doesn't review a draft, your own pull request, or one whose checks haven't finished. `watch` also skips a pull request whose checks failed, and one whose author it doesn't trust. Each prints what it does on standard error. `review` exits with 0 when it reviewed or skipped the pull request, and 1 when the dispatcher doesn't list it, or the review or a GitHub CLI request failed, including a label change after the review was posted. `watch` logs a failed review and goes on to the next pull request. Without `--once`, it runs until it's stopped and logs a queue it can't read. With `--once`, it exits with 0 after one look, and with 1 when it can't read the queue, or can't read it again before claiming a head, after it went on to the other pull requests. Either way it exits with 1 when it can't read the signed-in login. Both exit with 2, with the usage, when the arguments are wrong.

## Run it on a schedule

`pr-watch watch` runs until it's stopped. To keep a watcher going without a terminal, have the operating system's scheduler start `pr-watch watch --once` every ten minutes instead. Each start looks once, reviews what's ready, and exits, so nothing has to stay running, and a machine that slept or restarted picks up where it left off. Give the scheduler the full path to `pr-watch`. On Windows, `pr-watch` finds the factory programs beside it; elsewhere, put them on the `PATH` the scheduler gives it.

On Windows, register a Task Scheduler task from PowerShell. `IgnoreNew` keeps a start from overlapping a look that is still running, and the log collects what each run printed. A look can take hours when several pull requests are ready, so the task has no time limit: a task stopped in the middle of a review leaves its claim, which holds other watchers off that head for three hours:

```powershell
$watch = "C:\path\to\target\debug\pr-watch.exe"
$state = "$HOME\pr-watch"
New-Item -ItemType Directory -Force $state | Out-Null
$arguments = "/c `"`"$watch`" watch --once --state `"$state`" -- copilot `"--allow-tool=shell(git:*)`" --allow-tool=write `"--deny-tool=shell(git push)`" `"--deny-tool=shell(git credential)`" `"--deny-tool=shell(git config)`" >> `"$state\watch.log`" 2>&1`""
$action = New-ScheduledTaskAction -Execute cmd.exe -Argument $arguments
$trigger = New-ScheduledTaskTrigger -Once -At (Get-Date) -RepetitionInterval (New-TimeSpan -Minutes 10)
$settings = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName pr-watch -Action $action -Trigger $trigger -Settings $settings
```

Pause it with `Disable-ScheduledTask pr-watch`, resume it with `Enable-ScheduledTask pr-watch`, see its last run with `Get-ScheduledTaskInfo pr-watch`, and remove it with `Unregister-ScheduledTask pr-watch`. The task runs as the Windows user who registered it, only while that user is signed in, so it uses that user's GitHub CLI and agent sign-ins.

On macOS and Linux, start the same command from a launchd agent with `StartInterval`, or from a systemd user timer. Neither starts a job again while its last run is still going.

## Claim a head

Each comment the watcher posts starts with a marker line that GitHub doesn't show:

```text
<!-- pr-watch {"head":"SHA","state":"reviewing","at":SECONDS} -->
```

`head` is the head commit, `state` is `reviewing` or `reviewed`, and `at` is when the comment took that state, in seconds since the Unix epoch. For each ready pull request, the watcher reads the comments and decides. It reads only markers in comments by an owner, member, or collaborator of the repository, by the watcher's own signed-in login, or by a login given with `--trust`, and never those by the pull request's author, so neither the author nor an outsider can hold off a review with a fake marker:

| The comments hold | The watcher |
|---|---|
| A `reviewed` marker for the head | Skips the head, unless a maintainer commented on the watcher's own review since, as [Update a review when a maintainer answers](#update-a-review-when-a-maintainer-answers) says. |
| A `reviewing` marker for the head less than three hours old, and dated at most five minutes ahead of the watcher's clock | Skips the head: another watcher is reviewing it. |
| Neither, or only a `reviewing` marker three hours old or older, longer than any run takes, so its watcher stopped, or one dated further ahead | Reviews the head. |

Before it claims a head, `watch` waits a random time and reads the comments again, so watchers that saw the head at the same moment seldom claim it together. It then fetches the pull request, its target branch, and the trusted branch, `main`, and prepares the run. The workflow, prompt, agent, checks, and rules always come from `main` of the repository that `--source` names, and no option selects another branch. The branch a pull request merges into reaches the review only as data. It skips the head without claiming it when the pull request moved to another head, or when the trusted branch has no `factory/workflows/pr-review.yaml`, as a branch that predates the workflow doesn't. It reads the dispatcher's list and the pull request once more, skipping the head when the list no longer has it with the same checks, `watch` no longer trusts its author or can't tell, or the pull request moved meanwhile, and the comments once more, and posts a comment with a `reviewing` marker. It then reads the comments again, and when another watcher's claim for the head came first, or the comments can't be read, it deletes its own claim and stops.

Otherwise it runs the review and reads the head again before editing its comment into the review with a `reviewed` marker. When the head moved, the watcher deletes its claim, logs both heads, and skips; the next look can review the new head. When it can't read the head, it deletes its claim and reports the error, so a later look can retry. Neither case counts as a failed review. When deletion fails, the watcher logs the failure, and the claim can hold off reviews of that head until it is three hours old. A push between the head read and the edit can still leave a stale review. A dry run prints the review without claiming or reading the head again after the run. When the run fails, or the edit does, the watcher deletes its claim, so another watcher can take the head; after a failed edit, it says where the review it couldn't post is saved. When the claim can't be posted, for example because the conversation is locked, the watcher removes the run and counts a failure. A head whose run or claim failed twice on this machine isn't tried again here.

When the comments hold a `reviewed` marker for another head, the newest one is the earlier review, and the watcher runs a re-review. It fetches the earlier head into the commits bundle and reports what the fix changed with the [contribution-review check](checks/contribution-review.md#review-a-fix). The watcher passes the target branch's tip to the check as `--base` and the earlier base as `--since-base`. The check compares the earlier change, from the earlier base to the earlier head, with the current change, from the current head's merge base with the target branch to the head. The watcher puts the earlier head, its base, the earlier review, and that report in the `pull-request` input. The earlier base is the one the earlier review's report names, when that commit is in the earlier head's history, so a target branch that was force-pushed since, as a stacked pull request's lower branch is, doesn't move it, and otherwise where the earlier head left the target branch. When the earlier head can't be fetched or checked, for example because a force push removed it or Git is older than 2.40, the watcher logs why and runs a first review.

Each comment ends with a note that an AI agent wrote the review for the signed-in login. A review is a comment: the watcher never approves a pull request or requests changes, and a maintainer decides whether it merges.

## What maintainers said

Every review reads what maintainers said on the pull request, in its comments and submitted reviews, so it counts their decisions and doesn't ask again what they answered. The watcher counts text only when all of these hold:

- An owner, member, or collaborator of the repository wrote it. `--trust` doesn't add maintainers.
- It isn't quoted: the watcher drops Markdown block quotes and the lines that continue them.
- No agent signed the comment. A watcher's comment and a contribution report don't count. Neither does a comment whose first or last line says an AI wrote it, such as `Written by an AI agent`, or whose last line is an agent's signature: a name at a `.local` host, or a line ending in `'s direction`. A decision or answer that [`human-review`](human-review.md) posted counts, though an agent posted it, because a maintainer made it.

The pull request author's own comments count, marked `by_author`. On a change to workflows or agent rules they settle nothing and answer nothing, because [another maintainer approves such a change](../../CONTRIBUTING.md#how-a-pull-request-merges). Inline comments on lines of the diff aren't read.

## Update a review when a maintainer answers

When a maintainer answers a review's question or settles a finding in a comment, the watcher updates the review without a new commit. For a head that its signed-in login reviewed, it looks for a comment that [counts](#what-maintainers-said) and was made after the last one the review considered. The marker records that comment's time as `answered`. For a review without one, the comment must be later than the review's claim. The author's own comments don't update a review that has the workflow warning.

The watcher runs the review agent with the posted review and those comments. The agent changes only what they settle or answer, adds nothing, and recomputes the result. The watcher edits the same comment, records `answered`, and [sets the label](#set-the-label), so the head keeps one review. Only the account that posted the review updates it, because the triage role can't edit another account's comment. An update posts no claim, so two watchers signed in to one account can both edit the review. A failed update leaves the review as it is, and after two failures on this machine the watcher stops trying that comment. A dry run prints the updated review and edits nothing. The trusted branch's input schema must have `earlier.answers`, or the run fails.

## Set the label

After it posts a review, the watcher sets the pull request's `needs human review` label, as [the contribution review skill](../../.github/skills/contribution-review/SKILL.md#set-the-label) says: it adds the label when the review has the maintainer line, and removes it otherwise. When the label is already right, it changes nothing. Otherwise, just before it changes the label, it looks for a newer review of the same head and then reads the head. When it finds a newer review, the watcher leaves the label alone, because whoever posted that review sets it. When the head moved, it also leaves the label alone, because the review of the new head sets it. GitHub can't tie a label change to a head or a review, so a push or a review in the moment between those reads and the change can leave the older review's label until the next review.

A newer review is a comment or a submitted GitHub review that has a report of this head, and that was posted at or after the time GitHub gives for the watcher's review. A comment counts from when it was created, so editing an older review doesn't make it newer. Another watcher's review counts from its last edit, because a watcher edits its claim into the review. The `### Contribution review:` heading must be the first `#` heading that starts its line. Other text can come first. The `Reviewed head` line under that heading, at the start of a paragraph, says which head the report is of. The watcher passes over a heading or a line in a code block, a block quote, a list, or an HTML block such as a comment, so text that a report quotes or hides doesn't count. GitHub also records the commit that a review was submitted on, but that can be a newer head than the one the review read, so the watcher uses it only for a submitted review without that line. A comment without the line doesn't count. A newer review counts only from the authors whose markers the watcher [reads](#claim-a-head), so neither the pull request's author nor an outsider can hold the label.

The watcher also leaves the label alone, and says so on standard error, when the trusted branch's workflow passes the `prompts` check a contract below 44 for its `review` step, or none. Those older rules let a report need a maintainer without the maintainer line, so a missing line says nothing about the label. Read the review and set the label by hand.

When the watcher can't look for a newer review, or can't read or change the label, the posted review stays, the head counts as reviewed, and the watcher says on standard error which change is missing, so a person can make it. It doesn't try the label again until it reviews another head. `review` then exits with status 1. `watch --once` logs the failure, and the label alone doesn't change its exit status.

## The state directory

| Path | What it holds |
|---|---|
| `repository` | A Git repository that the watcher fetches into. Nothing checks it out. |
| `runs/RUN` | For each review, the `pull-request` input, the commits bundle, and the claim and review comments as the watcher sent them. The run's own repository is removed when the run ends. |
| `runner` | The runner's state, with each run's record and the agent's logs, as [the runner](../../factory/runner/README.md) describes. |
| `failed/HEAD` | How many times the run that reviews a head, or its claim, failed here. Delete it to try the head again. |
| `failed/HEAD-answer-ID` | How many times an update for the comment `ID` failed here. |

Give each watcher a state directory of its own. Two watchers that share one never write into each other's runs, because each creates its run folder before writing to it and takes the next name, `RUN-2` and up to `RUN-100`, when the folder exists. One of them can still fail a review when both fetch into `repository` at once.

## Tests

Run the watcher's tests with `cargo test --locked -p factory-pr-watch`. The unit tests cover the marker, each claim decision, and which reports count as newer. The command tests run the built watcher with stand-ins for `gh`, `runner`, `pr-dispatch`, and `contribution-review` and the real Git, on a repository that the test writes, so no test calls GitHub or starts an agent. They cover the label too: added, removed, already right, left alone for a head that moved, a newer review of the same head, or a trusted branch with an older contract, and refused by GitHub. They cover maintainers' comments: what reaches the review, and the review updated in place once, but not for an agent's or an older comment, or for the author's on a change to workflows. The comment at the top of [tests/watch.rs](../../factory/pr-watch/tests/watch.rs) explains how the watcher finds the stand-ins.
