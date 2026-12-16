# Audit a committed revision

**Start:** A weekly [GitHub Agentic Workflow](https://github.github.com/gh-aw/) or its manual dispatch selects a committed revision. A contributor can request the same audit locally. Inputs are the commit, packaged product, prepared images and clients, and required scenario suite.

| Step | Check and next action |
|---|---|
| Prepare | On the Actions runner or local host, resolve the product and clients to exact versions and prepare the acceptance image. |
| Run offline | Start the package, clients, and tests in the isolated environment. Check readiness and the network boundary, then run all required scenarios. A missing report or skipped required case fails the audit. |
| Report | Return the commit, image digest, client versions, and counts of required, passed, failed, skipped, and missing cases. For failures on committed code, the GitHub job opens or updates the corresponding issue. A local run returns the evidence without posting by default. |
| Check for newer versions | When online comparison is enabled, compare the tracked public releases outside the acceptance container. Send each newly detected version to [version checking](version-update.md). Report it separately from the result for the committed revision. |

An audit does not authorize a live Azure comparison. If a scenario lacks applicable Azure evidence, the runner records what is missing and follows the [reference-run rules](../factory.md#sources-and-expected-behavior).
