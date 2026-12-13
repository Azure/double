// The version 2 coverage reader: what it accepts, what it refuses, and what it shows for a chosen
// API and SDK. These tests read a hand-written fixture built from the coverage format document's own
// examples; nothing here reads a generated file. The version 1 readers are exercised only to show
// they still answer as before and that a version 2 file never reads as version 1.
//
//   node --test extensions/tests/catalog-coverage-v2.test.mjs

import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { parseCoverage } from "../catalog/generate.mjs";
import { validateCatalog } from "../catalog/model.js";
import { ICONS, LEVELS, apiChoices, defaultApi, readCoverageV2, rowView, sdkChoices, selectRows } from "../catalog/coverage-v2.js";

const load = (name) => JSON.parse(readFileSync(new URL(`./fixtures/${name}`, import.meta.url), "utf8"));
const fixture = () => load("provider-record-v2.json");
const clone = (value) => JSON.parse(JSON.stringify(value));
const read = (mutate) => { const raw = fixture(); mutate?.(raw); return readCoverageV2(raw); };
const names = (rows) => rows.map((row) => row.ref);
const DOTNET = "dotnet|Azure.Security.KeyVault.Secrets|4.12.0";
const PYTHON = "python|azure-keyvault-secrets|4.12.0";

describe("reading a version 2 record", () => {
  test("the fixture reads whole, with the provider, its inventory digest and every row", () => {
    const record = read();
    assert.equal(record.provider, "example-secrets");
    assert.match(record.inventoryDigest, /^sha256:[0-9a-f]{64}$/);
    assert.equal(record.rows.length, 5);
    assert.deepEqual(record.skipped, []);
    assert.deepEqual(record.problems, []);
  });

  test("a version 1 file is refused as not version 2, and its bytes still read as before", () => {
    assert.throws(() => readCoverageV2(load("arm-coverage.json")), /version 1/);
    const digest = createHash("sha256").update(JSON.stringify(parseCoverage(load("arm-coverage.json")))).digest("hex");
    assert.equal(digest, "8703249ac93d0490d66f21e41ed0fd487cc9e8f1429ce3e5cc27b13334196efb");
  });

  test("a version 2 file never reads as version 1", () => {
    assert.throws(() => parseCoverage(fixture()), /version 2/);
    assert.throws(() => validateCatalog(fixture()));
  });

  test("anything else is refused with a sentence that names the problem", () => {
    for (const raw of [null, [], "text", { data_version: 3, provider: "x", rows: [] }, { data_version: 2, rows: [] }, { data_version: 2, provider: "x" }]) {
      assert.throws(() => readCoverageV2(raw), /coverage record/i);
    }
  });
});

describe("row identity", () => {
  test("an operation is keyed by service, plane and the published operation ID", () => {
    const [set] = read().rows;
    assert.equal(set.key, "example-secrets/data/SetSecret");
  });

  test("with no published ID the key is the upper-case method and the template, placeholders numbered by position", () => {
    const record = read((raw) => {
      const row = raw.rows[0];
      delete row.operation_id;
      row.method = "put";
      row.path = "/vaults/{vaultName}/secrets/{secret-name}";
    });
    assert.equal(record.rows[0].key, "example-secrets/data/PUT /vaults/{1}/secrets/{2}");
  });

  test("the display name is never part of the key", () => {
    const a = read();
    const b = read((raw) => { raw.rows[0].name = "A different label"; });
    assert.equal(a.rows[0].key, b.rows[0].key);
  });

  test("a capability is keyed by its namespace and registry key", () => {
    const capability = read().rows.find((row) => row.kind === "capability");
    assert.equal(capability.key, "Microsoft.Example/soft-delete-retention");
  });

  test("a collision keeps the first row, leaves the second out and reports it, with no suffix", () => {
    const record = read((raw) => { raw.rows.push({ ...clone(raw.rows[0]), name: "Same operation again", anchor: "other" }); });
    assert.equal(record.rows.length, 5);
    assert.equal(record.skipped.length, 1);
    assert.match(record.skipped[0].reason, /same operation/i);
    assert.equal(new Set(record.rows.map((row) => row.key)).size, 5);
  });

  test("a row with nothing to key on is left out and reported", () => {
    const record = read((raw) => { delete raw.rows[0].operation_id; delete raw.rows[0].method; delete raw.rows[0].path; });
    assert.equal(record.rows.length, 4);
    assert.match(record.skipped[0].reason, /identif/i);
  });
});

