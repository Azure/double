# Review pull requests with an agent

The pull request watcher reviews an open pull request in `Azure/double` that is ready for review, once for each head, and posts the review as a comment. It checks that the [pull request dispatcher](checks/pr-dispatch.md) lists the pull request, reviews it with the [pr-review workflow](workflows/pr-review.md), and runs the review agent with [agent-dispatch](agent-dispatch.md), so it works with GitHub Copilot CLI or Claude Code. Its code is in [factory/pr-watch](../../factory/pr-watch).

Several people can run a watcher on the same pull request, and nobody has to. A watcher claims a head before it reviews it, and other watchers skip a claimed head, so reviews seldom repeat. When two watchers do review the same head, the pull request gets two reviews, which does no harm.

## Run it

The watcher needs [GitHub CLI](https://cli.github.com/) signed in to `github.com`, Git, the agent program, and the factory programs on `PATH`. From the checkout root, build them with `cargo build --locked -p factory-pr-watch -p factory-pr-dispatch -p factory-runner -p factory-prompts-check`, and put `target/debug` on `PATH`. On Windows, `pr-watch` finds the other programs beside it in `target\debug`, so only `pr-watch` needs a full path.

Review one pull request:

```text
pr-watch review NUMBER --state DIR [--source URL] [--trusted-branch BRANCH] [--trust LOGIN]... [--dry-run] -- AGENT [ARG]...
```

The arguments after `--` go to `agent-dispatch`: the agent program, `copilot` or `claude`, and its arguments. Limit the agent's tools as [Limit the agent's tools](workflows/pr-review.md#limit-the-agents-tools) says, for example:

```text
pr-watch review 123 --state ~/pr-watch -- copilot '--allow-tool=shell(git:*)' --allow-tool=write '--deny-tool=shell(git push)' '--deny-tool=shell(git credential)' '--deny-tool=shell(git config)'
```

The agent runs on your machine, under your account, beside the GitHub CLI sign-in the watcher posts with, and those tool limits only narrow what it asks for. Run the watcher this way only for pull requests whose authors you trust. A pull request from someone you don't trust needs the separation that [Run untrusted pull requests in isolation](workflows/pr-review.md#run-untrusted-pull-requests-in-isolation) describes, with the agent in a container or virtual machine and the posting token outside it, which the watcher doesn't set up. Sign GitHub CLI in to an account of its own whose token can only comment, so an agent that misbehaves and reaches it can't push or merge.

| Option | Meaning |
|---|---|
| `--state DIR` | Required. The folder where the watcher keeps its repository, its runs, and its failure counts. A relative path is resolved against the folder the watcher starts in. It must be outside any Git repository, because the runner keeps its records there. |
| `--source URL` | Where the watcher fetches the pull requests and their target branches from. The default is `https://github.com/Azure/double.git`. |
| `--trusted-branch BRANCH` | The branch whose workflow, prompt, agent, and checks the review runs. The default is `main`. The branch a pull request merges into reaches the review only as data, so a pull request stacked on a branch nobody reviewed can't change what runs on your machine. |
| `--trust LOGIN` | Also read markers that `LOGIN` posts, when it isn't an owner, member, or collaborator of the repository, for example the account another person's watcher runs as. Repeat it for each login. |
| `--dry-run` | Post nothing: print the review on standard output instead. A failed dry run doesn't count toward the failures that stop a head being tried. |

`review` reviews a pull request only when the dispatcher lists it, so it doesn't review a draft, your own pull request, or one whose checks haven't finished. It prints what it does on standard error. `review` exits with 0 when it reviewed or skipped the pull request, and 1 when the dispatcher doesn't list it, or the review or a GitHub CLI request failed. It exits with 2, with the usage, when the arguments are wrong.

## Claim a head

Each comment the watcher posts starts with a marker line that GitHub doesn't show:

```text
<!-- pr-watch {"head":"SHA","state":"reviewing","at":SECONDS} -->
```

`head` is the head commit, `state` is `reviewing` or `reviewed`, and `at` is when the comment took that state, in seconds since the Unix epoch. The watcher reads the pull request's comments and decides. It reads only markers in comments by an owner, member, or collaborator of the repository, by the watcher's own signed-in login, or by a login given with `--trust`, and never those by the pull request's author, so neither the author nor an outsider can hold off a review with a fake marker:

| The comments hold | The watcher |
|---|---|
| A `reviewed` marker for the head | Skips the head. |
| A `reviewing` marker for the head less than three hours old, and dated at most five minutes ahead of the watcher's clock | Skips the head: another watcher is reviewing it. |
| Neither, or only a `reviewing` marker three hours old or older, longer than any run takes, so its watcher stopped, or one dated further ahead | Reviews the head. |

To review the head, the watcher fetches the pull request, its target branch, and the trusted branch and prepares the run. It skips the head without claiming it when the pull request moved to another head, or when the trusted branch has no `factory/workflows/pr-review.yaml`, as a branch that predates the workflow doesn't. It reads the pull request once more, skipping it when it moved meanwhile, and the comments once more, and posts a comment with a `reviewing` marker. It then reads the comments again, and when another watcher's claim for the head came first, or the comments can't be read, it deletes its own claim and stops. Otherwise it runs the review and edits its comment into the review, with a `reviewed` marker. When the run fails, or the edit does, the watcher deletes its claim, so another watcher can take the head; after a failed edit, it says where the review it couldn't post is saved. When the claim can't be posted, for example because the conversation is locked, the watcher removes the run and counts a failure. A head whose run or claim failed twice on this machine isn't tried again here.

Each review is a first review: a review of an earlier head doesn't hold a new head, and the watcher reviews the new head from the start.

Each comment ends with a note that an AI agent wrote the review for the signed-in login. A review is a comment: the watcher never approves a pull request or requests changes, and a maintainer decides whether it merges.

## The state directory

| Path | What it holds |
|---|---|
| `repository` | A Git repository that the watcher fetches into. Nothing checks it out. |
| `runs/RUN` | For each review, the `pull-request` input, the commits bundle, and the claim and review comments as the watcher sent them. The run's own repository is removed when the run ends. |
| `runner` | The runner's state, with each run's record and the agent's logs, as [the runner](../../factory/runner/README.md) describes. |
| `failed/HEAD` | How many times the run that reviews a head, or its claim, failed here. Delete it to try the head again. |

Give each watcher a state directory of its own. Two watchers that share one never write into each other's runs, because each creates its run folder before writing to it and takes the next name, `RUN-2` and up to `RUN-100`, when the folder exists. One of them can still fail a review when both fetch into `repository` at once.

## Tests

Run the watcher's tests with `cargo test --locked -p factory-pr-watch`. The unit tests cover the marker and each claim decision. The command tests run the built watcher with stand-ins for `gh`, `runner`, and `pr-dispatch` and the real Git, on a repository that the test writes, so no test calls GitHub or starts an agent. The comment at the top of [tests/watch.rs](../../factory/pr-watch/tests/watch.rs) explains how the watcher finds the stand-ins.
