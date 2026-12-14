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
import { CONCERN_KEYS, RETIRED_KEYS } from "../catalog/concern-keys.js";
import { CONCEPTS, ICONS, LEVELS, domainsOf, readCoverageV2, roleDefinitions, rowView, sdkChoices, selectRows } from "../catalog/coverage-v2.js";

const load = (name) => JSON.parse(readFileSync(new URL(`./fixtures/${name}`, import.meta.url), "utf8"));
const fixture = () => load("provider-record-v2.json");
const clone = (value) => JSON.parse(JSON.stringify(value));
const read = (mutate) => { const raw = fixture(); mutate?.(raw); return readCoverageV2(raw); };
const names = (rows) => rows.map((row) => row.ref);
const DOTNET = "dotnet|Azure.Security.KeyVault.Secrets|4.12.0";
const PYTHON = "python|azure-keyvault-secrets|4.12.0";
const ROW_COUNT = 6;
const domain = (record, key) => domainsOf(record).find((item) => item.key === key);
const apiOf = (dom, label) => dom.apis.find((choice) => choice.label === label);

describe("reading a version 2 record", () => {
  test("the fixture reads whole and valid, with the provider, its inventory digest and every row", () => {
    const record = read();
    assert.equal(record.provider, "example-secrets");
    assert.match(record.inventoryDigest, /^sha256:[0-9a-f]{64}$/);
    assert.equal(record.rows.length, ROW_COUNT);
    assert.deepEqual(record.skipped, []);
    assert.deepEqual(record.problems, []);
    assert.equal(record.status, "valid");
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

describe("a record with any diagnosis is rejected, and its valid rows stay visible", () => {
  test("a malformed row makes the record rejected, never promoted, while the other rows still read", () => {
    const record = read((raw) => { raw.rows[0].cells[0].verified[0].level = "verified"; });
    assert.equal(record.status, "rejected");
    assert.equal(record.rows.length, ROW_COUNT - 1);
  });

  test("an unsafe link makes the record rejected, with the row kept", () => {
    const record = read((raw) => { raw.rows[0].target.source = "javascript:alert(1)"; });
    assert.equal(record.status, "rejected");
    assert.equal(record.rows.length, ROW_COUNT);
    assert.equal(record.rows[0].target.source, null);
    assert.match(record.problems.join(" "), /link/i);
  });

  test("a broken anchor is diagnosed and rejects the record rather than being accepted", () => {
    const record = read((raw) => { delete raw.rows[0].anchor; });
    assert.equal(record.status, "rejected");
    assert.equal(record.rows[0].anchor, null);
    assert.match(record.problems.join(" "), /anchor/i);
  });

  test("a repeated anchor belongs to the first row only", () => {
    const record = read((raw) => { raw.rows[1].anchor = raw.rows[0].anchor; });
    assert.equal(record.rows[0].anchor, "example-secrets-data-setsecret");
    assert.equal(record.rows[1].anchor, null);
    assert.equal(record.status, "rejected");
  });
});

describe("row identity", () => {
  test("an operation is keyed by service, plane and the published operation ID", () => {
    assert.equal(read().rows[0].key, "example-secrets/data/SetSecret");
  });

  test("with no published ID the key is the upper-case method and the template, placeholders numbered by position", () => {
    const record = read((raw) => {
      const row = raw.rows[0];
      delete row.operation_id;
      row.method = "put";
      row.path = "/vaults/{vaultName}/secrets/{secret-name}";
      row.id = "example-secrets/data/PUT /vaults/{1}/secrets/{2}";
    });
    assert.equal(record.rows[0].key, "example-secrets/data/PUT /vaults/{1}/secrets/{2}");
  });

  test("the display name is never part of the key", () => {
    assert.equal(read().rows[0].key, read((raw) => { raw.rows[0].name = "A different label"; }).rows[0].key);
  });

  test("a capability is keyed by its namespace and registry key, and a role by its namespace and definition ID", () => {
    const record = read();
    assert.equal(record.rows.find((row) => row.kind === "capability").key, "Microsoft.Example/soft-delete-retention");
    assert.equal(record.rows.find((row) => row.kind === "role").key, "Microsoft.Example/00000000-0000-0000-0000-00000000a001");
  });

  test("a collision shows neither row, since only a source-backed resolution may choose one", () => {
    const record = read((raw) => { raw.rows.push({ ...clone(raw.rows[0]), name: "Same operation again", anchor: "other" }); });
    assert.equal(record.rows.length, ROW_COUNT - 1);
    assert.equal(record.skipped.length, 2);
    assert.match(record.skipped[0].reason, /no source-backed resolution/i);
    assert.equal(record.status, "rejected");
  });

  test("a row with nothing to key on is left out and reported", () => {
    const record = read((raw) => { delete raw.rows[0].operation_id; delete raw.rows[0].method; delete raw.rows[0].path; });
    assert.equal(record.rows.length, ROW_COUNT - 1);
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
    assert.equal(record.rows.length, ROW_COUNT - 1);
    assert.match(record.skipped[0].reason, /icon/i);
  });

  test("a cell with no icon is not given one", () => {
    const record = read((raw) => { delete raw.rows[2].cells[0].built.icon; });
    assert.match(record.skipped[0].reason, /icon/i);
  });

  test("a row names one of the six concepts, and anything else is shown apart and reported", () => {
    assert.deepEqual(CONCEPTS, ["Service surfaces", "Shared platform", "Geography and resilience", "Ambient conditions", "World outside Azure", "Harness"]);
    const record = read((raw) => { raw.rows[0].concept = "Elsewhere"; });
    assert.equal(record.rows[0].concept, "unplaced");
    assert.match(record.problems.join(" "), /concept/i);
  });

  test("the five surfaces are kept as metadata on the row and never decide its group", () => {
    const record = read();
    assert.equal(record.rows[0].surface, "Data plane");
    assert.equal(record.rows[0].concept, "Service surfaces");
    const odd = read((raw) => { raw.rows[0].surface = "elsewhere"; });
    assert.equal(odd.rows[0].surface, null);
    assert.equal(odd.rows[0].concept, "Service surfaces");
  });
});

describe("explicit tuples, never a Cartesian product", () => {
  test("a pair the target does not list is not offered, even when its API and its SDK each appear elsewhere in the row", () => {
    const record = read();
    const data = domain(record, "example-secrets/data");
    const choices = (label) => sdkChoices(data, apiOf(data, label)).slice(1).map((choice) => choice.key);
    assert.deepEqual(choices("7.6"), [DOTNET, PYTHON]);
    assert.deepEqual(choices("7.5"), [DOTNET]);
  });

  test("a row stays in view for an SDK only on the API versions where that exact pair is listed", () => {
    const data = domain(read(), "example-secrets/data");
    const python = sdkChoices(data, apiOf(data, "7.6")).find((choice) => choice.key === PYTHON);
    assert.deepEqual(names(selectRows(data, { api: apiOf(data, "7.6"), sdk: python })), ["SetSecret"]);
    assert.deepEqual(names(selectRows(data, { api: apiOf(data, "7.5"), sdk: { key: PYTHON } })), []);
  });

  test("a tuple naming an API version the row does not list is left out and reported", () => {
    const record = read((raw) => { raw.rows[0].target.tuples.push({ api_version: "9.9", sdk: { ecosystem: "go", package: "azsecrets", release: "1.0.0" } }); });
    assert.match(record.problems.join(" "), /not an applicable release/i);
    assert.equal(record.status, "rejected");
    assert.equal(sdkChoices(domain(record, "example-secrets/data"), apiOf(domain(record, "example-secrets/data"), "7.6")).length, 3);
  });

  test("evidence for a pair the target does not list is left out and reported, never shown", () => {
    const record = read((raw) => { raw.rows[0].cells[0].verified[1].sdk.release = "9.9.9"; });
    assert.match(record.problems.join(" "), /pair the target does not list/i);
  });
});

describe("version domains stay separate by plane", () => {
  test("each service and plane is its own domain, with capabilities and roles apart", () => {
    assert.deepEqual(domainsOf(read()).map((item) => item.key),
      ["example-secrets/data", "example-secrets/control", "example-secrets/capability", "example-secrets/roles"]);
  });

  test("a domain lists only its own versions, newest first, and defaults to the newest of them", () => {
    const record = read();
    const data = domain(record, "example-secrets/data");
    assert.deepEqual(data.apis.map((choice) => choice.label), ["7.6", "7.5"]);
    assert.equal(data.defaultApi.label, "7.6");
    assert.deepEqual(domain(record, "example-secrets/control").apis.map((choice) => choice.label), ["2024-11-01"]);
  });

  test("a domain that mixes version schemes has no default, and nothing is compared across schemes", () => {
    const record = read((raw) => { raw.rows[2].target.api_versions = ["2024-11-01"]; raw.rows[2].target.tuples = []; raw.rows[2].cells = []; });
    const data = domain(record, "example-secrets/data");
    assert.equal(data.mixedSchemes, true);
    assert.equal(data.defaultApi, null);
  });

  test("a domain whose rows are all unrecorded offers only the not-recorded choice, which still lists version-independent rows", () => {
    const capability = domain(read(), "example-secrets/capability");
    assert.deepEqual(capability.apis.map((choice) => choice.label), ["API version not recorded"]);
    assert.deepEqual(names(selectRows(capability, { api: capability.defaultApi, sdk: null })), ["soft-delete-retention", "private-endpoint-resolution"]);
  });

  test("an empty list of API versions is never a wildcard", () => {
    const data = domain(read((raw) => { raw.rows[0].target.api_versions = []; raw.rows[0].target.tuples = []; }), "example-secrets/data");
    assert.equal(names(selectRows(data, { api: apiOf(data, "7.6"), sdk: null })).includes("SetSecret"), false);
    assert.deepEqual(names(selectRows(data, { api: apiOf(data, "API version not recorded"), sdk: null })), ["SetSecret"]);
  });

  test("choosing an API version changes the rows", () => {
    const data = domain(read(), "example-secrets/data");
    assert.deepEqual(names(selectRows(data, { api: apiOf(data, "7.6"), sdk: null })), ["SetSecret", "ExampleGet"]);
    assert.deepEqual(names(selectRows(data, { api: apiOf(data, "7.5"), sdk: null })), ["SetSecret"]);
  });
});

describe("the three columns for one row", () => {
  const record = read();
  const data = domain(record, "example-secrets/data");
  const control = domain(record, "example-secrets/control");
  const row = (id) => record.rows.find((item) => item.ref === id);
  const any = { key: "any" };
  const at = (dom, label) => ({ api: apiOf(dom, label), sdk: any });

  test("target, built and verified are three separate answers", () => {
    const view = rowView(row("Vaults_CreateOrUpdate"), at(control, "2024-11-01"));
    assert.equal(view.target.known, true);
    assert.match(view.target.source, /azure-rest-api-specs/);
    assert.equal(view.built.icon, "none");
    assert.equal(view.verified[0].icon, "none");
    assert.match(view.scope.reason, /outside the secrets unit/i);
  });

  test("the SetSecret row is partial where the case disables challenge-resource verification", () => {
    const view = rowView(row("SetSecret"), at(data, "7.6"));
    assert.equal(view.built.icon, "full");
    assert.deepEqual(view.verified.map((line) => line.icon), ["partial", "partial"]);
    assert.match(view.verified[0].exception, /challenge-resource verification/);
    assert.equal(view.verified[1].level, "undetermined");
  });

  test("a full icon comes only from the record, and it carries two proofs", () => {
    const view = rowView(row("ExampleGet"), at(data, "7.6"));
    assert.deepEqual(view.verified.map((line) => line.icon), ["full"]);
    assert.equal(view.verified[0].assertion, "get-example-returns-body");
    assert.match(view.verified[0].negativeControl.reference, /accepts_and_closes/);
  });

  test("a listed pair with no recorded evidence is shown partial with its reason, and its absence is said", () => {
    const view = rowView(row("SetSecret"), at(data, "7.5"));
    assert.deepEqual(view.verified.map((line) => [line.sdk.key, line.missing, line.icon]), [[DOTNET, true, "partial"]]);
    assert.match(view.verified[0].reason, /no evidence is recorded/i);
    assert.equal(view.applicability, "applicable-no-evidence");
  });

  test("an SDK choice shows only that pair's evidence", () => {
    const python = sdkChoices(data, apiOf(data, "7.6")).find((choice) => choice.key === PYTHON);
    assert.equal(rowView(row("SetSecret"), { api: apiOf(data, "7.6"), sdk: python }).verified.length, 1);
  });

  test("an API version with no cell says nothing is recorded for it, as a missing-evidence icon", () => {
    const view = rowView(row("SetSecret"), at(data, "7.5"));
    assert.equal(view.built.missing, true);
    assert.equal(view.built.icon, "partial");
    assert.match(view.built.reason, /nothing is recorded/i);
  });

  test("a disputed result keeps its level and is partial, never absent", () => {
    const capability = domain(record, "example-secrets/capability");
    const view = rowView(row("soft-delete-retention"), { api: capability.defaultApi, sdk: any });
    assert.equal(view.target.independent, "The retention window does not depend on the API version.");
    assert.equal(view.verified[0].level, "disputed");
    assert.equal(view.verified[0].icon, "partial");
  });

  test("unknown applicability is its own state, not no-evidence", () => {
    const capability = domain(record, "example-secrets/capability");
    const view = rowView(row("private-endpoint-resolution"), { api: capability.defaultApi, sdk: any });
    assert.equal(view.applicability, "unknown");
    assert.equal(view.built.missing, true);
    assert.equal(view.scope.disposition, "not-emulated");
  });

  test("a row with evidence is applicable with evidence", () => {
    assert.equal(rowView(row("ExampleGet"), at(data, "7.6")).applicability, "applicable-evidence");
  });
});

describe("a full icon needs two proofs, and a join never earns one", () => {
  test("a full verified icon without the independent negative control is diagnosed", () => {
    const record = read((raw) => { delete raw.rows[2].cells[0].verified[0].negative_control; });
    assert.match(record.problems.join(" "), /negative control/i);
    assert.equal(record.status, "rejected");
  });

  test("a full verified icon without the named assertion is diagnosed", () => {
    const record = read((raw) => { delete raw.rows[2].cells[0].verified[0].assertion; });
    assert.match(record.problems.join(" "), /negative control/i);
  });

  test("a shared-service row names the owner's exact row, version and concern", () => {
    const record = read((raw) => { raw.rows[0].scope = { disposition: "provided-by-shared-service", reason: "The shared identity service supplies this." }; });
    assert.match(record.problems.join(" "), /owner row/i);
  });

  test("a shared-service row is clean when its owner row resolves in a shipped record and claims nothing the owner has not shown", () => {
    const record = readCoverageV2(shared(), { shipped: [owner()] });
    assert.deepEqual(record.problems, []);
  });
});

const OWNER = { provider: "shared-network", row: "shared-network/data/ExampleGet", concern: "shared-platform.network-access", api_version: "7.6", anchor: "docs/providers/shared-network/README.md#shared-network-data-exampleget" };
function shared(mutate) {
  const raw = fixture();
  raw.rows[4].scope = { disposition: "provided-by-shared-service", reason: "The shared network service supplies this.", owner: { ...OWNER } };
  raw.rows[4].concerns = ["shared-platform.network-access"];
  delete raw.rows[4].gap;
  mutate?.(raw);
  return raw;
}
function owner(mutate) {
  const raw = fixture();
  raw.provider = "shared-network";
  raw.rows = [raw.rows[2]];
  raw.rows[0].service = "shared-network";
  raw.rows[0].id = "shared-network/data/ExampleGet";
  raw.rows[0].concerns = ["shared-platform.network-access"];
  raw.rows[0].concept = "Shared platform";
  raw.rows[0].surface = "data-plane";
  mutate?.(raw);
  return raw;
}

describe("the final format: concern keys, dispositions, surfaces and owners", () => {
  test("the adopted table has 49 keys across the six concepts, and the retired keys map to current ones", () => {
    assert.equal(CONCERN_KEYS.size, 49);
    assert.deepEqual([...new Set([...CONCERN_KEYS.values()].map((key) => key.concept))], ["Service surfaces", "Shared platform", "Geography and resilience", "Ambient conditions", "World outside Azure", "Harness"]);
    assert.equal(RETIRED_KEYS.size, 6);
    assert.ok(RETIRED_KEYS.get("shared-platform.identity-access").includes("shared-platform.rbac-assignments"));
  });

  test("a row names at least one concern key, and one that is missing, unknown or retired is diagnosed", () => {
    assert.match(read((raw) => { delete raw.rows[0].concerns; }).problems.join(" "), /concern key/i);
    assert.match(read((raw) => { raw.rows[0].concerns = ["service-surfaces.nothing"]; }).problems.join(" "), /not in the adopted list/i);
    const retired = read((raw) => { raw.rows[0].concerns = ["shared-platform.identity-access"]; }).problems.join(" ");
    assert.match(retired, /retired/i);
    assert.match(retired, /shared-platform\.authentication/);
  });

  test("the concept comes from the key, and a row under another concept is diagnosed", () => {
    assert.match(read((raw) => { raw.rows[0].concept = "Harness"; }).problems.join(" "), /concept/i);
  });

  test("a disposition the key does not allow is diagnosed", () => {
    const offered = read((raw) => { raw.rows[0].scope = { disposition: "provided-by-shared-service", reason: "x", owner: OWNER }; }).problems.join(" ");
    assert.match(offered, /does not allow/i);
    const catalog = read((raw) => { raw.rows[0].concerns = ["harness.catalog"]; raw.rows[0].concept = "Harness"; raw.rows[0].surface = "cross-cutting"; raw.rows[0].scope = { disposition: "not-emulated", reason: "x" }; }).problems.join(" ");
    assert.match(catalog, /does not allow/i);
  });

  test("the old name for the shared disposition is refused", () => {
    assert.match(read((raw) => { raw.rows[0].scope = { disposition: "shared", reason: "x" }; }).skipped.map((item) => item.reason).join(" "), /disposition/i);
  });

  test("the surface uses the format's names, and one the key does not list is diagnosed", () => {
    const ok = readCoverageV2(shared((raw) => { raw.rows[4].surface = "side-effects"; }), { shipped: [owner()] });
    assert.equal(ok.rows[4].surface, "Observable side effect");
    assert.match(read((raw) => { raw.rows[0].surface = "external-triggers"; }).problems.join(" "), /surface/i);
  });

  test("an owner that does not resolve in the same build fails, and the row is not accepted", () => {
    const none = readCoverageV2(shared());
    assert.match(none.problems.join(" "), /owner row/i);
    assert.equal(none.status, "rejected");
    assert.match(readCoverageV2(shared(), { shipped: [owner((raw) => { raw.rows[0].concerns = ["shared-platform.locks"]; })] }).problems.join(" "), /owner row/i);
  });

  test("a consumer cannot be full while the owner's row is not full at the named version", () => {
    const weak = owner((raw) => { raw.rows[0].cells[0].verified[0].icon = "partial"; });
    const record = readCoverageV2(shared((raw) => { raw.rows[4].cells = [{ api_version: null, built: { icon: "full", level: "implemented" }, verified: [] }]; }), { shipped: [weak] });
    assert.match(record.problems.join(" "), /join alone/i);
  });

  test("a negative control that did not reject the product case makes the assertion inert, and the icon cannot be full", () => {
    for (const result of ["accepted-unexpectedly", "not-run"]) {
      const record = read((raw) => { raw.rows[2].cells[0].verified[0].negative_control.result = result; });
      assert.match(record.problems.join(" "), /cannot cite its product case/i, result);
    }
  });
});

describe("the field shapes the format owner named", () => {
  const SDK = { ecosystem: "dotnet", package: "Azure.Security.KeyVault.Secrets", release: "4.12.0" };
  const lineOf = (record) => rowView(record.rows.find((item) => item.ref === "ExampleGet"), { api: { kind: "api", value: "7.6" }, sdk: { key: DOTNET } }).verified[0];

  test("a control result outside the three values is refused, and passed is one of them", () => {
    for (const result of ["passed", "ok", "", null]) {
      const record = read((raw) => { raw.rows[2].cells[0].verified[0].negative_control.result = result; });
      assert.match(record.problems.join(" "), /negative control result/i, String(result));
      assert.equal(record.status, "rejected");
    }
    assert.deepEqual(read().problems, []);
  });

  test("pins are objects with a name and a version sorted by name, conditions are text, and both reach the evidence", () => {
    const pins = [{ name: "azure-core", version: "1.30.0" }, { name: "azure-identity", version: "1.16.0" }];
    const record = read((raw) => { Object.assign(raw.rows[2].target.tuples[0], { pins, conditions: ["windows 11", "image sha256:abc"] }); });
    assert.deepEqual(record.problems, []);
    assert.deepEqual(lineOf(record).pins, pins);
    assert.deepEqual(lineOf(record).conditions, ["windows 11", "image sha256:abc"]);
    assert.match(read((raw) => { raw.rows[2].target.tuples[0].pins = [...pins].reverse(); }).problems.join(" "), /pins/i);
    assert.match(read((raw) => { raw.rows[2].target.tuples[0].pins = ["azure-core 1.30.0"]; }).problems.join(" "), /pins/i);
    assert.match(read((raw) => { raw.rows[2].target.tuples[0].conditions = [3]; }).problems.join(" "), /conditions/i);
  });

  test("a line's kind is released-client or product-interface, and product-interface never carries the released-client level", () => {
    assert.equal(lineOf(read()).kind, "released-client");
    assert.match(read((raw) => { delete raw.rows[2].cells[0].verified[0].kind; }).problems.join(" "), /kind/i);
    assert.match(read((raw) => { raw.rows[2].cells[0].verified[0].kind = "client"; }).problems.join(" "), /kind/i);
    const product = read((raw) => { raw.rows[2].cells[0].verified[0].kind = "product-interface"; });
    assert.equal(lineOf(product).kind, "product-interface");
    assert.match(product.problems.join(" "), /product-interface.*released-client passed/i);
  });

  test("a row's id is its identity: a wrong or missing id is refused, and a role is identified by namespace and ID", () => {
    assert.ok(read().skipped.length === 0);
    assert.match(read((raw) => { raw.rows[0].id = "example-secrets/data/set-a-secret"; }).skipped.map((item) => item.reason).join(" "), /row id/i);
    assert.match(read((raw) => { delete raw.rows[0].id; }).skipped.map((item) => item.reason).join(" "), /row id/i);
    assert.equal(read().rows[5].key, "Microsoft.Example/00000000-0000-0000-0000-00000000a001");
  });

  test("an owner row that is a label rather than a row id does not resolve", () => {
    const record = readCoverageV2(shared((raw) => { raw.rows[4].scope.owner.row = "Get an example"; }), { shipped: [owner()] });
    assert.match(record.problems.join(" "), /owner row/i);
  });

  test("the owner's anchor is a repo-relative page path and a row anchor, and the reader keeps it for the link", () => {
    const record = readCoverageV2(shared(), { shipped: [owner()] });
    assert.equal(record.rows[4].scope.owner.anchor, OWNER.anchor);
    for (const anchor of [undefined, "https://example.test/page#x", "/docs/page.md#x", "docs/../page.md#x", "docs/page.md", "docs/page.md#"]) {
      const bad = readCoverageV2(shared((raw) => { raw.rows[4].scope.owner.anchor = anchor; }), { shipped: [owner()] });
      assert.match(bad.problems.join(" "), /owner anchor/i, String(anchor));
    }
  });
});

describe("a known gap names itself and links its issue", () => {
  test("a gap row keeps its reason, pinned sources and issue link", () => {
    const row = read().rows.find((item) => item.ref === "Vaults_CreateOrUpdate");
    assert.equal(row.gap.issue, "https://example.test/issues/101");
    assert.deepEqual(row.gap.sources, ["spec"]);
    assert.match(row.gap.reason, /does not create vaults/);
  });

  test("a not-emulated row with no gap is diagnosed, since silent absence fails", () => {
    const record = read((raw) => { delete raw.rows[1].gap; });
    assert.match(record.problems.join(" "), /exact gap/i);
    assert.equal(record.status, "rejected");
  });

  test("a gap with no issue link is diagnosed as not ready for publication", () => {
    const record = read((raw) => { delete raw.rows[1].gap.issue; });
    assert.match(record.problems.join(" "), /no issue link/i);
  });

  test("an unsafe issue link is dropped and diagnosed", () => {
    const record = read((raw) => { raw.rows[1].gap.issue = "javascript:alert(1)"; });
    assert.equal(record.rows.find((item) => item.ref === "Vaults_CreateOrUpdate").gap.issue, null);
    assert.match(record.problems.join(" "), /issue link is not an http/i);
  });
});

describe("built-in roles", () => {
  const record = read();
  const role = record.rows.find((row) => row.kind === "role");

  test("a role carries its pinned definition: permission blocks intact, assignable scopes and source", () => {
    assert.equal(role.role.permissions.length, 2);
    assert.deepEqual(role.role.permissions[0].actions, ["Microsoft.Example/vaults/read"]);
    assert.deepEqual(role.role.scopes, ["/"]);
    assert.equal(role.role.source, "https://example.test/roles/a001");
  });

  test("planes come from the blocks: actions mean control, data actions mean data, both mean both", () => {
    assert.deepEqual(role.role.planes, ["control", "data"]);
    const only = (mutate) => read((raw) => { mutate(raw.rows[5].definition.permissions); }).rows[5].role.planes;
    assert.deepEqual(only((blocks) => { blocks[1].dataActions = []; }), ["control"]);
    assert.deepEqual(only((blocks) => { blocks[0].actions = []; blocks[0].notActions = ["x"]; blocks[1].dataActions = []; }), ["control"]);
    assert.deepEqual(only((blocks) => { blocks[0].actions = []; blocks[1].dataActions = []; blocks[1].notDataActions = ["y"]; }), ["data"]);
    assert.deepEqual(only((blocks) => { blocks[0].actions = []; blocks[1].dataActions = []; }), []);
  });

  test("a role with no pinned definition is left out and reported", () => {
    const record2 = read((raw) => { delete raw.rows[5].definition; });
    assert.equal(record2.rows.length, ROW_COUNT - 1);
    assert.match(record2.skipped[0].reason, /pinned definition/i);
  });

  test("a role is partial until enforcement evidence names each plane it needs", () => {
    const full = read((raw) => { raw.rows[5].cells[0].built.icon = "full"; });
    assert.match(full.problems.join(" "), /does not prove enforcement/i);
    const enforced = read((raw) => {
      raw.rows[5].cells[0].built.icon = "full";
      raw.rows[5].enforcement = [
        { plane: "control", scope: "/", state: "enforced", evidence: "a" },
        { plane: "data", scope: "/", state: "enforced", evidence: "b" },
      ];
    });
    assert.deepEqual(enforced.problems, []);
  });

  test("roles are listed for assignment by ID, with description, intact permissions and enforcement by plane and scope", () => {
    const [listed] = roleDefinitions(record);
    assert.equal(listed.id, "00000000-0000-0000-0000-00000000a001");
    assert.equal(listed.description, "Reads secrets in an example vault. Synthetic.");
    assert.deepEqual(listed.planes, ["control", "data"]);
    assert.equal(listed.permissions.length, 2);
    assert.deepEqual(listed.assignableScopes, ["/"]);
    assert.deepEqual(listed.enforcement, [
      { plane: "control", scope: null, state: "not-enforced", evidence: null },
      { plane: "data", scope: null, state: "not-enforced", evidence: null },
    ]);
  });

  test("a role with no enforced entry is labelled listed, not enforced; inventory never counts as enforcement", () => {
    assert.equal(roleDefinitions(record)[0].label, "Listed, not enforced");
    const some = read((raw) => { raw.rows[5].enforcement = [{ plane: "control", scope: "/", state: "enforced", evidence: "a" }]; });
    const [partly] = roleDefinitions(some);
    assert.equal(partly.label, "Enforced on the control plane only");
    assert.deepEqual(partly.enforcement.map((item) => [item.plane, item.state]), [["control", "enforced"], ["data", "not-enforced"]]);
    const explicit = read((raw) => { raw.rows[5].enforcement = [{ plane: "data", scope: "/", state: "not-enforced" }]; });
    assert.equal(roleDefinitions(explicit)[0].label, "Listed, not enforced");
  });

  test("an enforced entry without evidence, or an entry without a known state, is diagnosed and not counted", () => {
    const bad = read((raw) => {
      raw.rows[5].enforcement = [{ plane: "control", scope: "/", state: "enforced" }, { plane: "data", scope: "/", evidence: "b" }];
    });
    assert.equal(bad.status, "rejected");
    assert.equal(bad.problems.filter((problem) => /enforcement/i.test(problem)).length, 2);
    assert.equal(roleDefinitions(bad)[0].label, "Listed, not enforced");
  });

  test("enforcement on one scope does not cover another", () => {
    const one = read((raw) => {
      raw.rows[5].definition.assignable_scopes = ["/", "/example"];
      raw.rows[5].enforcement = [{ plane: "control", scope: "/", state: "enforced", evidence: "a" }];
    });
    const entries = roleDefinitions(one)[0].enforcement.filter((item) => item.plane === "control");
    assert.deepEqual(entries.map((item) => [item.scope, item.state]), [["/", "enforced"], ["/example", "not-enforced"]]);
  });

  test("the label says Enforced only when every plane is enforced at every assignable scope", () => {
    const partial = (extra) => read((raw) => {
      raw.rows[5].definition.assignable_scopes = ["/", "/example"];
      raw.rows[5].enforcement = [
        { plane: "control", scope: "/", state: "enforced", evidence: "a" },
        { plane: "data", scope: "/", state: "enforced", evidence: "b" },
        ...extra,
      ];
    });
    assert.equal(roleDefinitions(partial([]))[0].label, "Enforced on some scopes only");
    const every = partial([{ plane: "control", scope: "/example", state: "enforced", evidence: "c" }, { plane: "data", scope: "/example", state: "enforced", evidence: "d" }]);
    assert.equal(roleDefinitions(every)[0].label, "Enforced");
  });

  test("a full icon needs enforcement on every plane at every assignable scope", () => {
    const full = (enforcement) => read((raw) => {
      raw.rows[5].definition.assignable_scopes = ["/", "/example"];
      raw.rows[5].cells[0].built.icon = "full";
      raw.rows[5].enforcement = enforcement;
    });
    const some = [{ plane: "control", scope: "/", state: "enforced", evidence: "a" }, { plane: "data", scope: "/", state: "enforced", evidence: "b" }];
    assert.match(full(some).problems.join(" "), /does not prove enforcement/i);
    const all = [...some, { plane: "control", scope: "/example", state: "enforced", evidence: "c" }, { plane: "data", scope: "/example", state: "enforced", evidence: "d" }];
    assert.deepEqual(full(all).problems, []);
  });

  test("a role is its own domain, listed without any API version, since its definition is pinned instead", () => {
    const roles = domain(record, "example-secrets/roles");
    assert.deepEqual(roles.apis, []);
    assert.deepEqual(names(selectRows(roles, { api: roles.defaultApi, sdk: null })), ["00000000-0000-0000-0000-00000000a001"]);
  });
});

describe("evidence that is not what it claims", () => {
  const lineOf = (record) => rowView(record.rows.find((item) => item.ref === "ExampleGet"), { api: { kind: "api", value: "7.6" }, sdk: { key: DOTNET } }).verified[0];

  test("a product-interface line claiming released-client passed is kept at a lower level and never full", () => {
    const record = read((raw) => { raw.rows[2].cells[0].verified[0].kind = "product-interface"; });
    const line = lineOf(record);
    assert.match(record.problems.join(" "), /product-interface/i);
    assert.notEqual(line.level, "released-client passed");
    assert.equal(line.level, "reference-compared");
    assert.notEqual(line.icon, "full");
  });

  test("a missing or invalid kind is shown as undetermined, never as a released client", () => {
    for (const kind of [undefined, "released", ""]) {
      const record = read((raw) => { if (kind === undefined) delete raw.rows[2].cells[0].verified[0].kind; else raw.rows[2].cells[0].verified[0].kind = kind; });
      const line = lineOf(record);
      assert.equal(line.kind, null);
      assert.equal(line.level, "undetermined");
      assert.notEqual(line.icon, "full");
      assert.match(record.problems.join(" "), /evidence kind/i);
    }
  });

  test("an owner anchor is checked and dropped whatever the disposition, so it can never become a link", () => {
    for (const disposition of ["emulate", "not-emulated"]) {
      for (const anchor of ["javascript:alert(1)", "https://evil/", "//evil/x.md#a"]) {
        const record = read((raw) => { raw.rows[0].scope = { disposition, reason: "x", owner: { provider: "p", row: "p/data/X", concern: "service-surfaces.data-plane", api_version: "1", anchor } }; });
        assert.match(record.problems.join(" "), /owner anchor/i, `${disposition} ${anchor}`);
        assert.equal(record.rows.find((item) => item.ref === "SetSecret").scope.owner.anchor, null);
      }
    }
    const fine = read((raw) => { raw.rows[0].scope = { disposition: "emulate", reason: "x", owner: { provider: "p", row: "p/data/X", concern: "service-surfaces.data-plane", api_version: "1", anchor: "docs/providers/p/README.md#p-data-x" } }; });
    assert.equal(fine.rows.find((item) => item.ref === "SetSecret").scope.owner.anchor, "docs/providers/p/README.md#p-data-x");
  });
});
