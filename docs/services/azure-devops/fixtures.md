# Import a pull request fixture

[Azure DevOps](README.md) / Import a pull request fixture

Seed one repository and pull request, with reviewers and optional review evidence, in an existing project without creating Git history. The `azure-double devops scenario import` management command is Azure Double's own fixture loader, with no Azure DevOps equivalent.

## Import the sample

1. [Start the listener](connect.md#start-the-listener), for example with `azure-double start --devops-port 0`. Without it, the import returns `400`.
2. [Create a project](projects.md) and keep its ID in `PROJECT_ID`. Set `PORTAL_URL` to this instance's portal URL.
3. From the repository root, import the [sample document](../../../tests/clients/azure-devops/review-scenario.json), which holds fictional identities, a repository, and pull request 42 with three different reviewer votes:

   ```bash
   azure-double devops scenario import --organization fabrikam --project-id "$PROJECT_ID" --scenario tests/clients/azure-devops/review-scenario.json --portal "$PORTAL_URL"
   ```

The response holds the project, repository, and pull request IDs and an ETag, the fixture's version. The same import is a form on the portal's **Management** page and the request `POST /api/management/devops/scenarios/{organization}/{projectId}` with `{"scenario": <document>}`.

Import only creates fixtures, so it takes no `If-Match` and no `--if-match`: a version can't replace a fixture.

Importing the same document again changes neither the fixture nor its version. A different document at the same repository and pull request IDs returns `409 FixtureAlreadyExists` and keeps the stored votes, comments, and notifications. Use another repository or pull request ID for a different scenario.

## Export a fixture

Run `azure-double devops scenario show --organization fabrikam --project-id <project-id> --repository-id <repository-id> --pull-request-id 42 --portal <portal-url> --output json`, or `GET /api/management/devops/scenarios/{organization}/{projectId}/{repositoryId}/{pullRequestId}`. Save the response's `scenario` field as a document for `import`.

Reviewer names, votes, flags, and statuses round-trip. Threads and notification history are runtime effects, not fixture fields, so export leaves them out and import never overwrites them.

## Write a fixture document

The document has `actor`, `repository`, and `pullRequest`:

- The actor has `id`, `displayName`, and optional `uniqueName`. The repository has `id` and `name`.
- The pull request has `pullRequestId`, `title`, `status` (`active`, `completed`, or `abandoned`), `sourceRefName` and `targetRefName` starting with `refs/heads/`, and `reviewers`.
- Each reviewer has a distinct `id`, a `displayName`, and a `vote` of `-10`, `-5`, `0`, `5`, or `10`, with optional `uniqueName`, `isFlagged`, `isContainer`, and `isRequired`.
- Organization, identity, and repository IDs use letters, digits, hyphens, or underscores, and the pull request number is positive.
- Reads return `isRequired` only when it's `true`.

The pull request may also have `isDraft`, `labels`, `lastMergeSourceCommit`, `lastMergeTargetCommit`, `autoCompleteSetBy`, and `completionOptions`. Reads return each one only when the fixture seeds it, and `isDraft` only when it's `true`. Unknown fields fail the import. [Pull request fixtures](operations.md#pull-request-fixtures) gives each field's accepted values.

## Seed pull request evidence

The pull request may carry `iterations`, `statuses`, and `policyEvaluations`, each empty by default:

```json
{
  "iterations": [
    { "id": 1, "sourceRefCommit": { "commitId": "1111111111111111111111111111111111111111" } },
    { "id": 2, "sourceRefCommit": { "commitId": "2222222222222222222222222222222222222222" } }
  ],
  "statuses": [
    { "iterationId": 1, "state": "succeeded", "context": { "name": "build", "genre": "ci" } },
    { "iterationId": 2, "state": "pending", "context": { "name": "build", "genre": "ci" } }
  ],
  "policyEvaluations": [
    { "evaluationId": "30000000-0000-4000-8000-000000000001", "status": "approved" }
  ]
}
```

- Each iteration has a distinct positive `id` and a `sourceRefCommit` with a 40-digit hexadecimal `commitId`.
- Each status has a `state` of `notSet`, `pending`, `succeeded`, `failed`, `error`, or `notApplicable`, and a `context` with a nonempty `name` and optional `genre`. It may name a seeded `iterationId`, and add a `description`, `targetUrl`, `createdBy`, `creationDate`, and `updatedDate`.
- The statuses read returns seeded statuses numbered from `1` in fixture order, followed by the statuses a client posts. `scenario show` exports them without status IDs, so an import renumbers them.
- Each policy evaluation has a distinct `evaluationId` and a `status` of `queued`, `running`, `approved`, `rejected`, `notApplicable`, or `broken`, with an optional `context` and `configuration`.

A client tells the current check from a stale one by taking the highest iteration ID and keeping the statuses with that `iterationId`. [Operations](operations.md#pull-request-fixtures) gives every field's rules.

An imported pull request has no Git repository, so completing it returns `501`. Its policy evaluations are the ones it seeds, and branch policies don't evaluate it. Its repository still answers the pull request list. A pull request created through the API takes posted statuses, and gets its evaluations from [branch policies](operations.md#policy) and its iterations from its branches.

The [evidence suite](../../../tests/clients/azure-devops/evidence.test.js) seeds this evidence and reads it through the released Node client.
