# Azure DevOps provider

How the provider stores projects and repositories, computes Git objects, hosts extensions, and keeps its documentation tables. Test authors read [Azure DevOps](../../docs/services/azure-devops/README.md); this page is for changing the code.

## State and randomness

- Project creation commits the metadata and the successful operation before it replies. Polling simulates no queue duration, background worker, failure progression, or state that depends on the poll count.
- Generated identifiers come from the provider's injected `Randomness`. The executable creates a fresh source at startup.
- Repository state is keyed separately by organization, project ID, and repository ID. A push copies and version-checks only that repository, not every repository in the process.
- Repository creation checks name uniqueness atomically with insertion.
- Stored commits share immutable snapshot maps. New snapshots share unchanged text allocations rather than copying every file for each commit, and still copy their bounded path index and hash their tree.
- A push validates its entire commit sequence before it publishes one version-checked state change, so a failed later commit leaves no earlier one behind.
- Git objects stay in memory. REST writes start no Git process and create no files on disk.
- Each successful pull request request commits its state with a version check, including concurrent per-reviewer flag changes.

## Hashing and encoding

- Commit and tree hashing reuses `ring`, already used for Transport Layer Security (TLS), with no custom hash implementation.
- SDK query strings use `percent-encoding` for UTF-8 paths.
- Comment content length is counted in Unicode scalar values.

## Dependencies

What each third-party dependency does.

| Dependency | Use |
|---|---|
| `zip` | Reads compressed VSIX entries without extracting files to disk. |
| `roxmltree` | Parses the VSIX XML manifest rather than matching XML as text. |
| `diffy` | Merges a text file that both branches of a pull request changed, line by line, when a completion merges them. |
| `percent-encoding` | Decodes SDK query values as UTF-8 and encodes item paths in generated URLs. |
| `azure-devops-extension-sdk` 5.0.0 | Supplies the portal's cross-document messaging module for the released extension SDK's handshake, request correlation, and function proxies. |
| `azure-devops-extension-sdk` 4.2.0<br>`azure-devops-extension-api` 5.282.0 | Test-only in the client project: the released SDK and REST client that the REST-location scenario bundles into its fictional extension. |
| `esbuild`<br>`fflate` | Test-only in the client project: bundle that extension's script and pack its VSIX in memory. |

## Generated tables

`cargo xtask pages` writes the tables between `<!-- table:...:start -->` and `<!-- table:...:end -->` markers from the YAML file with the same name as the page, as [Tables from YAML files](../../docs/xtask.md#tables-from-yaml-files) describes.

| Data file | Tables | Page |
|---|---|---|
| [operations.yaml](../../docs/services/azure-devops/operations.yaml) | `statuses`<br>each route table<br>`clone-and-fetch`<br>`push`<br>`contributions` | [operations.md](../../docs/services/azure-devops/operations.md) |
| [clients.yaml](../../docs/services/azure-devops/clients.yaml) | `statuses`<br>`extension-behaviors` | [clients.md](../../docs/services/azure-devops/clients.md#cases-by-client) |

A unit test in [lib.rs](src/lib.rs) reads the `operations` of operations.yaml. It fails when a registered route has no entry, an entry names a route the provider doesn't register, or an entry has no `behavior`.

## Project creation sequence

Polling uses the SDK's public REST client, because `azure-devops-node-api` 17.0.2 has no generated operations API.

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

## Extension handshake sequence

The browser and server interactions of Request Review:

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

## Git acceptance driver

The [acceptance driver](../../tests/acceptance/azure-devops/git_smart_http.rs) supplies the marker to stock Git through an askpass program. Its `pre-push` hook moves a branch through REST between Git's discovery and its push, so an atomic push meets a moved branch. It reads each push back through REST and through a fresh clone checked with `git fsck --strict`.

## Retake the extension demo

The [extension demo](../../docs/services/azure-devops/extensions.md#watch-the-demo) comes from [capture-devops-demo.mjs](../../portal/scripts/capture-devops-demo.mjs), which says at its top what it needs. Build `portal/dist`, set `AZURE_DOUBLE` to an executable built from the same sources, and put FFmpeg on `PATH`. The script downloads the Request Review 0.1.1 release and checks its hash; set `REQUEST_REVIEW_VSIX` to a local copy to skip the download. The Request Review browser test with `ADO_DEMO_VIDEO_DIR` set also records a `.webm` and three verification screenshots.

1. Crop to the portal content and trim the loading frames.
2. Leave the selected package, installed state, **Reviewers** tab, confirmation, and reloaded result on screen for about three seconds each.
3. Use FFmpeg to add the numbered callouts for the three controls and convert the result to a GIF.
4. Check that the GIF contains only fictional data before sharing it.
5. Keep raw captures out of Git.
