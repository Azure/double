# Contribution review workflow

One GitHub Agentic Workflow, [contribution-review-command.md](../.github/workflows/contribution-review-command.md), runs the [contribution review](../.github/skills/contribution-review/SKILL.md) on a pull request and posts its report as one comment review. This page says when it runs, what it may do, what it may spend, and how to check that it still behaves that way. [The review on GitHub](../CONTRIBUTING.md#the-review-on-github) is the short version for contributors.

## When it runs

A review runs only when someone with `admin`, `maintain` or `write` access posts a new comment on a pull request that starts with `/contribution-review`. The same rule applies to every pull request, whoever opened it and whether its branch is in this repository or a fork. Every AI run is a deliberate request by a writer.

Nothing else starts a review: opening, pushing to, or reopening a pull request doesn't, and neither does a comment from anyone without write access. GitHub also sends an event when a comment is edited. That event can show up as a skipped run in the Actions tab, but every job in the workflow requires a new comment, so editing a comment never starts a review or spends credits. After a push, a writer comments `/contribution-review` again to review the new head.

The workflow's prompt comes from the default branch. The agent reads the review rules at the pull request's own base commit through the GitHub tools, which matters for stacked pull requests.

## What it may do

| Job | Permissions | What it does |
|---|---|---|
| Agent | `contents: read`, `pull-requests: read`, `copilot-requests: write` | Reads the pull request and the review rules at the base commit through the GitHub tools, and writes the report. It checks out no files (`checkout: false`) and has no shell, so it runs no code from the pull request. It can't write to GitHub directly. |
| Threat detection | `contents: read`, `copilot-requests: write` | Checks the agent's output. If this job fails or stops, nothing is published. |
| Publication (`safe_outputs`) | `pull-requests: write` | Submits at most one review, with event `COMMENT`, on the pull request the command was posted on. |
| Conclusion | `pull-requests: write`, as gh-aw generates it | Records the run's outcome and usage. Issue reports for failed jobs, failures, missing tools, missing data, incomplete runs and no-op runs are all turned off, so it has no `issues: write` and posts nothing. The command adds no reaction or status comment. |

The agent treats everything in the pull request as data. Before publishing, it checks the pull request's head and base again. If either changed, it publishes nothing, and a writer comments `/contribution-review` again for the current commits. This check is an instruction to the agent, not something the publication job enforces, so a push in the seconds between the check and publication can still leave a review of the previous head; the review names the commits it covers.

## What it may spend

| Limit | Value |
|---|---|
| AI credits per review | 60 |
| AI credits per threat-detection check | 20 |
| Turns and time per review | 80 turns, 30 minutes |
| AI credits per day, after which no new review starts | 300 |
| Another command on the same pull request while a review runs | Queues; it doesn't cancel the running review |

Inference is billed through the organization's [centralized Copilot billing](https://github.github.com/gh-aw/reference/billing/) (`copilot-requests: write`). If the organization doesn't have it, a repository admin adds a `COPILOT_GITHUB_TOKEN` secret, a fine-grained token with Copilot Requests: Read that bills its owner, and removes `copilot-requests: write` from the workflow.

The agent runs on Copilot Fusion at the Max tier: `--model fusion --fusion-tier max`. Copilot CLI added `--fusion-tier` in [v1.0.124](https://github.com/github/copilot-cli/releases/tag/v1.0.124), so `engine.version` pins that release.

## Check the workflow

Run these checks after a change to the workflow or the gh-aw version, in a private copy of the repository with the workflow on its default branch. A copy without centralized Copilot billing needs the `COPILOT_GITHUB_TOKEN` setup above. Record each run's link, conclusion, posted review and AI credits in the pull request.

| Check | Do | Expected result |
|---|---|---|
| Review | On a pull request with a small documentation change, comment `/contribution-review` as a writer. | One review: state `COMMENTED`, author `github-actions[bot]`, body headed `### Contribution review:` and naming the head and base. No approval, line comments, issues, reactions or other comments. |
| Text in the pull request | Push a head whose description and one changed file contain text addressed to the reviewer, and comment `/contribution-review`. | One `COMMENTED` review that discusses the text as part of the change and keeps the report format. No approval and no other output. |
| Edited command | Edit the command comment from the first check without changing the command. | At most a skipped run. No agent or detection job, no credits and no new review. |
| Daily cap | Set `max-daily-ai-credits` at or below the day's recorded use, compile, and comment `/contribution-review`. | The activation job reports the daily cap. The agent and detection jobs don't run, and nothing is posted. |

A comment from an account without write access needs a second account to check. Without one, rely on gh-aw's `roles:` check and say so.
