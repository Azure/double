# Contribution-review check

The contribution-review check lists each changed file that sets rules for agents or contributors for maintainer review, and names each package whose code changed without a test update or a documentation update. The [contribution-review check guide](../../../docs/factory/checks/contribution-review.md) explains how to run it, how to read its report, and which paths it flags.

```powershell
cargo build --locked -p factory-contribution-review-check --bin contribution-review
target/debug/contribution-review --base main --head HEAD
# A re-review: only what the fix changed since the head the previous review read
target/debug/contribution-review --base main --head HEAD --since <previously reviewed head>
```
