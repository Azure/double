# Operations

[Azure DevOps](README.md) / Operations

What each request does and what it answers. The Node client calls REST routes under an organization URL, stock Git uses the Git transport, the Azure Pipelines agent uses the agent routes, and extensions use the portal.

The [provider](../../../crates/azure-double-devops/src/lib.rs) registers these routes on `Host::DevOps`. [Coverage](coverage.md) counts the routes of the pinned REST specification. A local client check isn't a comparison with the live service; [Tested clients](clients.md) gives each suite's scope.

- [API versions](#api-versions)
- [Authentication](#authentication)
- [Discovery and projects](#discovery-and-projects)
- [Git and review](#git-and-review)
- [Git transport](#git-transport)
- [Policy](#policy)
- [Pipelines and build tags](#pipelines-and-build-tags)
- [Self-hosted agents and jobs](#self-hosted-agents-and-jobs)
- [Pull request fixtures](#pull-request-fixtures)
- [Local extension hosting](#local-extension-hosting)
- [Status labels](#status-labels)

## API versions

| Request | Version |
|---|---|
| REST routes | `7.1`, in the query string or `Accept` header |
| Policy evaluations | `7.1-preview.1` |
| Pull request update and statuses | `7.1` or `7.2-preview.2` |
| Discovery `OPTIONS` routes | `7.1` or none, as the released client sends them |
| Agent routes | Not checked |

Discovery advertises `7.1` as the highest released version, so the client negotiates down from its generated `7.2-preview` requests. The policy area advertises `0.0`, so the client sends the preview version. Literal path segments match in any ASCII case, as [routes](../../providers.md#routes) describes.

The Git 7.2 reference gives `7.2-preview.2` for [updating a pull request](https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-requests/update?view=azure-devops-rest-7.2) and for [listing](https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-request-statuses/list?view=azure-devops-rest-7.2), [creating](https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-request-statuses/create?view=azure-devops-rest-7.2), and [updating](https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-request-statuses/update?view=azure-devops-rest-7.2) its statuses.

### Refused requests

| Request | Answer |
|---|---|
| Outside the agent routes:<br>another API version<br>an unsupported field or query parameter | `501`, Azure Double's own answer |
| A body that isn't JSON | `400 InvalidJson`, Azure Double's own choice |

## Authentication

| Credential | Accepted by | Notes |
|---|---|---|
| Marker `azure-double-local` as a bearer token<br>The marker as the Basic password with any user name | Project, Git, policy, and pipeline routes<br>Git transport | The [published REST specification](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L17099-L17103) defines the Basic form. |
| Read marker `azure-double-local-read` | Project and Git reads | A `vso.code` extension gets it. |
| [Microsoft Entra](../entra/README.md) access token from this instance's authority | Project, Git, policy, and pipeline routes<br>Git transport | Audience `499b84ac-1321-427f-aa17-267ca6975798`<br>or `https://app.vssps.visualstudio.com`. |
| Marker as a personal access token, or a token the organization issued | Agent routes | Issued tokens last one hour on the [service clock](../../management.md#service-time). |
| None | Extension assets | A browser loads the iframe and its files. |

The provider checks an Entra token's signature, issuer, audience, lifetime on the service clock, and tenant, with the [shared bearer check](../../../crates/azure-double-bearer/src/lib.rs) that Microsoft Graph and Resource Manager also use. Without the authority in the same process, only the marker works. Never send a real token.

Azure Double has no organization membership model, so a valid token from any loaded tenant reaches every organization. The [Entra suite](../../../tests/clients/azure-devops/entra.test.js) checks tokens with the released client.

### Refused requests

| Request | Answer |
|---|---|
| A different marker<br>An Entra token that is expired, changed, or for another audience | `401` with the type key `LocalMarkerRequired` |
| An Entra token sent as the Basic password | `401` |
| A Git request without an accepted credential | `401` with a `WWW-Authenticate: Basic` challenge |
| The read marker on a write | Refused |

## Discovery and projects

Each path starts with `/{organization}`, a local namespace created on demand. [Start Azure DevOps and create a project](projects.md) shows the client sequence.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Resource areas | | Discovery lists Core, Git, Policy, Pipelines, and Build.<br>Each area's `OPTIONS` route lists its routes. |
| Project | `202` with an operation that has already succeeded.<br>Takes `name`, optional `description`, and private `visibility`.<br>Takes the capabilities of the [create example](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/create?view=azure-devops-rest-7.1). | Read by ID or exact name. |
| Operation | | Returns `succeeded` at once. |

A new project has no repository, process, team, permissions, pipeline, or extension. Different organizations can use the same project name. State lasts as long as the process.

### Refused requests

| Request | Answer |
|---|---|
| Unknown project fields<br>Other capabilities or visibility<br>A duplicate name in the organization<br>History, or valueless query parameters | `501` |
| A project or operation ID of another organization | `404` |

<!-- table:discovery:start -->
| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `OPTIONS /{organization}/_apis/Location` | Advertises resource-area discovery. | client-tested | [Details](operations.yaml#L32) |
| `GET /{organization}/_apis/resourceAreas` | Lists the Core, Git, Policy, Pipelines and Build resource areas. | client-tested | [Details](operations.yaml#L39) |
| `OPTIONS /{organization}/_apis/core` | Advertises the projects route. | client-tested | [Details](operations.yaml#L46) |
| `OPTIONS /{organization}/_apis/git` | Advertises the Git routes the released client uses. | client-tested | [Details](operations.yaml#L53) |
| `OPTIONS /{organization}/_apis/policy` | Advertises the policy routes. | client-tested | [Details](operations.yaml#L60) |
| `OPTIONS /{organization}/_apis/pipelines` | Advertises the pipelines and runs routes. | client-tested | [Details](operations.yaml#L67) |
| `OPTIONS /{organization}/_apis/build` | Advertises the build tags route. | client-tested | [Details](operations.yaml#L74) |
| `POST /{organization}/_apis/projects` | Creates a project and returns a queued operation. | client-tested | [Details](operations.yaml#L81) |
| `GET /{organization}/_apis/operations/{operationId}` | Returns a completed project operation. | client-tested | [Details](operations.yaml#L88) |
| `GET /{organization}/_apis/projects` | Lists the organization's projects. | client-tested | [Details](operations.yaml#L95) |
| `GET /{organization}/_apis/projects/{projectId}` | Reads a project by ID or name. | client-tested | [Details](operations.yaml#L102) |
<!-- table:discovery:end -->

## Git and review

Paths start with `/{organization}/{project}/_apis/git`, with the project's ID or exact name. [Create repositories and pull requests](git.md) shows the client sequence.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Repository | Takes `name`, unique in the project ignoring ASCII case.<br>Takes an optional matching `project: {id}`.<br>Starts empty. | Read by ID or name. |
| Push | One ref update and 1 to 16 commits.<br>Each commit has 1 to 256 add, edit, or delete changes.<br>All or nothing. | Lists pushes newest first. |
| Commit | REST commits use `Local Author <author@example.test>` and the service clock.<br>A known commit ID keeps its first metadata. | Git tree and SHA-1 commit IDs, computed as Git does. |
| Branch | The zero object ID creates a branch.<br>So does an existing commit ID in a push.<br>A zero `newObjectId` deletes one. | Each ref reports `success` and `updateStatus`.<br>Statuses include `staleOldObjectId` and `succeededNonExistentRef`. |
| Item | | Reads a text file at a version.<br>Item links name the commit, so they keep reading that revision. |
| Pull request | Takes `title`, optional `description`, and source and target branches.<br>Numbers count up within each repository. | Lists filter by status, source branch, and reviewer.<br>They also filter by repository, `minTime`, and `maxTime`.<br>Listed descriptions are cut to 400 characters. |
| Reviewer | A batch assigns 1 to 100 reviewers, all or none. A single `PUT` can set a vote. | Read, list, and remove. |
| Completion | Merges three-way against one merge base, and can delete the source branch. | Adds `mergeStatus`, `closedDate`, and the last merge commits. |
| Auto-complete | `autoCompleteSetBy` names the creator or a reviewer.<br>The empty GUID clears it.<br>Completes in the write that lets every policy pass. | A conflict sets `mergeStatus` `conflicts`, and the next write tries again. |
| Iteration | Added at creation.<br>Added when a push, ref update, or completion moves the source branch. | Lists source, target, and common commits. |
| Status | Takes `state` and `context.name`. Numbered after the highest ID held or removed. | Lists seeded and posted statuses. |
| Label | Added and removed, also on completed and abandoned pull requests. | Lists labels. |
| Thread and comment | Thread IDs count up in the pull request.<br>Comment IDs start at `1` in each thread. | Read and list. |
| Mention | `@<identity-id>` in a new comment records a local notification per person.<br>No email is sent. | The portal shows them under **Local notifications**. |

An imported pull request has no creation date, so a creation time range never lists it.

The [Git suite](../../../tests/clients/azure-devops/git.test.js) checks exact project names for repository creation and listing, push creation, branch ref updates, and one reviewer vote. Repository and reviewer reads by name return nothing for another organization's fixture. Reads of one repository, one reviewer, and a commit use project IDs. Other rows are checked only by project ID.

Each successful request commits its state with a version check, including concurrent per-reviewer flag changes. The imported actor is the comment author, and dates come from the shared [service clock](../../management.md#service-time), including a stopped clock.

Comment IDs follow the published [Threads - List sample](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/httpExamples/pullRequestThreads/GET__git_repositories__repositoryId__pullRequests__pullRequestId__threads.json), where each of eight threads has a comment `1`. The [`Comment` schema](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L10578-L10582) says IDs are unique to a pull request instead. The live service's choice is unresolved.

Comment length counts Unicode scalar values. No cited source publishes a limit, so 16384 is a local limit. [Labels - Create](https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-request-labels/create?view=azure-devops-rest-7.1) and [Labels - Delete](https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-request-labels/delete?view=azure-devops-rest-7.1) don't restrict by status, and the service's answer on an inactive pull request is unresolved. No cited source gives its answer for an unknown pull request ID.

Microsoft describes [mention notifications](https://learn.microsoft.com/en-us/azure/devops/organizations/notifications/at-mentions?view=azure-devops). A mention in a new thread or comment records one notification per distinct imported actor or reviewer, atomically with the comment. Each record holds `recipient` (`id` and `displayName`), `threadId`, `commentId`, and `createdDate`.

The portal's **Refresh notifications** reads the latest records, and `GET /api/devops/context/{organization}/{projectId}/{repositoryId}/{pullRequestId}` returns them as `notifications`. Subscriptions, notification preferences, and delivery are out of scope.

The by-ID route [takes no repository](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L757-L765), so a fixture that reuses an ID another repository holds is refused. Pull requests created through the API are numbered per repository, so they can share an ID with each other or with an imported one.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Repository | `name` | None | 1 to 128 bytes, without `/`, `\`, `?`, `#`, or control characters |
| Commit | `comment` | None | 1 to 4096 bytes |
| Change | `newContent` | None | Raw text or base64 UTF-8, up to 1 MiB |
| Change | `item.path` | None | Absolute, up to 1024 bytes, without traversal or `.git` |
| Commit | Snapshot | None | Up to 1024 files and 16 MiB |
| Pull request | `title` | None | Up to 4096 bytes |
| Pull request | `description` | None | Up to 16384 bytes |
| Reviewer | `vote` | `0` | `-10`, `-5`, `0`, `5`, or `10` |
| Comment | `content` | None | 1 to 16384 characters |
| Thread | Comments | None | Up to 500, the size of one page |
| Completion | `mergeStrategy` | `noFastForward` | `noFastForward`, `squash`, `rebase`, or `rebaseMerge` |
| Completion | `mergeCommitMessage` | `Merge pull request {id} from {source} into {target}` | Up to 4096 bytes |
| Iterations | `includeCommits` | `false` | `false` |

### Refused requests

| Request | Answer |
|---|---|
| A stale push head | `409`, storing nothing |
| A stale `lastMergeSourceCommit` | `409 StaleLastMergeSourceCommit` |
| A merge conflict | `409 PullRequestMergeConflicts`, changing nothing |
| A completion while a blocking policy isn't `approved` or `notApplicable` | `409 PullRequestPoliciesNotMet` |
| A second active pull request for the same source and target | `409` |
| A write to a completed or abandoned pull request<br>(reactivation and labels are accepted) | `409` |
| A branch beside a branch under its name, such as `a` and `a/b` | `501` |
| Deleting the default branch<br>Deleting a branch an active pull request names<br>A ref update with both IDs zero | `501` |
| Non-fast-forward or multi-ref REST updates | Refused |
| Unrelated histories, or several merge bases<br>Rebasing a merge commit<br>Completing an imported pull request | `501` |
| A read by ID of a number two repositories share | `501` |
| Empty search criteria, sent as `searchCriteria=[object Object]`<br>Other search filters | `501` |
| Comment content outside the accepted length | `501` |
| Another `autoCompleteSetBy`, or `null`<br>Auto-complete with `status`<br>`autoCompleteIgnoreConfigIds` | `501` |
| An unknown mention identity | Refused, saving nothing |
| A missing pull request or reviewer | `404`, which the client returns as `null` |

<!-- table:repositories:start -->
Paths are relative to `/{organization}/{projectId}/_apis/git`.

| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `POST /repositories` | Creates an empty repository. | client-tested | [Details](operations.yaml#L250) |
| `GET /repositories` | Lists the project's repositories. | client-tested | [Details](operations.yaml#L257) |
| `GET /repositories/{repositoryId}` | Reads a repository by ID or name. | client-tested | [Details](operations.yaml#L264) |
| `POST /repositories/{repositoryId}/pushes` | Pushes commits to one branch atomically. | client-tested | [Details](operations.yaml#L271) |
| `GET /repositories/{repositoryId}/pushes/{pushId}` | Reads a push. | client-tested | [Details](operations.yaml#L278) |
| `GET /repositories/{repositoryId}/pushes` | Lists pushes newest first. | client-tested | [Details](operations.yaml#L285) |
| `GET /repositories/{repositoryId}/commits/{commitId}` | Reads a commit. | client-tested | [Details](operations.yaml#L292) |
| `GET /repositories/{repositoryId}/refs` | Lists branch heads. | client-tested | [Details](operations.yaml#L299) |
| `POST /repositories/{repositoryId}/refs` | Creates, moves or deletes a branch. | client-tested | [Details](operations.yaml#L306) |
| `GET /repositories/{repositoryId}/items` | Reads a text file at a version. | client-tested | [Details](operations.yaml#L313) |
| `POST /repositories/{repositoryId}/pullRequests` | Creates a pull request. | client-tested | [Details](operations.yaml#L320) |
| `GET /repositories/{repositoryId}/pullRequests` | Lists the repository's pull requests. | client-tested | [Details](operations.yaml#L327) |
| `GET /pullRequests` | Lists the project's pull requests across repositories. | client-tested | [Details](operations.yaml#L334) |
| `GET /pullRequests/{pullRequestId}` | Reads a pull request by ID without its repository. | client-tested | [Details](operations.yaml#L341) |
<!-- table:repositories:end -->

<!-- table:pull-requests:start -->
Paths are relative to `/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests`.

| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /{pullRequestId}/statuses` | Lists pull request statuses. | client-tested | [Details](operations.yaml#L352) |
| `POST /{pullRequestId}/statuses` | Posts a pull request status. | client-tested | [Details](operations.yaml#L359) |
| `PATCH /{pullRequestId}/statuses` | Removes pull request statuses. | client-tested | [Details](operations.yaml#L366) |
| `GET /{pullRequestId}/labels` | Lists pull request labels. | client-tested | [Details](operations.yaml#L373) |
| `POST /{pullRequestId}/labels` | Adds a label. | client-tested | [Details](operations.yaml#L380) |
| `DELETE /{pullRequestId}/labels/{labelIdOrName}` | Removes a label. | client-tested | [Details](operations.yaml#L387) |
| `PATCH /{pullRequestId}` | Abandons, reactivates, completes or sets auto-complete. | client-tested | [Details](operations.yaml#L394) |
| `GET /{pullRequestId}/iterations` | Lists pull request iterations. | client-tested | [Details](operations.yaml#L401) |
| `GET /{pullRequestId}/iterations/{iterationId}` | Reads one iteration. | client-tested | [Details](operations.yaml#L408) |
| `GET /{pullRequestId}/reviewers` | Lists reviewers. | client-tested | [Details](operations.yaml#L415) |
| `POST /{pullRequestId}/reviewers` | Assigns a batch of reviewers. | client-tested | [Details](operations.yaml#L422) |
| `GET /{pullRequestId}/reviewers/{reviewerId}` | Reads one reviewer. | client-tested | [Details](operations.yaml#L429) |
| `PUT /{pullRequestId}/reviewers/{reviewerId}` | Assigns a reviewer or sets a vote. | client-tested | [Details](operations.yaml#L436) |
| `DELETE /{pullRequestId}/reviewers/{reviewerId}` | Removes a reviewer. | client-tested | [Details](operations.yaml#L443) |
| `GET /{pullRequestId}` | Reads a pull request and its reviewers. | client-tested | [Details](operations.yaml#L450) |
| `GET /{pullRequestId}/threads` | Lists comment threads. | client-tested | [Details](operations.yaml#L457) |
| `PATCH /{pullRequestId}/reviewers` | Resets reviewer votes. | client-tested | [Details](operations.yaml#L464) |
| `POST /{pullRequestId}/threads` | Creates a thread with one comment. | client-tested | [Details](operations.yaml#L471) |
| `GET /{pullRequestId}/threads/{threadId}` | Reads one thread. | client-tested | [Details](operations.yaml#L478) |
| `PATCH /{pullRequestId}/threads/{threadId}` | Changes a thread's status. | client-tested | [Details](operations.yaml#L485) |
| `POST /{pullRequestId}/threads/{threadId}/comments` | Adds a comment to a thread. | client-tested | [Details](operations.yaml#L492) |
| `PATCH /{pullRequestId}/threads/{threadId}/comments/{commentId}` | Edits a comment's content. | client-tested | [Details](operations.yaml#L499) |
| `PATCH /{pullRequestId}/reviewers/{reviewerId}` | Flags or unflags a reviewer. | client-tested | [Details](operations.yaml#L506) |
<!-- table:pull-requests:end -->

## Git transport

Git uses the [Azure Repos clone URL](https://learn.microsoft.com/en-us/azure/devops/repos/git/clone?view=azure-devops#get-the-clone-url-of-an-azure-repos-git-repo) on the HTTPS listener, with project and repository names. [Clone and fetch over HTTPS](git.md#clone-and-fetch-over-https) and [Push over HTTPS](git.md#push-over-https) list the scenarios stock Git runs.

### Settings

| Setting | Value |
|---|---|
| Clone and fetch | Protocol version 2 |
| Push | Version 0 form, since receive-pack has no version 2 |
| Push capabilities | `report-status`<br>`delete-refs`<br>`side-band-64k`<br>`quiet`<br>`atomic`<br>`ofs-delta` |
| Request body | Chunked or gzip, up to 16 MiB |
| Pushed commits | Keep the author, committer, dates, message, and ID Git wrote |
| Push record | One per push that updates a branch, by the local identity<br>Numbered after REST pushes |

### Refused requests

| Request | Answer |
|---|---|
| Upload-pack without `Git-Protocol: version=2` | `501 AzureDoubleUnsupported` |
| A missing project or repository | `404` without an Azure-specific body |
| Tags, symbolic links, or submodules | `ng` for that ref, storing nothing |
| ID-based clone URLs<br>Shallow clones<br>Git Large File Storage (LFS)<br>Push options, or signed pushes | Not served |

<!-- table:git-transport:start -->
Paths are relative to `/{organization}/{projectName}/_git/{repositoryName}`.

| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /info/refs?service=git-upload-pack` | Advertises Git protocol version 2 for clone and fetch. | stock-git | [Details](operations.yaml#L517) |
| `POST /git-upload-pack` | Serves clone and fetch. | stock-git | [Details](operations.yaml#L524) |
| `GET /info/refs?service=git-receive-pack` | Advertises branches for a push. | stock-git | [Details](operations.yaml#L531) |
| `POST /git-receive-pack` | Stores a Git push. | stock-git | [Details](operations.yaml#L538) |
<!-- table:git-transport:end -->

### Clone and fetch with Git

<!-- table:clone-and-fetch:start -->
| Scenario | Summary | Details |
| --- | --- | --- |
| Clone by project and repository name | Reads branch tips from the same state as REST. | [Details](operations.yaml#L688) |
| Clone or fetch with a large request | Accepts gzip bodies up to 16 MiB and answers the flush probe. | [Details](operations.yaml#L692) |
| Clone with `--no-checkout --no-tags --filter=blob:none` | Sends a complete pack without filtering. | [Details](operations.yaml#L696) |
| Fetch by branch or by commit ID | Skips objects reachable from the commits Git reports with `have`. | [Details](operations.yaml#L700) |
| Fetch a completed pull request's merge commit | Reads the merge commit and both parents' histories. | [Details](operations.yaml#L704) |
| Missing or incorrect marker | `401` with a Basic challenge. | [Details](operations.yaml#L708) |
| Git wire protocol version 0 or 1 | `501` with `AzureDoubleUnsupported`. | [Details](operations.yaml#L712) |
| Missing project or repository | `404` without an Azure-specific body. | [Details](operations.yaml#L716) |
<!-- table:clone-and-fetch:end -->

### Push with Git

<!-- table:push:start -->
| Scenario | Summary | Details |
| --- | --- | --- |
| New branch with several commits | Resolves the thin pack and checks every object before `ok`. | [Details](operations.yaml#L723) |
| Merge commit | Stores every parent of a merge commit. | [Details](operations.yaml#L727) |
| Fast-forward and forced push | Applies a fast-forward, or a non-fast-forward update with `git push --force`. | [Details](operations.yaml#L731) |
| Branch moved since Git read it | Rejects the moved branch; rejects the whole push only with `--atomic`. | [Details](operations.yaml#L735) |
| Large push | Accepts chunked and gzip bodies up to 16 MiB. | [Details](operations.yaml#L739) |
| Branch deletion | Deletes the branch under the REST ref update rules. | [Details](operations.yaml#L743) |
| Pull request source branch | Gives an active pull request a new iteration. | [Details](operations.yaml#L747) |
| Content the store can't hold | Reports `ng` and stores nothing for tags, symbolic links, submodules and the like. | [Details](operations.yaml#L751) |
<!-- table:push:end -->

## Policy

The provider stores branch policy configurations per project for two types: **Minimum number of reviewers** (`fa4e907d-c16b-4a4c-9dfa-4906e5d171dd`) and **Status** (`cbdc66da-9728-4af8-aada-9a5a32e4a226`). Older samples name the first "Minimum approval count".

The [policy provider](../../../crates/azure-double-devops/src/policies.rs) follows the [published configuration samples](https://github.com/MicrosoftDocs/vsts-rest-api-specs/tree/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/policy/7.1/httpExamples/configurations) for the minimum-reviewer type and its scope entries. The [Terraform provider](https://github.com/microsoft/terraform-provider-azuredevops/blob/88270f52ecab22b725692d62d17c9b40a2741edc/azuredevops/internal/service/policy/branch/common.go#L28-L38) lists both type IDs, and its [Status check resource](https://github.com/microsoft/terraform-provider-azuredevops/blob/88270f52ecab22b725692d62d17c9b40a2741edc/azuredevops/internal/service/policy/branch/resource_branchpolicy_status_check.go) gives the Status settings.

The display names come from the Policy Types - List output that a [third-party PowerShell module](https://github.com/msc365/az-devops-psmodule/blob/e09f5a64ae15ef936cd1ccac983aa38ab9d1b42e/docs/Get-AdoPolicyType.md) documents, so both names are unresolved. Pull requests created through the API are evaluated against these configurations, and [auto-complete](#git-and-review) waits on their blocking and optional evaluations.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Configuration | Needs boolean `isEnabled` and `isBlocking`, and a `type.id`.<br>Needs `settings.scope` entries with a full branch `refName`. | IDs count up from `1` per project, and aren't reused.<br>A deleted one returns `404 PolicyConfigurationNotFound`. |
| Evaluation | | One per enabled configuration that covers the pull request.<br>A configuration covers a repository and target branch.<br>Computed at each read. |

A stored configuration has `id`, `revision`, `url`, `type` with `id` and `displayName`, `isEnabled`, `isBlocking`, `isDeleted`, `settings`, `createdBy` (the local author), and `createdDate` from the service clock. `matchKind` returns as `Exact`, as the samples return it.

A `null` `repositoryId` covers every repository in the project. An imported pull request returns the evaluations its fixture seeds. Evaluations leave out `notApplicable` unless `includeNotApplicable=true`.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Scope | `matchKind` | None | `Exact` in any ASCII case |
| Minimum reviewers | `minimumApproverCount` | None | A positive number |
| Minimum reviewers | `creatorVoteCounts` | `false` | Boolean |
| Minimum reviewers | `allowDownvotes` | `false` | Boolean |
| Status | `statusName` | None | Nonempty text |
| Status | `statusGenre`<br>`defaultDisplayName` | None | Text |
| Status | `policyApplicability` | `null` | `null`, `0`, or `1` to apply only once a status is posted |
| Status | `invalidateOnSourceUpdate` | `false` | Boolean; counts only statuses of the latest iteration |

### Evaluation results

| Policy | `approved` | `rejected` | `queued` |
|---|---|---|---|
| Minimum reviewers | Enough approvals (vote `5` or `10`)<br>The creator counts only with `creatorVoteCounts` | Any negative vote, the creator's too, unless `allowDownvotes` | Otherwise |
| Status | The latest matching status is `succeeded` | It is `failed` or `error` | No matching status, `pending`, or `notSet` |

A matching status has `context.name` equal to `statusName` and `context.genre` equal to `statusGenre`. A `notApplicable` status, or no status under `policyApplicability` `1`, gives `notApplicable`. An `evaluationId` is a GUID derived from the pull request and the configuration ID, so it stays the same across reads. [Evaluations - List](https://learn.microsoft.com/en-us/rest/api/azure/devops/policy/evaluations/list?view=azure-devops-rest-7.1) doesn't say how the service assigns it.

Evaluations are computed at each read or completion check, so a configuration, vote, or status changes them at once, where the service re-evaluates in the background. The rules follow the [branch policies guide](https://learn.microsoft.com/en-us/azure/devops/repos/git/branch-policies?view=azure-devops) and the [pull request status guide](https://learn.microsoft.com/en-us/azure/devops/repos/git/pull-request-status?view=azure-devops).

These are local choices and unresolved: counting only a matching status, rejecting on the creator's negative vote without `creatorVoteCounts`, `queued` rather than `running` for an unmet policy, and `rejected` for a `failed` or `error` status. So are ID reuse after a delete, the `404` for a deleted configuration, and the `400` for a changed type.

With `invalidateOnSourceUpdate`, a REST or Git push to the source branch, or a completion that rebases it, records a new iteration and returns the evaluation to `queued`. A conditional policy that had a matching status also returns to `queued`, since the status guide says it applies once the first status is posted.

The [Status policy guide](https://learn.microsoft.com/en-us/azure/devops/repos/git/pr-status-policy?view=azure-devops) says this setting resets the status on a source change, and that a status applies only to its iteration's code. A status with an `iterationId` counts when it names the latest iteration. One without it counts only when posted after that iteration was recorded, a local choice.

### Refused requests

| Request | Answer |
|---|---|
| Another policy type<br>A prefix or default-branch scope, or a scope without `refName` | `501` |
| A file-name filter, or a status author<br>A reset-on-push reviewer setting with a value | `501`; `null`, `false`, and empty values are accepted |
| `$top` or `$skip` on evaluations, or an `artifactId` two pull requests share | `501` |
| Other malformed input, or an update that changes the type | `400` |

<!-- table:policy:start -->
Paths are relative to `/{organization}/{projectId}/_apis/policy`.

| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `POST /configurations` | Creates a policy configuration. | client-tested | [Details](operations.yaml#L549) |
| `GET /configurations` | Lists policy configurations. | client-tested | [Details](operations.yaml#L556) |
| `GET /configurations/{configurationId}` | Reads a policy configuration. | client-tested | [Details](operations.yaml#L563) |
| `PUT /configurations/{configurationId}` | Replaces a policy configuration. | client-tested | [Details](operations.yaml#L570) |
| `DELETE /configurations/{configurationId}` | Deletes a policy configuration. | client-tested | [Details](operations.yaml#L577) |
| `GET /evaluations` | Lists a pull request's policy evaluations. | client-tested | [Details](operations.yaml#L584) |
<!-- table:policy:end -->

## Pipelines and build tags

`devops pipeline create` registers a pipeline, and `devops pipeline run complete` completes a run, as the [management reference](../../management-reference.md) describes. No YAML runs and no agent job is queued. [Register and run a pipeline](pipelines.md) shows the workflow, and the [pipelines module](../../../crates/azure-double-devops/src/pipelines.rs) is the source.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Pipeline | Registered by the management command. | IDs count up from `1` per organization, with `folder` `\` and `revision` `1`. |
| Run | Starts `inProgress`, echoing `refName`, `version`, `variables`, and `templateParameters`.<br>Ignores `versionType: "commit"`. | IDs count up from `1` per organization. Named `yyyyMMdd.N`, per pipeline per day.<br>Its ID is the build ID. Listed newest first. `_links.web` isn't served. |
| Build tag | Keeps each tag once. | Lists tags in ordinal order. |

### Refused requests

| Request | Answer |
|---|---|
| A pipeline, run, or build of another project, or an ID that isn't a number | `404` with `PipelineNotFoundException`<br>`PipelineRunNotFoundException`<br>or `BuildNotFoundException` |
| A duplicate pipeline name in a project, or a second completion | `409` |
| Another `versionType` | `501` |
| A tag of only white space, or not UTF-8 once decoded | `400` |
| A pipeline command while the listener is off | `400` |

Azure Double chooses the IDs, names, `folder`, `revision`, list order, tag order, `409` answers, and `typeKey` names without a published source.

<!-- table:pipelines:start -->
Paths are relative to `/{organization}/{projectId}/_apis`.

| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /pipelines` | Lists registered pipelines. | client-tested | [Details](operations.yaml#L595) |
| `GET /pipelines/{pipelineId}` | Reads a pipeline. | client-tested | [Details](operations.yaml#L602) |
| `POST /pipelines/{pipelineId}/runs` | Queues a run. | client-tested | [Details](operations.yaml#L609) |
| `GET /pipelines/{pipelineId}/runs` | Lists a pipeline's runs. | client-tested | [Details](operations.yaml#L616) |
| `GET /pipelines/{pipelineId}/runs/{runId}` | Reads a run. | client-tested | [Details](operations.yaml#L623) |
| `PUT /build/builds/{buildId}/tags/{tag}` | Adds a build tag. | client-tested | [Details](operations.yaml#L630) |
| `GET /build/builds/{buildId}/tags` | Lists a build's tags. | client-tested | [Details](operations.yaml#L637) |
<!-- table:pipelines:end -->

## Self-hosted agents and jobs

Paths start with `/{organization}` and follow the [released agent source](https://github.com/microsoft/azure-pipelines-agent/tree/v5.282.0). Connection data reports the deployment type `hosted`, which the agent reads as Azure DevOps Services. [Run a self-hosted agent](agents.md) shows the workflow.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Agent | Registers in the `Default` pool with its public key. | Lists registered agents. |
| Token | Issued for a signed JSON Web Token (JWT) assertion, for one hour. | |
| Session and message | Only the listener's token, for its own agent. | Delivers the next job, which stays with that agent. |
| Job lock | `PATCH` renews it, and `lockedUntil` reports its end. | Nothing releases a job when the lock ends. |
| Task | `devops task install` adds a task version. | Downloads need `Accept: application/zip`. |
| Timeline, log, and result | Only the job's token, for its own plan. Records merge, ignoring `null` fields. | A log append returns the path `logs/{id}`. |

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Token | Assertion start | None | Up to 300 seconds ahead of the service clock |
| Job | Lock | 300 seconds | Renewed by the agent |
| Task | Package | None | A zip up to 8 MiB, with `task.json` up to 1 MiB |
| Location | Highest version | `7.2` | |

### Refused requests

| Request | Answer |
|---|---|
| No accepted token | `401` |
| An issued token on a session, or another agent's job request | `403` |
| Another agent's session or message<br>A task download without `Accept: application/zip`<br>An unknown plan, timeline, or log | `404` |
| An agent name already registered | `409 TaskAgentExistsException` |
| A task version already installed, or a report after the job completes | `409` |
| A registration without a name, or a base64 `modulus` and `exponent`<br>A name that isn't UTF-8<br>A body or report missing what it needs | `400` |
| Another plan event | `501` |
| A session or job request body that isn't a JSON object | `400` |
| No random source | `500 RandomSourceUnavailable` |

Azure Double chooses these codes, limits, error type names, the record merge, and the `logs/{id}` path without a published source. The [agent reads](https://github.com/microsoft/azure-pipelines-agent/blob/v5.282.0/src/Microsoft.VisualStudio.Services.Agent/Util/ServerUtil.cs) the deployment type `hosted`. A job's token reads tasks and the pool routes. The [management reference](../../management-reference.md) lists `devops task install`, `devops job queue`, and `devops job show`.

### Registration

The source is [agent registration](../../../crates/azure-double-devops/src/agent/registration.rs).

<!-- table:agent-registration:start -->
| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /{organization}/_apis/connectionData` | Returns service identities and the location service. | synthetic | [Details](operations.yaml#L112) |
| `OPTIONS /{organization}/_apis/` | Advertises the agent and worker routes. | synthetic | [Details](operations.yaml#L119) |
| `GET /{organization}/_apis/distributedtask/pools` | Returns the `Default` pool. | synthetic | [Details](operations.yaml#L126) |
| `GET /{organization}/_apis/distributedtask/pools/{poolId}/agents` | Lists registered agents. | synthetic | [Details](operations.yaml#L133) |
| `POST /{organization}/_apis/distributedtask/pools/{poolId}/agents` | Registers an agent and its public key. | synthetic | [Details](operations.yaml#L140) |
| `POST /{organization}/_apis/oauth2/token` | Issues an agent token for a signed JWT assertion. | synthetic | [Details](operations.yaml#L147) |
<!-- table:agent-registration:end -->

### Sessions, job messages and tasks

The source is [jobs](../../../crates/azure-double-devops/src/agent/jobs.rs).

<!-- table:agent-sessions:start -->
Paths are relative to `/{organization}/_apis/distributedtask`.

| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `POST /pools/{poolId}/sessions` | Opens an agent session. | synthetic | [Details](operations.yaml#L158) |
| `DELETE /pools/{poolId}/sessions/{sessionId}` | Closes the agent's session. | synthetic | [Details](operations.yaml#L165) |
| `GET /pools/{poolId}/messages` | Delivers the next job to the agent. | synthetic | [Details](operations.yaml#L172) |
| `DELETE /pools/{poolId}/messages/{messageId}` | Acknowledges a job message. | synthetic | [Details](operations.yaml#L179) |
| `PATCH /pools/{poolId}/jobrequests/{requestId}` | Renews the lock on a job request. | synthetic | [Details](operations.yaml#L186) |
| `GET /tasks/{taskId}` | Downloads a task, with the version in the query. | synthetic | [Details](operations.yaml#L193) |
| `GET /tasks/{taskId}/{versionString}` | Downloads an installed task version. | synthetic | [Details](operations.yaml#L200) |
<!-- table:agent-sessions:end -->

### Job reports

The source is [reports](../../../crates/azure-double-devops/src/agent/reports.rs). A wrong plan returns `404`. After the job completes, each of these routes returns `409`.

<!-- table:job-reports:start -->
Paths are relative to `/{organization}/{scopeIdentifier}/_apis/distributedtask/hubs/{hubName}/plans/{planId}`.

| Route | Summary | Status | Details |
| --- | --- | --- | --- |
| `PATCH /timelines/{timelineId}/records` | Merges timeline records into the job. | synthetic | [Details](operations.yaml#L211) |
| `POST /timelines/{timelineId}/records/{recordId}/feed` | Stores live console lines. | synthetic | [Details](operations.yaml#L218) |
| `POST /logs` | Creates a job log. | synthetic | [Details](operations.yaml#L225) |
| `POST /logs/{logId}` | Appends to a job log. | synthetic | [Details](operations.yaml#L232) |
| `POST /events` | Stores the job's result. | synthetic | [Details](operations.yaml#L239) |
<!-- table:job-reports:end -->

## Pull request fixtures

`devops scenario import` loads a pull request fixture, with no Azure DevOps equivalent. [Import or export a pull request](fixtures.md) shows the procedure.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Fixture | An identical document imports again unchanged. Import takes no `If-Match`. | `scenario show` exports it, without status IDs. |
| Pull request | Its ID names one pull request in its organization. | Returns `isRequired` and `isDraft` only when `true`. |
| Status | Optional `description`, `createdBy`, and RFC 3339 dates.<br>Optional absolute `http` or `https` `targetUrl`. | Numbered from `1` in fixture order, before posted statuses. |
| Policy evaluation | `artifactId` `vstfs:///CodeReview/CodeReviewId/{projectId}/{pullRequestId}`<br>A `configuration` with a positive `id`, `isEnabled`, `isBlocking`, and `type`. | Returned as seeded. Without a `configuration`, none. |

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Label | `active` | `true` | Boolean, with a nonempty `name` |
| Evaluation configuration | `revision` | `1` | A number |
| Evaluation configuration | `isDeleted` | `false` | Boolean |
| Evaluation configuration | `settings` | Empty | An object |
| Pull request | `autoCompleteSetBy` | None | An identity with `id`, `displayName`, and optional `uniqueName` |
| Completion | `mergeStrategy` | None | `noFastForward`, `squash`, `rebase`, or `rebaseMerge` |
| Completion | `deleteSourceBranch`<br>`transitionWorkItems` | None | Boolean |
| Completion | `mergeCommitMessage` | None | Text |
| Merge commits | `commitId` | None | 40 hexadecimal digits |

### Refused requests

| Request | Answer |
|---|---|
| A different document at the same IDs | `409 FixtureAlreadyExists` |
| A repository name or ID paired differently from the one the project holds | `409 RepositoryAlreadyExists` |
| A pull request ID another repository holds | Refused |
| An unknown management operation | `404 UnknownOperation` |

## Local extension hosting

These are Azure Double routes, with no Azure DevOps equivalent, and take no `api-version` or marker. [Install and run Request Review](extensions.md) shows the procedure, and [Supported local packages](extensions.md#supported-local-packages) lists what a package can contribute, and [Cases by client](clients.md#cases-by-client) gives the scope of the tests.

### Resources

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Package | Installs a trusted VSIX: `200` with the contribution, asset URLs, and an ETag. | Lists installed packages, without feature state. |
| Project feature | Turns a declared feature on or off per project. | |
| Asset | | Serves addressable files, with up to three URL-safe path segments. |
| Context | | What an extension view reads, including local notifications. |

The iframe uses the separate DevOps origin, `sandbox="allow-scripts allow-same-origin"`, and a local-only content security policy. Request Review's three writes are separate, so a later failure keeps an earlier vote reset or comment.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Package | Compressed size | None | Up to 8 MiB |
| Package | Entries | None | Up to 256, each up to 4 MiB |
| Package | Expanded size | None | Up to 16 MiB |
| `vso.code` package | Contributions | None | Up to 64 |

### Host services

| Service | What the extension gets |
|---|---|
| `getHost()` | `type` `4`, `isHosted` `true`, `serviceVersion` `7.1`<br>The organization name as `id` and `name` |
| `getPageRoute()` | `azure-double.devops.pull-request`<br>`azure-double.devops.repos`<br>`azure-double.devops.project-settings` |
| Location service | The organization URL for core, Git, policy, pipelines, and build<br>The same URL for `getServiceLocation()` |
| `openMessageDialog()` | A text dialog with an optional title |
| Context, marker, navigation, and query parameters<br>Project and repository lookup, load, and resize | Supported |

### Refused requests

| Request | Answer |
|---|---|
| An invalid archive | `400` |
| A package already installed | `409` |
| A browser write from another origin | `403` |
| Traversal or duplicate paths<br>Custom contribution types, or feature override rules | Refused |
| An undeclared file | `404` |
| `getAppToken()`, `routeUrl()`<br>Other host services, areas, service types, or host levels<br>Dialog options, or browser alerts | Fails |
| Generated REST methods, which send `7.2-preview` | `501`; `beginRequest()` with `7.1` works |

### Contributions

<!-- table:contributions:start -->
| Contribution | Summary | Details |
| --- | --- | --- |
| `ms.vss-web.tab` | A PR tab in `ms.vss-code-web.pr-tabs`; gets project, repository and PR. | [Details](operations.yaml#L759) |
| `ms.vss-web.hub` | A Repos hub in `ms.vss-code-web.code-hub-group`; gets project and repository. | [Details](operations.yaml#L763) |
| `ms.vss-web.hub` | A settings hub in `ms.vss-web.project-admin-hub-group`; gets the project only. | [Details](operations.yaml#L767) |
| `ms.vss-web.feature` | A default-off project feature, in `ms.vss-web.managed-features`. | [Details](operations.yaml#L771) |
| `ms.vss-web.action` | A PR action in `ms.vss-code-web.pull-request-action-menu`; calls `execute`. | [Details](operations.yaml#L775) |
<!-- table:contributions:end -->

### Extension routes

The portal listener serves the management routes, and the [management reference](../../management-reference.md) lists every management command, including scenario import:

<!-- table:extension-management:start -->
Paths are relative to `/api/management/devops/extensions`.

| Portal route | Summary | Details |
| --- | --- | --- |
| `POST /{organization}` | Installs a trusted VSIX. | [Details](operations.yaml#L648) |
| `GET /{organization}` | Lists installed extensions. | [Details](operations.yaml#L652) |
| `PUT /{organization}/{publisherId}/{extensionId}/projects/{projectId}/features/{featureId}` | Turns a declared feature on or off. | [Details](operations.yaml#L656) |
<!-- table:extension-management:end -->

The portal listener also serves the context an extension view reads:

<!-- table:extension-context:start -->
Paths are relative to `/api/devops/context`.

| Portal route | Summary | Details |
| --- | --- | --- |
| `GET /{organization}/{projectId}/{repositoryId}/{pullRequestId}` | Reads the context an extension view gets. | [Details](operations.yaml#L664) |
<!-- table:extension-context:end -->

The DevOps listener serves extension assets:

<!-- table:extension-assets:start -->
Paths are relative to `/{organization}/_extensions/{publisher}/{extension}/{version}`.

| DevOps route | Summary | Details |
| --- | --- | --- |
| `GET /{asset}` | Serves an extension asset. | [Details](operations.yaml#L672) |
| `GET /{folder}/{asset}` | Serves an extension asset. | [Details](operations.yaml#L676) |
| `GET /{folder}/{subfolder}/{asset}` | Serves an extension asset. | [Details](operations.yaml#L680) |
<!-- table:extension-assets:end -->

## Status labels

The Status column of each route table means:

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| client-tested | A suite drives the route through the released `azure-devops-node-api` 17.0.2. |
| synthetic | Tests send synthetic requests rather than a released client's. |
| stock-git | Tests drive the route with stock Git. |
<!-- table:statuses:end -->

Each row's details in [operations.yaml](operations.yaml) say more about its status.
