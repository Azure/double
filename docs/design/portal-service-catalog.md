# Portal service catalog

Azure Double is a tool for testing. It is experimental and not for production use. The Portal service
catalog tells a person which parts of each Azure service Azure Double emulates today and which parts it
is known not to cover yet, so they can decide before they write a test whether the double will answer.

## Why

**Global.** A test double is only useful when its edges are known. A person who finds a gap by hitting a
failing test loses time and trust. The same evidence-backed records that back the documentation should
answer "does it do this?" in the Portal, without a second hand-typed list that drifts.

**Local.** The catalog is an extension, not a change to the Portal. It is a header action that opens a
drawer. If its data is missing or wrong, only the drawer says so; the rest of the Portal is unaffected.

## What a person sees

![Service catalog for Microsoft Graph, light theme, 1280 px](../images/portal-catalog-graph-light-1280.png)

![Service catalog for Microsoft Graph, dark theme, 1280 px](../images/portal-catalog-graph-dark-1280.png)

A service with no record yet is listed and says so; it is never filled with guessed rows.

![A service with no catalog record yet, light theme, 1280 px](../images/portal-catalog-no-record-light-1280.png)

![A service with no catalog record yet, dark theme, 1280 px](../images/portal-catalog-no-record-dark-1280.png)

The numbered markers, in the first picture: 1 the "Service catalog" header action, 2 the experimental notice,
3 the version selector, 4 the service list, 5 the coverage counts, 6 released-client acceptance,
7 the "classified by hand" notice, 8 a surface heading. The pictures are captures of the real catalog,
generated from this repository's records.

1. The "Service catalog" header action.
2. The experimental notice, repeated in the drawer. The Portal's own banner stays visible beside it.
3. The API or SDK version selector. It defaults to the latest released API version; pre-release versions
   (beta, preview, rc) are never the default.
4. The service list.
5. Two distinct states with separate counts: Fully emulated, and Discovered, not yet covered.
6. Released-client acceptance, shown on its own line and never added into the coverage counts.
7. Rows grouped under five headings: Control plane; Data plane operations and behavior; Observable side
   effects; Simulated external triggers; Cross-cutting interactions. A surface the factory's record calls
   not applicable, or discovered and not covered, shows its recorded reason instead of an empty note.
8. A visible "Surfaces classified by hand" notice when no factory record placed the rows.

Each control has a "?" toggle that reveals a plain-language description (keyboard operable, with
`aria-expanded`), and the selector is described by the same text. Colors come only from Fluent theme
tokens, so light and dark follow the Portal theme. Test data are copies of real files or fictional services.

## The real data sources

