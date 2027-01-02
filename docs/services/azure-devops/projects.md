# Create a project

[Azure DevOps](README.md) / Create a project

Create a project in a local organization, read it back, check that organizations don't share projects, and sign in with a Microsoft Entra token instead of the marker.

## Create and read a project

1. [Start the listener](connect.md#start-the-listener) and create a `WebApi` client for the organization URL, such as `http://127.0.0.1:<port>/fabrikam/`.
2. Call `core.queueCreateProject` with a nonempty `name`, an optional `description`, optional private `visibility`, and these capabilities from Microsoft's [project-create example](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/create?view=azure-devops-rest-7.1):

   ```json
   {
     "versioncontrol": { "sourceControlType": "Git" },
     "processTemplate": { "templateTypeId": "6b724908-ef14-45cf-84f8-768b5384da45" }
   }
   ```

3. Read the returned operation URL with `core.rest.get`. It already reports `succeeded`, with the project URL in `resultUrl`.
4. Read the project with `core.getProject(projectId)` or `core.getProject("Review Sandbox")`. Pass `true` as the second argument to include its capabilities.

`core.getProjects()` lists the organization's projects at `/{organization}/_apis/projects`, without a project segment. `core.getProject("Review Sandbox")` and `core.getProject(projectId)` read the same project when the name and ID match. Use the returned ID or the exact name in [Git requests](git.md).

A new project holds only its metadata, with no repository, process, team, permissions, pipeline, or extension. Create repositories with the client, or [import a pull request fixture](fixtures.md). Unknown fields, other capabilities or visibility, a duplicate name in the organization, and other API versions return `501`, as [Operations](operations.md#discovery-and-projects) lists.

The [project scenarios](../../../tests/clients/azure-devops/projects.test.js) run these steps with fictional input and no Azure account. The [project creation sequence](../../../crates/azure-double-devops/README.md#project-creation-sequence) shows each request the client sends.

## Check organization isolation

The same project name can exist in different organizations, and a project ID from another organization returns `404`. The [Git client test](../../../tests/clients/azure-devops/git.test.js) creates `Review Sandbox` in both `fabrikam` and `contoso`, and each organization lists only its own project.

1. [Prepare the Node client](clients.md#run-the-client-tests) and start a fresh listener.
2. Open a second Bash terminal at the repository root, and set `PORT` to the port number in `endpoints.devOps`. The [client setup](../../../tests/clients/azure-devops/scenario-client.js) uses the released client and the fictional marker.
3. Create the project in both organizations, then read Contoso's project ID in Fabrikam:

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

This excerpt from the response leaves out two headers:

```console
HTTP/1.1 404 Not Found
content-type: application/json
...

{"message":"No project with this ID exists in this organization.","typeKey":"AzureDoubleProjectNotFound"}
```

The listener returns `404` even though both projects have the same name. Fabrikam's project ID reads its project.

## Create a project with curl

Start a fresh instance with `azure-double start --devops-port 7499`, then run these commands in one Bash session. A restart discards earlier projects and pipelines, so the name `Workshop` is free and the pipeline and run both get ID `1`:

```console
$ export DEVOPS=http://127.0.0.1:7499/fabrikam
$ curl -fsS -X POST "$DEVOPS/_apis/projects?api-version=7.1" -H 'Authorization: Bearer azure-double-local' -H 'Content-Type: application/json' -d '{"name":"Workshop","capabilities":{"versioncontrol":{"sourceControlType":"Git"},"processTemplate":{"templateTypeId":"6b724908-ef14-45cf-84f8-768b5384da45"}}}' -o /dev/null -w 'Project: HTTP %{http_code}\n'
Project: HTTP 202
```

Read the project back and keep its ID, which differs on each run:

```console
$ read -r project name state < <(curl -fsS -X GET "$DEVOPS/_apis/projects/Workshop?api-version=7.1" -H 'Authorization: Bearer azure-double-local' | python3 -c 'import json,sys; p=json.load(sys.stdin); print(p["id"],p["name"],p["state"])') && echo "$name $state"
Workshop wellFormed
```

[Queue and complete pipeline runs](pipelines.md#try-it-with-curl) continues this session. In the portal, [Management](../../portal.md#management) runs `azure-double request list` with **host** set to `devOps` to show each request to the listener, its status, and the route that answered it.

## Authenticate with a Microsoft Entra token

Project, Git, policy, and pipeline operations accept an access token that this instance's [authority](../entra/README.md) issues for Azure DevOps, sent as a bearer token.

1. [Import a tenant](../../management.md#tenants) with an application that has a client secret, a service principal for that application, and a service principal for Azure DevOps. Set the Azure DevOps principal's `appId` to `499b84ac-1321-427f-aa17-267ca6975798` and its `servicePrincipalNames` to that identifier and `https://app.vssps.visualstudio.com`. The import returns `200`.
2. Request a client credentials token from `{endpoints.authority}{tenant}/oauth2/v2.0/token` with the scope `499b84ac-1321-427f-aa17-267ca6975798/.default` or `https://app.vssps.visualstudio.com/.default`. The response holds the token in `access_token`.
3. Create the client with `getBearerHandler(access_token)` and the organization URL. `(await client.getCoreApi()).getProjects()` returns the organization's projects.

Microsoft's [Entra OAuth guide](https://learn.microsoft.com/en-us/azure/devops/integrate/get-started/authentication/entra-oauth?view=azure-devops#tips-for-building-and-migrating) gives the resource identifier, and its [service principal guide](https://learn.microsoft.com/en-us/azure/devops/integrate/get-started/authentication/service-principal-managed-identity?view=azure-devops) gives the scope. The provider accepts a token whose audience is either value. The [Entra client test](../../../tests/clients/azure-devops/entra.test.js) requests a token for each scope and creates and reads a project with the released client.

The authority must run in the same process. Without it, as with `--service devops` alone, only the marker works, and the `401` message names only the marker.

Azure Double doesn't model organization membership, so any principal in a loaded tenant with a valid token reaches every organization. The agent routes don't take Entra tokens. A refused token returns `401`, as [Operations](operations.md#authentication) describes.
