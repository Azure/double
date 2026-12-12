# Resolve a difference

This step runs [the service build](../../workflows/service-build.yaml) as a child workflow for the behavior change the comparison found. The dispatch program starts the child run with these inputs:

| Service build input | Value |
|---|---|
| `service` | `{input:service}` |
| `use-case` | The `resolve.use_case` text in `{input:compare-versions}` |
| `versions` | The `resolve.versions` object in `{input:compare-versions}` |
| `target-base` | `{input:target-base}` |
| `references` | `{input:references}` |

The service build validates changed expectations against Azure evidence, builds and checks the change, and runs the required scenarios with the released candidate client.

## Output

The child run's published result, which matches `factory/workflows/schemas/service-result.schema.json`. When the change is tested, `versions` are the candidate versions and every required scenario passed. When it isn't, `gap` is `true` and `gaps` says what evidence or input is still needed; the update then stops for that input.
