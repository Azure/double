---
description: Rules for preparing, describing, and opening a pull request in Azure Double.
applyTo: ".github/pull_request_template.md"
---

# Pull request instructions

- Give each pull request one purpose. Keep it to a few hundred lines of code at most and check that it passes on its own.
- Before opening the pull request, review the change against the [design principles](../../docs/design/principles.md) and the [evidence and testing instructions](evidence.md).
- Follow the [pull request template](../pull_request_template.md). Describe what changed, which principles the change touches, and the proof that it works.
- List each check you ran, its command, and its result. Say whether a person or only an agent saw the change work end to end.
- For a service that a factory workflow built, paste the output of `runner summary` for each run under Validation, after the run ends. Run the [evidence check](../../factory/checks/evidence/README.md) against the description, the run's record, and the pull request's base and head, and include its report.
