---
description: Runs the contribution review on pull requests from the maintainers listed below and posts the report as one review.
on:
  pull_request:
    types: [opened, synchronize, reopened, ready_for_review]
if: >-
  github.event.pull_request.draft == false &&
  contains(fromJSON('["nihaue", "dblock", "oleksandr-bilyk"]'), github.event.pull_request.user.login)
permissions:
  contents: read
  pull-requests: read
  copilot-requests: write
engine:
  id: copilot
  version: "1.0.124"
  model: fusion
  args: ["--fusion-tier", "max"]
timeout-minutes: 30
max-turns: 80
max-ai-credits: 60
max-daily-ai-credits: 600
tools:
  github:
    toolsets: [pull_requests, repos]
safe-outputs:
  submit-pull-request-review:
    max: 1
    allowed-events: [COMMENT]
  create-pull-request-review-comment:
    max: 10
imports:
  - shared/contribution-review.md
---

# Contribution review for maintainers' pull requests

This workflow runs for each new head of a ready pull request opened by one of the logins in its `if:` condition. Everyone else's pull requests are reviewed when a maintainer comments `/contribution-review`; see [contribution-review-command.md](contribution-review-command.md).
