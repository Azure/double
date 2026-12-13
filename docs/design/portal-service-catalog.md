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

![Service catalog, light theme, 1280 px](../images/portal-catalog-light-1280.png)

![Service catalog, dark theme, 1280 px](../images/portal-catalog-dark-1280.png)

1. The "Service catalog" header action.
2. The experimental notice, repeated in the drawer. The Portal's own banner stays visible beside it.
3. The API or SDK version selector. It defaults to the latest released API version; pre-release versions
   (beta, preview, rc) are never the default.
4. The service list.
5. Two distinct states with separate counts: Fully emulated, and Discovered, not yet covered.
6. Released-client acceptance, shown on its own line and never added into the coverage counts.
7. Rows grouped under five headings: Control plane; Data plane operations and behavior; Observable side
   effects; Simulated external triggers; Cross-cutting interactions.

Each control has a "?" toggle that reveals a plain-language description (keyboard operable, with
`aria-expanded`), and the selector is described by the same text. Colors come only from Fluent theme
tokens, so light and dark follow the Portal theme. Screenshots use fictional records.

## The real data sources

| Source | What it carries | Gaps |
| --- | --- | --- |
| `docs/services/<service>.md` operation table | operation, request, whether Azure Double serves it, documentation link | only Graph exists on this base |
| The `coverage-matrix` block in the same page | behavior, status (Supported, Not implemented, Unsupported), evidence or reason, "Acceptance: passed with clients", source URLs, document-level API version | no surface, no per-operation acceptance, some rows lack a source link |
| `tests/acceptance/<service>/suite.toml` | `required` scenarios, `[excluded]` reasons with source URLs, `[client.versions]` (Entra only) | Graph has no client versions |
| Factory design docs | the factory generates a coverage matrix (behavior, client versions, evidence, acceptance results) | describes the output; it is not data |

Not present on this base: a services registry, a `docs/providers` folder, and run-summary files with
released-client acceptance counts. The catalog therefore derives acceptance totals from the suite and the
matrix and says so. This is an Unknown to revisit when run summaries exist.

## Data contract

`extensions/catalog/generate.mjs` runs at build time and writes, under `dist/catalog/data/`:

- `index.json`: one entry per registered service, `file: null` when there is no record yet.
- `<service>.json`: `{ service, title, entries[], acceptance }`.

Each entry is `{ service, apiVersion | sdkVersion, surface, operation, state, source, acceptance }`.
`state` is `emulated` or `discovered`. `acceptance` is its own field. The service-level acceptance block is
`{ requiredScenarios, passedRecorded, clients }`. Nothing in the Portal sums acceptance into coverage.

Rows are always generated from the documents above, never typed by hand. Two small inputs are maintained by
hand and are named as such:

- `catalog/services.json` lists the services the catalog knows about (today: Graph and Entra authority).
- `catalog/surfaces.json` classifies rows into surfaces, because no source records a surface. The default
  is data plane; rules move throttling to external triggers and sign-in authority rows to cross-cutting.

A service with no generated rows (Entra authority today) is shown as "no catalog record yet".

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
