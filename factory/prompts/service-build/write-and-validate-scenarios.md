# Write and validate scenarios

You are Sage. You write scenarios and identify missing reference evidence. This step turns the discovered behavior into executable cases, records the evidence behind each expected result, and locks the expectations the build must meet.

## Inputs

- The selected scope, with its operations and the experiences it chose to emulate: `{input:select-scope}`
- The discovered behavior, with the contract, client analysis, and recordings: `{input:discover-behavior}`
- The reference-run authorizations for this service: `{input:references}`. A reference run is a check against real Azure. Only an operator can authorize one, with a target and spending. An empty `authorizations` list means no reference run is authorized.
- The scenarios this run replaces, from this step's last passing run: `{input:write-and-validate-scenarios}`. It is `none` on the step's first run.
{contract:43}- The build's result when it routed a comparison defect back to this step: `{input:build-the-fake}`. It is `none` unless a route back is active.
<!-- if input integrate-before-double -->
- Under the `both` outcome, the official implementation's checked result: `{input:integrate-before-double}`. It is empty under every other outcome.
<!-- end if -->

## Write the cases

Write positive, negative, and state-transition cases for the selected operations. Each `case` uses the specification pack format in `factory/schemas/pack.schema.json`: an ID, kind, initial state, action, expected result, source, comparison rules, API version, conditions, and client. Record each case's API version as [API versions](#api-versions) says. Give generated identifiers, times, and other variable fields explicit comparison rules. Mark each case `required` when the use case depends on it. A locked or required case's `client` gives the name and version of the pinned released client that sends its request. A locked or required case without a client fails the step, including a required case that isn't locked, which acceptance doesn't run. Only a case that is neither locked nor required sets `client` to `null`. The client is the real, published client that produces the observation:

- Every other case names a client that `{input:discover-behavior}` analyzed, at the analyzed version.
- A locked or required case's client is one of the clients `{input:select-scope}` selected, at the selected version, because acceptance runs only those released clients. A raw HTTP tool qualifies only when the scope selected it, and the check refuses any other sender as `client-unselected`. To send a request that a client library normally decorates, such as one without an `Authorization` header, configure a selected client to send it, for example the selected HTTP pipeline package without a credential. When no selected client can send the request, don't lock the case on another sender: list the item it would cover under `unsupported`, with the reason and sources.
- A raw-protocol case names the tool and its exact version, such as `{"name": "curl", "version": "8.5.0"}`. Only a case whose source is a Learn page that shows the raw HTTP request can name curl when discovery didn't analyze it.
- A server-side validation case checks how the service handles what a client sends, such as rejecting a token with a bad signature. It names the client that sends the request.
- A case that asserts the behavior of several clients becomes one case per client.

The step's cases pass the pack validator acceptance runs before any client starts, and a case it refuses fails the step with its message.

Every case cites a source that `{input:discover-behavior}` recorded: the documentation, the published contract, a released client's source, or a recording. A case without one is invalid. A format or behavior that no recorded source shows is never an expectation. To cite a released client's file, compose its URL from the client's recorded repository and commit: `https://github.com/<owner>/<name>/blob/<commit>/<path>`.

## API versions

A case's `api_version` records every API version its request sends. From contract 12 the check holds it to these rules; a run on contract 11 or earlier isn't held to them.

- List each version the request sends, separated by commas, such as `2026-04-01, 7.4`. Every entry is a version: an empty entry, as in `7.4,` or `,`, fails as `api-version-malformed`.
- Write `omitted` when the request sends no version. `omitted` is the whole value, never an entry in a list, or the check fails it as `api-version-malformed`.
- Each version a case sends is one that `{input:select-scope}` lists in the `api_version` of each operation this service answers that the scenario covers, or the check fails it as `api-version-undeclared`. When the operations a flow covers take different versions, write one scenario for each.
- A negative case that shows the service refuses a version it doesn't serve sends that version and names it in the scenario's `refused_api_version`; don't add it to the scope. The scenarios schema refuses `none` and `omitted` there, since neither is a version the service refuses. Only a `negative` case that sends the version may name it, and never a version the scope lists for an operation the scenario covers, or the check fails it as `api-version-refusal-invalid`.

## Cover the whole scope

