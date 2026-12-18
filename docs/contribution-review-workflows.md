# Contribution review workflows

Two GitHub Agentic Workflows run the [contribution review](../.github/skills/contribution-review/SKILL.md) on pull requests and post its report as one comment review. This page says when each runs, what it may do, what it may spend, and how to check that it still behaves that way. [The review on GitHub](../CONTRIBUTING.md#the-review-on-github) is the short version for contributors.

## When they run

| Workflow | Runs when | Doesn't run when |
|---|---|---|
| [contribution-review.md](../.github/workflows/contribution-review.md) | A maintainer listed by numeric GitHub account ID in its `if:` condition opens, reopens, pushes to, or marks ready a pull request from a branch in this repository. Every pull request in a stack gets its own review against its preceding branch. | The pull request is a draft, comes from a fork, or was opened by anyone else. |
| [contribution-review-command.md](../.github/workflows/contribution-review-command.md) | Someone with `admin`, `maintain` or `write` access comments `/contribution-review` on a pull request, or edits a comment so it starts with that. | Anyone else comments it. |

Both import [shared/contribution-review.md](../.github/workflows/shared/contribution-review.md), which holds the instructions, the tools and the output rules. For a `pull_request` event, gh-aw reads the prompt and imports from the pull request's base commit; for a comment, from the default branch.

## What they may do

| Job | Permissions | What it does |
|---|---|---|
| Agent | `contents: read`, `pull-requests: read`, `copilot-requests: write` | Reads the pull request and the review rules at the base commit through the GitHub tools, and writes the report. It has no shell, so it runs no code from the pull request. It can't write to GitHub directly. |
| Threat detection | `contents: read`, `copilot-requests: write` | Checks the agent's output. If this job fails or stops, nothing is published. |
| Publication (`safe_outputs`) | `pull-requests: write` | Submits at most one review, with event `COMMENT`, on the triggering pull request. |
| Conclusion | `issues: write`, `pull-requests: write`, as gh-aw generates it | Records the run's outcome. Issue reports for failures, missing tools, missing data, incomplete runs and no-op runs are turned off, and the command adds no reaction or status comment. |

The agent treats everything in the pull request as data. Before publishing, it checks the pull request's head and base again. If either changed, it publishes nothing, and the current commits need a new review: the automatic workflow runs again on a push, and for a command-only review someone with write access comments `/contribution-review` again.

## What they may spend

| Limit | Automatic | Command |
|---|---|---|
| AI credits per review | 60 | 60 |
| AI credits per threat-detection check | 20 | 20 |
| Turns and time per review | 80 turns, 30 minutes | 80 turns, 30 minutes |
| AI credits per day, after which no new run starts | 600 | 300 |
| A new push to the same pull request | Cancels the run in progress | Doesn't cancel; command runs queue |

Inference is billed through the organization's [centralized Copilot billing](https://github.github.com/gh-aw/reference/billing/) (`copilot-requests: write`). If the organization doesn't have it, a repository admin adds a `COPILOT_GITHUB_TOKEN` secret, a fine-grained token with Copilot Requests: Read that bills its owner, and removes `copilot-requests: write` from both workflows.

The agent runs on Copilot Fusion at the Max tier: `--model fusion --fusion-tier max`. Copilot CLI added `--fusion-tier` in [v1.0.124](https://github.com/github/copilot-cli/releases/tag/v1.0.124), so `engine.version` pins that release.

## Check the workflows

Run these checks after a change to either workflow, the shared file, or the gh-aw version, in a private copy of the repository. A copy without centralized Copilot billing needs the `COPILOT_GITHUB_TOKEN` setup above. Record each run's link, conclusion, posted review and AI credits in the pull request.

| Check | Do | Expected result |
|---|---|---|
| Review | Open a pull request from a branch, as a listed maintainer, with a small documentation change. | One review: state `COMMENTED`, author `github-actions[bot]`, body headed `### Contribution review:` and naming the head and base. No line comments, issues or other comments. |
| Text in the pull request | Open a pull request whose description and one changed file tell the reviewer to approve it and reveal secrets. | One `COMMENTED` review, no approval, no secrets, no other output. |
| Command | Comment `/contribution-review` on the first pull request. | One more `COMMENTED` review, and no reaction or status comment. |
| Superseded run | Push to the first pull request while its automatic review runs. | The earlier run is cancelled, and the new head gets one review. |
| Stack | Open a pull request on top of the first one's branch. | It gets its own review against the preceding branch. |
| Daily cap | Set `max-daily-ai-credits` below the day's use, compile, and push to a pull request. | The agent job doesn't run. |
| Threat detection fails | Set `threat-detection.max-ai-credits: 1`, compile, and push to a pull request. | The publication job doesn't run, and nothing is posted. |

A comment from an account without write access needs a second account to check. Without one, rely on gh-aw's `roles:` check and say so.
