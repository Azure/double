// The catalog's rules, with no browser: which records are accepted, how a version choice selects
// rows, and how coverage counts stay apart from released-client acceptance.
//
//   node --test extensions/tests/catalog-model.test.mjs

import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { SURFACES, countRows, latestOption, selectRows, acceptanceSummary, validateCatalog, versionOptions } from "../catalog/model.js";
import { ALPHA, GAMMA } from "./catalog-samples.mjs";

describe("reading a catalog", () => {
  test("a malformed record is skipped and reported with the reason, and the rest are kept", () => {
    const { catalog, skipped } = validateCatalog(GAMMA);
    assert.deepEqual(catalog.entries.map((entry) => entry.id), ["send"]);
    assert.equal(skipped.length, 5);
    assert.match(skipped.find((item) => item.label === "broken-state").reason, /state/i);
    assert.match(skipped.find((item) => item.label === "broken-surface").reason, /surface/i);
    assert.match(skipped.find((item) => item.label === "broken-source").reason, /source/i);
    assert.match(skipped.find((item) => item.label === "no-name").reason, /name/i);
    assert.match(skipped.find((item) => item.label === "record 6").reason, /object/i);
  });

  test("a catalog that is not a catalog is refused as a whole", () => {
    assert.throws(() => validateCatalog(null), /catalog/i);
    assert.throws(() => validateCatalog({ schema: 2, entries: [] }), /schema/i);
    assert.throws(() => validateCatalog({ schema: 1, entries: "x" }), /entries/i);
  });

  test("the five surfaces have the headings the request names", () => {
    assert.deepEqual(SURFACES.map((surface) => surface.title), [
      "Control plane", "Data plane operations and behavior", "Observable side effects",
      "Simulated external triggers", "Cross-cutting interactions",
    ]);
  });
});

describe("choosing a version", () => {
  const { catalog } = validateCatalog(ALPHA);
  const options = versionOptions([catalog]);

  test("the options list API versions and SDK versions, and the default is the latest API version", () => {
    assert.deepEqual(options.map((option) => option.key), ["api:2025-06", "api:2024-01", "sdk:Alpha.Client 4.0.0", "sdk:Alpha.Client 3.1.0"]);
    assert.equal(latestOption(options).key, "api:2025-06");
  });

  test("pre-release API versions never become the default over a stable one", () => {
    const mixed = versionOptions([{ entries: [{ apiVersion: "beta", acceptance: { clients: [] } }, { apiVersion: "v1.0", acceptance: { clients: [] } }] }]);
    assert.equal(latestOption(mixed).key, "api:v1.0");
  });

  test("choosing another API version changes the rows, and a row for every version stays", () => {
    const ids = (key) => selectRows(catalog, options.find((o) => o.key === key)).map((row) => row.id);
    assert.deepEqual(ids("api:2024-01"), ["create-store", "list-widgets", "create-widget", "widget-mail", "widget-timer", "metrics"]);
    assert.deepEqual(ids("api:2025-06"), ["widget-v2", "widget-v2-labels", "metrics"]);
  });

  test("choosing an SDK version keeps what that client was accepted on, and the gaps that no client changes", () => {
    const rows = selectRows(catalog, options.find((o) => o.key === "sdk:Alpha.Client 3.1.0"));
    assert.deepEqual(rows.filter((row) => row.state === "emulated").map((row) => row.id), ["list-widgets", "create-widget"]);
    assert.ok(rows.some((row) => row.state === "discovered"));
  });
});

describe("counts", () => {
  const { catalog } = validateCatalog(ALPHA);
  const [latest, older] = versionOptions([catalog]);

  test("coverage counts only count states, and acceptance has its own numbers", () => {
    const rows = selectRows(catalog, older);
    assert.deepEqual(countRows(rows), { emulated: 3, discovered: 3 });
    const acceptance = acceptanceSummary(catalog, older);
    assert.deepEqual({ required: acceptance.required, passed: acceptance.passed }, { required: 5, passed: 2 });
    assert.deepEqual(acceptance.clients, ["Alpha.Client 3.1.0"]);
  });

  test("the required total belongs to the service, and passes are those recorded for the chosen version", () => {
    const acceptance = acceptanceSummary(catalog, latest);
    assert.deepEqual({ required: acceptance.required, passed: acceptance.passed }, { required: 5, passed: 1 });
    assert.deepEqual(acceptance.clients, ["Alpha.Client 4.0.0"]);
  });
});
