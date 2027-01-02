# Tested clients

[Azure DevOps](README.md) / Tested clients

The released client tests of Azure DevOps, what they establish, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| JavaScript | `azure-devops-node-api` 17.0.2<br>`azure-devops-extension-sdk` 4.2.0 and 5.0.0<br>`azure-devops-extension-api` 5.282.0 | [package.json](../../../tests/clients/azure-devops/package.json)<br>[package-lock.json](../../../tests/clients/azure-devops/package-lock.json) | `bash xtask/ci/prepare.sh devops-client`<br>`cargo test --locked -p azure-double --features engine --test devops_node` |
| Rust | Stock Git 2.98.0<br>Azure Pipelines agent 5.282.0 with `CmdLine` 2.283.0 | [pack.json](../../../tests/acceptance/azure-devops/pack.json)<br>[git_smart_http.rs](../../../tests/acceptance/azure-devops/git_smart_http.rs)<br>[devops_node.rs](../../../crates/azure-double/tests/devops_node.rs) | `cargo test --locked -p azure-double --features engine --test devops_git`<br>`cargo test -p azure-double --features engine --test devops_node -- --ignored` |

The Rust row drives stock Git and the released agent from Rust tests, which [Stock Git](connect.md#stock-git) and [Azure Pipelines agent](connect.md#azure-pipelines-agent) describe.

The exact npm release and its transitive dependencies are pinned in the [client project](../../../tests/clients/azure-devops/package.json) and [lockfile](../../../tests/clients/azure-devops/package-lock.json). The published package's `WebApi.js`, `LocationsApi.js`, `VsoClient.js`, `CoreApi.js`, and `ClientApiBases.js` establish the discovery sequence, location IDs, API-version negotiation, headers, and response deserialization. These files establish client behavior, not service fidelity.

Microsoft documents [project retrieval](https://learn.microsoft.com/en-us/rest/api/azure/devops/core/projects/get?view=azure-devops-rest-7.1) and [operation retrieval](https://learn.microsoft.com/en-us/rest/api/azure/devops/operations/operations/get?view=azure-devops-rest-7.1). The project-create documentation lists `200` in its response table and `202` in its example. The provider uses the `202` example. A client accepting that response does not resolve the documentation discrepancy or establish which responses the live service returns.

The [project scenarios](../../../tests/clients/azure-devops/projects.test.js) start the built executable, allocate every port dynamically, create differently named projects, check operation and project URLs, retrieve earlier state, check organization and process isolation, overlap independent creates, and verify rejection without mutation. They use fictional input and no Azure credentials or account. They are product tests, not mock-server tests.

The pinned `typed-rest-client` 3.1.3 resolves a `404` to a null result rather than throwing. The isolation assertions check both the generated client's null result and the REST client's exposed HTTP status.

## Run the client tests

To run the project, Git, reads, Entra, evidence, and extension suites, run these commands from the repository root. The first one restores the client project's locked packages:

```bash
bash xtask/ci/prepare.sh devops-client
cargo test --locked -p azure-double --features engine --test devops_node
```

The project, Git, reads, Entra, evidence, and extension tests share process startup, readiness, cleanup, and SDK setup. Node.js is required, and `AZURE_DOUBLE_BIN` can select an executable when running `npm test` from the client project.

By default the feature-gated suite uses a [synthetic VSIX](../../../tests/clients/azure-devops/fixtures/review-tab.vsix) without an external package, and its REST-location scenario uses installed Microsoft Edge or the browser that `PORTAL_BROWSER` names.

The ordinary `cargo xtask ci` command does not run this suite. The [Coverage workflow](../../continuous-integration.md#test-coverage) runs it on each pull request and each push to `main`.

For acceptance evidence, restore dependencies during networked preparation, then run the test with `engine` in its own [acceptance container](../../factory/README.md#acceptance-environment) with external networking disabled. A native test run alone does not establish isolation, and local `202` verification does not resolve the live-service response-code question.

The ignored tests in [devops_node.rs](../../../crates/azure-double/tests/devops_node.rs) run the unmodified agent on Linux. Point them at an unpacked agent release and a task package, as [Run a self-hosted agent](agents.md) builds:

```bash
AZURE_PIPELINES_AGENT_DIR=/path/to/agent CMDLINE_TASK_PACKAGE=/path/to/cmdline-task.json cargo test -p azure-double --features engine --test devops_node -- --ignored
```

These local tests don't establish project-name validation, duplicate-name error semantics, real authentication or authorization, provisioning side effects, timing, failed operations, Git transport, pipelines, Marketplace installation, or delivery of review notifications.

## Verify the browser workflow

The [portal management suite][portal-suite] installs a fictional write-scope VSIX in the portal, runs its tab script on the local DevOps listener, and reopens the tab after reload. A second fictional package bundles the unchanged SDK pinned in the portal and exercises the cases in [Cases by client](#cases-by-client).

Build Azure Double, restore the portal's pinned packages, then run `node --test portal/tests/management/devops.test.mjs` from the repository root. Set `AZURE_DOUBLE` to select an executable outside the default debug build.

The opt-in [genuine-package browser scenario](../../../tests/clients/azure-devops/extension.test.js) uses the released Node client to create its project, repository, commits, PR, and three assigned reviewers. Its [setup helper](../../../tests/clients/azure-devops/scenario-client.js) uses the sample document for fictional names, branch names, and votes, not for import. The test verifies the repository and commit ancestry through the SDK before installing the genuine VSIX through the UI.

The [REST-location scenario](../../../tests/clients/azure-devops/extension.test.js) runs by default. It bundles a fictional PR tab with esbuild from the released [extension SDK 4.2.0][extension-sdk-4] and [REST client 5.282.0][extension-api], the newest pair the REST client's peer range allows, packs it with fflate, and installs it through the management API.

In the browser, the tab reads `getHost()`, resolves the core, Git and policy resource areas and the default service location, and reads a PR through `getClient(GitRestClient)`.

It also checks that an unknown resource area, a service location at another host level, `getAppToken()`, and a generated client method that sends `7.2-preview.2` fail.

Assertions cover vote resets, one closed mention comment from the SDK-created PR's local author, concurrent flag writes, persistence after reload, SDK readback of extension changes, invalid archives, and cross-origin installation refusal.

A separate legacy fixture scenario retains organization/project/repository/PR isolation and all-or-nothing batch validation coverage.

Both stop the clock at `2030-01-02T03:04:05Z`. Browser requests outside this instance's two origins are aborted and fail the test; no supported API responses are intercepted or fabricated.

Build the executable and restore the client project's pinned dependencies first. The scenario uses installed Microsoft Edge or the browser executable set by `PORTAL_BROWSER`, as described in the [portal browser setup](../../../portal/README.md#check-accessibility). Set `ADO_EXTENSION_VSIX` to the absolute path of the [released VSIX](extensions.md#try-it-locally).

From `tests/clients/azure-devops`, run `npm run test:extension`. `AZURE_DOUBLE_BIN` optionally selects the executable.

Set `ADO_DEMO_VIDEO_DIR` to an artifact directory to record a short `.webm` and three verification screenshots of the actual install, initial reviewers, and saved request. Recording requires Playwright's matching FFmpeg binary; restore it during networked preparation if absent.

[Retake the extension demo](../../../crates/azure-double-devops/README.md#retake-the-extension-demo) turns this recording into the [extension demo](extensions.md#watch-the-demo).

The test starts and stops its own server and browser. Its browser-level outbound-request check is not a container network boundary. A native browser recording establishes this local workflow only, not live Azure DevOps behavior or isolated-container acceptance.

## Cases by client

The [Git acceptance cases](../../../tests/acceptance/azure-devops/pack.json) list the stock Git scenarios. The [portal suite][portal-suite] runs a fictional package through the released [Azure DevOps Extension SDK 5.0.0][extension-sdk]. The pinned manifest examples establish the contribution shapes, not fidelity with the live host.

The original run failed at `400 InvalidVsix` before any read-scope view opened. The passing run exercises the supported browser behavior below. The local management operations and access markers model test controls, not Azure contracts.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| Tested | Tests in this repository check the behavior. |
<!-- table:statuses:end -->

<!-- table:extension-behaviors:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| Install read-only packages with PR tabs, Repos and settings hubs | SDK 5.0.0 in all views; unit tests reject other placements and write-scope hubs. | Tested | [Details](clients.yaml#L20) |
| Scope navigation and project or repository lookup to the active view | SDK 5.0.0 gets local route IDs, query parameters and context. | Tested | [Details](clients.yaml#L25) |
| Serve nested addressable assets | Bundled assets load with their MIME types; undeclared files return `404`. | Tested | [Details](clients.yaml#L30) |
| Issue separate read and write markers | The read marker reads a PR and can't write a thread. | Tested | [Details](clients.yaml#L35) |
| Toggle a declared project feature and apply its constraint | The CLI toggles the feature and the portal applies it in a PR. | Tested | [Details](clients.yaml#L40) |
| Call a registered PR action and display a message | SDK 5.0.0 runs `execute` and shows a message. | Tested | [Details](clients.yaml#L45) |
| Resolve REST locations for released REST clients | SDK 4.2.0 and REST client 5.282.0 resolve local locations and read a PR. | Tested | [Details](clients.yaml#L50) |
<!-- table:extension-behaviors:end -->

[portal-suite]: ../../../portal/tests/management/devops.test.mjs
[extension-sdk]: https://www.npmjs.com/package/azure-devops-extension-sdk/v/5.0.0
[extension-sdk-4]: https://www.npmjs.com/package/azure-devops-extension-sdk/v/4.2.0
[extension-api]: https://www.npmjs.com/package/azure-devops-extension-api/v/5.282.0
