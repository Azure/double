# Azure DevOps project experiment

The experimental [Azure DevOps](https://learn.microsoft.com/en-us/azure/devops/user-guide/what-is-azure-devops) provider exercises a small project metadata lifecycle through the published `azure-devops-node-api` 17.0.2 client: create a project, retrieve its operation, and read the resulting project. It runs only when explicitly selected. This is a local client-compatibility experiment, not reference-validated Azure DevOps support or a replacement for Azure DevOps Server.

## Run the experiment

Build the executable from the repository root with `cargo build --locked -p azure-double`. Start it with `azure-double start --devops-port 0 --output json`, using the built executable. The operating system chooses the DevOps port; the readiness JSON reports its URL as `endpoints.devOps`. The other listeners retain their usual defaults. Set their port options to `0` too when running multiple instances.

The organization URL is that endpoint followed by a fictional organization and a trailing slash, such as `http://127.0.0.1:<port>/fabrikam/`. Organization paths are independent local namespaces, created on demand, not provisioned Azure DevOps organizations.

Configure the released client with this URL and `getBearerHandler("azure-double-local")`. The marker is fictional, not a credential or an authorization model. Every declared DevOps route rejects a different marker with `401`; never supply a real token. The scenario uses the client's documented `allowRedirects: false` and `socketTimeout: 5000` options. It does not disable certificate checks or patch the client. The client accepts plain HTTP for this loopback endpoint.

The listener is off by default. `--devops-port <port>` selects plain HTTP; `--devops-origin <https-origin>` selects HTTPS through the [existing listener controls](cli.md#serve-a-listener-over-https). It participates in `--bind` like the other service listeners. The portal remains separate.

## What the client exercises

The [provider](../crates/azure-double-devops/src/lib.rs) registers the following routes on `Host::DevOps`. Ordinary operations accept API version `7.1` in the query string or `Accept` header. Discovery advertises a maximum and released version of `7.1`, allowing the unmodified client to negotiate down from its generated `7.2-preview` requests.

| Method and organization-relative path | Behavior and source | Coverage with `azure-devops-node-api` 17.0.2 |
|---|---|---|
| `OPTIONS /_apis/Location` | Advertise the resource-area discovery route; the released client's `LocationsApi.js` and `VsoClient.js` describe discovery | Implemented and client-tested; live-service comparison unresolved |
| `GET /_apis/resourceAreas` | Return the Core resource area at this instance's local organization URL; [Microsoft's resource-area client source](https://github.com/microsoft/azure-devops-node-api/blob/cdf57a1407df00ed9465eeaed6c90c7777b74bb1/api/LocationsApi.ts#L252-L292) | Implemented and client-tested; live-service comparison unresolved |
| `OPTIONS /_apis/core` | Advertise the projects route; the released client's `CoreApi.js` uses this discovery route | Implemented and client-tested; live-service comparison unresolved |
| `POST /_apis/projects` | Store private project metadata and a completed operation atomically; return a `202` queued operation reference; [Projects - Create](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/create?view=azure-devops-rest-7.1) | Implemented and client-tested; `200` versus `202` response contract unresolved |
| `GET /_apis/operations/{operationId}` | Return the completed operation and a local project-result URL; [Operations - Get](https://learn.microsoft.com/en-us/rest/api/azure/devops/operations/operations/get?view=azure-devops-rest-7.1) | Implemented and client-tested; live-service comparison unresolved |
| `GET /_apis/projects/{projectId}` | Retrieve this organization's stored metadata by ID; include capabilities only with `includeCapabilities=true`; [Projects - Get](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/get?view=azure-devops-rest-7.1) | Implemented and client-tested; live-service comparison unresolved |
| Other operations, versions, provisioning side effects, and authorization | Return a named unsupported error, or reject a marker other than the fictional local marker | Unsupported; no live-service compatibility claim |

The request contains a nonempty `name`, an optional string `description`, optional private `visibility`, and these exact capabilities from Microsoft's [project-create example](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/create?view=azure-devops-rest-7.1):

```json
{
  "versioncontrol": { "sourceControlType": "Git" },
  "processTemplate": { "templateTypeId": "6b724908-ef14-45cf-84f8-768b5384da45" }
}
```

The provider stores those capabilities as metadata. It does not initialize a Git repository, process, team, permissions, pipeline, or extension. Unknown project fields, other capabilities or visibility, duplicate project names within one organization, history, plugin-specific polling, valueless query parameters, and API versions other than `7.1` return `501`, not a fabricated success. These are local scope errors, not reproduced Azure DevOps error contracts. A project or operation ID from another organization returns `404`. The same project name can be used in different organizations.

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

## Evidence and boundaries

The exact npm release and its transitive dependencies are pinned in the [client project](../tests/clients/azure-devops/package.json) and [lockfile](../tests/clients/azure-devops/package-lock.json). The published package's `WebApi.js`, `LocationsApi.js`, `VsoClient.js`, `CoreApi.js`, and `ClientApiBases.js` establish the discovery sequence, location IDs, API-version negotiation, headers, and response deserialization. These files establish client behavior, not service fidelity.

Microsoft documents [project retrieval](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/get?view=azure-devops-rest-7.1) and [operation retrieval](https://learn.microsoft.com/en-us/rest/api/azure/devops/operations/operations/get?view=azure-devops-rest-7.1). The project-create documentation lists `200` in its response table and `202` in its example. This experiment uses the `202` example. A client accepting that response does not resolve the documentation discrepancy or establish which responses the live service returns.

The [real-client scenarios](../tests/clients/azure-devops/projects.test.js) start the built executable, allocate every port dynamically, create differently named projects, check operation and project URLs, retrieve earlier state, check organization and process isolation, overlap independent creates, and verify rejection without mutation. They use fictional input and no Azure credentials or account. They are product tests, not mock-server tests.

The pinned `typed-rest-client` 3.1.3 resolves a `404` to a null result rather than throwing. The isolation assertions check both the generated client's null result and the REST client's exposed HTTP status.

To run them, first restore packages with `npm ci --ignore-scripts --no-audit --no-fund` from the client project's directory. Then run this command from the repository root:

```console
cargo test --locked -p azure-double --features engine --test devops_node
```

The test starts and stops only its own child processes. Node.js is required, and `AZURE_DOUBLE_BIN` can select an executable when running `npm test` directly from the client project. The four scenarios include wire-level `202` verification through the SDK's public REST client and rejection of valueless plugin and history options. The ordinary `cargo xtask ci` command does not run this feature-gated suite. For acceptance evidence, restore dependencies during networked preparation, then explicitly enable `engine` to run the test in its own [acceptance container](design/factory.md#acceptance-environment) with external networking disabled. A native test run alone does not establish isolation, and local `202` verification does not resolve the live-service response-code question.

Live-service reference validation and isolated-container acceptance are separate requirements before promoting this experiment to the support matrix. The experiment does not establish project-name validation, duplicate-name error semantics, authentication, authorization, provisioning side effects, timing, failed operations, or coverage of pipelines and extensions.
