// What the catalog may claim from a record, and how a row is identified.
//
// A row is verified only for the exact API version and client whose named result passed. An entry
// with no API version is unknown, not a wildcard. A row is identified by the record (a published
// operation ID, else the upper-case method and path template with placeholders numbered by
// position), never by its display name. Target, built and verified stay three separate things.
// A provider page in the operations-matrix layout is read too, so its operations are not lost.
//
// The page excerpt is a copy of a real generated file:
//   fixtures/key-vault-page.md  lines 13-37 and 105-109 and 153 of docs/providers/key-vault/README.md
//                               at commit 6076c3c8f251737f10a00890910cd1ac4b9c1c6c
//                               (sha256 F5695224...96327)
//
//   node --test extensions/tests/catalog-evidence.test.mjs

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseCoverage, parseDocument } from "../catalog/generate.mjs";
import { acceptanceSummary, countRows, selectRows, validateCatalog, versionOptions } from "../catalog/model.js";

const page = await readFile(fileURLToPath(new URL("./fixtures/key-vault-page.md", import.meta.url)), "utf8");

const item = (extra = {}) => ({
  kind: "operation", name: "Things_Put", method: "put", path: "/things/{thingId}", plane: "data", surface: "data-plane",
  state: "emulated", reason: "", source: "https://example.test/spec", api_versions: ["2"], sdks: [{ name: "py", version: "1" }, { name: "net", version: "3" }],
  evidence: { scenarios: ["s1"], tests: [], acceptance: [{ id: "s1", outcome: "passed" }] },
  ...extra,
});
const record = (...entries) => ({ data_version: 1, surfaces: [], versions: { sdk: [] }, entries });
const tuple = (apiVersion, name, version, outcome = "passed") => ({ id: "s1", outcome, api_version: apiVersion, sdk: { name, version } });

describe("a provider page in the operations-matrix layout", () => {
  const read = parseDocument(page, {});
  const row = (id) => read.entries.find((entry) => entry.id === id);

  test("its operations are read, not only its scenario rows", () => {
    assert.equal(read.entries.filter((entry) => entry.request).length, 21);
    assert.ok(read.entries.some((entry) => entry.name === "secret-version-lifecycle" || entry.name === "Secret version lifecycle"), "the scenario rows are still read");
  });

  test("a served operation is built, in the plane the page names, and identified by its published operation ID", () => {
    assert.deepEqual([row("SetSecret").state, row("SetSecret").surface, row("SetSecret").request], ["emulated", "data-plane", "PUT /secrets/{secret-name}"]);
    assert.equal(row("Vaults_Get").surface, "control-plane");
  });

  test("an operation the page says is not implemented stays visible as discovered, with the page's reason", () => {
    assert.equal(row("Vaults_Get").state, "discovered");
    assert.match(row("Vaults_Get").reason, /answers 501/);
  });

  test("an operation with no published ID is identified by its upper-case method and template, placeholders numbered by position", () => {
    assert.ok(row("POST {0}"), "the discovered token endpoint row");
    assert.equal(row("POST {0}").request, "POST {discovered-token-endpoint}");
  });

  test("the page names no API version, so no operation row claims one", () => {
    assert.ok(read.entries.filter((entry) => entry.request).every((entry) => entry.apiVersion === null));
  });
});

describe("an entry is passed only for the tuple whose result passed", () => {
  test("a pass for one client at one API version credits that client at that version and no other", () => {
    const entry = item({ api_versions: ["1", "2"], evidence: { scenarios: ["s1"], tests: [], acceptance: [tuple("2", "py", "1")] } });
    const rows = parseCoverage(record(entry)).entries;
    const at = (version) => rows.find((row) => row.apiVersion === version);
    assert.deepEqual(at("2").acceptance, { result: "passed", clients: ["py 1"] });
    assert.notEqual(at("1").acceptance.result, "passed");
    assert.deepEqual(at("1").acceptance.clients, []);
  });

  test("a client that failed is not credited, though the entry lists it", () => {
    const entry = item({ evidence: { scenarios: ["s1"], tests: [], acceptance: [tuple("2", "py", "1"), tuple("2", "net", "3", "failed")] } });
    assert.deepEqual(parseCoverage(record(entry)).entries[0].acceptance.clients, ["py 1"]);
  });

  test("a passing scenario with no recorded API version and client is a scenario-only result, not a pass, and names no client", () => {
    const rows = parseCoverage(record(item())).entries;
    assert.deepEqual(rows[0].acceptance, { result: "scenario-only", clients: [] });
  });

  test("the passed count counts only exact-tuple passes", () => {
    const entries = [item({ name: "A", path: "/a" }), item({ name: "B", path: "/b", evidence: { scenarios: ["s1"], tests: [], acceptance: [tuple("2", "py", "1")] } })];
    const parsed = parseCoverage(record(...entries));
    assert.deepEqual(parsed.entries.map((row) => row.acceptance.result), ["scenario-only", "passed"]);
  });
});

