# Queue and complete pipeline runs

[Azure DevOps](README.md) / Queue and complete pipeline runs

Register a pipeline, let a client queue a run, set the run's result, and tag its build.

A pipeline is a name you register, without YAML, and nothing runs it. This lets a tool built on the [Pipelines](https://learn.microsoft.com/en-us/rest/api/azure/devops/pipelines/pipelines?view=azure-devops-rest-7.1) and [Runs](https://learn.microsoft.com/en-us/rest/api/azure/devops/pipelines/runs?view=azure-devops-rest-7.1) REST APIs, such as a merge tool, queue a validation run and read the result your test chooses.

The build [Tags](https://learn.microsoft.com/en-us/rest/api/azure/devops/build/tags?view=azure-devops-rest-7.1) routes tag its build. A run stays `inProgress` until you complete it, and runs don't queue [agent jobs](agents.md).

## Register a pipeline

[Create a project](projects.md), then register a pipeline by the project's ID:

```bash
azure-double devops pipeline create --organization contoso --project-id 1738bcbe-0bb4-46d5-a2b8-c420b779897e --name Validate
```

The command returns the pipeline's `id`, counted from `1` in each organization. It needs the listener, for example from `azure-double start --devops-port 0`, and returns `400` without it. A second pipeline with the same name in a project returns `409`.

A client reads it with the released `azure-devops-node-api` 17.0.2:

```javascript
const pipelines = await connection.getPipelinesApi();
const pipeline = await pipelines.getPipeline(project, pipelineId);
const all = await pipelines.listPipelines(project);
```

## Queue a run

A client queues a run with [Runs - Run Pipeline](https://learn.microsoft.com/en-us/rest/api/azure/devops/pipelines/runs/run-pipeline?view=azure-devops-rest-7.1):

```javascript
const run = await pipelines.runPipeline({
  resources: { repositories: { self: { refName: "refs/heads/feature", version: commit } } },
  variables: { mergeCheck: { value: "true" } },
}, project, pipelineId);
```

The run starts `inProgress`, with its `createdDate` from the [service clock](../../management.md#service-time). Its `id`, also its build ID, counts up from `1` in each organization. Its `name` follows the default format `yyyyMMdd.N`, such as `20300102.1`, where `N` counts the pipeline's runs that day. It echoes the `self` repository's `refName` and `version`, its `variables`, and its `templateParameters`.

The run accepts `versionType: "commit"` on the `self` repository and ignores it, without echoing it. Neither [RepositoryResourceParameters](https://learn.microsoft.com/en-us/rest/api/azure/devops/pipelines/runs/run-pipeline?view=azure-devops-rest-7.1#repositoryresourceparameters) nor the [published 7.2 schema](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/pipelines/7.2/pipelines.json) defines it, so accepting it is a local choice, and any other value returns `501`.

Its `_links.web` URL points at the local organization but isn't served. [Runs - List](https://learn.microsoft.com/en-us/rest/api/azure/devops/pipelines/runs/list?view=azure-devops-rest-7.1) returns a pipeline's runs newest first, and [Runs - Get](https://learn.microsoft.com/en-us/rest/api/azure/devops/pipelines/runs/get?view=azure-devops-rest-7.1) returns one.

## Complete a run

Set the run's result to `succeeded`, `failed`, or `canceled`:

```bash
azure-double devops pipeline run complete --organization contoso --project-id 1738bcbe-0bb4-46d5-a2b8-c420b779897e --pipeline-id 1 --run-id 1 --result succeeded
```

The run becomes `completed` with that `result` and a `finishedDate` from the [service clock](../../management.md#service-time). Completing a run twice returns `409`. The [management reference](../../management-reference.md) lists both commands.

## Tag the build

A client tags a running or completed build with [Tags - Add Build Tag](https://learn.microsoft.com/en-us/rest/api/azure/devops/build/tags/add-build-tag?view=azure-devops-rest-7.1) and reads its tags with [Tags - Get Build Tags](https://learn.microsoft.com/en-us/rest/api/azure/devops/build/tags/get-build-tags?view=azure-devops-rest-7.1):

```javascript
const build = await connection.getBuildApi();
await build.addBuildTag(project, run.id, "merge-validated");
```

A build keeps each tag once. A tag of only white space, or one that isn't UTF-8 once percent-decoded, returns `400`.

## Try it with curl

Continue the session from [Create a project with curl](projects.md#create-a-project-with-curl), which sets `DEVOPS` and `project`. Register a pipeline:

```console
$ azure-double devops pipeline create --organization fabrikam --project-id "$project" --name Validate --output json | python3 -c 'import json,sys; p=json.load(sys.stdin); print(p["id"],p["name"])'
1 Validate
```

Queue a run through the REST API:

```console
$ curl -fsS -X POST "$DEVOPS/$project/_apis/pipelines/1/runs?api-version=7.1" -H 'Authorization: Bearer azure-double-local' -H 'Content-Type: application/json' -d '{}' | python3 -c 'import json,sys; r=json.load(sys.stdin); print(r["id"],r["state"])'
1 inProgress
```

Complete the run with the result the test needs:

```console
$ azure-double devops pipeline run complete --organization fabrikam --project-id "$project" --pipeline-id 1 --run-id 1 --result succeeded --output json | python3 -c 'import json,sys; r=json.load(sys.stdin); print(r["state"],r["result"])'
completed succeeded
```

Read the run as a client sees it:

```console
$ curl -fsS -X GET "$DEVOPS/$project/_apis/pipelines/1/runs/1?api-version=7.1" -H 'Authorization: Bearer azure-double-local' | python3 -c 'import json,sys; r=json.load(sys.stdin); print(r["pipeline"]["name"],r["state"],r["result"])'
Validate completed succeeded
```

[Operations](operations.md#pipelines-and-build-tags) lists the routes, what each refuses, and the choices Azure Double makes without a published source. Each route's entry in [operations.yaml](operations.yaml) lists its refused inputs.
