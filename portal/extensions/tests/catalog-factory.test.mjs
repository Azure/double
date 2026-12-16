// The catalog generator's first sources: the factory's services registry and each provider's
// generated coverage data. The documentation page and acceptance suite stay a fallback, and a
// service classified by one of the catalog's own rules says so.
//
// The fixtures are written by hand to the shape of the factory's registry and of the coverage
// data a provider's documentation step writes. They are not copies of files in this repository:
//   fixtures/services.yaml      a registry of five services
//   fixtures/arm-coverage.json  a provider's coverage data, data_version 1
//
//   node --test extensions/tests/catalog-factory.test.mjs

import assert from "node:assert/strict";
import { copyFile, mkdtemp, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import { generate, parseRegistry } from "../catalog/generate.mjs";
import { validateCatalog } from "../catalog/model.js";

const fixture = (name) => fileURLToPath(new URL(`./fixtures/${name}`, import.meta.url));

const DOC = [
  "# Fictional",
  "",
  "Emulates API version `v9.0` of Fictional.",
  "",
  "<!-- coverage-matrix:start -->",
  "| Behavior | Status | Evidence or reason |",
  "|---|---|---|",
  "| `read-things` | Supported | Required. Acceptance: passed with Fictional.Sdk 2.0.0. |",
  "| `throttle-things` | Not implemented | Throttling is not modeled. Source: https://example.test/throttle |",
  "<!-- coverage-matrix:end -->",
].join("\n");

async function repo(t, { coverage = true, registry = true } = {}) {
  const root = await mkdtemp(join(tmpdir(), "catalog-factory-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  await mkdir(join(root, "docs/services"), { recursive: true });
  await mkdir(join(root, "docs/providers/arm"), { recursive: true });
  if (registry) await copyFile(fixture("services.yaml"), join(root, "docs/services/services.yaml"));
  if (coverage) await copyFile(fixture("arm-coverage.json"), join(root, "docs/providers/arm/coverage.json"));
  await writeFile(join(root, "docs/services/fictional.md"), DOC);
  await writeFile(join(root, "surfaces.json"), JSON.stringify({ fictional: { rules: [{ pattern: "throttl", surface: "external-trigger" }] } }));
  return { root, out: join(root, "out"), surfaces: join(root, "surfaces.json") };
}

const read = async (out, name) => JSON.parse(await readFile(join(out, name), "utf8"));

describe("the services registry", () => {
  test("every registered service is listed with its short name and display name", async () => {
    const services = parseRegistry(await readFile(fixture("services.yaml"), "utf8"));
    assert.deepEqual(services.map((service) => service.short), ["entra", "graph", "arm", "key-vault", "managed-identity"]);
    assert.equal(services[1].name, "Microsoft Graph");
  });

  test("the registry is the first source: its services are listed, and one with coverage data gets a record", async (t) => {
    const { root, out, surfaces } = await repo(t);
    await generate({ root, surfaces, out });
    const bundle = await read(out, "all.json");
    assert.deepEqual(bundle.services.map((service) => service.id), ["entra", "graph", "arm", "key-vault", "managed-identity", "fictional"]);
    assert.ok("arm" in bundle.records);
    assert.ok(!("key-vault" in bundle.records));
    assert.equal(bundle.services.find((service) => service.id === "arm").title, "Azure Resource Manager");
  });

  test("without a registry the services are the ones the repository publishes", async (t) => {
    const { root, out, surfaces } = await repo(t, { registry: false });
    await generate({ root, surfaces, out });
    assert.deepEqual((await read(out, "all.json")).services.map((service) => service.id), ["arm", "fictional"]);
  });
});

describe("a provider's coverage data", () => {
  test("surfaces, states, versions and sources come from the record, and the portal accepts every entry", async (t) => {
    const { root, out, surfaces } = await repo(t);
    await generate({ root, surfaces, out });
    const file = (await read(out, "all.json")).records.arm;
    const { catalog, skipped } = validateCatalog(file);
    assert.deepEqual(skipped, []);
    assert.equal(file.classifiedBy, "factory");
    assert.equal(catalog.entries.length, 6);
    assert.deepEqual(catalog.entries.map((entry) => entry.state), ["emulated", "emulated", "emulated", "emulated", "emulated", "discovered"]);
    const cascade = catalog.entries.find((entry) => entry.state === "discovered");
    assert.equal(cascade.surface, "cross-cutting");
    assert.match(cascade.reason, /no scenario to check it/);
    const create = catalog.entries.find((entry) => entry.name === "ResourceGroups_CreateOrUpdate");
    assert.equal(create.apiVersion, "2022-09-01");
    assert.equal(create.request, "PUT /subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}");
    // The record says a scenario passed, not which API version and client; no client is credited.
    assert.deepEqual(create.acceptance, { result: "scenario-only", clients: [] });
    assert.match(create.source, /^https:\/\/github\.com\//);
  });

  test("required scenarios are counted from the record, no pass is claimed without an API version and client, and the coverage states stay apart", async (t) => {
    const { root, out, surfaces } = await repo(t);
    await generate({ root, surfaces, out });
    const { catalog } = validateCatalog((await read(out, "all.json")).records.arm);
    assert.deepEqual(catalog.acceptance, { requiredScenarios: 6, passedRecorded: 0, clients: ["azure-mgmt-resource 23.1.1"] });
  });

  test("a surface the record calls not applicable keeps its reason for the page", async (t) => {
    const { root, out, surfaces } = await repo(t);
    await generate({ root, surfaces, out });
    const { catalog } = validateCatalog((await read(out, "all.json")).records.arm);
    assert.equal(catalog.surfaceNotes["data-plane"].state, "not_applicable");
    assert.match(catalog.surfaceNotes["data-plane"].reason, /no data-plane endpoint/);
    assert.equal(catalog.surfaceNotes["side-effect"].state, "not_applicable");
    assert.equal(catalog.surfaceNotes["external-trigger"].state, "not_applicable");
  });

  test("coverage data of a version this generator does not read is reported, and the page of the service is the fallback", async (t) => {
    const { root, out, surfaces } = await repo(t);
    const file = join(root, "docs/providers/arm/coverage.json");
    await writeFile(file, JSON.stringify({ ...JSON.parse(await readFile(file, "utf8")), data_version: 99 }));
    await writeFile(join(root, "docs/services/arm.md"), DOC);
    const report = await generate({ root, surfaces, out });
    assert.match(report.problems.join("\n"), /arm: coverage data version 99 is not one this generator reads/);
    assert.equal(((await read(out, "all.json")).records.arm).classifiedBy, "hand");
  });
});

describe("the bundle", () => {
  test("all.json lists every service, and holds a record only for a service that has one", async (t) => {
    const { root, out, surfaces } = await repo(t);
    await generate({ root, surfaces, out });
    assert.deepEqual(await readdir(out), ["all.json"]);
    const bundle = await read(out, "all.json");
    assert.equal(bundle.schema, 1);
    assert.deepEqual(Object.keys(bundle.records).sort(), ["arm", "fictional"]);
    for (const [id, record] of Object.entries(bundle.records)) assert.equal(record.service, id);
  });

  test("the bundle is the only file a host has to declare: it exists even when no service has a record", async (t) => {
    const { root, out, surfaces } = await repo(t, { coverage: false, registry: false });
    await rm(join(root, "docs/services/fictional.md"));
    await generate({ root, surfaces, out });
    assert.deepEqual(await read(out, "all.json"), { schema: 1, services: [{ id: "arm", title: "Arm" }], records: {} });
  });
});

describe("the fallback", () => {
  test("a service with only a page is classified by the catalog's own rules, and the file says so", async (t) => {
    const { root, out, surfaces } = await repo(t, { registry: false, coverage: false });
    await generate({ root, surfaces, out });
    const file = (await read(out, "all.json")).records.fictional;
    assert.equal(file.classifiedBy, "hand");
    const { catalog } = validateCatalog(file);
    assert.equal(catalog.entries.find((entry) => entry.id === "throttle-things").surface, "external-trigger");
  });

  test("coverage data wins over a page: the hand rules do not move its rows", async (t) => {
    const { root, out, surfaces } = await repo(t);
    await writeFile(join(root, "docs/services/arm.md"), DOC);
    await writeFile(surfaces, JSON.stringify({ arm: { rules: [{ pattern: ".", surface: "side-effect" }] } }));
    await generate({ root, surfaces, out });
    const { catalog } = validateCatalog((await read(out, "all.json")).records.arm);
    assert.equal(catalog.entries.filter((entry) => entry.surface === "control-plane").length, 5);
  });
});
