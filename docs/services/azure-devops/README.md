# Azure DevOps

The opt-in [Azure DevOps](https://learn.microsoft.com/en-us/azure/devops/user-guide/what-is-azure-devops) provider runs local project and Git REST workflows and hosts the unmodified [Request Review extension](https://github.com/dblock/ado-request-review). It uses fictional data and process-local state. The [operation coverage](operations.md) distinguishes local client checks from unresolved Azure DevOps service behavior.

- [Start the listener and create a project](projects.md) with the released Node client.
- [Create a repository and pull request](git.md) with the Git REST client.
- [Clone and fetch a repository](git.md#clone-and-fetch-over-https) and [push to it](git.md#push-over-https) with Git.
- [Import or export a pull request fixture](fixtures.md) to set up a review without creating Git history, or to [seed pull request evidence](fixtures.md#seed-pull-request-evidence) such as iterations, statuses, and policy evaluations.
- [Configure branch policies](operations.md#policy) with the Policy REST client.
- [Install and run Request Review](extensions.md) in the portal.
- [Queue and complete pipeline runs](pipelines.md) and tag their builds with the Pipelines and Build REST clients.
- [Run a self-hosted agent](agents.md) and take a queued job with the released Azure Pipelines agent.
- [Verify client and browser workflows](evidence.md) and see what those checks establish.

## Differences from Azure

- No test compares these routes with the live service. The [evidence page](evidence.md) says what the local checks establish.
- Organizations are local namespaces, created on demand. State lasts only as long as the process.
- The fictional marker `azure-double-local` signs in to project, Git, policy and pipeline operations. It isn't an authorization model, and a real token is never needed. [Start Azure DevOps](projects.md) describes the marker and Microsoft Entra tokens.
- A new project has no Git repository, process, team, permissions or pipeline, and its queued operation succeeds at once.
- Commits made through REST have the fictional author `Local Author <author@example.test>`, and every push is recorded under that identity. Commits pushed with Git keep their own authors. The [Git page](git.md) gives the limits on file and snapshot size.
- A pipeline is a name you register, without YAML, and a run stays `inProgress` until you [complete it](pipelines.md#complete-a-run). Runs don't queue agent jobs.
- Self-hosted agents run only the `CmdLine` 2.283.0 task, as [Not Emulated](agents.md#not-emulated) lists.
- Branch policies cover only the minimum number of reviewers and status checks. Evaluations change at once, where the service evaluates them in the background. [Policy](operations.md#policy) lists the refused settings.
- Outside the [agent routes](operations.md#self-hosted-agents-and-jobs), unsupported fields and API versions return `501`, which is Azure Double's own answer, not an Azure DevOps error.