describe("an entry with no API version is unknown, not every version", () => {
  const unknown = item({ name: "U", path: "/u", api_versions: [] });
  const known = item({ name: "K", path: "/k" });
  const catalog = validateCatalog({ schema: 1, service: "s", title: "S", entries: parseCoverage(record(unknown, known)).entries.map((row) => ({ service: "s", ...row })) }).catalog;

  test("choosing an API version does not show it", () => {
    const option = versionOptions([catalog]).find((candidate) => candidate.key === "api:2");
    assert.deepEqual(selectRows(catalog, option).map((row) => row.name), ["K"]);
  });

  test("it is listed under its own 'not recorded' choice, never the default", () => {
    const options = versionOptions([catalog]);
    const unknownOption = options.find((candidate) => candidate.label === "API version not recorded");
    assert.ok(unknownOption);
    assert.deepEqual(selectRows(catalog, unknownOption).map((row) => row.name), ["U"]);
    assert.equal(options[0].key, "api:2");
  });
});

describe("a row is identified by the record, not by its name", () => {
  const ids = (...entries) => parseCoverage(record(...entries)).entries.map((row) => row.id);

  test("the method is upper-cased and placeholders are numbered by position, with the API version", () => {
    assert.deepEqual(ids(item({ path: "/a/{x}/b/{y}" })), ["PUT /a/{0}/b/{1}@2"]);
  });

  test("a published operation ID wins over the method and path", () => {
    assert.deepEqual(ids(item({ operation_id: "Things_CreateOrUpdate" })), ["Things_CreateOrUpdate@2"]);
  });

  test("renaming the display name does not change the identity", () => {
    assert.deepEqual(ids(item({ name: "Renamed" })), ids(item({ name: "Things_Put" })));
  });

  test("an unknown API version is part of the identity as 'unknown'", () => {
    assert.deepEqual(ids(item({ api_versions: [] })), ["PUT /things/{0}@unknown"]);
  });

  test("two entries with one identity are not suffixed: the second is left out and reported", () => {
    const parsed = parseCoverage(record(item({ name: "First" }), item({ name: "Second" })));
    assert.deepEqual(parsed.entries.map((row) => row.name), ["First"]);
    assert.equal(parsed.problems.length, 1);
    assert.match(parsed.problems[0], /PUT \/things\/\{0\}.*more than one/);
  });

  test("an entry with nothing to key on stays visible, marked unkeyed, and is reported", () => {
    const parsed = parseCoverage(record(item({ kind: "experience", name: "Sign in with the CLI", method: undefined, path: undefined, api_versions: [] })));
    assert.equal(parsed.entries.length, 1);
    assert.match(parsed.entries[0].id, /^unkeyed:/);
    assert.match(parsed.problems[0], /no stable identity/);
  });
});

describe("target, built and verified stay three separate things", () => {
  const entries = parseCoverage(record(
    item({ name: "A", path: "/a", evidence: { scenarios: ["s1"], tests: [], acceptance: [tuple("2", "py", "1")] } }),
    item({ name: "B", path: "/b" }),
    item({ name: "C", path: "/c", state: "discovered-not-covered", reason: "Not modeled.", evidence: { scenarios: [], tests: [], acceptance: [] } }),
  )).entries.map((row) => ({ service: "s", ...row }));
  const catalog = validateCatalog({ schema: 1, service: "s", title: "S", acceptance: { requiredScenarios: 3, passedRecorded: 1, clients: [] }, entries }).catalog;
  const option = versionOptions([catalog])[0];

  test("the target keeps the gap row; the counts name a row served when no client pass is recorded for it", () => {
    const rows = selectRows(catalog, option);
    assert.equal(rows.length, 3);
    assert.deepEqual(countRows(rows), { emulated: 1, served: 1, discovered: 1 });
  });

  test("verified counts only exact passes, and scenario-only results are reported on their own", () => {
    assert.deepEqual(acceptanceSummary(catalog, option), { required: 3, passed: 1, unattributed: 1, clients: ["py 1"] });
  });
});