| Source | What it carries | Gaps |
| --- | --- | --- |
| `docs/services/services.yaml` (factory registry) | each service's `short` name, display name, Microsoft source page, aliases and owned paths | none for the list of services; it is the first source |
| `docs/providers/<short>/coverage.json` (the docs step's generated coverage data, `data_version` 1) | per entry: kind, name, method and path, plane, `surface`, API versions, SDKs, `state` (`emulated` or `discovered-not-covered`), reason, source, evidence (scenarios, tests, acceptance outcomes); per provider: a state for each of the five surfaces (covered, not applicable, discovered and not covered) with reason and sources, and the API and SDK versions | the factory writes it from its five-surfaces contract; no service on this base has one yet, and it records no run-summary totals |
| `docs/services/<service>.md` operation table and `coverage-matrix` block | operation, request, whether Azure Double serves it, behavior, status (Supported, Not implemented, Unsupported), evidence or reason, "Acceptance: passed with clients", source URLs, document-level API version | fallback only; no surface, no per-operation acceptance, some rows lack a source link |
| `tests/acceptance/<service>/suite.toml` | `required` scenarios, `[excluded]` reasons with source URLs, `[client.versions]` (Entra only) | fallback only; Graph has no client versions |
| Factory design docs | the factory generates a coverage matrix (behavior, client versions, evidence, acceptance results) | describes the output; it is not data |

The generator reads, per service, the registry first, then the provider's `coverage.json`, and only when
there is none the page and suite. Surfaces come from the coverage data when it exists. When it does not,
`catalog/surfaces.json` classifies the rows and the page says "Surfaces classified by hand".

Test fixtures are copies of real files, not invented shapes: `tests/fixtures/services.yaml` is the factory
registry at commit `c4ccf5ffc8bb`, and `tests/fixtures/arm-coverage.json` is the coverage data the docs step
wrote for the Resource Manager provider, taken from the five-surfaces work at its head `eaae04a9`. That file
is generated output that was not yet committed when it was copied, so its shape is a Verified copy but is
not yet pinned by a commit; the test header lists its sha256.

Not present on this base: `docs/providers`, and run-summary files with released-client acceptance counts. The
catalog therefore derives acceptance totals from the coverage data, or from the suite and matrix, and says so.

## Data contract

`extensions/catalog/generate.mjs` runs at build time and writes, under `dist/catalog/data/`:

- `index.json`: one entry per registered service, `file: null` when there is no record yet.
- `<service>.json`: `{ service, title, classifiedBy, surfaceNotes, entries[], acceptance }`.
- `all.json`: `{ schema, index, records }`, the index and every service record in one file. The page reads
  only this file, so a host that declares its files at compile time lists one data file whatever the number
  of services. A test checks that the bundle equals the per-service records.

Every empty group says why it is empty, from the surface state in the record: not applicable to this service
(with the record's reason), discovered and not yet covered (with the reason), covered but listing no rows,
no row for the selected version, or no statement either way (worded differently for hand and factory
classification).

Each entry is `{ service, apiVersion | sdkVersion, surface, operation, state, source, acceptance }`.
`state` is `emulated` or `discovered`. `acceptance` is its own field. The service-level acceptance block is
`{ requiredScenarios, passedRecorded, clients }`. Nothing in the Portal sums acceptance into coverage.
`classifiedBy` is `factory` when the surfaces came from a coverage record and `hand` otherwise.
`surfaceNotes` carries the record's reason for a surface that is not applicable or not covered.

Rows are always generated from the sources above, never typed by hand. Two small fallback inputs are
maintained by hand and are named as such:

- `catalog/services.json` lists services and their page and suite when no registry or coverage data names them
  (today: Graph and Entra authority).
- `catalog/surfaces.json` classifies rows into surfaces only for a service with no coverage record. The default
  is data plane; rules move throttling to external triggers and sign-in authority rows to cross-cutting.
  The page marks such a service "Surfaces classified by hand".

A service with no generated rows (Entra authority today) is shown as "no catalog record yet". Coverage data
the generator cannot read (an unknown `data_version`) is reported by the build and the service falls back.

## Version selection

- Choosing an API version keeps rows with that `apiVersion` or none.
- Choosing an SDK keeps emulated rows accepted with that SDK, plus every discovered row, since a gap does
  not depend on the client.
- Acceptance `required` comes from the suite; `passed` counts rows for the selected version with a pass.

## Graceful degradation

`validateCatalog` skips a malformed record and reports the count and reasons on the page. A missing or
unreadable file, or a wrong schema, shows an explanatory error inside the drawer. A module that fails to
load makes the host show "Service catalog is unavailable" and leaves every other screen alone. Empty
versions say "No records for this version".

## Scope and wiring

No core crate changed. Only `extensions/build.mjs` gained the module, the stylesheet copy and the
generator call. The base has no executable that consumes the Portal extension declarations yet, so a
`DESCRIPTOR` sample ships with the tests; wiring a provider into the executable belongs with the extension
wiring work.

## Verification

Node tests cover the model, the generator and the browser behavior (version changes rows, counts stay
separate, no-record service, malformed record reported, keyboard focus order, axe with tags wcag2a, wcag2aa,
wcag21aa and wcag22aa in light and dark at 1280 px, contrast ratios).

Unknown, needs a person: screen reader reading order, Windows high contrast, narrow widths beyond the
tested ones.


## What a record may claim

- **Verified for a tuple only.** A row is credited to a released client only when the record names a passing
  result for that exact API version and client. A client list on an entry says which clients its scenarios cover,
  not which passed. A passing scenario with no recorded API version and client is a "scenario-only" result: the
  page says it is not counted as a pass, and names no client.
- **Unknown is not every version.** An entry with no API version is listed under its own "API version not
  recorded" choice and under no API version. When no row names an API version, that is the only choice and it is
  not called the latest.
- **Identity comes from the record.** A published operation ID, else the upper-case method and path template with
  placeholders numbered by position, plus the API version (`unknown` when none). The display name is never part
  of it. Two entries with one identity are not suffixed: the later one is left out and reported at build time. An
  entry with nothing to key on stays visible with a position-based anchor and is reported.
- **Target, built and verified stay separate.** The rows are the target as recorded; the state chips count built
  and gaps; acceptance has its own line and its own counts.
- **Provider pages in the operations-matrix layout** (a table of operation, plane, source, status and evidence
  between `operations-matrix` markers) are read as well as the coverage matrix, so a page in that layout no longer
  yields only its scenario rows. Page excerpt pinned in `tests/fixtures/key-vault-page.md`
  (docs/providers/key-vault/README.md at commit 6076c3c8f251737f10a00890910cd1ac4b9c1c6c).
  The existing table layouts read exactly as before.

Screenshots: `docs/images/portal-catalog-key-vault-{light,dark}-1280.png`, from that pinned excerpt.

## Version 2 coverage records (reader behind the existing readers)

`portal/extensions/catalog/coverage-v2.js` reads the version 2 coverage format (`data_version: 2`, one record per
provider with rows, each row carrying a target, a scope decision and cells per API release). It is a separate
reader with its own view (`coverage-view.js`). Nothing in the build produces such a record yet, so no published
output changes: a bundle record that carries `data_version: 2` is drawn by the new view, and every other record is
read exactly as before. A version 1 file is refused by the new reader and a version 2 file is refused by the version 1
readers, so neither reads the other.

What it shows for the chosen API version and SDK, as three separate columns: **Target** (known, with its pinned source
and why a row is not tied to a release), **Built** (icon, level, reason, and the scope decision) and **Verified**
(one line per SDK pair: icon, evidence level, the exception that kept it from full, and a link to details).
Icons are `full`, `none` and `partial`, each with a visible word, a glyph that is hidden from assistive technology
and an accessible name that says which row, SDK and API release it is for. Each icon links to the details section for
its row; details name every missing item as "Not recorded". The portal never works out an icon or level.

Fixture: `tests/fixtures/provider-record-v2.json`, written by hand from the format document's own examples (the SetSecret
row, partial, and the Vaults_CreateOrUpdate row, none). Every other value is illustrative.

Screenshots: `docs/images/portal-catalog-coverage-v2-{light,dark}-1280.png` and
`docs/images/portal-catalog-coverage-v2-details-{light,dark}-1280.png`.

### Decisions applied from the format owner's answers

The generated schema owns the canonical field names; `adapt()` in `coverage-v2.js` is the one place they would be mapped.
Each item below changes the reader prospectively only; old outputs are untouched.

1. Product evidence (`assertion`, `product_digest`), disposition (`scope`) and independent evidence (`negative_control`) are separate fields.
2. Applicability is explicit tuples (`target.tuples`), never the product of an API list and an SDK list. A tuple naming a release the row does not list is left out and diagnosed. The reader derives no status.
3. `full`, `none` and `partial` stay in the data and render as icons with a visible word and an accessible name in both the table and the details.
4. Four applicability states: not applicable (not a cell), unknown (its own "release not recorded" state), applicable with no evidence (partial, with the reason shown), applicable with evidence.
5. Version domains are per service and plane (capabilities and roles are their own domains). There is no majority default; a domain mixing schemes has no default release.
6. Each domain has its own API and SDK filters, offered only where its releases differ.
7. The only count is known target rows, and the page says it is not an icon or support count.
8. A broken anchor or link is diagnosed on the page and rejects the record; it is never silently accepted.
9. The six concepts are the headings; the five surfaces are a small tag on the row.
10. Any diagnosis marks the record `rejected`: valid rows stay visible as a preview, the page says the earlier catalog source stays in use, and nothing is promoted.
11. A collision shows neither row; only a source-backed resolution may choose, and the format defines none yet.
12. A full icon needs the packaged-product assertion and the negative control; a shared-service row must name the owner's row, version and evidence, and cannot be full on the join alone.
13. A built-in role is one row per definition ID with its pinned definition and assignable scopes. Control plane comes from `actions` or `notActions`, data plane from `dataActions` or `notDataActions`. A role is partial until enforcement evidence exists per plane. `roleDefinitions()` lists roles for assignment with `description`, intact `permissions` and `enforcement` entries `{plane, scope, state, evidence}`. A plane or assignable scope with no entry is listed as not enforced, an `enforced` entry without evidence is diagnosed and not counted, and a role with no enforced entry is labelled "Listed, not enforced". The shape is the shared role-row contract; the catalog's role rows are the only source and the IAM blade is a view over them. Roles appear in the catalog under "Built-in roles" in the shared platform concept, with the same evidence-link rules as every other row.
14. A known gap ships only with its exact reason, pinned sources and issue link; the gap row shows the link, and a missing link is shown as "No issue link yet" and diagnosed.

### Choices made where the format is silent

1. Record field names (the format names concepts, not fields): `rows[]`, `target` with `tuples`, `scope`, `gap`, `cells[]` with `built` and `verified[]`.
2. Icons are recorded per cell and per SDK line, not computed; a cell with no icon leaves the row out.
3. A row with no cell for the chosen API version shows a Partial missing-evidence icon, not nothing.
4. A role has no API release; it is pinned by its definition.
5. The global selector still drives version 1 services.
