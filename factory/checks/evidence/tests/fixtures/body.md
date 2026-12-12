## Description

Adds queue messages: send, receive with a peek lock, and delete, with the client scenarios that exercise them.

## Principles

- [Evidence decides](../../../../../docs/design/principles.md#p13-evidence-decides): the run's evidence follows, as `runner summary` printed it.

## Validation

The factory built this service.

### Workflow run `queue-messages-1`

Commands, in the order they ran:

1. Started the run at 2026-12-14T09:02:11Z:
   `runner start --state "~/factory state" --run queue-messages-1 --workflow factory/workflows/service-build.yaml --budget 600 --input "service=~/factory state/inputs/queue-messages-1/service.md" --input "use-case=~/factory state/inputs/queue-messages-1/use-case.md"`
2. Resumed the run at 2026-12-14T09:02:15Z:
   `runner run --state "~/factory state" --run queue-messages-1 -- ~/bin/dispatch`
3. Settled attempt 1 of step `build-the-fake`, charging 120 units at 2026-12-14T09:48:40Z:
   `runner settle --state "~/factory state" --run queue-messages-1`
4. Changed input `use-case` from version 1 to version 2 at 2026-12-14T11:40:03Z:
   `runner supply --state "~/factory state" --run queue-messages-1 --input "use-case=~/factory state/inputs/queue-messages-1/use-case-2.md"`
5. Raised the spending authorization from 600 to 900 units at 2026-12-14T11:41:27Z:
   `runner authorize --state "~/factory state" --run queue-messages-1 --amount 300`
6. Pinned `prompts` to SHA-256 `8ff165ff1814bcefe082e2c3962048df31782acb0a6beca2d797037e075e73e8` at 2026-12-14T11:41:31Z:
   `runner pin --state "~/factory state" --run queue-messages-1`
7. Checked 1 passing step again at 2026-12-14T11:41:36Z:
   `runner revalidate --state "~/factory state" --run queue-messages-1`
   - `select-scope`, attempt 1: passed with `prompts` at `<path>`, SHA-256 `8ff165ff1814bcefe082e2c3962048df31782acb0a6beca2d797037e075e73e8`
8. Resumed the run at 2026-12-14T11:42:05Z:
   `runner run --state "~/factory state" --run queue-messages-1 -- ~/bin/dispatch`

Terminal state: completed.

Actions after the run ended:

1. Operator, after the run failed:
   - Action: Narrowed the peek-lock scenarios to one queue
   - Why: The build step used all its attempts on cross-queue locks
   - Commit: <fix-commit>
2. Reviewer, after the run completed:
   - Action: Documented the visibility timeout
   - Why: The workflow has no step for service notes
   - Commit: <docs-commit>

## Checklist

- [x] I kept this change focused and updated related documentation.
