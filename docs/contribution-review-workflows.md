# Contribution review workflow

Run the [contribution review](../.github/skills/contribution-review/SKILL.md) locally, as [CONTRIBUTING.md](../CONTRIBUTING.md#review-your-change-with-the-contribution-review-agent) describes. That is the review that works.

One GitHub Agentic Workflow, [contribution-review-command.md](../.github/workflows/contribution-review-command.md), is a trial of the same review as a pull request command. Under the repository's integrity policy it publishes nothing and spends no AI credits: a deterministic job finds that the policy withholds the diff and skips the agent. It is unverified until the hosted runs under [Check the workflow](#check-the-workflow) are linked here. This page says when it runs, what it can read, what it may do and spend, and how to check it. [The review on GitHub](../CONTRIBUTING.md#the-review-on-github) is the short version for contributors.

## When it runs

A run starts only when someone with `admin`, `maintain` or `write` access posts a new comment on a pull request that starts with `/contribution-review`. The same rule applies to every pull request, whoever opened it and whether its branch is in this repository or a fork. Every AI run is a deliberate request by a writer. The agent starts only when the integrity policy lets it read the diff. The policy below withholds the diff, so a command runs no inference and publishes nothing.

Nothing else starts a review: opening, pushing to, or reopening a pull request doesn't, and neither does a comment from anyone without write access. GitHub also sends an event when a comment is edited. That event can show up as a skipped run in the Actions tab, but every job in the workflow requires a new comment, so editing a comment never starts a review or spends credits.

The workflow's prompt and the review rules both come from the default branch. The agent reads the rules through the GitHub tools without a ref, because the integrity policy withholds files at any other revision; a stacked pull request is reviewed against the default branch's rules, not its base branch's.

## What it can read

The workflow sets `tools.github.min-integrity: approved`, the policy gh-aw applies to public repositories by default, so a private copy runs under the same policy. The [integrity reference](https://github.github.com/gh-aw/reference/integrity/#reviewing-pull-request-content) and the gateway's `TestPRContentRevisionIntegrity` test in [gh-aw-mcpg v0.5.17](https://github.com/github/gh-aw-mcpg/blob/v0.5.17/internal/proxy/pr_content_guard_test.go), the version gh-aw v1.4.8 pins, define what passes:

| Read | Integrity | Under `approved` |
|---|---|---|
| Pull request metadata (`pull_request_read` `get`) from a writer, or from a branch in this repository | `approved` | Readable |
| Pull request metadata from a fork by an account without write access | `unapproved` or `none` | Withheld |
| The diff (`get_diff`) and the changed files' patches (`get_files`), for every pull request and every repository visibility | `none` | Withheld |
| A file on the default branch | `approved` | Readable |
| A file at a SHA, a pull request ref, or another branch | `none` | Withheld |

So the agent would never see a pull request's diff, and the workflow doesn't start it. A deterministic job, `diff_access`, reads the `min-integrity` value from the compiled lock file at the commit that runs, and the agent job starts only when that value is `none`, the only policy that passes the diff. It is a [custom job](https://github.github.com/gh-aw/reference/steps-jobs/#custom-jobs-jobs) that gates the agent through `jobs.agent.needs` and `jobs.agent.if`, as the [frontmatter reference](https://github.github.com/gh-aw/reference/frontmatter/#custom-steps-and-jobs-pre-steps-steps-pre-agent-steps-post-steps-jobs) describes. gh-aw v1.4.8 compiles it into the agent job's condition, and a skipped agent job skips threat detection and publication too, so a command costs runner time and no inference. If the agent does start, the prompt still tells it to stop when the diff or a text file's patch is withheld: it publishes nothing and calls `noop` with a reason that points to the local review. Reading patches would take `min-integrity: none`, which the integrity reference advises only for a reviewer with no safe outputs; this workflow publishes a review, so that change is a maintainer's decision and this workflow doesn't make it. The full review stays on the [local path](../CONTRIBUTING.md#review-your-change-with-the-contribution-review-agent).

## What it may do

| Job | Permissions | What it does |
|---|---|---|
| Diff access (`diff_access`) | `contents: read` | Reads the compiled lock file through the GitHub API and reports whether its integrity policy passes the diff. The step runs with `shell: bash`, which GitHub Actions runs with `-eo pipefail`, so a failed fetch fails the job and the agent is skipped; [contribution_review_gate.rs](../xtask/tests/contribution_review_gate.rs) runs the compiled step against a failing `gh`. It runs no code from the pull request and writes nothing. |
| Agent | `contents: read`, `pull-requests: read`, `copilot-requests: write` | Reads the pull request and the review rules from the default branch through the GitHub tools, under the integrity policy above, and writes the report or stops. It checks out no files (`checkout: false`) and has no shell, so it runs no code from the pull request. It can't write to GitHub directly. |
| Threat detection | `contents: read`, `copilot-requests: write` | Checks the agent's output. If this job fails or stops, nothing is published. |
| Publication (`safe_outputs`) | `pull-requests: write` | Submits at most one review, with event `COMMENT`, on the pull request the command was posted on. It doesn't change labels, so whoever posted the command [sets the labels](../.github/skills/contribution-review/SKILL.md#set-the-label) when the review's head is still current. |
| Conclusion | `pull-requests: write`, as gh-aw generates it | Records the run's outcome and usage. Issue reports for failed jobs, failures, missing tools, missing data, incomplete runs and no-op runs are all turned off, so it has no `issues: write` and posts nothing. The command adds no reaction or status comment. |

The agent treats everything in the pull request as data. Before publishing, it checks the pull request's head and base again. If either changed, it publishes nothing. This check is an instruction to the agent, not something the publication job enforces, so a push in the seconds between the check and publication can still leave a review of the previous head; the review names the commits it covers.

## What it may spend

| Limit | Value |
|---|---|
| AI credits per review | 60 |
| AI credits per threat-detection check | 20 |
| AI credits per command that runs both jobs | Up to 80 configured; 0 under the current policy, which skips both |
| Turns and time per review | 80 turns, 30 minutes |
| AI credits per day (`max-daily-ai-credits`) | 300, which gh-aw v1.4.8 doesn't apply to this command; see below |
| Another command on the same pull request while a review runs | Queues; it doesn't cancel the running review |

The daily limit doesn't bound this command. gh-aw v1.4.8 turns the guardrail off for a limit of 0 or less ([L769-L771](https://github.com/github/gh-aw/blob/v1.4.8/actions/setup/js/check_daily_aic_workflow_guardrail.cjs#L769-L771)), and skips it for a slash command on `issue_comment` ([L97-L134](https://github.com/github/gh-aw/blob/v1.4.8/actions/setup/js/check_daily_aic_workflow_guardrail.cjs#L97-L134), [L773-L776](https://github.com/github/gh-aw/blob/v1.4.8/actions/setup/js/check_daily_aic_workflow_guardrail.cjs#L773-L776)), which is the only event that starts this workflow. Daily spending is bounded only by how many commands writers post, at up to 80 configured AI credits each: 60 for the review and 20 for threat detection. Under the current policy no command starts the agent or threat detection, so none spends AI credits.

Inference is billed through the organization's [centralized Copilot billing](https://github.github.com/gh-aw/reference/billing/) (`copilot-requests: write`). If the organization doesn't have it, a repository admin adds a `COPILOT_GITHUB_TOKEN` secret, a fine-grained token with Copilot Requests: Read that bills its owner, and removes `copilot-requests: write` from the workflow.

The agent runs on Copilot Fusion at the Max tier: `--model fusion --fusion-tier max`. Copilot CLI added `--fusion-tier` in [v1.0.124](https://github.com/github/copilot-cli/releases/tag/v1.0.124), so `engine.version` pins that release. gh-aw v1.4.8 has no reviewed checksum for Copilot CLI v1.0.124, so its installer stops before the agent starts. Until a gh-aw release pins that version, or the workflow moves to an engine version gh-aw supports, no run of this workflow can start the agent, even with the policy open.

## Check the workflow

The hosted command is unverified until a completed run of each check is linked here with its jobs, posted output and credits. A trial of commit `a9ed7d1b` in a private copy of the repository recorded three runs that show the closed gate, not a review. A writer's command on a same-repository pull request passed pre-activation, activation and `diff_access` under `approved`, and the agent, detection and publication jobs were skipped, with no credits spent and nothing posted. The same held when the description and the changed file carried inert labels. An edited command produced a run with every job skipped. The fork and non-writer checks are unverified: they need a pull request from a fork and a second account, and only the compiled lock's checkout and role checks cover them. The daily-limit and failed-detection checks are blocked on a supported engine configuration. The failed-detection trial stopped when the pinned Copilot CLI failed to install, so it couldn't show that detection blocks a real review, and no run has reached the model to record the usage the daily-limit check needs.

Run these checks after a change to the workflow or the gh-aw version, in a private copy of the repository with the workflow on its default branch. A copy without centralized Copilot billing needs the `COPILOT_GITHUB_TOKEN` setup above. The workflow sets `min-integrity: approved` itself, so the copy runs under the public repository's policy. Two differences remain: the compiled repository scope is `all`, which the gateway narrows to `public` only in a public repository, and in a private repository the gateway raises pull request metadata to writer integrity. Neither changes the diff, patch, or revision-file rows above, which are `none` in every repository. Record each run's link, conclusion, posted output, the gateway's filtered reads, and AI credits in the pull request.

| Check | Do | Expected result |
|---|---|---|
| Withheld diff | From a fork, open a pull request with a known documentation change, and comment `/contribution-review` as a writer. | The `diff_access` job reports policy `approved` and diff readable `false`. The agent, detection and publication jobs are skipped, so no credits are spent. No review, issue, reaction or other comment posts. |
| Command without write access | Comment `/contribution-review` from an account without write access. | Pre-activation rejects the actor. No agent or detection job, no credits and no review. |
| Edited command | Edit the command comment from the first check without changing the command. | At most a skipped run. No agent or detection job, no credits and no new review. |
| Daily limit | In the private copy, first confirm that this workflow recorded positive AI-credit usage in the previous 24 hours, for example from the failed-detection check. Set `min-integrity: none` so that only the limit can stop the agent, set `max-daily-ai-credits` to a positive value no greater than that usage, compile, and comment `/contribution-review`. A limit of 0 turns the guardrail off, so a copy with no recorded usage can't exercise it. | Blocked until the agent can install (see above). Once it can, the source above predicts that the guardrail step logs `Skipping daily workflow AI Credits guardrail for manual or command-driven runs.` and reports status `skipped`, and that the agent runs. The run confirms or refutes that the limit doesn't bound this command. If the guardrail instead logs `Daily workflow AIC guardrail exceeded` with the usage and the limit and the agent is skipped, the limit does apply; update [What it may spend](#what-it-may-spend). |
| Failed threat detection | In the private copy, set `min-integrity: none` so the agent starts and has a review to publish, add a `threat-detection.steps` entry that runs `exit 1`, compile, and comment `/contribution-review`. | Blocked until the agent can install (see above). Once it can, the agent produces a review, the detection job fails, the publication job is skipped, and nothing is posted. |

The first two checks need a second account. Without one, rely on gh-aw's `roles:` check and the gateway test above, and say so.
