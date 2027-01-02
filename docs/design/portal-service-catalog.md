# Portal service catalog

This page describes the Portal extension that lists what each Azure service Azure Double emulates. The module in [`portal/extensions/catalog`](../../portal/extensions/catalog) contains the generator, model, and views. The [extension tests](../../portal/extensions/tests) register the catalog in a fixture so they can open it. The running Portal does not register it.

Azure Double is a tool for testing. It is experimental and not for production use. The catalog tells a person which parts of each Azure service Azure Double emulates and which parts it is known not to cover, so they can decide before they write a test whether the double will answer.

## Why

**Global.** A test double is only useful when its edges are known. A person who finds a gap by hitting a failing test loses time and trust. The same evidence-backed records that back the documentation answer "does it do this?" in the Portal, without a second hand-typed list that drifts.

**Local.** The catalog is an extension, not a change to the Portal. It is a header action that opens a drawer. If its data is missing or wrong, only the drawer says so; the rest of the Portal is unaffected.

## What a person sees

When the test fixture registers the extension, the header carries a **Service catalog** action. The drawer opens on the first service.

![The Portal overview in the light theme. The Service catalog action in the header is boxed in red.](../images/portal-catalog-step-open-light-1280.png)

![Service catalog for Microsoft Graph, light theme, 1280 px](../images/portal-catalog-graph-light-1280.png)

![Service catalog for Microsoft Graph, dark theme, 1280 px](../images/portal-catalog-graph-dark-1280.png)

The numbered markers in the Graph picture: 1 the experimental notice, 2 the version drop-down, 3 the service tabs, 4 the coverage counts, 5 released-client acceptance, 6 the "classified by hand" notice, 7 a surface heading. The pictures are captures of the real catalog, generated from this repository's records. The values in the screenshots in [Portal](../portal.md) are fictional where they say so.

1. The experimental notice, repeated in the drawer. The Portal's own banner stays visible beside it.
2. The API or SDK version drop-down. It defaults to the latest released API version; pre-release versions (beta, preview, rc) are never the default. A tooltip describes it, and a screen reader reads the same description.
3. The service tabs, one per service.
4. Three counts, each its own kind of row: **`Fully emulated`** (a released client has a recorded pass on it), **`Served, no client result recorded`** (Azure Double answers it and no released-client result is recorded) and **`Discovered, not yet covered`** (documentation or client code shows the capability exists and Azure Double does not emulate it).
5. Released-client acceptance, on its own line and never added into the counts.
6. A "Surfaces classified by hand" notice when no factory record placed the rows.
7. Rows grouped under the surface headings.

A service with no record is listed and says so; it is never filled with guessed rows.

![A service with no catalog record, light theme, 1280 px](../images/portal-catalog-no-record-light-1280.png)

![A service with no catalog record, dark theme, 1280 px](../images/portal-catalog-no-record-dark-1280.png)

The Key Vault service reads a provider page in the operations-matrix layout and shows built operations, discovered gaps and rows with no recorded API version.

![Service catalog for Azure Key Vault, light theme, 1280 px](../images/portal-catalog-key-vault-light-1280.png)

![Service catalog for Azure Key Vault, dark theme, 1280 px](../images/portal-catalog-key-vault-dark-1280.png)

The controls are Fluent components: a drop-down made through the shared field helper, tables made through the shared table helper, badges and message bars. Colors come only from Fluent theme tokens, so light and dark follow the Portal theme. The test data are hand-written fixtures in the shape of the real files, or fictional services.

## Two views of a record

A service record is drawn in one of two views, by its format.

- **The version 1 view** draws a record the generator writes. Its rows are grouped under five surface headings: Control plane; Data plane operations and behavior; Observable side effects; Simulated external triggers; Cross-cutting interactions. A surface the record calls not applicable, or discovered and not covered, shows its recorded reason instead of an empty note.
- **The version 2 view** draws a record with `data_version: 2`. Its rows are grouped under six concepts, and the five surfaces are a small tag on each row. The six concepts are Service surfaces, Identity and access, Built-in roles, Shared platform, Capabilities and Diagnostics.

A version 1 record is refused by the version 2 reader and a version 2 record is refused by the version 1 reader, so neither reads the other.

## The data sources

