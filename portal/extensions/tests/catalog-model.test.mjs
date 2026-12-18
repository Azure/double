// The catalog's rules, with no browser: which records are accepted, how a version choice selects
// rows, and how coverage counts stay apart from released-client acceptance.
//
//   node --test extensions/tests/catalog-model.test.mjs

import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { CLAIMS, SURFACES, claimOf, countRows, emptyGroupText, skippedSentence, latestOption, selectRows, acceptanceSummary, validateCatalog, versionOptions } from "../catalog/model.js";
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
    assert.deepEqual(options.map((option) => option.key), ["api:2025-06", "api:2024-01", "api:unknown", "sdk:Alpha.Client 4.0.0", "sdk:Alpha.Client 3.1.0"]);
    assert.equal(latestOption(options).key, "api:2025-06");
  });

  test("pre-release API versions never become the default over a stable one", () => {
    const mixed = versionOptions([{ entries: [{ apiVersion: "beta", acceptance: { clients: [] } }, { apiVersion: "v1.0", acceptance: { clients: [] } }] }]);
    assert.equal(latestOption(mixed).key, "api:v1.0");
  });

  test("choosing another API version changes the rows, and a row with no recorded version shows only under the not-recorded choice", () => {
    const ids = (key) => selectRows(catalog, options.find((o) => o.key === key)).map((row) => row.id);
    assert.deepEqual(ids("api:2024-01"), ["create-store", "list-widgets", "create-widget", "widget-mail", "widget-timer"]);
    assert.deepEqual(ids("api:2025-06"), ["widget-v2", "widget-v2-labels"]);
    assert.deepEqual(ids("api:unknown"), ["metrics"]);
  });

  test("choosing an SDK version keeps what that client was accepted on, and the gaps that no client changes", () => {
    const rows = selectRows(catalog, options.find((o) => o.key === "sdk:Alpha.Client 3.1.0"));
    assert.deepEqual(rows.filter((row) => row.state === "emulated").map((row) => row.id), ["list-widgets", "create-widget"]);
    assert.ok(rows.some((row) => row.state === "discovered"));
  });
});

describe("what a row claims", () => {
  const row = (state, result, clients = []) => ({ state, acceptance: { result, clients } });

  test("only a recorded released-client pass is called fully emulated", () => {
    assert.equal(claimOf(row("emulated", "passed", ["Alpha.Client 3.1.0"])), "emulated");
    assert.equal(claimOf(row("emulated", "scenario-only")), "served");
    assert.equal(claimOf(row("emulated", "not-recorded")), "served");
    assert.equal(claimOf(row("emulated", "none")), "served");
    assert.equal(claimOf(row("discovered", "none")), "discovered");
    assert.equal(CLAIMS.served, "Served, no client result recorded");
  });

  test("the counts have one number for each kind, from a row of each", () => {
    const rows = [row("emulated", "passed", ["Alpha.Client 3.1.0"]), row("emulated", "not-recorded"), row("discovered", "none")];
    assert.deepEqual(countRows(rows), { emulated: 1, served: 1, discovered: 1 });
  });
});

describe("counts", () => {
  const { catalog } = validateCatalog(ALPHA);
  const [latest, older] = versionOptions([catalog]);

  test("coverage counts only count states, and acceptance has its own numbers", () => {
    const rows = selectRows(catalog, older);
    assert.deepEqual(countRows(rows), { emulated: 2, served: 1, discovered: 2 });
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

describe("saying why a group is empty", () => {
  const empty = (extra) => emptyGroupText({ note: null, otherVersions: false, classifiedBy: "factory", ...extra });

  test("a group with rows for another version says to choose another version", () => {
    assert.match(empty({ otherVersions: true, note: { state: "not_applicable", reason: "No data plane." } }), /Nothing in this group applies to the selected version\. Choose another version/);
  });

  test("a surface the record calls not applicable says it is not applicable to the service, and why", () => {
    assert.equal(empty({ note: { state: "not_applicable", reason: "It has no data plane." } }), "Not applicable to this service: It has no data plane.");
  });

  test("a surface the record calls discovered and not covered says so, and why", () => {
    assert.equal(empty({ note: { state: "discovered_not_covered", reason: "A timer is not modeled." } }), "Discovered, not yet covered: A timer is not modeled.");
  });

  test("a surface the record calls covered but that lists no rows says that", () => {
    assert.match(empty({ note: { state: "covered", reason: "" } }), /calls this group covered but lists no rows/);
  });

  test("with no note, a hand-classified service says no source tells whether the group applies, and a factory record says it does not say", () => {
    assert.match(empty({ classifiedBy: "hand" }), /no source says whether this group applies/);
    assert.match(empty({}), /The factory record does not say whether this group applies/);
  });
});

describe("saying how many records were skipped", () => {
  test("one is singular, several are plural", () => {
    assert.equal(skippedSentence(1), "1 record was skipped because it could not be read.");
    assert.equal(skippedSentence(3), "3 records were skipped because they could not be read.");
  });
});
