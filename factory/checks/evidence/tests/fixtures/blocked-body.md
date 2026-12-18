## Description

Adds queue messages: send, receive with a peek lock, and delete, with the client scenarios that exercise them.

## Principles

- [Evidence decides](../../../../../docs/design/principles.md#p13-evidence-decides): the run's evidence follows, as `runner summary` printed it.

## Validation

The factory run is blocked until an operator confirms the new `prompts` program.

### Workflow run `queue-messages-1`

Commands, in the order they ran:

1. Started the run at 2026-12-15T08:30:02Z:
   `runner start --state STATE --run queue-messages-1 --workflow WORKDIR/factory/workflows/service-build.yaml --budget 600 --input service=<path> --input use-case=<path>`
2. Resumed the run at 2026-12-15T08:30:06Z:
   `runner run --state STATE --run queue-messages-1 -- <path> (2 arguments not shown)`

Terminal state: blocked at step `build-the-fake` (`check-binary-changed`). The run continues after an operator confirms the `prompts` found now and runs `runner pin`.

Actions after the run ended: none.

## Checklist

- [x] I kept this change focused and updated related documentation.
