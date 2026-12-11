# Specification packs and coverage matrices

A specification pack describes what a scenario tests and identifies the records supporting it. The checker reads one pack from standard input. It either writes a checked JSON matrix or renders the same rows as a Markdown table. If any scenario is invalid, neither command writes rows; the diagnostic goes to standard error and the process exits unsuccessfully.

From `factory/schemas`, check the [fictional inventory](examples/inventory.json) against its [versioned source](examples/widget-contract.md):

```sh
cargo run --quiet --locked -- validate < examples/inventory.json
cargo run --quiet --locked -- table < examples/inventory.json
cargo test --locked
```

## Write a scenario

Start with the example. Give each case a unique ID containing only ASCII letters, digits or hyphens. Record the initial state, action, expected result and comparison rules, including how to compare variable fields. Set `api_version` and describe the relevant configuration, dependency versions and operating conditions in `conditions`. Set `client` to the name and version when targeting a released client.

Record a source location and license. Use `version` for a release or commit. For unversioned material, use `retrieved_on` (a calendar date in `YYYY-MM-DD` form) and `content` (the retained relevant text) instead. Use locations relative to the pack for local artifacts. The checker never follows locations or contacts a service.

## Add evidence

Use the checked records for this scenario, not an author's estimate. The checker derives the highest supported level; `level`, `azure_validated` and `complete` are outputs, not pack fields.

| Highest evidence level | What to supply |
| --- | --- |
| `inventoried` | The sourced case. No local implementation is asserted. |
| `implemented` | Add `implementation`: the location of the stateful implementation test result. |
| `reference-compared` | Also add `reference`: the Azure run's recorded `case`, `result: "passed"` and `artifact` location. Set `comparison` to the result of the passing local comparison against that reference. |
| `released-client passed` | Also add `released_client`: the client's `name`, `version`, `result: "passed"` and the packaged-product test `artifact` location. The client must match the release in the case. |

Use the snapshot from the reference run, not a copy of the proposed case. A reference qualifies only when its full recorded case equals the proposed case, including the source, versions, conditions and comparison rules. A passing applicable reference alone sets `azure_validated`, **not** `reference-compared`: the local comparison is separate evidence. `complete` applies to one cell with all four levels, never to the suite as a whole. A failed or inapplicable result cannot be supplied as qualifying evidence; keep it in the run record instead.

The [pack schema](pack.schema.json) and [matrix schema](matrix.schema.json) describe the JSON formats. For offline schema tools, resolve the matrix's relative reference to the adjacent pack schema. Use the checker to enforce unique IDs and compare records across fields. The JSON matrix retains each row's input evidence; the two-column table is its display form. This checks record consistency, not artifact authenticity or contents. The execution producing the evidence must establish what actually ran; this command neither runs a client nor certifies Azure behavior.
