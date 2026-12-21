# Install and run Request Review

The **Azure DevOps** page at `devops.html` installs a genuine VSIX, the ZIP package an Azure DevOps extension ships in, into this process and hosts its original HTML, JavaScript and CSS. It is Azure Double's local UI, not a replica of Azure DevOps or the Marketplace. Only install extensions whose code is suitable to run locally.

## Watch the Demo

The recording shows a running Azure Double portal with a fictional pull request. After installation, the extension re-requests reviews from two people who already voted. Their requests are still visible after the page reloads. No email is sent.

![Azure Double installs Request Review 0.1.1, opens the Reviewers tab, and re-requests reviews from two fictional reviewers. Both requests are still visible after reloading.](images/request-review-demo.gif)

1. Choose the VSIX in **Local extension packages**, then select **Install extension**.
2. Select the new **Reviewers** tab once the portal confirms the install.
3. Select **Re-request from all who voted** and check the confirmation.

## Try It Locally

1. Download `dblock.request-review-v0.1.1.zip` from the [Request Review 0.1.1 release](https://github.com/dblock/ado-request-review/releases/tag/v0.1.1). Rename the file to `dblock.request-review-v0.1.1.vsix`. The release ZIP is already a VSIX; don't extract or edit it.
2. Start Azure Double with `--devops-port 0`, create a project, and use the [Git SDK sequence](git.md) to create a repository, main commit, changed feature branch, PR and reviewer votes. The [sample fixture import](fixtures.md) remains an alternative for testing only the extension.
3. Open **Azure DevOps** in the Portal. Enter `fabrikam` and the project, repository and PR IDs returned by the SDK. With the optional fixture import, use repository ID `20000000-0000-4000-8000-000000000001` and PR number `42` instead.
4. Choose the VSIX in **Local extension packages**, then select **Install extension**. The success message includes the package's actual display name and version; its contributed **Reviewers** tab appears.
5. Open **Reviewers** and select **Re-request from all who voted**. The real extension resets two votes, posts one closed mention thread, flags those reviewers, reloads the APIs, and shows its saved reviewer state. Reloading the page and reopening the tab reads that same state.

The local install is a declared management operation, `azure-double devops extension install --organization fabrikam --package <package.json> --portal <portal-url>`, also available on **Management**. Its package document is `{"base64": "<original VSIX bytes encoded as base64>"}`. The dedicated page reads the selected VSIX and sends that same document to `POST /api/management/devops/extensions/{organization}` as `{"package": <document>}`; the encoding changes no packaged file. The operation returns `200` with the installed contribution, local asset URLs and ETag. An invalid archive returns `400`; a duplicate publisher/extension returns `409` without replacement. The existing management boundary rejects browser writes from another origin with `403`.

Read installed packages with `azure-double devops extension list --organization fabrikam --portal <portal-url> --output json`, or `GET /api/management/devops/extensions/{organization}`. The list includes each installed package's metadata and local asset URLs, in stable order, and returns an empty array for an organization with no installations.

Limits are 8 MiB compressed, 256 entries, 4 MiB per file and 16 MiB decompressed. Traversal paths and duplicate file paths are rejected; nothing is extracted to disk. The supported package subset follows Microsoft's [extension manifest reference](https://learn.microsoft.com/en-us/azure/devops/extend/develop/manifest?view=azure-devops): manifest version 1, the `vso.code_write` scope, and one `ms.vss-web.tab` contribution targeting `ms.vss-code-web.pr-tabs`. The [genuine-package browser scenario](evidence.md#verify-the-browser-workflow) exercises this subset; other contributions, scopes, Marketplace installation and live-service package comparison remain unsupported or unresolved. The tab URI uses one folder and a filename. Addressable assets can be at the archive root, as the genuine package's license and manifest are, or in one folder. Installation rejects deeper addressable paths before storing any package rather than silently dropping them. Installation and fixture state last only for this process.

Selecting the pull request's **Overview** tab reads its current context again, so vote resets made by the extension appear without reloading the page. The browser scenario checks that transition after the extension saves its reset, comment and flags. The released Node client and the Request Review extension are separate clients. A native run does not establish that the browser workflow passed in a network-disabled container.

The iframe uses the separate DevOps origin, `sandbox="allow-scripts allow-same-origin"`, a local-only content security policy, and no access to the Portal's management DOM. The implemented host calls provide project/PR context, the fictional access marker, the local Git location, navigation context, load notifications and resize acknowledgments. Other host services fail explicitly. This is not a real access token, permissions implementation, Marketplace connection or email service.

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

See [Verify the browser workflow](evidence.md#verify-the-browser-workflow).
