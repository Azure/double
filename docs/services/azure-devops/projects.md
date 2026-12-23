# Start Azure DevOps and create a project

From the repository root, build and start the listener:

```bash
cargo build --locked -p azure-double
./target/debug/azure-double start --devops-port 0 --output json
```

The operating system chooses the DevOps port; the readiness JSON reports its URL as `endpoints.devOps`. The other listeners retain their usual defaults. Set their port options to `0` too when running multiple instances.

The organization URL is that endpoint followed by a fictional organization and a trailing slash, such as `http://127.0.0.1:<port>/fabrikam/`. Organization paths are independent local namespaces, created on demand, not provisioned Azure DevOps organizations.

Configure the released client with this URL and `getBearerHandler("azure-double-local")`. The marker is fictional, not a credential or an authorization model. Project, Git, and policy operations also take it as the Basic password, with any user name, as `getPersonalAccessTokenHandler` and `getBasicHandler` send it, and reject a different marker with `401`. The [published REST specification](https://github.com/MicrosoftDocs/vsts-rest-api-specs/blob/bbb87f6967ffbf35b1621aa7360c85c30b8ec728/specification/git/7.1/git.json#L17099-L17103) defines that Basic form for its operations, reads and writes alike. The [agent routes](operations.md#self-hosted-agents-and-jobs) take the same marker as a personal access token, or a token the organization issued. Installed static assets are anonymous so a browser can load the iframe and its bundled files. Never supply a real token. The Node client scenarios use `allowRedirects: false` and `socketTimeout: 5000` without disabling certificate validation or patching the client. The client accepts plain HTTP for this loopback endpoint.

The listener is off by default. `--devops-port <port>` selects plain HTTP; `--devops-origin <https-origin>` selects HTTPS through the [existing listener controls](../../cli.md#serve-a-listener-over-https). It participates in `--bind` like the other service listeners. The portal remains separate.

## Create and read a project

Keep the client at the organization URL. `core.getProjects()` lists that organization's projects at `/{organization}/_apis/projects` without a project segment. `core.getProject("Review Sandbox")` and `core.getProject(projectId)` retrieve the same project when the name and ID match. Use the returned ID or the exact name for [project-scoped Git requests](git.md).

The project creation request contains a nonempty `name`, an optional string `description`, optional private `visibility`, and these exact capabilities from Microsoft's [project-create example](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/create?view=azure-devops-rest-7.1):

```json
{
  "versioncontrol": { "sourceControlType": "Git" },
  "processTemplate": { "templateTypeId": "6b724908-ef14-45cf-84f8-768b5384da45" }
}
```

The provider stores those capabilities as metadata. Project creation initializes no Git history, process, team, permissions, pipeline, or extension. Create Git repositories explicitly with the SDK, or import a PR fixture using the [fixture loader](fixtures.md); local extensions also require an explicit install. Unknown project fields, other capabilities or visibility, duplicate project names within one organization, history, plugin-specific polling, valueless query parameters, and API versions other than `7.1` return `501`, not a fabricated success. These are local scope errors, not reproduced Azure DevOps error contracts. A project or operation ID from another organization returns `404`. The same project name can be used in different organizations.

Creation commits metadata and the successful operation before replying. The queued reference describes acceptance; polling immediately returns `succeeded`. Polling simulates no queue duration, background worker, failure progression, or poll-count-dependent state change. State lasts for this process only. Generated identifiers come from the provider's injected `Randomness`; the executable creates a fresh source at startup.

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

## Check organization isolation

The [Git client test](../../../tests/clients/azure-devops/git.test.js) creates `Review Sandbox` in both `fabrikam` and `contoso`. Each organization lists only its own project. The test also reads the same repository by project name and ID.

To try the project lookup, [prepare the Node client](evidence.md#run-the-client-tests) and start a fresh listener. Open a second Bash terminal at the repository root. Set `PORT` to the port number in `endpoints.devOps`. The [client setup](../../../tests/clients/azure-devops/scenario-client.js) uses the released SDK and the fictional marker.

```bash
cd tests/clients/azure-devops
export DEVOPS="http://127.0.0.1:${PORT}/"
contoso_id=$(node --input-type=module -e '
  import { client, createProject } from "./scenario-client.js";
  for (const org of ["fabrikam", "contoso"]) {
    const core = await client(process.env.DEVOPS, org).getCoreApi();
    const id = await createProject(core, "Review Sandbox");
    if (org === "contoso") console.log(id);
  }
')
curl -q -siS --noproxy '*' -H 'Authorization: Bearer azure-double-local' \
  "${DEVOPS}fabrikam/_apis/projects/${contoso_id}?api-version=7.1"
```

This excerpt from the curl response omits two headers:

```console
HTTP/1.1 404 Not Found
content-type: application/json
...

{"message":"No project with this ID exists in this organization.","typeKey":"AzureDoubleProjectNotFound"}
```

The request uses Contoso's project ID in Fabrikam. The listener returns `404` even though both projects have the same name. Use Fabrikam's project ID to retrieve its project.

See [operation coverage](operations.md) and [client evidence](evidence.md).
