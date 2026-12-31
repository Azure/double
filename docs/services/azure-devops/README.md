# Azure DevOps

The opt-in [Azure DevOps](https://learn.microsoft.com/en-us/azure/devops/user-guide/what-is-azure-devops) provider runs local project and Git REST workflows and hosts the unmodified [Request Review extension](https://github.com/dblock/ado-request-review). It uses fictional data and process-local state. The [operation coverage](operations.md) distinguishes local client checks from unresolved Azure DevOps service behavior, and the [full operation reference](#full-devops-operation-reference) lists the core, Git, operations, pipelines and policy operations that Azure DevOps specifies and marks those that Azure Double implements. It leaves out the build and agent operations. The operation coverage page lists the ones that Azure Double serves.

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
Azure Double implements 52 of 153 operations of Azure DevOps 7.1, from [vsts-rest-api-specs at bbb87f6](https://github.com/MicrosoftDocs/vsts-rest-api-specs/tree/bbb87f6967ffbf35b1621aa7360c85c30b8ec728). More APIs have no pinned specification and aren't counted: Build, Distributed Task, other Azure DevOps APIs.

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

### Git

37 of 111 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Requests_Get Pull Requests By Project](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L553)<br>`GET /{organization}/{project}/_apis/git/pullrequests` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Requests_Get Pull Request By Id](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L766)<br>`GET /{organization}/{project}/_apis/git/pullrequests/{pullRequestId}` |
| [✅](../../../crates/azure-double/tests/devops_git_refusals.rs "a_repository_needs_a_usable_name_and_its_own_project") | [Repositories_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L999)<br>`POST /{organization}/{project}/_apis/git/repositories` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Repositories_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1077)<br>`GET /{organization}/{project}/_apis/git/repositories` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Repositories_Get Repository](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1211)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Commits_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1964)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/commits`<br>`/{commitId}` |
| [✅](../../../crates/azure-double/tests/devops_git_refusals.rs "a_pull_request_needs_a_usable_title_and_two_existing_branches") | [Pull Requests_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3287)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullrequests` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Requests_Get Pull Requests](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3366)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullrequests` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Requests_Get Pull Request](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3593)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullrequests`<br>`/{pullRequestId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Requests_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3694)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullrequests`<br>`/{pullRequestId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Iterations_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4149)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Iterations_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4224)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Labels_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4914)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/labels` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Labels_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4996)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/labels` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Labels_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5071)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/labels/{labelIdOrName}` |
| [✅](../../../crates/azure-double/tests/devops_git_refusals.rs "a_reviewer_assignment_that_cannot_apply_changes_no_reviewer") | [Pull Request Reviewers_Create Pull Request Reviewers](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5374)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers` |
| [✅](../../../crates/azure-double/tests/devops_git_refusals.rs "a_reviewer_assignment_that_cannot_apply_changes_no_reviewer") | [Pull Request Reviewers_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5530)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Reviewers_Update Pull Request Reviewers](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5601)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Reviewers_Create Pull Request Reviewer](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5675)<br>`PUT /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers/{reviewerId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Reviewers_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5765)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers/{reviewerId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Reviewers_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5834)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers/{reviewerId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Reviewers_Update Pull Request Reviewer](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5909)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers/{reviewerId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Statuses_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6064)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/statuses` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Statuses_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6151)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/statuses` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Statuses_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6223)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/statuses` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Threads_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6450)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Threads_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6534)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Threads_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6624)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Threads_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6712)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Thread Comments_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6798)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pull Request Thread Comments_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7123)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments/{commentId}` |
| [✅](../../../crates/azure-double/tests/devops_git_refusals.rs "a_push_and_a_read_of_it_accept_the_largest_counts") | [Pushes_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7518)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pushes` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Pushes_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7614)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pushes` |
| [✅](../../../crates/azure-double/tests/devops_git_refusals.rs "a_push_and_a_read_of_it_accept_the_largest_counts") | [Pushes_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7752)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pushes/{pushId}` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Refs_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7837)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/refs` |
| [✅](../../../crates/azure-double/tests/devops_git_refusals.rs "a_pull_request_needs_a_usable_title_and_two_existing_branches") | [Refs_Update Refs](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8062)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/refs` |
| [✅](../../../crates/azure-double/tests/devops_node.rs "released_node_client_scenarios") | [Items_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L9620)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/items?path={path}` |
| ❌ | [Repositories_Get Deleted Repositories](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L175)<br>`GET /{organization}/{project}/_apis/git/deletedrepositories` |
| ❌ | [Refs Favorites_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L227)<br>`POST /{organization}/{project}/_apis/git/favorites/refs` |
| ❌ | [Refs Favorites_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L286)<br>`GET /{organization}/{project}/_apis/git/favorites/refs` |
| ❌ | [Refs Favorites_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L352)<br>`DELETE /{organization}/{project}/_apis/git/favorites/refs/{favoriteId}` |
| ❌ | [Refs Favorites_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L401)<br>`GET /{organization}/{project}/_apis/git/favorites/refs/{favoriteId}` |
| ❌ | [Policy Configurations_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L458)<br>`GET /{organization}/{project}/_apis/git/policy/configurations` |
| ❌ | [Repositories_Get Recycle Bin Repositories](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L829)<br>`GET /{organization}/{project}/_apis/git/recycleBin/repositories` |
| ❌ | [Repositories_Delete Repository From Recycle Bin](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L881)<br>`DELETE /{organization}/{project}/_apis/git/recycleBin/repositories/{repositoryId}` |
| ❌ | [Repositories_Restore Repository From Recycle Bin](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L930)<br>`PATCH /{organization}/{project}/_apis/git/recycleBin/repositories/{repositoryId}` |
| ❌ | [Repositories_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1156)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}` |
| ❌ | [Repositories_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1274)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}` |
| ❌ | [Annotated Tags_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1355)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/annotatedtags` |
| ❌ | [Annotated Tags_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1428)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/annotatedtags`<br>`/{objectId}` |
| ❌ | [Blobs_Get Blobs Zip](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1496)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/blobs` |
| ❌ | [Blobs_Get Blob](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1576)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/blobs/{sha1}` |
| ❌ | [Cherry Picks_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1675)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/cherryPicks` |
| ❌ | [Cherry Picks_Get Cherry Pick For Ref Name](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1741)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/cherryPicks` |
| ❌ | [Cherry Picks_Get Cherry Pick](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1804)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/cherryPicks`<br>`/{cherryPickId}` |
| ❌ | [Commits_Get Push Commits](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L1868)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/commits` |
| ❌ | [Commits_Get Changes](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2044)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/commits`<br>`/{commitId}/changes` |
| ❌ | [Statuses_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2129)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/commits`<br>`/{commitId}/statuses` |
| ❌ | [Statuses_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2209)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/commits`<br>`/{commitId}/statuses` |
| ❌ | [Commits_Get Commits Batch](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2305)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/commitsbatch` |
| ❌ | [Diffs_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2408)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/diffs/commits` |
| ❌ | [Import Requests_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2629)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/importRequests` |
| ❌ | [Import Requests_Query](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2700)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/importRequests` |
| ❌ | [Import Requests_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2774)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/importRequests`<br>`/{importRequestId}` |
| ❌ | [Import Requests_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2841)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/importRequests`<br>`/{importRequestId}` |
| ❌ | [Items_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L2922)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/items` |
| ❌ | [Items_Get Items Batch](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3141)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/itemsbatch` |
| ❌ | [Pull Request Query_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3218)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullrequestquery` |
| ❌ | [Pull Request Attachments_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3771)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/attachments` |
| ❌ | [Pull Request Attachments_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3839)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/attachments/{fileName}` |
| ❌ | [Pull Request Attachments_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3928)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/attachments/{fileName}` |
| ❌ | [Pull Request Attachments_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L3992)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/attachments/{fileName}` |
| ❌ | [Pull Request Commits_Get Pull Request Commits](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4066)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/commits` |
| ❌ | [Pull Request Iteration Changes_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4297)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}/changes` |
| ❌ | [Pull Request Commits_Get Pull Request Iteration Commits](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4402)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}/commits` |
| ❌ | [Pull Request Iteration Statuses_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4494)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}/statuses` |
| ❌ | [Pull Request Iteration Statuses_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4583)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}/statuses` |
| ❌ | [Pull Request Iteration Statuses_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4663)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}/statuses` |
| ❌ | [Pull Request Iteration Statuses_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4748)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}/statuses/{statusId}` |
| ❌ | [Pull Request Iteration Statuses_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L4827)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/iterations/{iterationId}/statuses/{statusId}` |
| ❌ | [Pull Request Labels_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5142)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/labels/{labelIdOrName}` |
| ❌ | [Pull Request Properties_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5221)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/properties` |
| ❌ | [Pull Request Properties_Update](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5289)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/properties` |
| ❌ | [Pull Request Reviewers_Create Unmaterialized Pull Request Reviewer](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5455)<br>`PUT /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/reviewers` |
| ❌ | [Pull Request Share_Share Pull Request](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L5993)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/share` |
| ❌ | [Pull Request Statuses_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6300)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/statuses/{statusId}` |
| ❌ | [Pull Request Statuses_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6371)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/statuses/{statusId}` |
| ❌ | [Pull Request Thread Comments_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6887)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments` |
| ❌ | [Pull Request Thread Comments_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L6964)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments/{commentId}` |
| ❌ | [Pull Request Thread Comments_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7043)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments/{commentId}` |
| ❌ | [Pull Request Comment Likes_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7217)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments/{commentId}/likes` |
| ❌ | [Pull Request Comment Likes_Delete](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7291)<br>`DELETE /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments/{commentId}/likes` |
| ❌ | [Pull Request Comment Likes_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7365)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/threads/{threadId}/comments/{commentId}/likes` |
| ❌ | [Pull Request Work Items_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7450)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/pullRequests`<br>`/{pullRequestId}/workitems` |
| ❌ | [Refs_Update Ref](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L7976)<br>`PATCH /{organization}/{project}/_apis/git/repositories/{repositoryId}/refs` |
| ❌ | [Reverts_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8149)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryId}/reverts` |
| ❌ | [Reverts_Get Revert For Ref Name](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8220)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/reverts` |
| ❌ | [Reverts_Get Revert](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8288)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/reverts`<br>`/{revertId}` |
| ❌ | [Stats_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8352)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/stats/branches` |
| ❌ | [Suggestions_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8482)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/suggestions` |
| ❌ | [Trees_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8542)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/trees/{sha1}` |
| ❌ | [Merge Bases_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8643)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryNameOrId}/commits`<br>`/{commitId}/mergebases` |
| ❌ | [Forks_List](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8733)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryNameOrId}/forks`<br>`/{collectionId}` |
| ❌ | [Forks_Create fork sync request](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8808)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryNameOrId}`<br>`/forkSyncRequests` |
| ❌ | [Forks_Get Fork Sync Requests](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8882)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryNameOrId}`<br>`/forkSyncRequests` |
| ❌ | [Forks_Get fork sync request](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L8956)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryNameOrId}`<br>`/forkSyncRequests/{forkSyncOperationId}` |
| ❌ | [Merges_Create](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L9028)<br>`POST /{organization}/{project}/_apis/git/repositories/{repositoryNameOrId}/merges` |
| ❌ | [Merges_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L9108)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryNameOrId}/merges`<br>`/{mergeOperationId}` |
| ❌ | [Repositories_Get Repository With Parent](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L9186)<br>`GET /{organization}/{project}/_apis/git/repositories`<br>`/{repositoryId}?includeParent={includeParent}` |
| ❌ | [Commits_Get Commits](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L9250)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/commits?` |
| ❌ | [Stats_Get](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L9850)<br>`GET /{organization}/{project}/_apis/git/repositories/{repositoryId}/stats`<br>`/branches?name={name}` |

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

## Point a client at the emulator

Start Azure Double with `azure-double start --devops-port 7499`. The organization URL is the listener's address followed by a fictional organization, such as `http://127.0.0.1:7499/fabrikam/`. Sign in with the fictional marker `azure-double-local`, never a real token. [Start Azure DevOps](projects.md) describes the marker and Microsoft Entra tokens.