| Source | What it carries | Gaps |
| --- | --- | --- |
| `docs/services/services.yaml` (the factory registry) | each service's short name, display name, Microsoft source page, aliases and owned paths | none for the list of services; it is the first source when it exists |
| `docs/providers/<id>/coverage.json` (the docs step's generated coverage data, `data_version` 1) | per entry: kind, name, method and path, plane, surface, API versions, SDKs, state (`emulated` or `discovered-not-covered`), reason, source and evidence; per provider: a state for each of the five surfaces | it records no run-summary totals |
| `docs/providers/<id>/README.md`, `docs/services/<id>.md`, `docs/<id>.md` | the operation table and the generated `coverage-matrix` block: operation, request, whether Azure Double serves it, behavior, status, evidence or reason, acceptance, source URLs, document-level API version | used when there is no coverage data; no surface, no per-operation acceptance, some rows lack a source link |
| `tests/acceptance/<id>/suite.toml` | `required` scenarios, `[excluded]` reasons with source URLs, and versions from each client entry | used when there is no coverage data; a client version is not a test result |
| the pack the suite names (`pack = "…"` in `suite.toml`, such as `tests/acceptance/key-vault/pack.json`) | each case's id and its declared `api_version`: one version, a comma-separated list, or `omitted` | used when there is no coverage data; a declared version says which versions a case sends, not which passed |

The generator reads the registry, then each provider's `coverage.json`. Without a coverage record it uses the first page with coverage rows, together with the acceptance suite. The suite is `tests/acceptance/<id>/suite.toml` and any `suite.toml` one folder below it, such as `tests/acceptance/storage/blob/suite.toml`: the generator merges their required scenarios, clients and pack cases. Overview pages without coverage do not hide another page's rows. The catalog reads the matrix the [docs step](../../factory/prompts/service-build/write-service-docs.md) generates, with its header and its four statuses: a Supported row is emulated, and a Not implemented, Unsupported, or Provided by row stays visible as discovered, with its reason. It also reads a matrix with a Note column, whose status is an icon or `open`: a ✅ row is emulated, and a 🟡, ❌, `open`, or Provided by row stays visible as discovered. A 🟡 row is covered only in part or not tested, so the catalog does not count it as emulated. The note tells a scenario (`not implemented` or `not compared`) from an item that no scenario covers (`unsupported`, `partial`, `not tested`, or `no scenario`). The generator reports a row with any other status and note, or a matrix with another header, and leaves it out. It ignores the detailed evidence table after the matrix. A Supported or ✅ row whose acceptance names no passing client does not count as a pass. Without a coverage record, `catalog/surfaces.json` classifies the rows and the page says "Surfaces classified by hand".

A coverage row whose behavior names a pack case takes its API version from that case's declaration, not from the page. A case with one declared version labels its row with it. A case with several becomes one row per version, with the id `<case>@<version>`. A case that declares `omitted` gets no version. A row that names no case keeps the page's version. Declarations are not results: the matrix records a pass per scenario and names its clients, not the API version they ran. A recorded pass becomes `scenario-only` on a version row and names no client, even for a case with one version. A row without a recorded pass keeps its result. The service's `passedRecorded` counts the matrix rows before the split, once per scenario, as `requiredScenarios` does.

A page that serves several API versions names them in its first "API versions `a`, `b` and `c`" phrase; a page with one names it as "API version `a`". Each served operation in the page's `operations-matrix` block gets a row at each of those versions, with the id `<operation>@<version>` when there are several, so a version filter shows every operation served at that version. These rows carry no client result, because the matrix records no run against an operation. A version row's source is the link in the operation's Source cell for that version: a specification under `stable/<version>/` or generated client code under `v<version>/`, such as `v7_4`. When the cell has no link for the version, the row has no source, rather than another version's. An operation that is not implemented gets no version. On a page that names its versions, an operation whose specifications name only versions the page doesn't list, such as a Resource Manager operation on a data-plane page, is served at the newest of them. A coverage-matrix row that names an operation of the `operations-matrix` block adds no row of its own, so each operation appears once with its plane and versions; a client pass the coverage row records moves to the operation's rows.

For Markdown coverage rows, the SDK filter uses the client package and release named by the [factory's acceptance rule](../../factory/checks/acceptance/README.md#limits). Packages listed as suite dependencies receive no credit, and a row that names no runner credits no client.

The test fixtures `tests/fixtures/services.yaml`, `tests/fixtures/arm-coverage.json` and `tests/fixtures/key-vault-page.md` are hand-written in the shape of the real files. They are not copies pinned to a commit, so a change to a real file does not change them.

## Where the services come from

The generator builds the list of services at build time from what each provider already publishes. A service is any id that appears as a suite folder under `tests/acceptance/<id>/`, a folder under `docs/providers/<id>/`, a page `docs/services/<id>.md`, or a crate `azure-double-<id>` with a matching page `docs/<id>.md`. The title is the registry's display name, else the page's first heading, else the capitalised id. A provider added to the repository appears in the catalog with no edit to the catalog. A service with no generated record is listed as having no record.

## How the module is built

The module has a manifest, `catalog/module.json`, that names its entry scripts, its extra assets and its generate step. `extensions/build.mjs` finds every folder with a manifest, so a new module adds a folder and no edit to the build. The build writes a module to `portal/extensions/modules/<folder>/`. `portal/extensions/dist` holds only `host.js` and `host.css`, the files the host serves, and a test in the portal extension crate fails if `dist` holds anything else.

## Data contract

`extensions/catalog/generate.mjs` runs at build time and writes one file, `modules/catalog/data/all.json`:

```json
{ "schema": 1, "services": [{ "id": "graph", "title": "Microsoft Graph" }], "records": { "graph": { } } }
```

A service has a record when its id is a key of `records`. The page reads only this file, so a host that declares its files at compile time lists one data file whatever the number of services.

A version 1 record is `{ service, title, classifiedBy, surfaceNotes, entries[], acceptance }`. Each entry is `{ service, apiVersion | sdkVersion, surface, operation, state, source, acceptance }`. `state` is `emulated` or `discovered`. `acceptance` is its own field, and the service-level acceptance block is `{ requiredScenarios, passedRecorded, clients }`. Nothing in the Portal sums acceptance into coverage. `classifiedBy` is `factory` when the surfaces came from a coverage record and `hand` otherwise. `surfaceNotes` carries the record's reason for a surface that is not applicable or not covered.

What a row claims comes from its acceptance and nothing else. A row with a recorded released-client pass is **`Fully emulated`**. A row Azure Double serves with no such pass is **`Served, no client result recorded`**. A discovered row is **`Discovered, not yet covered`**. A test covers one row of each kind.

Every empty group says why it is empty, from the surface state in the record: not applicable to this service (with the record's reason), discovered and not covered (with the reason), covered but listing no rows, no row for the selected version, or no statement either way.

Rows are always generated from the sources above, never typed by hand. One small input is maintained by hand: `catalog/surfaces.json` classifies rows into surfaces for a service with no coverage record. The default is data plane. Rules move throttling rows to external triggers and sign-in authority rows to cross-cutting. They move every other Azure Resource Manager row to the control plane, and they move a Key Vault coverage row there when it names a Resource Manager operation, such as `Subscriptions_List`, and an Event Hubs row when its scenario calls Resource Manager, such as `namespace-delete`.

## Version selection

- Choosing an API version keeps rows with that `apiVersion` or none.
- Choosing an SDK keeps emulated rows accepted with that SDK, plus every discovered row, since a gap does not depend on the client.
- Acceptance `required` comes from the suite; `passed` counts rows for the selected version with a pass.

## Graceful degradation

`validateCatalog` skips a malformed record and reports the count and reasons on the page. A missing or unreadable file, or a wrong schema, shows an explanatory error inside the drawer. A module that fails to load makes the host show "Service catalog is unavailable" and leaves every other screen alone. Empty versions say "No records for this version".

## Scope and wiring

The catalog changes one core test: `crates/azure-double-portal-extension/tests/host.rs`. The test used to skip every folder under `portal/extensions/dist`, which hid a built catalog that nothing served. It now asserts that `dist` holds no folder, and the catalog builds into `portal/extensions/modules`. No other core crate changes.

No provider declares the catalog's files, so the host serves nothing from `modules`. The tests install a sample `DESCRIPTOR` that points at the built module, and the fixture server serves the `modules` folder. Wiring a provider that declares the catalog belongs with the extension wiring work, tracked in an issue.

## Verification

Node tests cover the model, the generator and the browser behavior: the version changes the rows, the counts stay separate, a service with no record, a malformed record reported, keyboard focus order, axe with tags wcag2a, wcag2aa, wcag21aa and wcag22aa in light and dark at 1280 px, and contrast ratios. Run them in the Portal test image:

```text
npm run test:extensions
node extensions/build.mjs --check
```

Not checked, and needing a person: the screen reader reading order, Windows high contrast, and widths narrower than the tested ones.

## What a record may claim

- **Verified for a pair only.** A row is credited to a released client only when the record names a passing result for that exact API version and client. A client list on an entry says which clients its scenarios cover, not which passed. A passing scenario with no recorded API version and client is a "scenario-only" result: the page says it is not counted as a pass, and names no client.
- **Unknown is not every version.** An entry with no API version is listed under its own "API version not recorded" choice and under no API version. When no row names an API version, that is the only choice and it is not called the latest.
- **Identity comes from the record.** A published operation ID, else the upper-case method and path template with placeholders numbered by position, plus the API version (`unknown` when none). The display name is never part of it. Two entries with one identity are not suffixed: the later one is left out and reported at build time. An entry with nothing to key on stays visible with a position-based anchor and is reported.
- **Target, built and verified stay separate.** The rows are the target as recorded; the counts say how many are built and how many are gaps; acceptance has its own line and its own counts.
- **Provider pages in the operations-matrix layout** (a table of operation, plane, source, status and evidence between `operations-matrix` markers) are read as well as the coverage matrix. The existing table layouts read exactly as before.

## Version 2 coverage records

`portal/extensions/catalog/coverage-v2.js` reads the version 2 coverage format (`data_version: 2`): one record per provider, with rows. Each row carries a target, a scope decision and cells per API release. It is a separate reader with its own view, `coverage-view.js`.

The view shows, for the chosen API version and SDK, three separate columns: **Target** (known, with its pinned source and why a row is not tied to a release), **Built** (icon, level, reason, and the scope decision) and **Verified** (one line per SDK pair: icon, evidence level, the exception that kept it from full, and a link to details).

![The version 2 coverage view, dark theme, 1280 px](../images/portal-catalog-coverage-v2-dark-1280.png)

Icons are `full`, `none` and `partial`, each with a visible word, a glyph that is hidden from assistive technology and an accessible name that says which row, SDK and API release it is for. Each icon links to the details section for its row. The details name every missing item as "Not recorded". The Portal never works out an icon or a level.

![The details an icon links to, light theme, 1280 px](../images/portal-catalog-coverage-v2-details-light-1280.png)

The fixture `tests/fixtures/provider-record-v2.json` is written by hand from the format document's own examples: the SetSecret row (partial) and the Vaults_CreateOrUpdate row (none). Every other value is illustrative.

### Terms

- **Format owner.** The person who owns the version 2 coverage format and answered the questions this reader follows.
- **Pair.** One API version together with one SDK, the unit a verified result applies to. The record lists each pair under `target.tuples`.
- **Negative control.** An independent check that fails when the behavior is wrong, so a passing assertion means something. A full icon needs one.
- **Product digest.** A hash of the packaged product the assertion ran against, so the evidence names exactly what was tested.
- **Packaged-product assertion.** A test result obtained against the packaged product rather than against the source tree.

### Decisions applied from the format owner's answers

The generated schema owns the canonical field names; `adapt()` in `coverage-v2.js` is the one place they would be mapped. Each item changes the reader prospectively only; old outputs are untouched.

1. Product evidence (`assertion`, `product_digest`), disposition (`scope`) and independent evidence (`negative_control`) are separate fields.
2. Applicability is an explicit list of pairs (`target.tuples`), never the product of an API list and an SDK list. A pair naming a release the row does not list is left out and diagnosed. The reader derives no status.
3. `full`, `none` and `partial` stay in the data and render as icons with a visible word and an accessible name in both the table and the details.
4. Four applicability states: not applicable (not a cell), unknown (its own "release not recorded" state), applicable with no evidence (partial, with the reason shown), applicable with evidence.
5. Version domains are per service and plane (capabilities and roles are their own domains). No majority default applies; a domain mixing schemes has no default release.
6. Each domain has its own API and SDK drop-downs, offered only where its releases differ.
7. The only count is known target rows, and the page says it is not an icon or support count.
8. A broken anchor or link is diagnosed on the page and rejects the record; it is never silently accepted.
9. The six concepts are the headings; the five surfaces are a small tag on the row.
10. A record with any problem is shown as a preview and isn't used; the page keeps the earlier source. Valid rows stay visible, and nothing is promoted.
11. A collision shows neither row; only a source-backed resolution may choose, and the format defines none.
12. A full icon needs the packaged-product assertion and the negative control; a shared-service row must name the owner's row, version and evidence, and cannot be full on the join alone.
13. A built-in role is one row per definition ID with its pinned definition and assignable scopes. Control plane comes from `actions` or `notActions`, data plane from `dataActions` or `notDataActions`. A role is partial until enforcement evidence exists per plane. `roleDefinitions()` lists roles for assignment with `description`, intact `permissions` and `enforcement` entries `{plane, scope, state, evidence}`. A plane or assignable scope with no entry is listed as not enforced, an `enforced` entry without evidence is diagnosed and not counted, and a role with no enforced entry is labelled "Listed, not enforced". The shape is the shared role-row contract; the catalog's role rows are the only source and the IAM blade is a view over them. Roles appear in the catalog under "Built-in roles" in the shared platform concept, with the same evidence-link rules as every other row.
14. A known gap ships only with its exact reason, pinned sources and issue link; the gap row shows the link, and a missing link is shown as `No issue link yet` and diagnosed.

### Choices made where the format is silent

1. Record field names (the format names concepts, not fields): `rows[]`, `target` with `tuples`, `scope`, `gap`, `cells[]` with `built` and `verified[]`.
2. Icons are recorded per cell and per SDK line, not computed; a cell with no icon leaves the row out.
3. A row with no cell for the chosen API version shows a Partial missing-evidence icon, not nothing.
4. A role has no API release; it is pinned by its definition.
5. The version drop-down drives version 1 services.
