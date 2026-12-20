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
  "| `read-things` | Supported | Required. Acceptance: passed with Fictional.Sdk 2.0.0 on runner fictional. [Details](#coverage-details) |",
  "| `throttle-things` | Supported | Required. Acceptance: not run. |",
  "| `write-things` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |",
  "| `page-things` | Not implemented | Paging is undefined. Source: https://example.test/paging. |",
  "| Scenarios need roles. | Unsupported | Not modeled. Sources: steps\\a\\5; https://example.test/roles |",
  "| `login` | Provided by [Fictional Authority](../authority/README.md) | Fictional Authority serves this operation; this service's build doesn't implement it. |",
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
    assert.deepEqual(parsed.problems, []);
    assert.equal(byId("read-things").state, "emulated");
    assert.deepEqual(byId("read-things").acceptance, { result: "passed", clients: ["Fictional.Sdk 2.0.0"] });
    assert.deepEqual(byId("throttle-things").acceptance, { result: "not-recorded", clients: [] });
    assert.equal(byId("throttle-things").surface, "external-trigger");
    assert.equal(byId("write-things").state, "emulated");
    assert.deepEqual(byId("write-things").acceptance, { result: "not-recorded", clients: [] });
    assert.equal(byId("page-things").state, "discovered");
    assert.equal(byId("page-things").reason, "Paging is undefined.");
    assert.equal(byId("page-things").source, "https://example.test/paging");
    assert.equal(byId("page-things").surface, "data-plane");
  });

  test("an operation another service provides stays visible as discovered and names that service", () => {
    const provided = parsed.entries.filter((entry) => entry.name === "login" && !entry.request);
    assert.equal(provided.length, 1);
    assert.equal(provided[0].state, "discovered");
    assert.match(provided[0].reason, /^Provided by Fictional Authority\. Fictional Authority serves this operation/);
    assert.deepEqual(provided[0].acceptance, { result: "none", clients: [] });
  });

  test("the link to the detailed evidence table is not part of a row's evidence", () => {
    for (const entry of parsed.entries) assert.doesNotMatch(entry.reason ?? "", /Details|coverage-details/, entry.id);
  });

  test("a status the generator doesn't write, or a table that isn't the generated one, is reported and not read", () => {
    const row = (status) => [
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      `| \`write-things\` | ${status} | Required. No released client has completed this scenario. |`,
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    for (const status of ["Unverified", "Supported subset", "Not modeled"]) {
      const read = parseDocument(row(status), RULES);
      assert.deepEqual(read.entries, [], status);
      assert.equal(read.problems.length, 1, status);
      assert.match(read.problems[0], new RegExp(`write-things: status "${status}"`));
    }
    const graphShape = [
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Contract | Assertion | Azure validation |",
      "|---|---|---|---|---|",
      "| `get-user` | Supported | https://example.test/user | Test. | Not run. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const read = parseDocument(graphShape, RULES);
    assert.deepEqual(read.entries, []);
    assert.match(read.problems[0], /generated header/);
  });

  test("an escaped pipe stays inside its cell", () => {
    const read = parseDocument([
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `a-or-b` | Not implemented | Filters a \\| b aren't parsed. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n"), RULES);
    assert.equal(read.entries[0].reason, "Filters a | b aren't parsed.");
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
    assert.equal(catalog.entries.filter((entry) => entry.state === "emulated").length, 4);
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
  const STATES = { Supported: "emulated", "Not implemented": "discovered", Unsupported: "discovered" };
  // Each generated matrix row, as [name, status], read from the page between the markers.
  const matrixRows = (markdown) => markdown.replace(/\r\n/g, "\n").split("<!-- coverage-matrix:start -->\n")[1].split("<!-- coverage-matrix:end -->")[0]
    .split("\n").slice(2).filter(Boolean).map((line) => line.split(/(?<!\\)\|/).slice(1, 3).map((cell) => cell.trim()));
  const readPage = async (path) => {
    const markdown = await readFile(join(repoRoot, path), "utf8");
    const parsed = parseDocument(markdown, {});
    return { rows: matrixRows(markdown), parsed, coverage: parsed.entries.filter((entry) => !("request" in entry)) };
  };
  const assertEveryRow = ({ rows, parsed, coverage }) => {
    assert.deepEqual(parsed.problems, []);
    assert.equal(coverage.length, rows.length);
    rows.forEach(([behavior, status], index) => {
      const name = behavior.replace(/`/g, "");
      assert.equal(coverage[index].name.toLowerCase(), (/^[a-z0-9]+(-[a-z0-9]+)+$/.test(name) ? name.replaceAll("-", " ") : name).toLowerCase(), behavior);
      assert.equal(coverage[index].state, STATES[status] ?? (status.startsWith("Provided by ") ? "discovered" : "unknown status"), behavior);
    });
  };

  test("the generated fixture page's rows all become records with their status", async () => {
    const page = await readPage("factory/fixtures/prompts/service-build/docs/services/resource-groups/README.md");
    assertEveryRow(page);
    assert.deepEqual(page.coverage.map((entry) => entry.state), ["emulated", "discovered", "emulated", "emulated", "emulated", "emulated", "discovered", "discovered"]);
  });

  test("every row of the Microsoft Graph matrix becomes a record with its status", async () => {
    const page = await readPage("docs/services/graph/README.md");
    assertEveryRow(page);
    assert.equal(page.coverage.length, 42);
    const state = (id) => page.coverage.find((entry) => entry.id === id)?.state;
    assert.equal(state("filter-service-principals-by-app-id"), "emulated");
    assert.equal(state("project-service-principal-certificates"), "emulated");
    assert.equal(state("reject-roleless-other-service-principal"), "emulated");
    assert.equal(state("service-principal-customsecurityattributes"), "discovered");
    assert.equal(state("follow-service-principal-continuations"), "emulated");
    assert.equal(page.coverage.filter((entry) => entry.state === "emulated").length, 31);
  });

  test("every row of the Key Vault matrix becomes a record with its status", async () => {
    const page = await readPage("docs/services/key-vault/README.md");
    assertEveryRow(page);
    assert.equal(page.coverage.length, 45);
    assert.equal(page.coverage.filter((entry) => entry.state === "emulated").length, 19);
    const provided = page.coverage.filter((entry) => entry.reason?.startsWith("Provided by Microsoft Entra ID."));
    assert.deepEqual(provided.map((entry) => entry.name), ["POST /{tenant}/oauth2/v2.0/token", "GET /{tenant}/v2.0/.well-known/openid-configuration", "GET /{tenant}/.well-known/openid-configuration"]);
    const resourceManager = page.coverage.filter((entry) => entry.reason?.startsWith("Provided by Azure Resource Manager."));
    assert.deepEqual(resourceManager.map((entry) => entry.name), ["GET /metadata/endpoints", "Subscriptions_List"]);
    assert.ok(page.coverage.every((entry) => !/answers 501.*(metadata\/endpoints|every request)/.test(entry.reason ?? "")));
    assert.equal(page.coverage.find((entry) => entry.id === "vaults-list")?.state, "discovered");
  });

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
