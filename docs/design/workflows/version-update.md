# Check an SDK or API version

**Start:** A contributor requests a particular released version, or the online comparison in an [audit](audit.md) finds a new release for a tracked service. The input is the service, candidate version, last tested version, and their source references. An older successful run for the same inputs can be reused; finding a release does not add it to the support matrix.

| Step | Check and next action |
|---|---|
| Compare versions | In the service worktree, compare the pinned contracts and released client behavior, including changed dependencies, errors, polling, and authentication. Select the affected scenarios. |
| Exercise the candidate | Prepare the candidate client and run its required scenarios against the packaged product in the offline acceptance environment. Matching schemas do not substitute for this run. |
| Resolve a difference | If behavior changes, call [the service build](service-build.md) with the affected scope. It validates changed expectations against Azure evidence and returns its tested change or a gap. |
| Record coverage | Add support for the candidate version only after all its required released-client scenarios pass. Return the comparison, exact versions, and results to the contributor or audit; leave prior version results intact. |
