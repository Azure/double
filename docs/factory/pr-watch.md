# Review pull requests as they become ready

The pull request watcher reviews open pull requests in `Azure/double` whose checks pass, posts each review as a comment, and labels the pull request when the review needs a maintainer. It skips already reviewed heads unless new maintainer discussion calls for a refresh of its own review. It finds the pull requests with the [pull request dispatcher](checks/pr-dispatch.md), reviews each with the [pr-review workflow](workflows/pr-review.md), and runs the review agent with [agent-dispatch](agent-dispatch.md), so it works with GitHub Copilot CLI or Claude Code. Its code is in [factory/pr-watch](../../factory/pr-watch).

Several people can run a watcher at the same time, and nobody has to. A watcher claims a head before it reviews it, and other watchers skip a claimed head. It also skips a head that a person or another tool reviewed, and reviews the pull request again after a push. Reviews seldom repeat this way. When two reviews of the same head are posted at the same moment, the pull request gets both, which does no harm.

## Start it from a checkout

From the root of a checkout of `main`, start the watcher with GitHub Copilot CLI, or give `claude` for Claude Code:

```console
cargo xtask watch pr-watch copilot
```

The task builds the factory programs and starts `pr-watch watch`. [cargo xtask watch](../xtask.md#cargo-xtask-watch) describes it.

Start the watcher this way or directly in a terminal, not by asking an agent session to run it. The watcher and its review agents never ask a question, but a session around them can turn a question in a posted review into one for you.

The task passes no arguments to the agent program. To give it a model or an effort, or to use other options of the watcher, [run it](#run-it) yourself. That section also says which account to sign GitHub CLI in to, and whose pull requests the watcher reviews.

## Run it

The watcher needs [GitHub CLI](https://cli.github.com/) signed in to `github.com`, Git (2.40 or later for re-reviews), the agent program, and the factory programs on `PATH`. Claude Code must be [version 2.1.248 or later](agent-dispatch/claude.md#steps-that-only-read). From the checkout root, build them with `cargo build --locked -p factory-pr-watch -p factory-pr-dispatch -p factory-runner -p factory-prompts-check -p factory-contribution-review-check`, and put `target/debug` on `PATH`. On Windows, `pr-watch` finds the other programs beside it in `target\debug`, so only `pr-watch` needs a full path. Build them together: before it claims a head, the watcher asks `agent-dispatch` whether it [supports steps that only read](agent-dispatch.md#steps-that-only-read), and it reviews nothing with one that doesn't.

Review one pull request:

```text
pr-watch review NUMBER --state DIR [--source URL] [--trust LOGIN]... [--dry-run] -- AGENT [ARG]...
```

Watch for pull requests and review each as it becomes ready:

```text
pr-watch watch --state DIR [--source URL] [--trust LOGIN]... [--dry-run] [--once] [--interval SECONDS] [--wait SECONDS] -- AGENT [ARG]...
```

The arguments after `--` go to `agent-dispatch`: the agent program, `copilot` or `claude`, and its arguments. The review agent [only reads and searches files](workflows/pr-review.md#limit-the-agents-tools), and `agent-dispatch` sets what it may use, so the only arguments for the agent program are a model and an effort, `--model` and `--effort`, for example:

```text
pr-watch watch --state ~/pr-watch -- copilot --model MODEL
```

The [options of `agent-dispatch`](agent-dispatch.md#run-it), such as `--program`, go before them. The watcher refuses any other argument, such as `--allow-tool`, so remove those from a saved command or a scheduled task.

The watcher makes every Git and GitHub call itself: it writes the diff, the changed files, and the commits to text files for the agent, and it posts the report from the agent's reply. The agent program still runs on your machine, under your account. Run the watcher this way only for pull requests whose authors you trust. `review` runs for the pull request you name, so name only one whose author you trust. `watch` reviews only the pull requests of the repository's owners, members, and collaborators, as GitHub reports the author's association, and of logins given with `--trust`, and logs and skips the rest. A pull request from someone you don't trust needs the separation that [Run untrusted pull requests in isolation](workflows/pr-review.md#run-untrusted-pull-requests-in-isolation) describes, with the agent in a container or virtual machine and the posting token outside it, which the watcher doesn't set up. Sign GitHub CLI in to an account of its own that has the triage role on the repository and no more, with a fine-grained token whose only write permission is `Pull requests` on `Azure/double`. That permission covers comments and labels, and also other changes to a pull request, such as closing it. Neither the token nor the role can push or merge, so an agent that misbehaves and reaches the token can't either. [Set the label](#set-the-label) says what the watcher does without the triage role. The watcher never approves workflow runs that wait for a maintainer. [Approve waiting workflow runs](../../.github/skills/contribution-review/SKILL.md#approve-waiting-workflow-runs) says who approves and records them. The watcher doesn't add the `modifies workflows` label either. When its review has the workflow warning, a maintainer adds it, as [the contribution review skill](../../.github/skills/contribution-review/SKILL.md#set-the-label) says.

| Option | Meaning |
|---|---|
| `--state DIR` | Required. The folder where the watcher keeps its repository, its runs, and its failure counts. A relative path is resolved against the folder the watcher starts in. It must be outside any Git repository, because the runner keeps its records there. |
| `--source URL` | Where the watcher fetches the pull requests, their target branches, and `main`, the trusted branch, from. The default is `https://github.com/Azure/double.git`. Name another repository only if you trust its `main`, because the review runs that branch's workflow and checks. When that branch's workflow passes a contract below 44, the watcher posts the review and [leaves the label alone](#set-the-label). |
| `--trust LOGIN` | Also trust `LOGIN` when it isn't an owner, member, or collaborator of the repository: read the markers and reviews it posts, for example as the account another person's watcher runs as, and have `watch` review its pull requests. Repeat it for each login. |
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
$arguments = "/c `"`"$watch`" watch --once --state `"$state`" -- copilot >> `"$state\watch.log`" 2>&1`""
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

`head` is the head commit, `state` is `reviewing` or `reviewed`, and `at` is when the comment took that state, in seconds since the Unix epoch. A `reviewed` marker also has `base`, the commit where the head left the target branch, which the review compared it with. The watcher writes both `answered`, the creation time of the newest eligible issue comment it delivers, and `answered_reviews`, the submission time of the newest eligible review it delivers. Each cutoff is a GitHub UTC timestamp or `""` when the watcher delivers nothing from that stream. With an empty cutoff, every eligible entry in that stream counts as newer. Older markers with only `answered` use it for both cutoffs. Markers with neither field use the time the watcher posts the review for both.

For each ready pull request, the watcher reads the comments and the submitted GitHub reviews and decides. It reads only those by an owner, member, or collaborator of the repository, by the watcher's own signed-in login, or by a login given with `--trust`, and never those by the pull request's author, so neither the author nor an outsider can hold off a review with a fake marker or review:

| The comments and reviews hold | The watcher |
|---|---|
| A `reviewed` marker for the head from the signed-in login, with a fitting base and a maintainer entry strictly newer than its stream's cutoff | Runs the review again and edits the existing comment without posting a claim. |
| Any other `reviewed` marker for the head | Skips the head when the marker's base still fits. A marker without a base, which an older watcher wrote, takes the one its report names. |
| A contribution report of the head, in a comment or a submitted review, whoever posted it | Skips the head when the report's base still fits. The report's `Reviewed head` line must name the full head and base, as [Set the label](#set-the-label) describes. A report in a dismissed review doesn't count. |
| A submitted review of the head without such a report, which approved it or requested changes | `watch` skips the head, and `review` reviews it. A review that only comments, a draft review, and a dismissed one don't count. |
| A `reviewing` marker for the head less than three hours old, and dated at most five minutes ahead of the watcher's clock | Skips the head: another watcher is reviewing it. |
| None of these, or only a `reviewing` marker three hours old or older, longer than any run takes, so its watcher stopped, or one dated further ahead | Reviews the head. |

A base fits when the head left it at the same commit where it left the target branch, so a report can name that commit or a later tip of the branch. When the pull request moved to another target branch, or its target branch was rewritten, the change to review can be another one with the same head. Such a report's base doesn't fit, and neither does one that GitHub doesn't know, so the watcher reviews the head again. It asks GitHub to compare the commits only when a review names a base, and a comparison that fails ends that look at the pull request with an error.

Maintainer discussion comes from owners, members, and collaborators, excluding the pull request's author and the signed-in watcher. `--trust` doesn't add maintainers. Discussion includes issue comments by creation time and nonempty submitted review bodies by submission time. It leaves out claims, contribution reports, draft reviews, and inline review comments.

For a refresh, the watcher records its review comment's `updated_at` and body from the comments list that supplies the review inputs. It checks that both still match when it confirms the refresh during preparation and again just before editing the comment, after it checks the head. If either changes or the comment is missing, the watcher logs the skip on standard error and leaves the comment and label alone. If a list read fails, the watcher reports the error. Neither case counts as a failed review. After a successful refresh edit, the watcher [reconciles the label](#set-the-label). A failed refresh run or edit leaves the existing review in place and counts toward the two-failure limit. A dry run prints the review without posting it or counting a failure.

The comments and submitted reviews list reads are not atomic. Reading one stream later does not advance the other stream's cutoff, so a missed entry newer than its own cutoff triggers a later refresh. The watcher reads each list page by page. Deleting a comment between page reads can move another comment onto a page the watcher has already read, so a later cutoff can hide the missed comment. An entry created in the same GitHub second as its stream's cutoff, after the watcher reads that stream, does not trigger a refresh. It appears in the next refresh's discussion. A concurrent refresh by the same login between the comments re-read and the edit can still overwrite a newer edit.

A head that a person decided on without a report still needs one before it [merges](../../CONTRIBUTING.md#how-a-pull-request-merges), and its label stays as it was. Run `pr-watch review NUMBER` to get both.

Before it claims a head, `watch` waits a random time and reads the comments and reviews again, so watchers that saw the head at the same moment seldom claim it together. It then fetches the pull request, its target branch, and the trusted branch, `main`, and prepares the run. The workflow, prompt, agent, checks, and rules always come from `main` of the repository that `--source` names, and no option selects another branch. The branch a pull request merges into reaches the review only as data. It skips the head without claiming it when the pull request moved to another head, or when the trusted branch has no `factory/workflows/pr-review.yaml`, as a branch that predates the workflow doesn't, or has one whose review step isn't `read_only` or doesn't take the files the watcher prepares. It reads the dispatcher's list and the pull request once more, skipping the head when the list no longer has it with the same checks, `watch` no longer trusts its author or can't tell, or the pull request moved meanwhile, and the comments and reviews once more, and posts a comment with a `reviewing` marker. It then reads them again, and when another watcher's claim or anyone's review of the head came first, or they can't be read, it deletes its own claim and stops.

Otherwise it runs the review and reads the head, the comments, and the reviews again before editing its comment into the review with a `reviewed` marker. When the head moved, the watcher deletes its claim, logs both heads, and skips; the next look can review the new head. When someone else posted a contribution report of the head during the run, the watcher deletes its claim, logs that, and posts nothing. A decision without a report doesn't stop it then, because merging needs the report. When it can't read the head, the comments, or the reviews, it deletes its claim and reports the error, so a later look can retry. None of these cases counts as a failed review. When deletion fails, the watcher logs the failure, and the claim can hold off reviews of that head until it is three hours old. A push between those reads and the edit can still leave a stale review, and a review posted then can still leave two. A dry run prints the review without claiming or reading anything again after the run. When the run fails, or the edit does, the watcher deletes its claim, so another watcher can take the head; after a failed edit, it says where the review it couldn't post is saved. When the claim can't be posted, for example because the conversation is locked, the watcher removes the run and counts a failure. The watcher stops trying a head after two failures on this machine, counting failed review runs, claim posts, and refresh edits.

When the comments and reviews hold a `reviewed` marker for another head or a contribution report of one, or one of this head whose base no longer fits, the one created last is the earlier review, whoever posted it, and the watcher runs a re-review. An approval or a request for changes without a report leaves nothing to check, so it isn't an earlier review. It fetches the earlier head, writes what changed since then to the `fix` input, and reports which files the fix changed with the [contribution-review check](checks/contribution-review.md#review-a-fix). The watcher passes the target branch's tip to the check as `--base` and the earlier base as `--since-base`. The check compares the earlier change, from the earlier base to the earlier head, with the current change, from the current head's merge base with the target branch to the head. The watcher puts the earlier head, its base, the earlier review, and that report in the `pull-request` input. The earlier base is the one the earlier review's report names, when that commit is in the earlier head's history, so a target branch that was force-pushed since, as a stacked pull request's lower branch is, doesn't move it, and otherwise where the earlier head left the target branch. An earlier review of this same head whose base isn't in its history gives nothing to compare, so the watcher runs a first review. When the earlier head can't be fetched or checked, for example because a force push removed it or Git is older than 2.40, the watcher logs why and runs a first review.

Each comment ends with a note that an AI agent wrote the review for the signed-in login. A review is a comment: the watcher never approves a pull request or requests changes, and a maintainer decides whether it merges.

## Set the label

After it posts a review, the watcher sets the pull request's `needs human review` label, as [the contribution review skill](../../.github/skills/contribution-review/SKILL.md#set-the-label) says: it adds the label when the review has the maintainer line, and removes it otherwise. When the label is already right, it changes nothing. Otherwise, just before it changes the label, it looks for a newer review of the same head and then reads the head. When it finds a newer review, the watcher leaves the label alone, because whoever posted that review sets it. When the head moved, it also leaves the label alone, because the review of the new head sets it. When `watch` skips the new head because a person decided on it, the label stays until `pr-watch review NUMBER` runs. GitHub can't tie a label change to a head or a review, so a push or a review in the moment between those reads and the change can leave the older review's label until the next review.

After a refresh edit, the watcher also checks its own comment in the comments list before changing the label. If the comment is missing or its listed `updated_at` is strictly newer than the time GitHub returns for this refresh edit, the watcher leaves the label alone and says why on standard error. The posted review stays and the skip does not count as a failure. An older listed timestamp does not block the label change.

A newer review is a comment or a submitted GitHub review that has a report of this head, and that was posted at or after the time GitHub gives for the watcher's review. A comment counts from when it was created, so editing an older review doesn't make it newer. Another watcher's review counts from its last edit, because a watcher edits its claim into the review. The `### Contribution review:` heading must be the first `#` heading that starts its line. Other text can come first. The `Reviewed head` line under that heading, at the start of a paragraph, says which head the report is of. It must name the full SHA of the head and of the base, and a report without it doesn't count. The watcher passes over a heading or a line in a code block, a block quote, a list, or an HTML block such as a comment, so text that a report quotes or hides doesn't count. GitHub also records the commit that a review was submitted on, but that can be a newer head than the one the review read, so the watcher never takes a report's head from it. A report in a dismissed review doesn't count either. A newer review counts only from the authors whose markers the watcher [reads](#claim-a-head), so neither the pull request's author nor an outsider can hold the label.

The watcher also leaves the label alone, and says so on standard error, when the trusted branch's workflow passes the `prompts` check a contract below 44 for its `review` step, or none. Those older rules let a report need a maintainer without the maintainer line, so a missing line says nothing about the label. Read the review and set the label by hand.

When label reconciliation fails because the watcher can't look for a newer review or can't read or change the label, the posted review stays and the head counts as reviewed. The watcher says on standard error which change is missing, so a person can make it. On a label reconciliation failure, `review` exits with status 1, while `watch --once` logs the failure without changing its exit status. The watcher tries the label again after it posts another review, including a successful refresh of the same head.

## The state directory

| Path | What it holds |
|---|---|
| `repository` | A Git repository that the watcher fetches into. Nothing checks it out. |
| `runs/RUN` | For each review, the `pull-request` input, the text files it prepared for the agent, and the claim and review comments as the watcher sent them. The run's own repository is removed when the run ends. |
| `runner` | The runner's state, with each run's record and the agent's logs, as [the runner](../../factory/runner/README.md) describes. |
| `failed/HEAD` | The count of failed review runs, claim posts, and refresh edits for this head. Delete it to try the head again. |

Give each watcher a state directory of its own. Two watchers that share one never write into each other's runs, because each creates its run folder before writing to it and takes the next name, `RUN-2` and up to `RUN-100`, when the folder exists. One of them can still fail a review when both fetch into `repository` at once.

## Tests

Run the watcher's tests with `cargo test --locked -p factory-pr-watch`. The unit tests cover the marker, each claim decision, which reviews by other people count, and which reports count as newer. The command tests run the built watcher with stand-ins for `gh`, `runner`, `pr-dispatch`, and `contribution-review` and the real Git, on a repository that the test writes, so no test calls GitHub or starts an agent. They cover the prepared files, a head that someone else reviewed before the watcher looks, one reviewed during the run, and one reviewed against another base. They cover the label too: added, removed, already right, left alone for a head that moved, a newer review of the same head, or a trusted branch with an older contract, and refused by GitHub. The discussion refresh tests cover the per-stream cutoffs and a comment that changes during the run. The comment at the top of [tests/watch.rs](../../factory/pr-watch/tests/watch.rs) explains how the watcher finds the stand-ins.
