# Install and run Request Review

[Azure DevOps](README.md) / Install and run Request Review

Install an unmodified extension package in the portal and run its pull request tab against local review state.

The portal's **Azure DevOps** page, `devops.html`, installs a VSIX, the ZIP package an Azure DevOps extension ships in, and hosts its original HTML, JavaScript, and CSS. It's Azure Double's own page, not a replica of Azure DevOps or the Marketplace. Only install extensions whose code is suitable to run locally.

## Watch the demo

The recording shows a running Azure Double portal with a fictional pull request. After installation, [Request Review](https://github.com/dblock/ado-request-review) re-requests reviews from two people who already voted, and the requests are still visible after the page reloads. No email is sent. [Retake the extension demo](../../../crates/azure-double-devops/README.md#retake-the-extension-demo) describes how the recording is made.

![Azure Double installs Request Review 0.1.1, opens the Reviewers tab, and re-requests reviews from two fictional reviewers. Both requests are still visible after reloading.](images/request-review-demo.gif)

1. Choose the VSIX in **Local extension packages**, then select **Install extension**.
2. Select the new **Reviewers** tab once the portal confirms the install.
3. Select **Re-request from all who voted** and check the confirmation.

## Try it locally

1. Download `dblock.request-review-v0.1.1.zip` from the [Request Review 0.1.1 release](https://github.com/dblock/ado-request-review/releases/tag/v0.1.1) and rename it to `dblock.request-review-v0.1.1.vsix`. The release ZIP is already a VSIX; don't extract or edit it.
2. Start Azure Double with `--devops-port 0`, [create a project](projects.md), and [create a repository and pull request with reviewer votes](git.md#push-commits-and-open-a-pull-request). The [Git SDK sequence](git.md) creates a main commit, a changed feature branch, the pull request, and votes. To test only the extension, [import the sample fixture](fixtures.md) instead.
3. Open **Azure DevOps** in the portal. Enter `fabrikam` and the project, repository, and pull request IDs the SDK returned. With the sample fixture, use repository ID `20000000-0000-4000-8000-000000000001` and pull request `42`.
4. Choose the VSIX in **Local extension packages**, then select **Install extension**. The message names the package's display name and version, and its **Reviewers** tab appears.
5. Open **Reviewers** and select **Re-request from all who voted**. The extension resets two votes, posts one closed mention thread, flags those reviewers, reloads the APIs, and shows the saved state. Reopening the tab after a reload reads the same state.

Selecting the pull request's **Overview** tab reads its context again, so vote resets appear without a reload. The browser scenario checks that transition after the extension saves its reset, comment, and flags. [Verify the browser workflow](clients.md#verify-the-browser-workflow) runs it.

## Install from a script

Run `azure-double devops extension install --organization fabrikam --package <package.json> --portal <portal-url>`, also available on **Management**. The package document is `{"base64": "<original VSIX bytes encoded as base64>"}`. The portal page sends the same document to `POST /api/management/devops/extensions/{organization}` as `{"package": <document>}`, and the encoding changes no packaged file. It returns `200` with the installed contribution, local asset URLs, and an ETag.

An invalid archive returns `400`, and a package with the same publisher and extension returns `409` without replacement. A browser write from another origin returns `403`.

List installed packages with `azure-double devops extension list --organization fabrikam --portal <portal-url> --output json`, or `GET /api/management/devops/extensions/{organization}`. The list holds each package's metadata and asset URLs in a stable order, and an empty array for an organization with no installs.

## Supported local packages

A package uses manifest version 1, no custom contribution types, and exactly one scope, following the [extension manifest reference](https://learn.microsoft.com/en-us/azure/devops/extend/develop/manifest?view=azure-devops):

- A `vso.code_write` package contributes one ungated pull request tab, as Request Review does. It gets the marker `azure-double-local`.
- A `vso.code` package contributes up to 64 pull request tabs, Repos hubs, project settings hubs, project features, and pull request actions. It gets the read marker `azure-double-local-read`, which works on Git and project reads and can't write.

The markers model this difference for trusted extensions, not authorization or isolation from a malicious package. An extension that hardcodes a cloud service URL can't use it here. Open a seeded or local pull request to reach the contributions; the page hosts Repos and settings hubs beside pull request tabs, without the full Azure DevOps navigation.

A view or action can have one `Feature` constraint naming a feature from the same package, and feature override rules are refused. Toggle it under **Project extension features**, or with `azure-double devops extension-feature set` from the [management reference](../../management-reference.md). The setting is kept per project, survives a reload, but not a restart.

Read the feature state in a local pull request's context, or by reopening the pull request; `extension list` returns no project state. Installed package metadata lists `scopes` and `contributions`, and the first pull request tab also supplies the top-level `contributionId`, `tabName`, and `uri`.

Entrypoints must be addressable HTML files, and only addressable files are served. An addressable path holds up to three URL-safe segments, so a relative reference such as `dist/assets/client.js` works unchanged. The installer extracts nothing to disk.

Azure Double doesn't interpret display ordering, replicate the live manifest validator, connect to the Marketplace, upgrade installed packages, or compare them with the live service.

## Call the host

The iframe has no access to the portal's management DOM. `getPageRoute()` returns local IDs that don't match Azure's route IDs. `openMessageDialog()` shows text and an optional title; other dialog options, confirmation buttons, callbacks, and browser alerts are refused.

`getHost()` describes an organization as [`IHostContext`](https://learn.microsoft.com/en-us/javascript/api/azure-devops-extension-sdk/ihostcontext) defines it: `type` `4` (`HostType.Organization`). Azure Double uses the organization name as `id`, where Azure uses a GUID.

The [location service](https://learn.microsoft.com/en-us/javascript/api/azure-devops-extension-api/ilocationservice) returns the organization URL on the DevOps listener, such as `https://localhost:7499/fabrikam/`, for the areas `_apis/resourceAreas` lists. So `getClient()` in `azure-devops-extension-api` finds its root, and a client such as `GitRestClient` reaches Azure Double with the marker.

`getAppToken()` fails because Azure Double issues no extension app tokens. The released REST client's generated methods send `7.2-preview`, which returns `501`; a request through `beginRequest()` with `7.1` reaches a supported route.

The released Node client and the extension are separate clients, and a native run doesn't establish that the browser workflow passes in a network-disabled container.

Installed packages and fixtures last only for this process. [Operations](operations.md#local-extension-hosting) lists the contribution types, the host services an extension can call, and the package limits. The [crate README](../../../crates/azure-double-devops/README.md#extension-handshake-sequence) shows the handshake sequence.