describe("what a record may carry", () => {
  test("the icon and level vocabularies are the format's", () => {
    assert.deepEqual([...ICONS.keys()], ["full", "none", "partial"]);
    assert.deepEqual([...LEVELS.keys()], ["inventoried", "implemented", "reference-compared", "released-client passed", "undetermined", "disputed"]);
  });

  test("an icon the format does not define leaves the row out, since the portal may not guess it", () => {
    const record = read((raw) => { raw.rows[2].cells[0].verified[0].icon = "green"; });
    assert.equal(record.rows.length, 4);
    assert.match(record.skipped[0].reason, /icon/i);
  });

  test("a cell with no icon is not given one", () => {
    const record = read((raw) => { delete raw.rows[2].cells[0].built.icon; });
    assert.equal(record.rows.length, 4);
    assert.match(record.skipped[0].reason, /icon/i);
  });

  test("an evidence level outside the six leaves the row out", () => {
    const record = read((raw) => { raw.rows[0].cells[0].verified[0].level = "verified"; });
    assert.equal(record.skipped.length, 1);
    assert.match(record.skipped[0].reason, /level/i);
  });

  test("an unsafe link is dropped, the row stays, and the page is told", () => {
    const record = read((raw) => { raw.rows[0].target.source = "javascript:alert(1)"; });
    assert.equal(record.rows.length, 5);
    assert.equal(record.rows[0].target.source, null);
    assert.match(record.problems.join(" "), /link/i);
  });

  test("a missing details anchor is reported and the row has none, not an invented one", () => {
    const record = read((raw) => { delete raw.rows[0].anchor; });
    assert.equal(record.rows[0].anchor, null);
    assert.match(record.problems.join(" "), /anchor/i);
  });

  test("a repeated anchor belongs to the first row only", () => {
    const record = read((raw) => { raw.rows[1].anchor = raw.rows[0].anchor; });
    assert.equal(record.rows[0].anchor, "example-secrets-data-setsecret");
    assert.equal(record.rows[1].anchor, null);
    assert.match(record.problems.join(" "), /anchor/i);
  });

  test("a surface the portal does not group by keeps the row, placed apart, and is reported", () => {
    const record = read((raw) => { raw.rows[0].surface = "elsewhere"; });
    assert.equal(record.rows[0].surface, "unplaced");
    assert.match(record.problems.join(" "), /surface/i);
  });
});

describe("API and SDK choices", () => {
  const record = read();

  test("the API choices are the versions the records name, newest first, with a separate choice for unrecorded", () => {
    const choices = apiChoices(record);
    assert.deepEqual(choices.map((choice) => choice.label), ["7.6", "7.5", "2024-11-01", "API version not recorded"]);
    assert.equal(defaultApi(choices).label, "7.6");
  });

  test("the unrecorded choice is absent when every row names its versions or says why it has none", () => {
    const tidy = read((raw) => { raw.rows.pop(); });
    assert.equal(apiChoices(tidy).some((choice) => choice.kind === "api-unknown"), false);
  });

  test("a version-independent row appears under every API version", () => {
    for (const choice of apiChoices(record).filter((item) => item.kind === "api")) {
      assert.ok(names(selectRows(record, { api: choice, sdk: null })).includes("soft-delete-retention"), choice.label);
    }
  });

  test("an empty list of API versions is never a wildcard", () => {
    const api = apiChoices(record).find((choice) => choice.label === "7.6");
    assert.equal(names(selectRows(record, { api, sdk: null })).includes("private-endpoint-resolution"), false);
    const unknown = apiChoices(record).find((choice) => choice.kind === "api-unknown");
    assert.deepEqual(names(selectRows(record, { api: unknown, sdk: null })), ["private-endpoint-resolution"]);
  });

  test("choosing an API version changes the rows", () => {
    const by = (label) => names(selectRows(record, { api: apiChoices(record).find((choice) => choice.label === label), sdk: null }));
    assert.deepEqual(by("7.6"), ["SetSecret", "ExampleGet", "soft-delete-retention"]);
    assert.deepEqual(by("7.5"), ["SetSecret", "soft-delete-retention"]);
    assert.deepEqual(by("2024-11-01"), ["Vaults_CreateOrUpdate", "soft-delete-retention"]);
  });

  test("the SDK choices are the pairs the target names, with 'Any SDK' first", () => {
    const api = apiChoices(record).find((choice) => choice.label === "7.6");
    const choices = sdkChoices(record, api);
    assert.equal(choices[0].key, "any");
    assert.deepEqual(choices.slice(1).map((choice) => choice.key), [DOTNET, PYTHON]);
  });

  test("choosing an SDK keeps only rows that name it, and a row that names no SDK is not a wildcard", () => {
    const api = apiChoices(record).find((choice) => choice.label === "7.6");
    const sdk = (key) => sdkChoices(record, api).find((choice) => choice.key === key);
    assert.deepEqual(names(selectRows(record, { api, sdk: sdk(PYTHON) })), ["SetSecret"]);
    assert.deepEqual(names(selectRows(record, { api, sdk: sdk(DOTNET) })), ["SetSecret", "ExampleGet"]);
  });
});

