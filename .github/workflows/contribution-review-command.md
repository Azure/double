---
description: Runs the contribution review on a pull request when a maintainer comments /contribution-review, and posts the report as one review.
on:
  slash_command:
    name: contribution-review
    events: [pull_request_comment]
  roles: [admin, maintainer, write]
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
max-daily-ai-credits: 300
tools:
  github:
    toolsets: [pull_requests, repos]
safe-outputs:
  submit-pull-request-review:
    max: 1
    target: triggering
    allowed-events: [COMMENT]
  create-pull-request-review-comment:
    max: 10
imports:
  - shared/contribution-review.md
---

# Contribution review on request

A maintainer starts this review by commenting `/contribution-review` on a pull request. It's how pull requests from contributors outside the maintainer list in [contribution-review.md](contribution-review.md) get a review: running it only when a maintainer asks keeps an outside contributor from spending the project's AI budget by opening or updating pull requests.
