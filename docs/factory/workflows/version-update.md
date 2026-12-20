# Check an SDK or API version

**Start:** A contributor requests a particular released version, or the online comparison in an [audit](audit.md) finds a new release for a tracked service. The input is the service, candidate version, last tested version, and their source references. An older successful run for the same inputs can be reused; finding a release does not add it to the support matrix.

| Step | Check and next action |
|---|---|
| Compare versions | In the service worktree, compare the pinned contracts and released client behavior, including changed dependencies, errors, polling, and authentication. Select the affected scenarios. |
| Exercise the candidate | Prepare the candidate client and run its required scenarios against the packaged product in the offline acceptance environment. Matching schemas do not substitute for this run. |
| Resolve a difference | If behavior changes, call [the service build](service-build.md) with the affected scope. It validates changed expectations against Azure evidence and returns its tested change or a gap. |
| Record coverage | Add support for the candidate version only after all its required released-client scenarios pass. Return the comparison, exact versions, and results to the contributor or audit; leave prior version results intact. |

[`version-update.yaml`](../../../factory/workflows/version-update.yaml) runs these steps under the factory runner. Compare versions returns the pinned contract and client source for both versions and the scenarios a change affects. A comparison that reports a behavior change goes to the service build with each client version as published, such as `1.10.0b1` for a Python client, and the [shared release schema](../../../factory/workflows/schemas/common.schema.json) checks them. Otherwise a prepared candidate goes to the offline acceptance run, which reuses the service build's `prompts --run-acceptance` check and its control run. A candidate run that fails returns to the comparison. A service build that returns a gap stops the update, and the support matrix stays unchanged. Record coverage keeps every result from the tested version and adds a matrix row for the candidate only when every required scenario passed with the candidate client.