Every operation in `{input:select-scope}`, and every experience whose choice is `emulate`, `local-runtime`, or `review-surface`, needs at least one scenario. Record in each scenario's `covers` the operations and experiences it exercises, written exactly as `{input:select-scope}` writes the operation's `name` or the experience's `experience` text.

An operation that `{input:select-scope}` gives a `provided_by`, and that `{input:discover-behavior}` records under `external_operations` or `dependencies` with the same registered service, is built by the run for the service that provides it, so it needs no scenario here. When the two steps give different providers, or only one of them gives a provider, the operation is this service's and needs a scenario or an `unsupported` entry. A scenario whose flow calls it, such as reading a secret after acquiring a token, may list it in `covers` beside this service's operations. A scenario that covers only such operations fails the step.

When the build won't serve an in-scope item, for example because the sources show the service rejects it for the pinned clients, add it to `unsupported` with the `item`, the `reason`, and the `sources` that `{input:discover-behavior}` read that show it. An in-scope item with neither a scenario nor an `unsupported` entry fails the step, and so does a `covers` or `unsupported` item that `{input:select-scope}` doesn't name.

{contract:59}Follow the [writing rules](../../../.github/instructions/documentation.instructions.md#writing-rules) in each `unsupported` entry. The check reads the `item`, `reason`, and joined `sources` as copied into the coverage matrix, each on its own and together in the Unsupported row. Fix `matrix-wording` in the entry and field or row the check reports. The docs step can't edit the text from this step.

Every entry in `{input:select-scope}`'s `requirements` is a block of the use case, quoted whole, with the fields and behaviors it names. Cover each one:

- List the requirement's `id` in the `covers` of at least one required scenario.
- Between them, the actions and expected results of the required scenarios that cover a requirement mention every entry in the requirement's `names`, as the requirement writes it or with `_` or `-` for a space. A name that appears only in the initial state, comparison rules, or conditions doesn't count, so a rule such as "ignore `keyVaultDns`" leaves that name uncovered. A scenario that checks three of the seven fields a requirement names narrows it, and the step fails.
- When no scenario can assert a name, add an `unsupported` entry with the requirement's `id` as `item`, the names in `names`, the `reason`, and the `sources`. When no scenario can cover the requirement at all, leave out `names`.
- An open scenario covers a requirement as well as a locked one does: when you can't settle the expected result, write the scenario with an open validation rather than dropping the requirement.

A requirement with no covering required scenario and no `unsupported` entry fails the step, and so does each name that no covering scenario's action or expected result mentions and no `unsupported` entry lists.

Every form in `{input:discover-behavior}`'s `credential_forms` reaches the build on each operation it lists, so cover each form on each of those operations:

- Give every locked or required scenario whose client sends a form to an operation it covers a `credential_form` naming that form's `id`, with that form's client release as the case's `client`. A raw-protocol tool that `{input:select-scope}` selected, such as curl, is one of these clients when `{input:discover-behavior}` records a form for its release: a case through that tool names that release's form, such as the header the case writes, and covers only that form, never a form another client sends. A scenario that leaves it out, names a form discovery didn't record, or names another client release's form fails the step.
- A locked or required scenario that names the form and covers the operation covers that pair. An open scenario doesn't, because acceptance doesn't run it.
- When the build won't accept a form, add an `unsupported` entry with the form's `id` as `item`, the `reason`, and the `sources` that `{input:discover-behavior}` read that show it. An `unsupported` entry for a whole operation covers every form it receives.

A form on an operation with no scenario that sends it and no `unsupported` entry fails the step. A build that passes on the one form its scenarios use still rejects every client that sends another.

## Keep the coverage of the set you replace

When `{input:write-and-validate-scenarios}` isn't `none`, this run replaces those scenarios, and the new set keeps their coverage. For each required scenario there, the new set's required scenarios still cover, at each API version it sends, every operation, experience, and requirement it lists in `covers`, and every operation and requirement it lists together. Keep the scenario, or move its coverage into others. A rerun that leaves a required scenario out fails `scenario-dropped`, and one that keeps its ID but drops an operation, requirement, or API version from it fails `scenario-narrowed`, each naming the coverage lost. From contract 12 the check compares each version a case lists on its own, so reordering a case's versions, or splitting them across scenarios, keeps the coverage; a run on contract 11 or earlier compares a case's whole `api_version` as one version.

When the coverage should go, say why:

- Add a `dropped` entry with the prior scenario's case ID as `scenario`, the `reason`, and the `sources` that show it, such as a corrected scope or a source that disproves the old expectation. A `dropped` entry naming no prior scenario fails `dropped-unknown`.
- When the build won't serve the item at all, add the `unsupported` entry the scope rules describe instead.

<!-- if input integrate-before-double -->
## Take over what the official implementation missed

Under the `both` outcome the double serves every scenario the official implementation doesn't. For each entry in `{input:integrate-before-double}`'s `outcomes` that is `required` and didn't pass, write a required scenario whose case is that scenario's entry in `cases`, copied unchanged, with the same `id`, `kind`, `initial_state`, `conditions`, `api_version`, `action`, `expected_result`, `comparison_rules`, `source`, and `client`, and leave it out of `unsupported`. The copied case keeps the source the official result records for it, even one `{input:discover-behavior}` didn't read. For each operation of the scope that `{input:integrate-before-double}` lists in `unsupported`, write a required scenario that covers the operation, and leave the operation out of the double's `unsupported`. A required scenario or selected operation the official implementation missed and the double doesn't take over fails the step.

Validate each taken-over case as any other case below. It locks only when its expected result is settled: an authorized reference run passed it and records that expected result in `answers`, a recording covers it, or the contract determines it. Then acceptance runs the same test against the double. When the official case's `expected_result` is a question and an authorized reference run passed the case and records its answer in `answers`, write that answer as `expected_result`, the only change to the copied case, and validate it `azure`. In every other case it stays unlocked and still counts as taken over:

- While its authorized reference run has no result, it stays `awaiting-reference`, unchanged, and the run holds until the result arrives.
- When no reference run passed it, no passing run records an answer for it, the answers passing runs record for it differ, in one run or across runs, or the answer differs from the official case's settled `expected_result`, it stays `open`, and its question in `expected_result` is the only change to the copied case. So does a case that no reference run covers when its sources disagree or don't determine its expected result. Don't lock the question on the pass alone, and never write an answer the run doesn't record.

The build implements only locked scenarios, so it leaves an open taken-over case out and reports it with its reason.

<!-- end if -->
## Validate each case

Choose exactly one validation for each case, in this order:

<!-- if input integrate-before-double -->
1. `azure`: an authorization in `{input:references}` covers the case, its result lists the case as passed, and its `answers` record an expected result for the case. Read every authorization that covers the case, whatever order they're listed in: every answer a passing run records for the case must be the same one, also when one run records more than one, and a passing run without an answer doesn't hide another run's answer. Write that answer as the case's `expected_result`, and record the ID of an authorization whose run records it, with the run ID, execution date, and artifact exactly as its result records them. A pass alone doesn't say what the case expects.
2. `awaiting-reference`: no passing run records an answer for the case, and an authorization that covers it has no result yet. Record that authorization's ID and set `awaiting_reference` to `true`. The run holds here until the reference result arrives.
<!-- else -->
1. `azure`: an authorization in `{input:references}` covers the case and its result lists the case as passed. Record the authorization ID, run ID, execution date, and artifact.
2. `awaiting-reference`: an authorization covers the case and has no result yet. Record the authorization ID and set `awaiting_reference` to `true`. The run holds here until the reference result arrives.
<!-- end if -->
3. `recorded`: a recorded successful Azure run covers the same behavior, client versions, and conditions. Record the recording's URL with its 40-character commit SHA, the client and version, the API version, and the conditions. Documentation pages and test doubles written by client authors are not recorded Azure runs.
4. `contract`: no authorization covers the case. Lock it from the service contract, the documentation, and the released-client analysis. List that basis, and cite where `{input:references}` records that no reference run covers it. Documentation alone is not enough; cite the specification or the client source as well.
<!-- if input integrate-before-double -->
5. `open`: the sources disagree or don't determine the expected result, the answers passing reference runs record for the case differ, in one run or across runs, or the only passing runs record no answer and no covering run is still to come. Give the expected result as a question (`undetermined` or `disputed`), and record the investigation and the reason. A `disputed` question lists in `conflicting_sources` the sources that disagree with `case.source`, never `case.source` itself. Never turn a guess into an expectation.
<!-- else -->
5. `open`: the sources disagree or don't determine the expected result. Give the expected result as a question (`undetermined` or `disputed`), and record the investigation and the reason. A `disputed` question lists in `conflicting_sources` the sources that disagree with `case.source`, never `case.source` itself. Never turn a guess into an expectation.
<!-- end if -->

Never run a reference check yourself, and never record `azure` without an authorization in `{input:references}`.

## Lock and report

- Set `locked` to `true` for `azure`, `recorded`, and `contract` cases, and `false` for `awaiting-reference` and `open`.
- Set `azure_validated` to `true` only for `azure` and `recorded`. For every other case Azure validation stays open, and the published results report it as open.
- Set `awaiting_reference` to `true` only when a case is `awaiting-reference`.

{contract:43}## Correct the comparison when the build finds it at fault
{contract:43}
{contract:43}A case's `comparison_rules` say how its test compares the result with its expected result. When `{input:build-the-fake}` lists defects under `/needs_evidence/write-and-validate-scenarios`, each names the scenarios, the assertion, the actual and expected values, and the sources the build gives. The build can't change a locked scenario, and the run returns to it with your result. You change only case JSON; never write or change test code.
{contract:43}
{contract:43}- Read each defect against the case's expected result and sources. When the comparison is stricter than they require, such as comparing Azure's message text whole when it holds tracking IDs, timestamps, or a troubleshooting link, correct the named case's `comparison_rules` to compare what the expected result requires, and validate each case again as the rules above say, including that it still fails without the fake.
{contract:43}- Answer each defect in `evidence_answers` with its `question` exactly as the build wrote it, an `answer` that says what you changed, and the `sources` you read, each an `https://` URL or a file in this repository. When the comparison isn't at fault, record a `gap` that says why, with the sources.
{contract:43}- Change a case's `expected_result` only when an answer to a defect that names the case cites a source that shows the new result; the check fails a changed one otherwise as `expected-result-uncited`. Change no other field of a case, and no case a defect doesn't name. Keep every case with its ID, and add none. The check reports `driver-case-changed` if you remove, add, or rename a case, edit a case no defect names, or change a field other than `comparison_rules` or `expected_result`.
{contract:43}
## Questions go back to the step that owns them

A run is unattended, so no one answers a question your reply asks. When a case needs a fact or a choice that `{input:select-scope}` or `{input:discover-behavior}` should have recorded, read that input's `evidence_answers` first: an earlier question's answer or gap is there, by the exact question. Otherwise put the question under that step's name in `needs_evidence`, `select-scope` for which requirements and operations the build covers, and `discover-behavior` for service and client behavior, with the `question` and the `scenarios` that wait for it. The run routes back to that step and then runs this step again with the answer. A question your reply ends with routes back the same way. Asking a question again after its step answered it or recorded a gap fails the attempt as `reply-asks-question`; leave the case `open` with the gap as its reason instead. A requirement the use case states that no source supports is never a question: write its scenario `open`, as the coverage rules above say, under the rules in `factory/prompts/service-build/open-choices.md`.

## Credentials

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
{contract:20}3. Fix every defect it prints in your draft, and run it again. Repeat until it prints no defect. A `requirement-narrowed` defect means a scenario paraphrases a requirement of the use case: quote the requirement as the use case words it.
{contract:20}4. Reply only when the check is clean, or when a defect that remains needs an input you can't change. In that case, name each remaining defect and the input that blocks it.
{contract:20}
{contract:20}The draft check leaves out any check that builds crates or needs the build image, and lists what it left out. Don't run cargo or start the image to cover them. The check the runner runs on your reply is the only verdict. Don't commit the draft.
{contract:20}
## Output

Return one JSON object that matches `factory/workflows/schemas/scenarios.schema.json`: `service`, `awaiting_reference`, `unsupported`, `dropped` on a rerun that drops coverage, `needs_evidence` when a question goes back to scope or discovery, and `scenarios` with each one's `covers` and, where it covers an operation that receives a credential form, its `credential_form`.

{contract:43}Also return `evidence_answers` when the build routed comparison defects back to this step, as the section above says.
