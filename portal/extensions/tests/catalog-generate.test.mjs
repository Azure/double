// The catalog generator: it reads the services' generated documentation and acceptance suites and
// writes one versioned JSON record file per service, plus an index. It never writes a row that no
// source has, and a service with no matrix gets no file.
//
//   node --test extensions/tests/catalog-generate.test.mjs

import assert from "node:assert/strict";
import { mkdtemp, mkdir, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import { generate, parseDocument, parseSuite } from "../catalog/generate.mjs";
import { validateCatalog } from "../catalog/model.js";

const DOC = [
  "# Fictional",
  "",
  "Emulates API version `v9.0` of Fictional.",
  "",
  "| Operation | Request | In Azure Double | Microsoft documentation |",
  "|---|---|---|---|",
  "| `things.List` | `GET /v9.0/things` | Served by the listener | [Microsoft documentation](https://example.test/things) |",
  "| `login` | `GET /{tenant}/login` | Not served: a sign-in authority request | [Microsoft documentation](https://example.test/login) |",
  "",
  "<!-- coverage-matrix:start -->",
  "| Behavior | Status | Evidence or reason |",
  "|---|---|---|",
  "| `read-things` | Supported | Required. Acceptance: passed with Fictional.Sdk 2.0.0, Fictional.Http 1.1.0. |",
  "| `throttle-things` | Supported | Required. |",
  "| `page-things` | Not implemented | Paging is undefined. Source: https://example.test/paging. |",
  "| `write-things` | Unverified | Required. No released client has completed this scenario. |",
  "| Scenarios need roles. | Unsupported | Not modeled. Sources: steps\\a\\5; https://example.test/roles |",
  "<!-- coverage-matrix:end -->",
].join("\n");

const SUITE = [
  'name = "fictional"',
  'required = ["read-things", "throttle-things", "write-things"]',
  "",
  "[excluded]",
  '"page-things" = "Paging is undefined."',
  "",
  "[[client]]",
  'name = "standalone"',
  "[client.versions]",
  '"Fictional.Sdk" = "2.0.0"',
  "",
  "[[client]]",
  'name = "additional"',
  'versions = { "Fictional.Sdk" = "2.0.0", "Fictional.Other" = "3.0.0" }',
].join("\n");

const RULES = { rules: [{ pattern: "^throttle", surface: "external-trigger" }, { pattern: "sign-in authority", surface: "cross-cutting" }] };

describe("reading a service document", () => {
  const parsed = parseDocument(DOC, RULES);
  const byId = (id) => parsed.entries.find((entry) => entry.id === id);

  test("operations become records with their request, version, and Microsoft documentation link", () => {
    assert.equal(byId("things.List").state, "emulated");
    assert.equal(byId("things.List").apiVersion, "v9.0");
    assert.equal(byId("things.List").request, "GET /v9.0/things");
    assert.equal(byId("things.List").source, "https://example.test/things");
    assert.equal(byId("login").state, "discovered");
    assert.equal(byId("login").surface, "cross-cutting");
  });

  test("behaviors take their state from the matrix status and their acceptance from its evidence column", () => {
    assert.equal(byId("read-things").state, "emulated");
    assert.deepEqual(byId("read-things").acceptance, { result: "passed", clients: ["Fictional.Sdk 2.0.0", "Fictional.Http 1.1.0"] });
    assert.deepEqual(byId("throttle-things").acceptance, { result: "not-recorded", clients: [] });
    assert.equal(byId("throttle-things").surface, "external-trigger");
    assert.equal(byId("page-things").state, "discovered");
    assert.equal(byId("page-things").source, "https://example.test/paging");
    assert.equal(byId("page-things").surface, "data-plane");
    assert.equal(byId("write-things").state, "discovered");
    assert.match(byId("write-things").reason, /No released client has completed/);
    assert.deepEqual(byId("write-things").acceptance, { result: "not-recorded", clients: [] });
  });

  test("a row credits only the client that ran on its runner, not the runner's suite dependencies", () => {
    const doc = [
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `secret-set` | Supported | Required. Acceptance: passed with Azure.Security.KeyVault.Secrets 4.12.0 on runner dotnet-keyvault; suite dependencies: Azure.Core 1.64.0, Azure.Security.KeyVault.Keys 4.8.0. |",
      "| `secret-get` | Supported | Required. Acceptance: passed with azure-keyvault-secrets 4.12.0 on runner python-secrets. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const entries = parseDocument(doc, RULES).entries;
    const acceptance = (id) => entries.find((entry) => entry.id === id).acceptance;
    assert.deepEqual(acceptance("secret-set"), { result: "passed", clients: ["Azure.Security.KeyVault.Secrets 4.12.0"] });
    assert.deepEqual(acceptance("secret-get"), { result: "passed", clients: ["azure-keyvault-secrets 4.12.0"] });
  });

  test("a runner name with spaces still credits only the client that ran on it", () => {
    const doc = [
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `secret-set` | Supported | Required. Acceptance: passed with Azure.Security.KeyVault.Secrets 4.12.0 on runner dotnet key vault; suite dependencies: Azure.Core 1.64.0, Azure.Security.KeyVault.Keys 4.8.0. |",
      "| `secret-get` | Supported | Required. Acceptance: passed with azure-keyvault-secrets 4.12.0 on runner python secrets, v2. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const entries = parseDocument(doc, RULES).entries;
    const acceptance = (id) => entries.find((entry) => entry.id === id).acceptance;
    assert.deepEqual(acceptance("secret-set"), { result: "passed", clients: ["Azure.Security.KeyVault.Secrets 4.12.0"] });
    assert.deepEqual(acceptance("secret-get"), { result: "passed", clients: ["azure-keyvault-secrets 4.12.0"] });
  });

  test("a row whose name is a sentence still becomes a record, with the first link as its source", () => {
    const sentence = parsed.entries.find((entry) => entry.name === "Scenarios need roles.");
    assert.equal(sentence.state, "discovered");
    assert.equal(sentence.source, "https://example.test/roles");
  });

  test("a document with no coverage matrix and no operations table yields nothing", () => {
    assert.equal(parseDocument("# Nothing here\n", RULES).entries.length, 0);
  });
});

describe("reading a suite", () => {
  test("the required scenarios and the client versions are counted from the suite", () => {
    const suite = parseSuite(SUITE);
    assert.deepEqual(suite.required, ["read-things", "throttle-things", "write-things"]);
    assert.deepEqual(suite.clients, ["Fictional.Sdk 2.0.0", "Fictional.Other 3.0.0"]);
    assert.deepEqual(Object.keys(suite.excluded), ["page-things"]);
  });
});

describe("generating the files", () => {
  async function repo(t) {
    const root = await mkdtemp(join(tmpdir(), "catalog-generate-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    await mkdir(join(root, "docs/services"), { recursive: true });
    await mkdir(join(root, "tests/acceptance/fictional"), { recursive: true });
    await writeFile(join(root, "docs/services/fictional.md"), DOC);
    await mkdir(join(root, "docs/providers/fictional"), { recursive: true });
    await writeFile(join(root, "docs/providers/fictional/README.md"), "# Fictional\n\nSee the service page for coverage.\n");
    await writeFile(join(root, "docs/services/bare.md"), "# Bare\n");
    await writeFile(join(root, "tests/acceptance/fictional/suite.toml"), SUITE);
    await mkdir(join(root, "docs/providers/absent"), { recursive: true });
    await writeFile(join(root, "docs/providers/absent/README.md"), "# Absent\n");
    await writeFile(join(root, "surfaces.json"), JSON.stringify({ fictional: RULES }));
    return root;
  }

  test("a service with a matrix gets a record file that the portal accepts, and the others are listed without a file", async (t) => {
    const root = await repo(t);
    const out = join(root, "out");
    const report = await generate({ root, surfaces: join(root, "surfaces.json"), out });
    assert.deepEqual((await readdir(out)).sort(), ["all.json"]);
    const bundle = JSON.parse(await readFile(join(out, "all.json"), "utf8"));
    assert.deepEqual(bundle.services, [
      { id: "absent", title: "Absent" },
      { id: "bare", title: "Bare" },
      { id: "fictional", title: "Fictional" },
    ]);
    const { catalog, skipped } = validateCatalog(bundle.records.fictional);
    assert.deepEqual(skipped, []);
    assert.equal(report.services.fictional, catalog.entries.length);
  });

  test("acceptance counts come from the suite and the matrix, apart from the coverage states", async (t) => {
    const root = await repo(t);
    const out = join(root, "out");
    await generate({ root, surfaces: join(root, "surfaces.json"), out });
    const catalog = JSON.parse(await readFile(join(out, "all.json"), "utf8")).records.fictional;
    assert.equal(catalog.generatedFrom[0], "docs/services/fictional.md");
    assert.deepEqual(catalog.acceptance, {
      requiredScenarios: 3,
      passedRecorded: 1,
      clients: ["Fictional.Sdk 2.0.0", "Fictional.Other 3.0.0"],
    });
    assert.equal(catalog.entries.filter((entry) => entry.state === "emulated").length, 3);
  });

  test("a service with only a folder guide contributes its coverage", async (t) => {
    const root = await mkdtemp(join(tmpdir(), "catalog-guide-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const folder = join(root, "docs/services/fictional");
    const out = join(root, "out");
    await mkdir(folder, { recursive: true });
    await writeFile(join(folder, "README.md"), DOC);

    await generate({ root, out });

    const bundle = JSON.parse(await readFile(join(out, "all.json"), "utf8"));
    assert.deepEqual(bundle.services, [{ id: "fictional", title: "Fictional" }]);
    assert.ok(bundle.records.fictional.entries.some((entry) => entry.id === "read-things"));
  });

  test("the generated files carry no absolute path or user name", async (t) => {
    const root = await repo(t);
    const out = join(root, "out");
    await generate({ root, surfaces: join(root, "surfaces.json"), out });
    for (const name of await readdir(out)) {
      const text = await readFile(join(out, name), "utf8");
      assert.doesNotMatch(text, /[A-Za-z]:\\|\/Users\/|\/home\//);
    }
  });
});

describe("this repository's services", () => {
  const repoRoot = fileURLToPath(new URL("../../../", import.meta.url));
  test("the Microsoft Graph record is generated from its document and suite, and every record is accepted", async (t) => {
    const out = await mkdtemp(join(tmpdir(), "catalog-real-"));
    t.after(() => rm(out, { recursive: true, force: true }));
    await generate({ root: repoRoot, out });
    const { catalog, skipped } = validateCatalog(JSON.parse(await readFile(join(out, "all.json"), "utf8")).records.graph);
    assert.deepEqual(skipped, []);
    assert.ok(catalog.entries.some((entry) => entry.state === "emulated"));
    assert.ok(catalog.entries.some((entry) => entry.state === "discovered"));
    assert.ok(catalog.acceptance.requiredScenarios > 0);
    assert.ok(catalog.acceptance.clients.includes("Microsoft.Graph 5.99.0"));
    assert.equal(catalog.acceptance.passedRecorded, 0, "the documented tests are not recorded passes");
    assert.ok(catalog.entries.every((entry) => entry.apiVersion === "v1.0"));
  });

  test("Key Vault keeps every required scenario without reviving obsolete pass claims", async (t) => {
    const out = await mkdtemp(join(tmpdir(), "catalog-vault-"));
    t.after(() => rm(out, { recursive: true, force: true }));
    await generate({ root: repoRoot, out });
    const { records } = JSON.parse(await readFile(join(out, "all.json"), "utf8"));
    const { required } = parseSuite(await readFile(join(repoRoot, "tests/acceptance/key-vault/suite.toml"), "utf8"));
    const vault = records["key-vault"];
    assert.equal(vault.acceptance.requiredScenarios, 19);
    assert.equal(vault.acceptance.passedRecorded, 0);
    for (const id of required) {
      assert.equal(vault.entries.find((entry) => entry.id === id)?.acceptance.result, "not-recorded", id);
    }
  });
});
