# Upgrade saved state

**Start:** A [release run](release.md) requests a migration test, or a user chooses to upgrade a saved environment. Both use the product's local upgrader, with the source environment and target format as inputs. End users do not need the factory plugin.

| Step | Check and next action |
|---|---|
| Inspect the source | Read the saved format and select a tested path to the target, including intermediate versions. An unsupported source returns an error before any modification. An environment already at the target needs no migration. |
| Back up the environment | Make a consistent backup before the first change. If a backup cannot be made, leave the original intact. |
| Apply the path | Run each migration in order and verify the resulting version and service state. On interruption, inspect the saved state and use the tested recovery path rather than blindly repeating a migration. |
| Return the result | Report the verified target format, or the error and how to restore the backup. A release test also verifies that restored data can be read. |

The [upgrade rationale](https://nickhauenstein.com/blog/2026/04/21/the-code-is-easy-the-change-is-hard/) explains the value of compatible changes. A saved environment uses a local migration rather than a live-service cutover.
