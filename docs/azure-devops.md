# Azure DevOps experiments

The experimental [Azure DevOps](https://learn.microsoft.com/en-us/azure/devops/user-guide/what-is-azure-devops) provider exercises project and Git REST workflows through `azure-devops-node-api` 17.0.2 and runs the unmodified [Request Review extension](https://github.com/dblock/ado-request-review) against stored local PRs. The DevOps listener runs only when selected. These are local client-compatibility experiments, not reference-validated Azure DevOps support or a replacement for Azure DevOps Server.

## Run the experiment

Build the executable from the repository root with `cargo build --locked -p azure-double`. Start it with `azure-double start --devops-port 0 --output json`, using the built executable. The operating system chooses the DevOps port; the readiness JSON reports its URL as `endpoints.devOps`. The other listeners retain their usual defaults. Set their port options to `0` too when running multiple instances.

The organization URL is that endpoint followed by a fictional organization and a trailing slash, such as `http://127.0.0.1:<port>/fabrikam/`. Organization paths are independent local namespaces, created on demand, not provisioned Azure DevOps organizations.

Configure the released client with this URL and `getBearerHandler("azure-double-local")`. The marker is fictional, not a credential or an authorization model. DevOps REST operations reject a different marker with `401`; installed static assets are anonymous so a browser can load the iframe and its bundled files. Never supply a real token. The scenario uses the client's documented `allowRedirects: false` and `socketTimeout: 5000` options. It does not disable certificate checks or patch the client. The client accepts plain HTTP for this loopback endpoint.

The listener is off by default. `--devops-port <port>` selects plain HTTP; `--devops-origin <https-origin>` selects HTTPS through the [existing listener controls](cli.md#serve-a-listener-over-https). It participates in `--bind` like the other service listeners. The portal remains separate.

## What the client exercises

The [provider](../crates/azure-double-devops/src/lib.rs) registers the following routes on `Host::DevOps`. Ordinary operations accept API version `7.1` in the query string or `Accept` header. Discovery advertises a maximum and released version of `7.1`, allowing the unmodified client to negotiate down from its generated `7.2-preview` requests.

| Method and organization-relative path | Behavior |
|---|---|
| `OPTIONS /_apis/Location` | Advertise the resource-area discovery route |
| `GET /_apis/resourceAreas` | Return the Core and Git resource areas at this instance's local organization URL |
| `OPTIONS /_apis/core` | Advertise the projects route |
| `POST /_apis/projects` | Store private project metadata and a completed operation atomically; return a `202` queued operation reference |
| `GET /_apis/operations/{operationId}` | Return the completed operation and a local project-result URL |
| `GET /_apis/projects/{projectId}` | Retrieve this organization's stored metadata by ID; include capabilities only with `includeCapabilities=true` |

The request contains a nonempty `name`, an optional string `description`, optional private `visibility`, and these exact capabilities from Microsoft's [project-create example](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/create?view=azure-devops-rest-7.1):

```json
{
  "versioncontrol": { "sourceControlType": "Git" },
  "processTemplate": { "templateTypeId": "6b724908-ef14-45cf-84f8-768b5384da45" }
}
```

The provider stores those capabilities as metadata. Project creation initializes no Git history, process, team, permissions, pipeline, or extension. Create Git repositories explicitly with the SDK, or import a PR fixture as described below; local extensions also require an explicit install. Unknown project fields, other capabilities or visibility, duplicate project names within one organization, history, plugin-specific polling, and API versions other than `7.1` return `501`, not a fabricated success. These are local scope errors, not reproduced Azure DevOps error contracts. A project or operation ID from another organization returns `404`. The same project name can be used in different organizations.

Creation commits metadata and the successful operation before replying. The queued reference describes acceptance; polling immediately returns `succeeded`. There is no simulated queue duration, background worker, failure progression, or poll-count-dependent state change. State lasts for this process only. Generated identifiers come from the provider's injected `Randomness`; the executable creates a fresh source at startup.

The sequence shows the actual released-client path. Polling uses the SDK's public REST client because this release does not provide a generated operations API.

```mermaid
sequenceDiagram
    participant Scenario
    participant SDK as azure-devops-node-api 17.0.2
    participant Server as Azure Double DevOps listener
    Scenario->>SDK: getCoreApi()
    SDK->>Server: OPTIONS Location, GET resourceAreas, OPTIONS core
    Server-->>SDK: Local Core URL and version 7.1 locations
    Scenario->>SDK: queueCreateProject(metadata)
    SDK->>Server: POST projects
    Server-->>SDK: 202 queued operation reference
    Scenario->>SDK: core.rest.get(operation URL)
    SDK->>Server: GET operations/{id}
    Server-->>SDK: succeeded, local project-result URL
    Scenario->>SDK: getProject(project ID, true)
    SDK->>Server: GET projects/{id}
    Server-->>SDK: Stored project metadata
```

## Evidence and boundaries

The exact npm release and its transitive dependencies are pinned in the [client project](../tests/clients/azure-devops/package.json) and [lockfile](../tests/clients/azure-devops/package-lock.json). The published package's `WebApi.js`, `LocationsApi.js`, `VsoClient.js`, `CoreApi.js`, and `ClientApiBases.js` establish the discovery sequence, location IDs, API-version negotiation, headers, and response deserialization. These files establish client behavior, not service fidelity.

Microsoft documents [project retrieval](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/get?view=azure-devops-rest-7.1) and [operation retrieval](https://learn.microsoft.com/en-us/rest/api/azure/devops/operations/operations/get?view=azure-devops-rest-7.1). The project-create documentation lists `200` in its response table and `202` in its example. This experiment uses the `202` example. A client accepting that response does not resolve the documentation discrepancy or establish which responses the live service returns.

The [real-client scenarios](../tests/clients/azure-devops/projects.test.js) start the built executable, allocate every port dynamically, create differently named projects, check operation and project URLs, retrieve earlier state, check organization and process isolation, overlap independent creates, and verify rejection without mutation. They use fictional input and no Azure credentials or account. They are product tests, not mock-server tests.

The pinned `typed-rest-client` 3.1.3 resolves a `404` to a null result rather than throwing. The isolation assertions check both the generated client's null result and the REST client's exposed HTTP status.

To run them, first restore packages with `npm ci --ignore-scripts --no-audit --no-fund` from the client project's directory. Then run this command from the repository root:

```console
cargo test --locked -p azure-double --features engine --test devops_node
```

The test starts and stops only its own child processes. Node.js is required, and `AZURE_DOUBLE_BIN` can select an executable when running `npm test` directly from the client project. For acceptance evidence, restore dependencies during the networked preparation phase, then run the test in its own [acceptance container](design/factory.md#acceptance-environment) with external networking disabled. A native test run alone does not establish that isolation.

Live-service reference validation and isolated-container acceptance are separate requirements before promoting these experiments to the support matrix. They do not establish project-name validation, duplicate-name error semantics, real authentication or authorization, provisioning side effects, timing, failed operations, Git transport, pipelines, Marketplace installation, or delivery of review notifications.

## Create repositories and pull requests through the SDK

The Git client discovers its resource area and negotiates API version `7.1` through `OPTIONS /_apis/git`. The following paths are relative to `/{organization}/{projectId}/_apis/git`; project and repository path arguments are IDs. The same fictional bearer marker applies.

| Method and suffix | Behavior |
|---|---|
| `POST /repositories` | Create an empty, named repository in an existing project |
| `GET /repositories` and `/repositories/{repositoryId}` | List this project's repositories or retrieve one |
| `POST /repositories/{repositoryId}/pushes` | Atomically create linear commits and update one branch using its expected old object ID |
| `GET /repositories/{repositoryId}/pushes/{pushId}` | Read a stored push, with optional `includeCommits` from 0 to 16 and boolean `includeRefUpdates` |
| `GET /repositories/{repositoryId}/commits/{commitId}` | Read immutable commit metadata and parent/tree IDs |
| `GET /repositories/{repositoryId}/refs` | Read branch heads, optionally filtered by an encoded `filter` such as `heads/` |
| `POST /repositories/{repositoryId}/refs` | Create or fast-forward one branch to an existing commit |
| `GET /repositories/{repositoryId}/items` | Retrieve a UTF-8 file by `path`, with optional `includeContent=true` and branch or commit version descriptor |
| `POST /repositories/{repositoryId}/pullRequests` | Create an active PR between two existing, distinct branches |
| `GET /repositories/{repositoryId}/pullRequests` | List active PRs with empty search criteria |
| `GET` or `POST /repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers` | List reviewers or assign a batch of identity references |
| `GET`, `PUT` or `DELETE /repositories/{repositoryId}/pullRequests/{pullRequestId}/reviewers/{reviewerId}` | Read, assign/vote or remove one reviewer |

Repository names are unique within a project, compared without ASCII case. Creation accepts `name` and an optional matching `project: {id}`; other fields fail explicitly. A push accepts one `refUpdates` entry with `name` and `oldObjectId`, and 1 to 16 `commits`. Each commit has a nonempty `comment` up to 4096 bytes and 1 to 256 file `changes`. The supported change types are add, edit and delete. Add/edit supply `newContent` with raw text or base64-encoded UTF-8 text. Files are limited to 1 MiB each; a snapshot holds at most 1024 files and 16 MiB. Paths are absolute repository paths without traversal segments or `.git` directories.

Commits contain immutable file snapshots, a canonical Git tree ID, and a canonical SHA-1 Git commit ID. Nested trees use Git's directory ordering and file modes. Hashing reuses `ring`, already used for TLS, rather than a custom hash implementation; SDK query strings use `percent-encoding` for UTF-8 paths. All commit authors and pushers use the fictional `Local Author <author@example.test>` identity, and timestamps come from the shared service clock. The objects stay in memory; these REST operations do not start a Git process, create files on disk or provide clone/fetch/push transport.

The zero object ID, `"0".repeat(40)`, creates a branch. A normal push must supply its current head; a stale head returns `409` without storing any commits, files or push IDs. Ref-update responses instead carry the SDK's per-ref `success` and `updateStatus`, including `staleOldObjectId` and `unresolvableToCommit`. Non-fast-forward updates, branch deletion and multi-ref updates fail explicitly. A push validates its entire commit sequence before publishing one version-checked state change, so a failed later commit cannot leave an earlier one behind.

The released SDK can build the review scenario without a PR import:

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

PR creation accepts `title`, optional `description`, `sourceRefName` and `targetRefName`. PR numbers increase within each repository; duplicate active source/target pairs return `409`. Reviewer assignment accepts `id`, optional `displayName`/`uniqueName`, and, for individual `PUT`, `vote`. Votes are `-10`, `-5`, `0`, `5` or `10`. Names are supplied local identity metadata, not a directory lookup or permission check. Existing reviewer names and flags survive vote-only writes. Invalid batch assignments commit nothing. The original reviewer-reset, thread and flag APIs read and modify this same PR state, and the Portal context can open SDK-created PRs.

The [Git scenarios](../tests/clients/azure-devops/git.test.js) run the built product through the unmodified released SDK. They independently recompute Git object IDs with Node's crypto library, check historical file contents and nested/encoded paths, race stale pushes and duplicate names, reject partial multi-commit writes, exercise reviewer assignment/voting/removal, and read the resulting PR through the Portal context. The SDK serializes empty PR search criteria as `searchCriteria=[object Object]`; this exact empty-filter representation is accepted. Other search filters and unrelated query options fail explicitly. Run `npm test` from the client directory after building and restoring its pinned dependencies.

This slice follows [Stay on the machine](design/principles.md#p1-stay-on-the-machine) and [No telemetry leaves the machine](design/principles.md#p2-no-telemetry-leaves-the-machine): every URL is local and requests change only process state. The scenarios use the published SDK unchanged ([Work with the clients customers ship](design/principles.md#p4-work-with-the-clients-customers-ship)), stop the service clock ([Tests control every input](design/principles.md#p7-tests-control-every-input)), exercise optimistic writes ([No locks](design/principles.md#p9-no-locks)), and assert actual returned state ([Evidence decides](design/principles.md#p13-evidence-decides)). These checks establish the listed local scenario, not live-service fidelity or container isolation.

## Import a local pull request

The `azure-double devops scenario import` management command creates one repository and PR fixture in an existing project. It is an Azure Double fixture loader, not an implementation of repository creation, branch pushes, commits or PR creation in Azure DevOps. Its [sample document](../tests/clients/azure-devops/review-scenario.json) contains fictional identities, a repository, and PR 42 with three different reviewer votes.

Create the project with the Core client first, then run this command from the repository root with its returned project ID and this instance's Portal URL:

```powershell
azure-double devops scenario import --organization fabrikam --project-id <project-id> --scenario tests\clients\azure-devops\review-scenario.json --portal <portal-url>
```

The same operation appears as a form on **Management** and as `POST /api/management/devops/scenarios/{organization}/{projectId}` with `{"scenario": <document>}`. The response includes the project, repository and PR IDs and an ETag. Import only creates fixtures; a duplicate never replaces votes or comments already stored. Use another repository or PR ID for a different scenario.

The document has exactly `actor`, `repository`, and `pullRequest`. The actor has `id`, `displayName`, and optional `uniqueName`; the repository has `id` and `name`. The PR has `pullRequestId`, `title`, `status`, `sourceRefName`, `targetRefName`, and `reviewers`. Status is `active`, `completed`, or `abandoned`; branch references start with `refs/heads/`. Each reviewer has `id`, `displayName`, and `vote`, with optional boolean `isFlagged` and `isContainer`. Votes are `-10`, `-5`, `0`, `5`, or `10`, and reviewer IDs are distinct. Organization and identity/repository IDs use letters, digits, hyphens or underscores; the PR number is positive. Unknown fields fail the import.

The following Git REST paths are relative to `/{organization}/{projectId}/_apis/git/repositories/{repositoryId}/pullRequests/{pullRequestId}`. Every call uses API version `7.1` and the fictional bearer marker.

| Method and suffix | Local behavior |
|---|---|
| `GET` | Read the stored PR and reviewers |
| `GET /threads` | Read the stored comment threads |
| `PATCH /reviewers` | Reset votes for a nonempty array of `{id}` objects; validate the whole batch before changing it |
| `POST /threads` | Store one text comment with `parentCommentId: 0` in a `closed` thread |
| `PATCH /reviewers/{reviewerId}` | Change only the boolean `isFlagged`, leaving the vote alone |

Writes to inactive PRs return `409`. A missing PR or reviewer returns `404`. Other write shapes return `501`. Each successful request commits its state with a version check, including concurrent per-reviewer flag changes. Thread IDs increase within the PR, the imported actor is the comment author, and dates come from the shared [service clock](management.md#service-time), including a stopped clock. The extension's three HTTP stages are separate writes: a later failure does not roll back an earlier reset or comment.

## Install and run the real extension

The **Azure DevOps** page at `devops.html` installs a genuine VSIX into this process and hosts its original HTML, JavaScript and CSS. It is Azure Double's local UI, not a replica of Azure DevOps or the Marketplace. Only install extensions whose code is suitable to run locally.

1. Package [Request Review 0.1.1 at commit `e4789049a8883273b46617afe1a5fa5d71da724e`](https://github.com/dblock/ado-request-review/tree/e4789049a8883273b46617afe1a5fa5d71da724e) in its own checkout with its documented `npm ci` and `npm run package -- --print-path`. This is a local `tfx-cli` package build, not a publish command. Do not edit the extension or its SDK.
2. Start Azure Double with `--devops-port 0`, create a project, and use the SDK sequence above to create a repository, main commit, changed feature branch, PR and reviewer votes. The sample fixture import remains an alternative for testing only the extension.
3. Open **Azure DevOps** in the Portal. Enter `fabrikam` and the project, repository and PR IDs returned by the SDK. With the optional fixture import, use repository ID `20000000-0000-4000-8000-000000000001` and PR number `42` instead.
4. Choose the VSIX in **Local extension packages**, then select **Install extension**. The success message includes the package's actual display name and version; its contributed **Reviewers** tab appears.
5. Open **Reviewers** and select **Re-request from all who voted**. The real extension resets two votes, posts one closed mention thread, flags those reviewers, reloads the APIs, and shows its saved reviewer state. Reloading the page and reopening the tab reads that same state.

The local install is a declared management operation, `azure-double devops extension install --organization fabrikam --package <package.json> --portal <portal-url>`, also available on **Management**. Its package document is `{"base64": "<original VSIX bytes encoded as base64>"}`. The dedicated page reads the selected VSIX and sends that same document to `POST /api/management/devops/extensions/{organization}` as `{"package": <document>}`; the encoding changes no packaged file. The operation returns `200` with the installed contribution, local asset URLs and ETag. An invalid archive returns `400`; a duplicate publisher/extension returns `409` without replacement. The existing management boundary rejects browser writes from another origin with `403`.

The loader uses the `zip` and `roxmltree` libraries rather than custom ZIP or XML parsers. Limits are 8 MiB compressed, 256 entries, 4 MiB per file and 16 MiB decompressed. Traversal paths and duplicate file paths are rejected; nothing is extracted to disk. The supported package shape is manifest version 1, the `vso.code_write` scope, and one `ms.vss-web.tab` contribution targeting `ms.vss-code-web.pr-tabs`. The tab URI and served addressable assets use one folder and a filename. Installation and fixture state last only for this process.

The iframe uses the separate DevOps origin, `sandbox="allow-scripts allow-same-origin"`, a local-only content security policy, and no access to the Portal's management DOM. The parent reuses the XDM module shipped in `azure-devops-extension-sdk` 5.0.0 for the real SDK's handshake, correlation and function proxies. The implemented host calls provide project/PR context, the fictional access marker, the local Git location, navigation context, load notifications and resize acknowledgments. Other host services fail explicitly. This is not a real access token, permissions implementation, Marketplace connection or email service.

The sequence shows the extension's actual browser and server interactions:

```mermaid
sequenceDiagram
    participant User
    participant Portal as Azure Double Portal
    participant Frame as Unmodified VSIX iframe
    participant DevOps as Local DevOps listener
    User->>Portal: Install original VSIX bytes
    Portal->>Portal: Validate and store manifest and assets
    User->>Portal: Open contributed Reviewers tab
    Frame->>Portal: SDK handshake and host services via XDM
    Portal-->>Frame: Local project, PR, marker and Git location
    Frame->>DevOps: GET PR and threads
    User->>Frame: Re-request reviews
    Frame->>DevOps: PATCH reviewer collection to reset votes
    Frame->>DevOps: POST one closed mention thread
    Frame->>DevOps: PATCH selected reviewers to flag them
    Frame->>DevOps: GET PR and threads again
    DevOps-->>Frame: Persisted local votes, flags and comments
```

## Verify and record the browser workflow

The [browser scenario](../tests/clients/azure-devops/extension.test.js) uses the released Node client to create its project, repository, initial commit, feature branch, changed feature commit, PR and three assigned reviewers with different votes. Its [setup helper](../tests/clients/azure-devops/scenario-client.js) reuses the sample document only for fictional names, branch names and votes; it never imports that document. The test verifies that the repository exists through the SDK and that the source commit's parent is the target commit. It then installs the genuine VSIX through the UI and clicks the unchanged extension.

Assertions cover vote resets, one closed mention comment from the SDK-created PR's local author, concurrent flag writes, persistence after reload, SDK readback of extension changes, invalid archives, and cross-origin installation refusal. A separate legacy fixture scenario retains organization/project/repository/PR isolation and all-or-nothing batch validation coverage. Both stop the clock at `2030-01-02T03:04:05Z`. Browser requests outside this instance's two origins are aborted and fail the test; no supported API responses are intercepted or fabricated.

Build the executable and restore the client project's pinned dependencies first. Set `ADO_EXTENSION_VSIX` to the archive's absolute path and optionally `PORTAL_BROWSER` to an installed Chromium-based browser. From `tests\clients\azure-devops`, run `npm run test:extension`. `AZURE_DOUBLE_BIN` optionally selects the executable. Set `ADO_DEMO_VIDEO_DIR` to an artifact directory to record a short `.webm` and three verification screenshots of the actual install, initial reviewers, and saved request. Recording requires Playwright's matching FFmpeg binary; restore it during networked preparation if absent.

The test starts and stops its own server and browser. Its browser-level outbound-request check is not a container network boundary. A native browser recording establishes this local workflow only, not live Azure DevOps behavior or isolated-container acceptance.
