# Create repositories and pull requests

[Azure DevOps](README.md) / Create repositories and pull requests

Create a repository, push commits, open a pull request with reviewers, complete it, and clone, fetch, and push with stock Git. Repositories and pull requests live in the listener process.

## Address a project

Configure `WebApi` with the [organization URL and marker](connect.md#javascript-node-client). For a `dev.azure.com/{organization}/{project}` address, replace the origin with the local listener and pass the project to each Git method. With the organization URL `http://127.0.0.1:<port>/fabrikam/`, `git.getRepositories("Review Sandbox")` reads `/fabrikam/Review%20Sandbox/_apis/git/repositories`.

Pass either the exact project name or its ID. Both reach the same repository and review state, and links carry the project ID. For example, a reviewer vote recorded by project name reads back by ID. A project with the same name in another organization has separate state. The tests don't cover a project name that matches another project's ID.

## Push commits and open a pull request

The released client builds a review without a fixture import:

```javascript
const git = await api.getGitApi(); // api is WebApi configured with the local organization URL
const repository = await git.createRepository({ name: "review-demo" }, projectId);
const zero = "0".repeat(40);
const initial = await git.createPush({
  refUpdates: [{ name: "refs/heads/main", oldObjectId: zero }],
  commits: [{
    comment: "Initialize",
    changes: [{
      changeType: 1,
      item: { path: "/README.md" },
      newContent: { content: "Review demo\n", contentType: 0 },
    }],
  }],
}, repository.id, projectId);
await git.updateRefs([{
  name: "refs/heads/review-demo",
  oldObjectId: zero,
  newObjectId: initial.commits[0].commitId,
}], repository.id, projectId);
await git.createPush({
  refUpdates: [{ name: "refs/heads/review-demo", oldObjectId: initial.commits[0].commitId }],
  commits: [{
    comment: "Update the checklist",
    changes: [{
      changeType: 2,
      item: { path: "/README.md" },
      newContent: { content: "Updated review checklist\n", contentType: 0 },
    }],
  }],
}, repository.id, projectId);
const pr = await git.createPullRequest({
  title: "Review the checklist",
  sourceRefName: "refs/heads/review-demo",
  targetRefName: "refs/heads/main",
}, repository.id, projectId);
const reviewers = [
  { id: "30000000-0000-4000-8000-000000000001", displayName: "Avery Green", vote: 10 },
  { id: "30000000-0000-4000-8000-000000000002", displayName: "Casey Reed", vote: -5 },
  { id: "30000000-0000-4000-8000-000000000003", displayName: "Jordan Lee", vote: 0 },
];
await git.createPullRequestReviewers(
  reviewers.map(({ id, displayName }) => ({ id, displayName })),
  repository.id, pr.pullRequestId, projectId,
);
for (const { id, vote } of reviewers) {
  if (vote !== 0) await git.createPullRequestReviewer({ id, vote }, repository.id, pr.pullRequestId, id, projectId);
}
```

1. `createRepository` takes a `name` that is unique in the project, compared without ASCII case.
2. The zero object ID creates a branch. A push from the current head adds commits; a stale head returns `409` and stores nothing.
3. `updateRefs` creates a branch from a commit, and deletes one with a zero `newObjectId`. Each ref reports `success` and `updateStatus`, such as `staleOldObjectId`.
4. `createPullRequest` takes a `title`, an optional `description`, and the source and target branches.
5. `createPullRequestReviewers` assigns 1 to 100 reviewers, and `createPullRequestReviewer` sets a vote of `-10`, `-5`, `0`, `5`, or `10`. Reviewer names are metadata you supply, with no directory lookup.

REST commits have the fictional author `Local Author <author@example.test>`, and their dates come from the [service clock](../../management.md#service-time). Each commit holds an immutable file snapshot and the tree and commit IDs that Git computes, so earlier file versions stay readable. The [Git settings](operations.md#git-and-review) table gives the sizes a push takes and each request's rules.

A push records a merge commit when a commit's `parents` lists the branch head, or the commit before it in the push, followed by other commits in the repository. When a push creates a branch, its first commit's `parents` can list existing commits, so the new branch's history includes theirs.

A ref update reports `success` and `updateStatus` for each ref: `staleOldObjectId`, `unresolvableToCommit`, `invalidRefName` for a name that isn't a valid `refs/heads/` branch, or `succeededNonExistentRef` for a deletion of a missing branch.

A push validates its whole commit sequence before one version-checked state change, so a failed later commit leaves no earlier one. REST writes start no Git process and create no files on disk.

Reviewer names are local identity metadata the request supplies, not a directory lookup or permission check. Reviewer names and flags survive vote-only writes, and an invalid batch assignment commits nothing.

## List pull requests

`getPullRequests` and the project-wide `getPullRequestsByProject` filter by status, source branch, reviewer, and, across the project, repository. Both take a time range, `minTime` and `maxTime`, on the date that `queryTimeRangeType` names, and cut each `description` to 400 characters.

The pinned client's generated `getPullRequests` requires a criteria object and sends an empty one as `searchCriteria=[object Object]`, which returns `501`. Pass criteria such as `{status: PullRequestStatus.Active, targetRefName}`, which it sends as `searchCriteria.status=1` and `searchCriteria.targetRefName`, or list without criteria through the client's public REST client.

## Complete a pull request

Completing a pull request whose target branch lacks its source commit merges the branches with the `noFastForward`, `squash`, `rebase`, or `rebaseMerge` strategy. A three-way merge against the single merge base produces the merged files, and a file that both branches change on different lines merges line by line.

`noFastForward` and `rebaseMerge` store a commit with two parents. A conflict or a stale source commit changes nothing.

An active pull request gains an iteration when it's created and each time a push, a ref update, or a completion moves its source branch to a new head.

Branch policies can hold a completion back, as [Operations](operations.md#policy) describes. The reviewer reset, thread, and flag requests an extension sends read and change the same pull request, and the portal context opens pull requests the client creates.

The [Git scenarios](../../../tests/clients/azure-devops/git.test.js) run these steps through the released client and recompute each Git object ID with Node's crypto library. They also race stale pushes and duplicate names, follow item links after branch moves, repeat identical commits across a fractional-second clock change, and complete pull requests with each merge strategy.

They check that overlapping lines, a file against a directory, a stale source commit, each unsupported history or message, or deleting a branch another active pull request names leaves the branches and the pull request unchanged. The [reads suite](../../../tests/clients/azure-devops/reads.test.js) checks the list criteria. [Run the client tests](clients.md#run-the-client-tests) runs them.

## Clone and fetch over HTTPS

1. [Start the listener over HTTPS](connect.md#start-the-listener), and create the project, the repository, and a first commit through REST.
2. Give Git the installation root with `http.sslCAInfo`, keep certificate verification on, and set `protocol.version=2`.
3. Clone `https://localhost:7499/fabrikam/Workshop/_git/Library`, with project and repository names and spaces encoded as `%20`.
4. Send the marker as the Basic password or a bearer header, as [Connect a client](connect.md#stock-git) shows. A request without it gets `401` with a Basic challenge.

Git reads the same branches and commits as REST, including a completed pull request's merge commit. [Clone and fetch with Git](operations.md#clone-and-fetch-with-git) lists each scenario and what the listener does.

The [acceptance driver](../../../tests/acceptance/azure-devops/git_smart_http.rs) targets Git 2.98.0 and compares stock Git's checkout, objects, and refs with REST readback. The [Coverage workflow](../../continuous-integration.md#test-coverage) runs it with its runner's Git, and the scenarios were also checked by hand with Git 2.56.1 on Windows.

The scope leaves out ID-based clone URLs, non-HTTPS Git transports, shallow clones, and Git Large File Storage (LFS). The local `404` for a missing project or repository doesn't establish what Azure Repos sends.

## Push over HTTPS

Push to the same clone URL with the same settings. A push stores its commits in the state REST reads, so REST refs, commits, items, and pushes, and later clones, read them. Each commit keeps the author, committer, dates, message, and ID that Git wrote. A push that moves a pull request's source branch adds an iteration.

A forced push applies a non-fast-forward update. A branch that moved since Git read it is rejected, and `--atomic` rejects the whole push. Tags, symbolic links, and submodules return `ng` and store nothing. [Push with Git](operations.md#push-with-git) lists each scenario.

The acceptance driver reads each push back through REST and a fresh clone checked with `git fsck --strict`. Its `pre-push` hook moves a branch through REST between Git's discovery and its push, so an atomic push meets a moved branch. Azure Repos requires the Force push permission for a forced push and a branch deletion; the listener checks no permissions.