describe("the three columns for one row", () => {
  const record = read();
  const api = (label) => apiChoices(record).find((choice) => choice.label === label);
  const row = (id) => record.rows.find((item) => item.ref === id);
  const any = { key: "any" };

  test("target, built and verified are three separate answers", () => {
    const view = rowView(row("Vaults_CreateOrUpdate"), { api: api("2024-11-01"), sdk: any });
    assert.equal(view.target.known, true);
    assert.match(view.target.source, /azure-rest-api-specs/);
    assert.equal(view.built.icon, "none");
    assert.equal(view.verified[0].icon, "none");
    assert.match(view.scope.reason, /outside the secrets unit/i);
  });

  test("the SetSecret row is partial where the case disables challenge-resource verification", () => {
    const view = rowView(row("SetSecret"), { api: api("7.6"), sdk: any });
    assert.equal(view.built.icon, "full");
    assert.deepEqual(view.verified.map((line) => line.icon), ["partial", "partial"]);
    assert.match(view.verified[0].exception, /challenge-resource verification/);
    assert.equal(view.verified[0].level, "released-client passed");
    assert.equal(view.verified[1].level, "undetermined");
  });

  test("a full icon comes only from the record", () => {
    const view = rowView(row("ExampleGet"), { api: api("7.6"), sdk: any });
    assert.deepEqual(view.verified.map((line) => line.icon), ["full"]);
  });

  test("an SDK choice shows only that pair's evidence, and its absence is said, not implied", () => {
    const python = sdkChoices(record, api("7.6")).find((choice) => choice.key === PYTHON);
    assert.equal(rowView(row("SetSecret"), { api: api("7.6"), sdk: python }).verified.length, 1);
    const view = rowView(row("SetSecret"), { api: api("7.5"), sdk: python });
    assert.equal(view.verified.length, 1);
    assert.equal(view.verified[0].missing, true);
    assert.equal(view.verified[0].icon, "partial");
    assert.match(view.verified[0].reason, /no evidence is recorded/i);
  });

  test("an API version with no cell says nothing is recorded for it, as a missing-evidence icon", () => {
    const view = rowView(row("SetSecret"), { api: api("7.5"), sdk: any });
    assert.equal(view.built.missing, true);
    assert.equal(view.built.icon, "partial");
    assert.match(view.built.reason, /nothing is recorded/i);
    assert.equal(view.verified[0].missing, true);
  });

  test("a disputed result keeps its level and is partial, never absent", () => {
    const view = rowView(row("soft-delete-retention"), { api: api("7.6"), sdk: any });
    assert.equal(view.target.independent, "The retention window does not depend on the API version.");
    assert.equal(view.verified[0].level, "disputed");
    assert.equal(view.verified[0].icon, "partial");
  });

  test("a row with no cell at all still shows its target and why nothing is built", () => {
    const view = rowView(row("private-endpoint-resolution"), { api: apiChoices(record).find((choice) => choice.kind === "api-unknown"), sdk: any });
    assert.equal(view.target.known, true);
    assert.equal(view.scope.disposition, "not-emulated");
    assert.equal(view.built.missing, true);
  });
});
