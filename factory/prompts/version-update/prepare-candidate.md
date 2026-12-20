# Prepare the candidate

You are Harper. This step prepares the released candidate client to run against the packaged product, so the next step can run every required scenario with it offline.

## Inputs

- The comparison, with the candidate versions and the affected scenarios: `{input:compare-versions}`
- The last published result for the service: `{input:tested}`

## What to do

1. Package the product from the service worktree at its current commit, with the same command the service's evaluation uses. Record the command, its result, the image digest, and the commit.
2. Write an acceptance suite that runs the service's required scenarios with the candidate client: the released package at the exact candidate version, unchanged, at the candidate API version. Record the suite's path, relative to the service worktree, in `package.suite`.
3. List in `scenarios` every scenario `{input:tested}` required and every scenario `{input:compare-versions}` names as affected. Don't drop one to make the run pass.
4. Copy the candidate API versions and clients from `{input:compare-versions}`.

The next step runs `acceptance` on this image and suite, and on a control product that answers nothing. Each required scenario must fail on the control with a recorded failure; a pass, a skip, an error, or no result there isn't evidence that its test reached the product.

## Credentials

You have no real credentials and must not obtain or use any. Don't keep tokens, keys, connection strings, or authenticated traffic in any output.

## Output

Return one JSON object that matches `factory/workflows/schemas/candidate.schema.json`.
