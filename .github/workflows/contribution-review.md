---
description: Runs the contribution review on each new head of a ready pull request opened by a listed maintainer, and posts the report as one comment review.
on:
  pull_request:
    types: [opened, synchronize, reopened, ready_for_review]
    max-stack: -1
# The listed maintainers, by numeric GitHub account ID.
if: >-
  github.event.pull_request.draft == false &&
  contains(fromJSON('[655949, 542335, 17872879]'), github.event.pull_request.user.id)
permissions:
  contents: read
  pull-requests: read
  copilot-requests: write
# gh-aw doesn't import the engine, the spending caps or the time limit, so each workflow sets its own.
engine:
  id: copilot
  version: "1.0.124"
  model: fusion
  args: ["--fusion-tier", "max"]
timeout-minutes: 30
max-turns: 80
max-ai-credits: 60
max-daily-ai-credits: 600
imports:
  - shared/contribution-review.md
---

# Contribution review for maintainers' pull requests

This workflow reviews each new head of a ready pull request opened by one of the maintainers in its `if:` condition, from a branch in this repository. Everyone else's pull requests are reviewed when a maintainer comments `/contribution-review`; see [contribution-review-command.md](contribution-review-command.md).
