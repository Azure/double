---
description: Runs the contribution review on a pull request when someone with write access comments /contribution-review, and posts the report as one comment review.
on:
  slash_command:
    name: contribution-review
    events: [pull_request_comment]
  roles: [admin, maintainer, write]
  reaction: none
  status-comment: false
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
max-daily-ai-credits: 300
imports:
  - shared/contribution-review.md
---

# Contribution review on request

Someone with write access starts this review by commenting `/contribution-review` on a pull request. It's how pull requests from contributors outside the maintainer list in [contribution-review.md](contribution-review.md) get a review: running only when a maintainer asks keeps an outside contributor from spending the project's AI budget by opening or updating pull requests.