- `azure-devops-node-api` 17.0.2: pass the organization URL and `getBearerHandler("azure-double-local")` to the [`WebApi` constructor](https://github.com/microsoft/azure-devops-node-api#get-started). `getPersonalAccessTokenHandler` takes the same marker.
- Stock Git: start the listener with `--devops-origin https://localhost:7499` instead of `--devops-port`, and set [`http.sslCAInfo`](https://git-scm.com/docs/git-config#Documentation/git-config.txt-httpsslCAInfo) to the installation root. [Create the project](projects.md#create-and-read-a-project), then [create the repository and push its first commit](git.md) through REST, because a clone returns `404` until both exist. Then pass the repository's HTTPS URL to [`git clone`](https://git-scm.com/docs/git-clone), such as `https://localhost:7499/fabrikam/Workshop/_git/Library`. [Clone and fetch over HTTPS](git.md#clone-and-fetch-over-https) lists the scenarios.
- Azure Pipelines agent 5.282.0: pass the HTTPS organization URL as `--url` to [`config.sh`](https://learn.microsoft.com/en-us/azure/devops/pipelines/agents/linux-agent?view=azure-devops#unattended-config). [Run a self-hosted agent](agents.md) gives the full command and how the agent trusts the certificate.
- `azure-devops-extension-sdk` 4.2.0 and `azure-devops-extension-api` 5.282.0: neither needs an endpoint setting. An extension installed in the portal gets the local address from its host through the SDK's [location service](https://learn.microsoft.com/en-us/javascript/api/azure-devops-extension-api/ilocationservice). [Install and run Request Review](extensions.md) shows one and gives the limits, such as the API versions that Azure Double refuses.

## Coverage

The [full operation reference](#full-devops-operation-reference) links each implemented operation to a test that runs it. The [operation coverage](operations.md) lists each Azure DevOps route, including the Git, build and agent routes, and says whether the released Node client, stock Git or a synthetic request checks it. The [evidence page](evidence.md) names the test suites, how to run them and what they don't establish.

## Seed and inspect data

Start a fresh instance with `azure-double start --devops-port 7499`. A restart discards earlier projects and pipelines, so the name `Workshop` is free and the pipeline and run both get ID `1`. Then run these commands in one Bash session:

```text
export DEVOPS=http://127.0.0.1:7499/fabrikam
```

Create a project in the fictional organization `fabrikam`.

```console
$ curl -fsS -X POST "$DEVOPS/_apis/projects?api-version=7.1" -H 'Authorization: Bearer azure-double-local' -H 'Content-Type: application/json' -d '{"name":"Workshop","capabilities":{"versioncontrol":{"sourceControlType":"Git"},"processTemplate":{"templateTypeId":"6b724908-ef14-45cf-84f8-768b5384da45"}}}' -o /dev/null -w 'Project: HTTP %{http_code}\n'
Project: HTTP 202
```

Read the project back and keep its ID, which differs on each run.

```console
$ read -r project name state < <(curl -fsS -X GET "$DEVOPS/_apis/projects/Workshop?api-version=7.1" -H 'Authorization: Bearer azure-double-local' | python3 -c 'import json,sys; p=json.load(sys.stdin); print(p["id"],p["name"],p["state"])') && echo "$name $state"
Workshop wellFormed
```

Register a pipeline with the CLI. Azure Double assigns IDs from `1` in each organization.

```console
$ azure-double devops pipeline create --organization fabrikam --project-id "$project" --name Validate --output json | python3 -c 'import json,sys; p=json.load(sys.stdin); print(p["id"],p["name"])'
1 Validate
```

Queue a run through the REST API. It stays `inProgress` because Azure Double runs no pipeline.

```console
$ curl -fsS -X POST "$DEVOPS/$project/_apis/pipelines/1/runs?api-version=7.1" -H 'Authorization: Bearer azure-double-local' -H 'Content-Type: application/json' -d '{}' | python3 -c 'import json,sys; r=json.load(sys.stdin); print(r["id"],r["state"])'
1 inProgress
```

Complete the run with the result that the test needs.

```console
$ azure-double devops pipeline run complete --organization fabrikam --project-id "$project" --pipeline-id 1 --run-id 1 --result succeeded --output json | python3 -c 'import json,sys; r=json.load(sys.stdin); print(r["state"],r["result"])'
completed succeeded
```

Read the run as a client sees it.

```console
$ curl -fsS -X GET "$DEVOPS/$project/_apis/pipelines/1/runs/1?api-version=7.1" -H 'Authorization: Bearer azure-double-local' | python3 -c 'import json,sys; r=json.load(sys.stdin); print(r["pipeline"]["name"],r["state"],r["result"])'
Validate completed succeeded
```

In the portal, open [Management](../../portal.md#management). Find `azure-double request list`, enter `devOps` in **host** and choose **Run** to see each request to the DevOps listener, its status and the route that answered it. To set up a pull request instead, [import a fixture](fixtures.md).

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
