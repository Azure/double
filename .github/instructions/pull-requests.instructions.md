---
description: Rules for preparing, describing, opening, and updating a pull request in Azure Double.
applyTo: ".github/pull_request_template.md"
---

# Pull request instructions

- Give each pull request one purpose. Keep it to a few hundred lines of code at most and check that it passes on its own.
- The line limit doesn't apply to a pull request from a factory build that adds or extends one service and has one purpose. Split such a pull request only when it holds parts that work on their own and serve different purposes, when a smaller pull request would make a specific defect easier to find or fix, or when the author asks for help splitting it. Hand-written pull requests, and changes outside a service build, such as factory, runner, or shared platform changes, keep the line limit.
- Before opening the pull request, and before each later push to it, have an AI agent run the [contribution review](../skills/contribution-review/SKILL.md) on the local change against its base. Start a new agent session for each review, one that did not write the change, and have it use the base branch's copy of the review. Give it the proposed title and description. The review is written for an agent to run. A person doesn't need to work through it by hand.
- Fix the rows under **What to fix** and run the review again. Open the pull request, or push to it, when the report says `no problems found` or `ready for maintainer review`, or when every row left under **What to fix** needs a maintainer to settle it. That includes a row you think is wrong and that the review repeats after you answer it: give your reason beside it, and don't run the review again for that row. List each such row in the description. The report's heading still says `changes needed` in that case, so read the rows, not only the heading.
- The first review of a pull request is complete, so a later review checks only the fixes. The [re-review rules](../skills/contribution-review/SKILL.md#review-the-contribution) say what it covers. The author's review before each later push is a re-review with `--since` set to the head the last review read, as the [contribution-review check guide](../../docs/factory/checks/contribution-review.md#review-a-fix) describes.
- A contributor who can't run an AI agent opens the pull request as a draft and says so in the description. A maintainer runs the review on the draft and on each later push to it, and marks it ready when the report allows.
- Write the title and the description to the [writing rules](documentation.instructions.md#writing-rules).
- Follow the [pull request template](../pull_request_template.md). Describe what changed, which principles the change touches, and the proof that it works.
- When a pull request includes a shell recording, follow the [terminal recording instructions](documentation.instructions.md#record-terminal-sessions).
- List each check you ran, its command, and its result. Include the contribution review, with its result and the commit it reviewed. The review doesn't replace a check. Say whether a person or only an agent saw the change work end to end.
- For a service that a factory workflow built, paste the output of `runner summary` for each run under Validation, after the run ends. Run the [evidence check](../../factory/checks/evidence/README.md) against the description, the run's record, and the pull request's base and head, and include its report.
