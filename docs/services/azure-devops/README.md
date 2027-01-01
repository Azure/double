# Azure DevOps

Test tools that work with [Azure DevOps](https://learn.microsoft.com/en-us/azure/devops/user-guide/what-is-azure-devops) projects, Git repositories, pull requests, branch policies, and pipeline runs locally. A released client creates projects and repositories, pushes commits over REST or stock Git, reviews and completes pull requests, and reads the pipeline results a test sets.

The portal also installs and runs an unmodified extension such as [Request Review](https://github.com/dblock/ado-request-review), and the released Azure Pipelines agent takes a queued job. Everything uses fictional data.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Run a Node client, stock Git, agent, or extension sample against the listener. |
| [Create a project](projects.md) | Create and read a project, and sign in with a Microsoft Entra token. |
| [Create repositories and pull requests](git.md) | Push commits, open and complete a pull request, and clone and push with Git. |
| [Import a pull request fixture](fixtures.md) | Seed a pull request with reviewers and review evidence, without Git history. |
| [Queue and complete pipeline runs](pipelines.md) | Register a pipeline, queue a run, set its result, and tag its build. |
| [Run a self-hosted agent](agents.md) | Register the released agent, install the `CmdLine` task, and run a queued job. |
| [Install and run Request Review](extensions.md) | Install an extension package (VSIX) and use its pull request tab. |

## Emulated scenarios

Each scenario links to the tests that run it, each named with its file extension, so you can read working code for the calls your test makes. A ⚠️ links to a difference from Azure.

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Projects | A created project is queued, and its operation has already succeeded.<br>Each organization sees only its own projects. | [`the released client creates distinct projects and retrieves their own state.js`](../../../tests/clients/azure-devops/projects.test.js#L42)<br>[`overlapping creates preserve every project and fresh instances share no state.js`](../../../tests/clients/azure-devops/projects.test.js#L139) | [⚠️](differences.md#project-creation) |
| Sign-in | The marker works as a bearer token or a Basic password.<br>An Entra token for Azure DevOps works as a bearer token.<br>A token for another resource gets `401`. | [`project and Git operations take the marker as a Basic password.js`](../../../tests/clients/azure-devops/reads.test.js#L277)<br>[`smart Git over HTTPS takes the Entra token that the REST routes take.js`](../../../tests/clients/azure-devops/entra.test.js#L109) | [⚠️](differences.md#sign-in) |
| Repositories and pushes | Pushes store commits with Git object IDs.<br>Earlier file versions stay readable.<br>A push from a stale head returns `409` and stores nothing. | [`identical commit objects retain their original metadata across branches.js`](../../../tests/clients/azure-devops/git.test.js#L269)<br>[`item links retain their resolved revision after the default branch moves.js`](../../../tests/clients/azure-devops/git.test.js#L255) | [⚠️](differences.md#rest-commit-author) |
| Branches | A ref update creates or deletes a branch only when its old object ID matches.<br>A push can start a branch from an existing commit or push merge commits. | [`the released client deletes a branch only when its old object ID matches.js`](../../../tests/clients/azure-devops/git.test.js#L211)<br>[`the released client pushes merge commits with the parents each commit names.js`](../../../tests/clients/azure-devops/git.test.js#L675) | [⚠️](differences.md#nested-branch-names) |
| Pull requests and reviewers | A pull request keeps its reviewers, votes, and flags.<br>An extension sees the same state. | [`scenario show and import round-trip a reviewer assigned by the released SDK.js`](../../../tests/clients/azure-devops/extension.test.js#L251)<br>[`the released client reads a pull request by ID without its repository.js`](../../../tests/clients/azure-devops/reads.test.js#L211) |  |
| Threads and comments | A client adds, edits, and deletes threads and comments.<br>A mention records a local notification, and no email is sent. | [`the released client edits an imported pull request's threads and comments.js`](../../../tests/clients/azure-devops/extension.test.js#L156) | [⚠️](differences.md#mentions) |
| Labels, statuses, and iterations | Labels and statuses are added and removed.<br>A pull request gains an iteration at creation and for each new source head. | [`the released client adds, lists and removes pull request labels.js`](../../../tests/clients/azure-devops/evidence.test.js#L266)<br>[`the released client posts and removes pull request statuses.js`](../../../tests/clients/azure-devops/evidence.test.js#L310)<br>[`a pull request created through the API takes statuses for its iterations.js`](../../../tests/clients/azure-devops/evidence.test.js#L374) | [⚠️](differences.md#labels-on-closed-pull-requests) |
| Completing pull requests | Completion merges with no fast-forward, or squashes, rebases, or rebase-merges.<br>A conflict or a stale source commit changes nothing. | [`every strategy merges a file whose branches change different lines of it.js`](../../../tests/clients/azure-devops/git.test.js#L582)<br>[`auto-complete that meets a merge conflict leaves the pull request active.js`](../../../tests/clients/azure-devops/policies.test.js#L250) |  |
| Listing pull requests | Lists filter by status, branch, reviewer, repository, and time range.<br>Each listed description is cut to 400 characters. | [`the released client lists active pull requests on an exact target branch.js`](../../../tests/clients/azure-devops/reads.test.js#L55)<br>[`the released client lists a project's pull requests across repositories.js`](../../../tests/clients/azure-devops/reads.test.js#L86)<br>[`the released client lists pull requests created or closed in a time range.js`](../../../tests/clients/azure-devops/reads.test.js#L134) |  |
| Branch policies and auto-complete | Policy configurations are created, updated, and deleted.<br>A pull request completes only once its blocking policies are approved. | [`a pull request isn't completed until its blocking policies are approved.js`](../../../tests/clients/azure-devops/policies.test.js#L174)<br>[`auto-complete waits on a failing status and is cancelled with the empty GUID.js`](../../../tests/clients/azure-devops/policies.test.js#L225) | [⚠️](differences.md#branch-policy-types) |
| Pull request fixtures | An imported pull request answers with its seeded reviewers, iterations,<br>statuses, and policy evaluations. | [`seeded evidence exports unchanged and invalid evidence is refused.js`](../../../tests/clients/azure-devops/evidence.test.js#L168)<br>[`the released client tells the current check from a stale one.js`](../../../tests/clients/azure-devops/evidence.test.js#L74) |  |
| Clone and fetch with Git | Stock Git clones and fetches branches and commits that REST pushed.<br>It reads a completed pull request's merge commit. | [`smart Git over HTTPS takes the Entra token that the REST routes take.js`](../../../tests/clients/azure-devops/entra.test.js#L109)<br>[`test_clone_by_name_from_rest_state.rs`](../../../tests/acceptance/azure-devops/git_smart_http.rs#L350)<br>[`test_fetch_pull_request_merge_with_both_parents.rs`](../../../tests/acceptance/azure-devops/git_smart_http.rs#L458) | [⚠️](differences.md#missing-git-repository) |
| Push with Git | Stock Git pushes new branches, merges, forced updates, and deletions.<br>REST reads them back. A moved branch fails an atomic push. | [`test_push_new_branch_with_several_commits.rs`](../../../tests/acceptance/azure-devops/git_smart_http.rs#L755)<br>[`test_atomic_push_after_the_branch_moves.rs`](../../../tests/acceptance/azure-devops/git_smart_http.rs#L1024)<br>[`test_push_to_pull_request_source_adds_iteration.rs`](../../../tests/acceptance/azure-devops/git_smart_http.rs#L966) | [⚠️](differences.md#forced-pushes-and-deletions) |
| Pipelines and build tags | A registered pipeline is readable.<br>A queued run stays in progress until the test completes it.<br>Its build takes tags. | [`the released client queues pipeline runs and reads their test-set results.js`](../../../tests/clients/azure-devops/pipelines.test.js#L72)<br>[`the released client tags a run's build.js`](../../../tests/clients/azure-devops/pipelines.test.js#L169) | [⚠️](differences.md#pipelines) |
| Self-hosted agent | The released agent registers in the `Default` pool and takes a queued job.<br>It runs the script and reports the result and log. | [`run_once_takes_queued_job.rs`](../../../crates/azure-double/tests/devops_node.rs#L363)<br>[`script_step_nonzero_exit_failed.rs`](../../../crates/azure-double/tests/devops_node.rs#L395) | [⚠️](differences.md#self-hosted-agent) |
| Extensions | An installed VSIX serves its unchanged files.<br>Its tab reaches the organization through the extension SDK. | [`the DevOps portal opens a local PR and runs the uploaded synthetic tab.mjs`](../../../portal/tests/management/devops.test.mjs#L104)<br>[`DevOps extension install rejects If-Match without installing a package.mjs`](../../../portal/tests/management/devops.test.mjs#L89) | [⚠️](differences.md#extension-routes) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | Which routes can a test call, and what does each refuse? |
| [Coverage](coverage.md) | Which operations in the pinned specifications does Azure Double serve? |
| [Differences from Azure DevOps](differences.md) | Where can a test that passes locally behave differently in Azure DevOps? |
| [Tested clients](clients.md) | Which clients verified these behaviors, and how do I run them? |
