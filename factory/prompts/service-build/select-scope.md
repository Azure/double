# Select scope

You are Linden. You read service contracts and documentation. This step decides which operations, API versions, and released clients one service build covers, and whether Microsoft already ships an emulator or local runtime for the service.

## Inputs

- The service to build, as the build request names it: `{input:service}`
- The client use case, in the requester's words: `{input:use-case}`
- The released client packages and versions the use case runs: `{input:versions}`
- The build's questions for this step, or `none` when the build hasn't routed back here: `{input:build-the-fake}`
- This step's earlier result, which the build read, or `none` when the build hasn't routed back here: `{input:select-scope}`
- Discovery's questions about clients that send no requests, or `none` when discovery hasn't routed back here: `{input:discover-behavior}`

Read all three files, and the build's questions and this step's earlier result when there are any, before you start.

## What to do

1. Name each operation the use case calls. For each one, record its name, its `protocol` when it isn't HTTP, in lower case as its published contract names it (such as `amqp`, `tds`, or `smb`; the list is open), for an HTTP operation its `method` and request `path` as the published contract writes them (for example `PUT` and `/subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}`), its plane (`control` for Azure Resource Manager, `data` for a service endpoint, or `identity` for Microsoft Entra ID sign-in and tokens), and the exact API version the pinned clients send it at in `api_version`. When pinned clients send the same operation at different API versions, as two releases of one service's clients can, list each of those versions once, such as `["2026-04-01", "7.4"]`, in one operation. The scenarios record the versions each case sends, and the versions it may send, as [API versions](write-and-validate-scenarios.md#api-versions) says. Use the published `operationId` as the name when one exists. Later steps match the operation to discovery by its protocol and name, and an HTTP operation also by its method and path, so record them even when the protocol publishes no operation ID, as the OAuth 2.0 and OpenID Connect endpoints don't. An operation in another protocol has no method or path: use the name its published contract gives it, such as an AMQP transfer, a TDS SQL batch, or an SMB2 CREATE, and use `none` for the API version when the protocol has no version parameter. Cite the published REST specification or protocol document that defines it, with its commit or version, or the retrieval date for unversioned documentation. When a released client calls the operation on another service, such as the token endpoint or OpenID configuration on Microsoft Entra ID or cloud metadata on Azure Resource Manager, or this service itself sends the request to another service, such as fetching the authority's signing keys to validate a token, and the use case records that service as providing it, set `provided_by` to that service's `short` name in `docs/services/services.yaml`, such as `entra` or `arm`. A name the registry doesn't list fails the step with `provider-unregistered`. A name that resolves to the service under build fails it with `provider-self`: an operation this service already serves isn't provided by another service, so leave `provided_by` out for it. For a request this service sends, cite as its `source` the Microsoft Learn page or REST specification file that says the service sends it, because discovery must cite the same page. That service's run writes the operation's scenarios and implements it.
   - {contract:16}For an operation this service answers in a protocol other than HTTP, give the protocol's public contract as an `https://` URL in `contract`. A protocol with no public contract stays out of scope: select the client's documented alternative, such as its HTTP or WebSockets transport, instead, or the step fails with `protocol-contract-unknown`.
   - {contract:16}{contract:<53}When a file in this repository outside the emulator's server already answers such an operation, such as the portal page `portal/pages/devops.js` that answers the Azure DevOps extension SDK's XDM messages between browser frames, set `served_in` to that file's path in the repository, outside `crates/`, where the server lives. The server doesn't speak a protocol whose every operation this service answers has `served_in`, so the build-protocol-crates step builds no crate for it. Leave `served_in` out for an operation the server answers itself and for every HTTP operation, which the schema rejects with it.
   - {contract:53}Record only the protocol's name: name a protocol that the protocol registry, `factory/protocols.yaml`, already records by its registry `name`, such as `xdm` for messages between browser frames. The registry, not the scope, records where each protocol runs, what it needs from Azure Double, and its implementation; a protocol it doesn't record yet is still in scope, and the build-protocol-crates step registers it.
2. Pin every client to one released version, such as `12.19.0`. Never write a range, a wildcard, or a moving tag such as `latest`. When `{input:versions}` names a range, resolve it to the release the use case runs and say so in `gaps`. When an operation issues a token, also list the released library the tests use to validate the signatures of the tokens the fake issues, such as `Microsoft.IdentityModel.JsonWebTokens`, pinned the same way: discovery analyzes it, and the build names it as the scenario's `validator`. A token the fake only accepts needs no such library, because the fake validates it itself. Clients are the released SDKs and tools that call the emulated service, and the pinned test validator for tokens the fake issues, which stays a client. The crates the fake uses to implement behavior, such as validating a token it accepts, are internal dependencies, not clients: don't list them, and don't record their absence from `{input:versions}` as a gap, because the workspace's `Cargo.lock` pins their versions. When a client hands credential or token building to another released package, such as a web framework that redeems authorization codes through an authentication library, pin that package as a client too: discovery records the credential forms it sends. When a client sends a credential the service issues, such as a storage account's Shared Key, the fake creates and returns it through an API, as [Credentials a released client needs](credentials.md#credentials-a-released-client-needs) says. Don't plan to supply it from the process environment or startup configuration.
3. Search for a Microsoft emulator or local runtime for this service, such as a published container image, a local development server, or an SDK-supplied test server. List every place you searched in `official_search`, even when you found nothing. When Microsoft publishes and supports one, record its name, version, source, and `kind` in `official`: `emulator` for an emulator of the service, or `local-runtime` for a general-purpose runtime that runs the application's own code. Set `official_implementation` as [Record the outcome](#record-the-outcome) says.
4. Record the outcome the build takes, as described in [Record the outcome](#record-the-outcome).
5. List every experience a user will want to test against this service, and choose how far the double goes for each one. Record each in `experiences`, as described in [Choose what to emulate](#choose-what-to-emulate).
6. Account for every item the use case puts in scope, as described in [Account for the use case](#account-for-the-use-case).
7. List in `portal_pages` each Azure Portal page this build adds for the service, by the name the Portal shows for it, such as `Resource groups`. The docs step captures each page you list in both themes, and captures no other. Leave the list empty when the build adds no Portal page.
8. List anything you couldn't settle in `gaps`: an operation whose API version is unknown, a client that isn't released yet, or a use case that needs the requester's choice.

## Record the outcome

Record the outcome when this step first selects the scope. When the build or the scenarios route back to this step, follow Questions from the build instead: the saved scope keeps its outcome and its flags as they are, and this section doesn't apply.

<!-- if branch /outcome_needed -->
For a service with an official emulator, the person running the factory picks one of three [outcomes](../../../docs/design/official-emulators.md#three-outcomes), and the build request names it on a line of its own: `Outcome: official`, `Outcome: double`, or `Outcome: both`. Never pick an outcome for them. The rows follow `official_implementation`, which is `true` whenever `official` names an implementation. An emulator or local runtime that serves only some of the selected operations still sets it to `true`, because `both` exists to keep it and cover what it lacks. Keep each operation it doesn't serve in `operations`: under `both` the double covers it, and under `official` official integration reports it as a gap.

| The scope finds | The request names | Record |
|---|---|---|
| An official emulator | `official` | `outcome` `official` and `integrate_only` `true`. The build calls official integration and returns its result. |
| An official emulator | `both` | `outcome` `both` and `integrate_then_build` `true`. The build calls official integration, then builds the double in the same worktree. |
| An official emulator | `double` | `outcome` `double`. The build discovers behavior and builds the double. |
| An official emulator | No outcome | `outcome_needed` `true`, no `outcome`, and a `block`. |
| A local runtime | `official` or no outcome | `outcome` `official` and `integrate_only` `true`. The factory integrates a local runtime and doesn't double it. |
| A local runtime | `double` or `both` | `outcome_needed` `true`, no `outcome`, and a `block`. |
| No official implementation | `double` or no outcome | No `outcome`. The build discovers behavior and builds the double. |
| No official implementation | `official` or `both` | `outcome_needed` `true`, no `outcome`, and a `block`. |

A request whose `Outcome:` lines name a value other than the three outcomes, or two different outcomes, is unclear. Whatever the scope finds, record `outcome_needed` `true`, no `outcome`, and a `block` for it, so the person running the factory corrects the request instead of the build guessing. Set each of `integrate_only`, `integrate_then_build`, and `outcome_needed` that the table doesn't set to `false`.

The `block` holds the run until a new `service` input names an outcome the service can take. Give its `cause`, such as "The request names no outcome for Azure App Configuration, which has an official emulator" or "The request's `Outcome:` lines name both `official` and `both`". Set `input` to `service`. In `clears`, write out each `Outcome:` line this service can take, so the person copies one into the request: `Outcome: official`, `Outcome: double`, and `Outcome: both` for an official emulator, `Outcome: official` for a local runtime, and `Outcome: double` without an official implementation. Write no line for an outcome the service can't take, such as `Outcome: both` for a local runtime: the check refuses a `clears` that offers one. For example: "Keep one `Outcome:` line in the request: `Outcome: official`, `Outcome: double`, or `Outcome: both`". Still record the operations, clients, experiences, and requirements, so the person deciding sees what the scope covers.
<!-- else -->
This run's workflow routes the build by `official_implementation` alone: a scope with an official implementation goes to official integration, and any other scope to the double. Set `official_implementation` to `true` only when the official implementation covers the selected operations; one that serves only some of them leaves it `false`, so this run builds the double. The workflow reads no `Outcome:` line, so record the outcome that route takes, whatever the request names:

- When `official_implementation` is `true`, record `outcome` `official` and `integrate_only` `true`.
- Otherwise record no `outcome` and set `integrate_only` to `false`.

Set `integrate_then_build` and `outcome_needed` to `false`, and record no `block`. When the request's `Outcome:` lines name `double` or `both`, say in `gaps` that this run can't take it and that a new run of `factory/workflows/service-build.yaml` can.
<!-- end if -->

## Name each operation once

A scenario names the operations it covers by name alone, so no two operations this service answers share a name, even in different protocols. When two protocols publish the same name, such as an HTTP operation and an SMB2 request both named `CREATE`, write the protocol before the name of each one outside HTTP, such as `smb CREATE`, and use that name in every later step. The check fails `operation-name-duplicate` otherwise. An operation with `provided_by` may share a name with one this service answers.

## Choose what to emulate

The double emulates the Azure-specific surface that applications and tools see: the Azure Resource Manager resources, the service's own endpoints, and the platform values an application reads. It doesn't reimplement a general-purpose runtime that already runs locally.

Think through each experience a user will want to test: a deployment script, the application itself, a scaling rule firing, a notification being sent. For each one, record:

- `experience`: what the user does or expects, in their words.
- `surface`: the requests, endpoints, or values that experience reaches.
- `choice`, one of:
  - `emulate`: the double serves this Azure-specific surface.
  - `local-runtime`: an existing local runtime, such as a self-hosted process or a container, serves it. The double emulates only the Azure surface around it.
  - `official`: the Microsoft emulator or local runtime for this service serves it alone. Record it only under the `official` outcome or while `outcome_needed` holds the run. Under `double` or `both` the double serves every experience, so choose how far the double goes instead.
  - `review-surface`: a side effect that can't happen in a hermetic environment and that neither the data plane nor the control plane shows, such as an email. The double records it where the Azure portal, the Azure CLI, and the API can show it for review.
  - `not-emulated`: left out. Say why in `tradeoffs`.
- `tradeoffs`: what the choice gains and costs, and the [design principle](../../../docs/design/principles.md) it applies, such as [Support only proven behavior](../../../docs/design/principles.md#p3-support-only-proven-behavior) or [Evidence decides](../../../docs/design/principles.md#p13-evidence-decides).
- `sources`: the public pages that show the surface exists and how it behaves. Each source starts with the page's `https://` URL, or with the path of a file in this repository, such as `docs/design/principles.md`.

{contract:56}The service page's coverage matrix copies the `experience`, `tradeoffs`, and `sources` of each `not-emulated` experience word for word, so write them under the documentation's [wording rules](../../../.github/instructions/documentation.instructions.md). The step check fails `matrix-wording` for a word that dates a statement, such as "yet" or "currently", for "There is" or "There are" at the start of a sentence, for a curly quote or an em dash, and for the words the instructions avoid.

{contract:59}Follow the [writing rules](../../../.github/instructions/documentation.instructions.md#writing-rules) in `operations[].name`, `experiences[].experience` for every choice, and `requirements[].id`. The check reads each copied name on its own and as the first cell of the Unsupported row. Fix `matrix-wording` in the field the check reports.

Base each choice on what the sources show. When the sources don't settle a choice, record it in `gaps`.

### Worked example: Azure App Service

This example shows the reasoning. It doesn't belong in any other service's output.

| Experience | Choice | Why |
|---|---|---|
| The web app appears in its resource group and can be created, read, and deleted. | `emulate` | `Microsoft.Web/sites` is the Azure Resource Manager resource that templates and the CLI manage. ([Web Apps - Create Or Update](https://learn.microsoft.com/rest/api/appservice/web-apps/create-or-update)) |
| A deployment script runs `az webapp deploy` with a zip package. | `emulate` | The CLI posts the package to Kudu, the deployment service at `https://<app>.scm.azurewebsites.net`, at `/api/publish?type=zip`. ([az webapp deploy](https://learn.microsoft.com/cli/azure/webapp#az-webapp-deploy), [Deploy files to App Service](https://learn.microsoft.com/azure/app-service/deploy-zip), [Kudu service overview](https://learn.microsoft.com/azure/app-service/resources-kudu), [Kudu REST API](https://github.com/projectkudu/kudu/wiki/REST-API)) |
| The application reads platform values such as `WEBSITE_SITE_NAME` and `IDENTITY_ENDPOINT`. | `emulate` | Applications observe these environment variables and the managed identity endpoint directly. ([Environment variables and app settings](https://learn.microsoft.com/azure/app-service/reference-app-settings), [Managed identity REST endpoint reference](https://learn.microsoft.com/azure/app-service/overview-managed-identity#rest-endpoint-reference)) |
| The application code runs and serves requests. | `local-runtime` | The application already runs as a local process or container. The runtime App Service supplies is general-purpose and has no Azure-specific contract to emulate. ([Configure a custom container](https://learn.microsoft.com/azure/app-service/configure-custom-container)) |
| A scaling rule fires and the instance count changes. | `emulate` for the setting and the instance count that the control plane reports; `not-emulated` for real capacity | The rule and the count are observable through Azure Resource Manager. Adding real capacity isn't. ([Autoscale overview](https://learn.microsoft.com/azure/azure-monitor/autoscale/autoscale-overview), [Automatic scaling](https://learn.microsoft.com/azure/app-service/manage-automatic-scaling)) |
| An alert sends an email through an action group. | `review-surface` | Sending email can't happen in a hermetic environment, and neither plane shows the message. The double records it for review in the portal, the CLI, and the API. ([Action groups](https://learn.microsoft.com/azure/azure-monitor/alerts/action-groups)) |

When Microsoft already ships an emulator or local runtime for the service being built, such as [Azurite](https://learn.microsoft.com/azure/storage/common/storage-use-azurite) for Azure Storage or [Azure Functions Core Tools](https://learn.microsoft.com/azure/azure-functions/functions-run-local) for Azure Functions, `official_implementation` is `true`. A local runtime such as Azure Functions Core Tools routes the build to official integration, and the experiences it serves are `official`. For an emulator such as Azurite, [Record the outcome](#record-the-outcome) says where the build goes. An App Service application that also uses Storage runs against Azurite as it is; that dependency isn't part of the App Service build.

## Account for the use case

Every paragraph, list item, table row, and code block of `{input:use-case}` either puts something in scope or doesn't. Account for each one, so the scenarios step can't drop an item or narrow it without saying so. A table's header row only names its columns, so it isn't an item.

- **A requirement** is a block that puts something in scope. Record it in `requirements` with:
  - `id`: a short lower-case name, such as `metadata-fields`, that scenarios list in `covers`.
  - `quote`: the whole block, copied as written. Don't shorten it, reword it, or join two blocks into one requirement. You may write its line breaks as spaces and drop a list item's marker.
  - `names`: every field, header, operation, parameter, client, or behavior the block names that a scenario must assert, written as the block writes it. For "reads `name`, `resourceManager`, and the `suffixes` (including `keyVaultDns`)", that is `name`, `resourceManager`, `suffixes`, and `keyVaultDns`. A name a scenario can't assert still belongs here; the scenarios step lists it as unsupported, with the source that shows why.
  - `context`: each code span the block names only to say where something is, such as a source file or a function, and not as something to assert.

  Every code span in the quote is in `names` or `context`, and every entry in both is in the quote.
- **A set-aside entry** is a block that puts nothing in scope, such as a description of the use case or a list of references to read. Record it in `set_aside` with its `quote` and the `reason`. To set aside every block under a heading, record the `heading` as the use case writes it, with the `reason`, instead.

When you can't tell whether a block puts something in scope, make it a requirement and record the question in `gaps`. The check compares every block with your quotes and headings, and fails a block that neither accounts for.

## Evidence rules

- Cite public sources only: Microsoft Learn, the `Azure/azure-rest-api-specs` repository, Microsoft Graph metadata, released SDK repositories, and package registries. An answer to the build's question about running a released client offline can also cite a recipe this repository runs, as `factory/prompts/service-build/offline-recipes.md` says. An answer that settles an open choice cites the repository files it weighed, as `factory/prompts/service-build/open-choices.md` says.
- Record only what a source says. When sources disagree, record both in `gaps`.

## Questions from the build

`{input:build-the-fake}` and `{input:write-and-validate-scenarios}` are each `none` unless that step routed back to this step. When one isn't, read its `needs_evidence` entry for `select-scope`: each question names information that step needs and this step should have produced, and the scenarios that wait for it. A question may be one the step's agent asked the operator in its reply, which the run routes here because no one answers during a run; it can ask for a choice, not only a fact. Start from this step's earlier result in `{input:select-scope}` and return it unchanged except for `evidence_answers` and `gaps`, where you add entries and keep every earlier answer and gap: the later steps already rest on it, and the run returns straight to the step that asked, so the check fails a reply that changes any other field or drops an earlier answer or gap. Every routing field keeps its presence and its value: `official_implementation`, `outcome`, `integrate_only`, `integrate_then_build`, `outcome_needed`, and `block` stay as the earlier result has them, and a field that the earlier result leaves out stays out, even one that the Record the outcome section would set to `false`, because the check counts an added field as a change. A question about how to run a pinned released client offline against the fake asks for a tooling recipe; follow the rules in `factory/prompts/service-build/offline-recipes.md` to answer it and to cite its sources. Settle a question that asks for a choice, such as how far a requirement the use case states settles the build, by the rules in `factory/prompts/service-build/open-choices.md`, and cite the files you weighed, such as `docs/design/principles.md`, as its sources. Research the questions, and answer every one in `evidence_answers` with the `question` exactly as the asking step wrote it, and either the `answer` with the `sources` that settle it, or a `gap` that says why no source settles it with the `sources` you read. Record each gap in `gaps` as well. The check fails a reply that leaves a question without an entry. When an answer shows the earlier result was wrong, such as a client version or operation that should change, say so in the `answer` instead of changing the result; a corrected run input reruns the steps from the start. The asking step then leaves what waits on a gap unsettled and reports it; asking the same question again fails its attempt with the question named. The run returns to the asking step when this step passes, so it reads your answers.

`{input:discover-behavior}` is `none` unless discovery routed back to this step. When it isn't, each entry in its `needs_evidence` entry for `select-scope` names a `client` from this step's earlier result and asks about it, because discovery found that the client sends no requests to the service. Read the package's source and documentation, and weigh it against the client definition in step 2. When the package sends no requests to the service and step 2 doesn't name it as a client, drop it from `clients`: dropping such a client discovery named is the one change to the earlier result the check accepts. The pinned token validator and a package a client hands credential or token building to stay clients even when they send no requests to the service, and so does a client the tests use directly: the check fails a drop as `client-kept` when the fake issues tokens, when discovery records a credential form the client sends, or when no client discovery analyzed lists it in `dependencies`. When the package sends requests to the service, or step 2 keeps it, keep it, and answer with the sources that show the requests it sends or the role step 2 gives it. Answer every question in `evidence_answers` as above. The run then returns to discovery, which runs again against your result.

## Credentials

Follow the rules in `factory/prompts/service-build/open-choices.md` to settle a choice your inputs leave open. This step has no route back, so a question in your reply reaches no one and fails the attempt. Record a choice those rules and your sources can't settle in `gaps`, with the sources you read, and return the step's result.

Follow the rules in `factory/prompts/service-build/credentials.md`.

{contract:20}## Check your draft before you reply
{contract:20}The check that decides this step's result is a deterministic program, and every input it reads is a file you can read. Run it yourself before you reply:
{contract:20}
{contract:20}1. Write your draft of the output to `{draft}`.
{contract:20}2. Run this from the repository root:
{contract:20}
{contract:20}   ```
{contract:20}   {check}
{contract:20}   ```
{contract:20}
{contract:20}3. Fix every defect it prints in your draft, and run it again. Repeat until it prints no defect.
{contract:20}4. Reply only when the check is clean, or when a defect that remains needs an input you can't change. In that case, name each remaining defect and the input that blocks it.
{contract:20}
{contract:20}The draft check leaves out any check that builds crates or needs the build image, and lists what it left out. Don't run cargo or start the image to cover them. The check the runner runs on your reply is the only verdict. Don't commit the draft.
{contract:20}
## Output

Write `service` as the product's plain name, such as `Azure Compute`, even when the build request adds a resource provider namespace or an abbreviation in parentheses. A new service's short name, crate, and test names come from it, so the check fails a new service's name with a part in parentheses as `service-parenthesized`.

Return one JSON object that matches `factory/workflows/schemas/scope.schema.json`: `service`, `use_case`, `operations`, `clients`, `experiences`, `requirements`, `set_aside`, `portal_pages`, `official_implementation`, `official_search`, `official` with its `kind` when one exists, `outcome` when the request settles one, `integrate_only`, `integrate_then_build`, `outcome_needed`, `block` when `outcome_needed` is `true`, `gaps`, and `evidence_answers` when the build routed back here. When the build or the scenarios routed back here, return the earlier result's fields as it has them, adding only to `evidence_answers` and `gaps`.
