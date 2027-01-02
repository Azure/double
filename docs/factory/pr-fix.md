# Keep your pull requests passing and answered

The pull request fixer watches your own open pull requests in `Azure/double` and logs what each one needs to keep passing CI and answer its reviews. It reruns jobs that failed on infrastructure itself. Its code is in [factory/pr-fix](../../factory/pr-fix).

The fixer never approves or merges. Approvals and merges stay with the maintainers and the [pull request watcher](pr-watch.md).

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

For any work, the fixer waits until the pull request has gone 20 minutes without a commit, or a comment or review by a trusted author, so it doesn't race you or another agent. Then it logs that the pull request needs a fix at its head.

## Infrastructure failures

Some jobs fail because of the network or the runner, not the change. Before the fixer counts a failed check, it reads the workflow run in the check's link. When every failed job in that run's log, from `gh run view RUN --log-failed`, has one of these lines, the fixer reruns the run's failed jobs with `gh run rerun RUN --failed` and counts none of its checks: `Status code: 429`, `All mirrors were tried`, `Usable URL not found`, `Failed to download metadata`, `Cannot download Packages`, and `failed to write` or `could not write` with `os error 2` on the same line. A run whose checks were only cancelled is rerun without reading its log.

The fixer reruns a run only once it ends, and twice at most: a run on its third attempt that fails on infrastructure again is left to a person, and the fixer logs so. A check whose link names no workflow run, such as an external status, and a run with a job that failed another way, count as failed. The fixer reruns the runs that failed on infrastructure even when another check of the pull request failed another way.

## The loop stays cheap

The fixer's loop never calls a model, so its memory doesn't grow while it runs. Each look reads the pull requests, checks, and runs from GitHub again. Between looks, the fixer keeps only the last line it logged about each open pull request, so a look that finds nothing new logs nothing, and it forgets a pull request once it's closed or merged. Keep it that way: a change that gives the loop a model, or carries what one look read into the next, doesn't belong in the fixer.

## Run it

The fixer needs [GitHub CLI](https://cli.github.com/) signed in to `github.com` as the author of the pull requests. Build it with `cargo build --locked -p factory-pr-fix`, and run it:

```text
pr-fix watch [--skip NUMBER]... [--dry-run] [--once] [--interval SECONDS]
```

| Option | Meaning |
|---|---|
| `--skip NUMBER` | A pull request to leave alone. Give it once for each. |
| `--dry-run` | Log the reruns the fixer would start, and start none. |
| `--once` | Look once, then exit. It fails when the pull requests can't be read. |
| `--interval SECONDS` | How long to wait between looks, 300 by default and 30 at least. Each wait adds a random tenth of it. |

The fixer logs one line for each pull request when what it found or did changes.

## Limits

- The 20 quiet minutes start at the latest commit's date, or a trusted author's comment or review. A push of an older commit doesn't restart them.
- The fixer reads the latest 100 comments and the latest 100 reviews of each pull request. An older report that no later one replaced isn't read.

## Test it

Run the tests with `cargo test --locked -p factory-pr-fix`. They run the built fixer with a stand-in for `gh`, so no test calls GitHub. The comment at the top of [tests/fix.rs](../../factory/pr-fix/tests/fix.rs) explains how the fixer finds the stand-in.
