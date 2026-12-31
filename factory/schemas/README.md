# Specification packs and coverage matrices

A specification pack describes what a scenario tests and identifies the records supporting it. The checker reads one pack from standard input. It either writes a checked JSON matrix or renders the same rows as a Markdown table. If any scenario is invalid, neither command writes rows; the diagnostic goes to standard error and the process exits unsuccessfully. The factory's step checks call the same checks through the crate's [`check`](src/lib.rs) function, so a step refuses a pack with the message acceptance would print.

The crate also holds [yaml::parse](src/yaml.rs), the strict YAML reader that the factory runner and the [pull request watcher](../../docs/factory/pr-watch.md) use for workflows and the prompts check uses for the [protocol registry](../protocols.yaml).

From the workspace root, check the [fictional inventory](examples/inventory.json), which cites a [versioned source](examples/widget-contract.md):

```sh
cargo run --quiet --locked -p factory-schemas -- validate < factory/schemas/examples/inventory.json
cargo run --quiet --locked -p factory-schemas -- table < factory/schemas/examples/inventory.json
cargo test --locked -p factory-schemas
```

## Write a scenario

Start with the example. Give each case a unique ID containing only ASCII letters, digits or hyphens. Set `kind` to `positive`, `negative` or `state-transition`. Record the initial state, action, expected result and comparison rules, including how to compare variable fields. Set `api_version` and describe the relevant configuration, dependency versions and operating conditions in `conditions`. Set `client` to the name and version when targeting a released client.

Record a source location and license. Use `version` for a release or commit. For unversioned material, use `retrieved_on` (a calendar date in `YYYY-MM-DD` form) and `content` (the retained relevant text) instead. A local source location is relative to the pack. The checker never follows locations or contacts a service.

If the source does not establish an expected result, replace the expected-result string with `{"status":"undetermined","investigation":"widget-errors"}`. Use the ID of the investigation that will settle the question. When sources disagree, keep the primary source in `case.source` and list the conflicting sources in `expected_result`:

```json
{
  "status": "disputed",
  "investigation": "widget-errors",
  "conflicting_sources": [
    { "location": "contracts/errors.md", "license": "MIT", "version": "2" }
  ]
}
```

The table shows the unresolved status and investigation ID. Neither status allows execution evidence. Replace the question with a sourced expected result before adding results.

## Add evidence

Use the checked records for this scenario, not an author's estimate. The checker derives the highest supported level; `level`, `azure_validated` and `complete` are outputs, not pack fields.

| Highest evidence level | What to supply |
| --- | --- |
| `inventoried` | The sourced case. No local implementation is asserted. |
| `implemented` | Add `implementation`, for example `{"result":"passed","artifact":"runs/local/widget-state-change.json"}`. |
| `reference-compared` | Add `reference` with the Azure run's recorded `case`, `run_id`, `executed_on` date, `result: "passed"` and `artifact` location. Add the passing local `comparison`, for example `{"result":"passed","artifact":"runs/local/widget-comparison.json"}`. |
| `released-client passed` | Also add `released_client`: the client's `name`, `version`, `result: "passed"` and the packaged-product test `artifact` location. The client must match the release in the case. |

Each `artifact` cites a [retained run output](../../docs/factory/README.md#recovery-and-spending) relative to the factory's state directory. Write `runs/<run-id>/<output>`. Separate nested output names with `/`. Each component after `runs/` starts and ends with an ASCII letter or digit and may contain letters, digits, `.`, `_` or `-` between them. The checker rejects URLs, absolute paths, empty components, `.` and `..` components, and locations outside `runs/`. For a reference, the run ID in the path must match `run_id`. For example, `runs/widget-run/reference.json` names an output of `widget-run`. The case's source location cannot double as an artifact.

Use the snapshot from the reference run. A reference qualifies only when its full recorded case equals the proposed case, including the source, versions, conditions and comparison rules. A passing applicable reference sets `azure_validated`. The `reference-compared` level also requires the local comparison. `complete` applies to one cell with all four levels, never to the suite as a whole. Keep failed or inapplicable results in the run record.

The [pack schema](pack.schema.json) and [matrix schema](matrix.schema.json) describe the JSON formats. For offline schema tools, resolve the matrix's relative reference to the adjacent pack schema. Use the checker to enforce unique IDs and compare records across fields. The JSON matrix retains each row's input evidence. The table shows the scenario, evidence level and investigation. The checker does not inspect artifact contents or establish authenticity. The execution that produces the evidence must establish what ran.
