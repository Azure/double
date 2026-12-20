# Consistency audit

The consistency audit is a weekly [GitHub Agentic Workflow](https://github.github.com/gh-aw/), [consistency-audit.md](../.github/workflows/consistency-audit.md). It asks an agent to find places where the code, build, or test infrastructure does one job in more than one way, and to open an issue for each new finding that a maintainer needs to decide. It backs up the rule in [Do each job one way](../CONTRIBUTING.md#do-each-job-one-way): review keeps a second way out of each pull request, and the audit finds the ones that review missed. The hosted run is unverified until a completed run in the private trial repository is linked from its pull request.

## What it reports

The agent reads the [building blocks](architecture.md#building-blocks) catalog and the code on the default branch through read-only GitHub tools. It reports a job only when the ways behave differently or invite a bug, such as two functions that build the same kind of response with different headers. It never reports documentation that repeats a fact, wording or style, which review keeps in step, or test code that repeats an expected value on purpose.

Before it opens an issue, the agent searches the `audit` issues in every state. It skips a job that an open or closed issue already covers. A maintainer who closes an audit issue has decided it, and the audit never reopens it or files the same job again.

## How to read its issues

Each issue is titled "Choose one way to" followed by the job, and carries the `audit` and `needs human decision` labels. Its body lists the places with links, the research on how the ways differ, two or three options with a table of pros and cons, a recommendation, and the guard that would keep the old way from returning. A guard is a behavior test, or a compiler or Clippy lint where the compiler resolves the actual call, never a check that reads file text. A maintainer picks an option or closes the issue. The pull request that carries out a decision follows [Do each job one way](../CONTRIBUTING.md#do-each-job-one-way).

## What it may do and spend

| Limit | Value |
|---|---|
| Schedule | Once a week, and on demand by someone with write access |
| Issues per run | At most 3 |
| AI credits per run | 60 |
| AI credits per threat-detection check | 20 |
| Turns and time per run | 80 turns, 30 minutes |
| AI credits per day, after which no new run starts | 120 |

The agent job has `contents: read`, `issues: read` and `copilot-requests: write`. It checks out no files and has no shell, so it runs no code; it reads the default branch and issues through GitHub tools under `min-integrity: approved`, the policy gh-aw applies to public repositories. It can't write to GitHub directly. A threat-detection job checks its output, and only if that check passes does the `safe_outputs` job create the issues. The `safe_outputs` job is the only job that files findings and the only job with `issues: write`; `report-issues: false` keeps the `conclusion` job, which summarizes the run, at `issues: read`. Reports of failures, missing tools, missing data, incomplete runs and no-op runs are turned off, so a run posts nothing but its findings. Inference is billed through the organization's [centralized Copilot billing](https://github.github.com/gh-aw/reference/billing/) (`copilot-requests: write`).

After you edit the workflow, install [GitHub Agentic Workflows](https://github.github.com/gh-aw/setup/quick-start/) v1.4.8 (`gh extension install github/gh-aw --pin v1.4.8`), run `gh aw compile --strict`, and commit the regenerated `.lock.yml` file with it.
