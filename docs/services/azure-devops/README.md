# Azure DevOps

The opt-in [Azure DevOps](https://learn.microsoft.com/en-us/azure/devops/user-guide/what-is-azure-devops) provider runs local project and Git REST workflows and hosts the unmodified [Request Review extension](https://github.com/dblock/ado-request-review). It uses fictional data and process-local state. The [operation coverage](operations.md) distinguishes local client checks from unresolved Azure DevOps service behavior, and the [full operation reference](#full-devops-operation-reference) lists the core, operations, pipelines and policy operations that Azure DevOps specifies and marks those that Azure Double implements. It leaves out the Git, build and agent operations. The operation coverage page lists the ones that Azure Double serves.

## What it emulates

- [Start the listener and create a project](projects.md) with the released Node client.
- [Create a repository and pull request](git.md) with the Git REST client.
- [Clone and fetch a repository](git.md#clone-and-fetch-over-https) and [push to it](git.md#push-over-https) with Git.
- [Import or export a pull request fixture](fixtures.md) to set up a review without creating Git history, or to [seed pull request evidence](fixtures.md#seed-pull-request-evidence) such as iterations, statuses, and policy evaluations.
- [Configure branch policies](operations.md#policy) with the Policy REST client.
- [Install and run Request Review](extensions.md) in the portal.
- [Queue and complete pipeline runs](pipelines.md) and tag their builds with the Pipelines and Build REST clients.
- [Run a self-hosted agent](agents.md) and take a queued job with the released Azure Pipelines agent.
- [Verify client and browser workflows](evidence.md) and see what those checks establish.

## Full DevOps Operation Reference

<!-- operations:start -->
Azure Double implements 15 of 42 operations of Azure DevOps 7.1, from [vsts-rest-api-specs at bbb87f6](https://github.com/MicrosoftDocs/vsts-rest-api-specs/tree/bbb87f6967ffbf35b1621aa7360c85c30b8ec728). More APIs have no pinned specification and aren't counted: Git, Build, Distributed Task, other Azure DevOps APIs.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Core

3 of 19 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/devops_pipelines.rs "a_registered_pipeline_is_readable_and_its_name_unique") | [Projects_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L150)<br>`GET /{organization}/_apis/projects` |
| [✅](../../../crates/azure-double/tests/devops_pipelines.rs "a_registered_pipeline_is_readable_and_its_name_unique") | [Projects_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L279)<br>`POST /{organization}/_apis/projects` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Projects_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L338)<br>`GET /{organization}/_apis/projects/{projectId}` |
| ❌ | [Processes_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L55)<br>`GET /{organization}/_apis/process/processes` |
| ❌ | [Processes_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L100)<br>`GET /{organization}/_apis/process/processes/{processId}` |
| ❌ | [Projects_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L400)<br>`DELETE /{organization}/_apis/projects/{projectId}` |
| ❌ | [Projects_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L448)<br>`PATCH /{organization}/_apis/projects/{projectId}` |
| ❌ | [Avatar_Remove Project Avatar](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L511)<br>`DELETE /{organization}/_apis/projects/{projectId}/avatar` |
| ❌ | [Avatar_Set Project Avatar](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L553)<br>`PUT /{organization}/_apis/projects/{projectId}/avatar` |
| ❌ | [Categorized Teams_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L609)<br>`GET /{organization}/_apis/projects/{projectId}/categorizedteams/` |
| ❌ | [Projects_Get Project Properties](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L683)<br>`GET /{organization}/_apis/projects/{projectId}/properties` |
| ❌ | [Projects_Set Project Properties](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L752)<br>`PATCH /{organization}/_apis/projects/{projectId}/properties` |
| ❌ | [Teams_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L816)<br>`POST /{organization}/_apis/projects/{projectId}/teams` |
| ❌ | [Teams_Get Teams](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L880)<br>`GET /{organization}/_apis/projects/{projectId}/teams` |
| ❌ | [Teams_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L968)<br>`DELETE /{organization}/_apis/projects/{projectId}/teams/{teamId}` |
| ❌ | [Teams_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L1021)<br>`GET /{organization}/_apis/projects/{projectId}/teams/{teamId}` |
| ❌ | [Teams_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L1081)<br>`PATCH /{organization}/_apis/projects/{projectId}/teams/{teamId}` |
| ❌ | [Teams_Get Team Members With Extended Properties](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L1154)<br>`GET /{organization}/_apis/projects/{projectId}/teams/{teamId}/members` |
| ❌ | [Teams_Get All Teams](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/core/7.1/core.json#L1236)<br>`GET /{organization}/_apis/teams` |

### Operations

1 of 1 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/devops_pipelines.rs "a_registered_pipeline_is_readable_and_its_name_unique") | [Operations_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/operations/7.1/operations.json#L39)<br>`GET /{organization}/_apis/operations/{operationId}` |

### Pipelines

5 of 10 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pipelines_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L109)<br>`GET /{organization}/{project}/_apis/pipelines` |
| [✅](../../../crates/azure-double/tests/devops_pipelines.rs "a_registered_pipeline_is_readable_and_its_name_unique") | [Pipelines_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L183)<br>`GET /{organization}/{project}/_apis/pipelines/{pipelineId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Runs_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L325)<br>`GET /{organization}/{project}/_apis/pipelines/{pipelineId}/runs` |
| [✅](../../../crates/azure-double/tests/devops_pipelines.rs "pipeline_runs_complete_with_the_result_a_test_chooses") | [Runs_Run Pipeline](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L383)<br>`POST /{organization}/{project}/_apis/pipelines/{pipelineId}/runs` |
| [✅](../../../crates/azure-double/tests/devops_pipelines.rs "pipeline_runs_complete_with_the_result_a_test_chooses") | [Runs_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L460)<br>`GET /{organization}/{project}/_apis/pipelines/{pipelineId}/runs/{runId}` |
| ❌ | [Pipelines_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L50)<br>`POST /{organization}/{project}/_apis/pipelines` |
| ❌ | [Preview_Preview](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L248)<br>`POST /{organization}/{project}/_apis/pipelines/{pipelineId}/preview` |
| ❌ | [Artifacts_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L525)<br>`GET /{organization}/{project}/_apis/pipelines/{pipelineId}/runs/{runId}/artifacts` |
| ❌ | [Logs_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L621)<br>`GET /{organization}/{project}/_apis/pipelines/{pipelineId}/runs/{runId}/logs` |
| ❌ | [Logs_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.1/pipelines.json#L710)<br>`GET /{organization}/{project}/_apis/pipelines/{pipelineId}/runs/{runId}/logs/{logId}` |

### Policy

6 of 12 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/devops_policy_refusals.rs "a_configuration_is_an_object_with_settings") | [Configurations_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L51)<br>`POST /{organization}/{project}/_apis/policy/configurations` |
| [✅](../../../crates/azure-double/tests/devops_policy_refusals.rs "a_configuration_is_an_object_with_settings") | [Configurations_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L133)<br>`GET /{organization}/{project}/_apis/policy/configurations` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Configurations_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L220)<br>`DELETE /{organization}/{project}/_apis/policy/configurations/{configurationId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Configurations_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L274)<br>`GET /{organization}/{project}/_apis/policy/configurations/{configurationId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Configurations_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L334)<br>`PUT /{organization}/{project}/_apis/policy/configurations/{configurationId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Evaluations_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L550)<br>`GET /{organization}/{project}/_apis/policy/evaluations` |
| ❌ | [Revisions_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L408)<br>`GET /{organization}/{project}/_apis/policy/configurations/{configurationId}/revisions` |
| ❌ | [Revisions_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L484)<br>`GET /{organization}/{project}/_apis/policy/configurations/{configurationId}/revisions`<br>`/{revisionId}` |
| ❌ | [Evaluations_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L633)<br>`GET /{organization}/{project}/_apis/policy/evaluations/{evaluationId}` |
| ❌ | [Evaluations_Requeue Policy Evaluation](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L689)<br>`PATCH /{organization}/{project}/_apis/policy/evaluations/{evaluationId}` |
| ❌ | [Types_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L746)<br>`GET /{organization}/{project}/_apis/policy/types` |
| ❌ | [Types_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/policy.json#L798)<br>`GET /{organization}/{project}/_apis/policy/types/{typeId}` |
<!-- operations:end -->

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
