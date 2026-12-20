# Resolve a difference

This step is a call step: the runner runs [the service build](../../workflows/service-build.yaml)'s steps in this run for the behavior change the comparison found, as the runner's [Call steps](../../runner/README.md#call-steps) describes. No agent reads this page. The service build's steps read these inputs:

| Service build input | Value |
|---|---|
| `service` | `{input:service}` |
| `use-case` | The `resolve.use_case` text in `{input:compare-versions}`, which the runner derives |
| `versions` | The `resolve.versions` object in `{input:compare-versions}`, which the runner derives |
| `target-base` | `{input:target-base}` |
| `references` | `{input:references}` |

The service build validates changed expectations against Azure evidence, builds and checks the change, and runs the required scenarios with the released candidate client.

## Output

The service build's published result, which matches `factory/workflows/schemas/service-result.schema.json`. When the change is tested, `versions` are the candidate versions and every required scenario passed. When it isn't, `gap` is `true` and `gaps` says what evidence or input is still needed; the update then stops for that input.
