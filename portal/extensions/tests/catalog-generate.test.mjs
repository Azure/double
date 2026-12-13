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
    assert.deepEqual(suite.clients, ["Fictional.Sdk 2.0.0"]);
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
    await writeFile(join(root, "docs/services/bare.md"), "# Bare\n");
    await writeFile(join(root, "tests/acceptance/fictional/suite.toml"), SUITE);
    await writeFile(join(root, "services.json"), JSON.stringify({ services: [
      { id: "fictional", title: "Fictional", doc: "docs/services/fictional.md", suite: "tests/acceptance/fictional/suite.toml" },
      { id: "bare", title: "Bare", doc: "docs/services/bare.md" },
      { id: "absent", title: "Absent" },
    ] }));
    await writeFile(join(root, "surfaces.json"), JSON.stringify({ fictional: RULES }));
    return root;
  }

  test("a service with a matrix gets a record file that the portal accepts, and the others are listed without a file", async (t) => {
    const root = await repo(t);
    const out = join(root, "out");
    const report = await generate({ root, services: join(root, "services.json"), surfaces: join(root, "surfaces.json"), out });
    assert.deepEqual((await readdir(out)).sort(), ["all.json", "fictional.json", "index.json"]);
    const index = JSON.parse(await readFile(join(out, "index.json"), "utf8"));
    assert.deepEqual(index.services, [
      { id: "fictional", title: "Fictional", file: "fictional.json" },
      { id: "bare", title: "Bare", file: null },
      { id: "absent", title: "Absent", file: null },
    ]);
    const { catalog, skipped } = validateCatalog(JSON.parse(await readFile(join(out, "fictional.json"), "utf8")));
    assert.deepEqual(skipped, []);
    assert.equal(report.services.fictional, catalog.entries.length);
  });

  test("acceptance counts come from the suite and the matrix, apart from the coverage states", async (t) => {
    const root = await repo(t);
    const out = join(root, "out");
    await generate({ root, services: join(root, "services.json"), surfaces: join(root, "surfaces.json"), out });
    const catalog = JSON.parse(await readFile(join(out, "fictional.json"), "utf8"));
    assert.deepEqual(catalog.acceptance, { requiredScenarios: 3, passedRecorded: 1, clients: ["Fictional.Sdk 2.0.0"] });
    assert.equal(catalog.entries.filter((entry) => entry.state === "emulated").length, 3);
  });

  test("the generated files carry no absolute path or user name", async (t) => {
    const root = await repo(t);
    const out = join(root, "out");
    await generate({ root, services: join(root, "services.json"), surfaces: join(root, "surfaces.json"), out });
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
    const { catalog, skipped } = validateCatalog(JSON.parse(await readFile(join(out, "graph.json"), "utf8")));
    assert.deepEqual(skipped, []);
    assert.ok(catalog.entries.some((entry) => entry.state === "emulated"));
    assert.ok(catalog.entries.some((entry) => entry.state === "discovered"));
    assert.ok(catalog.acceptance.requiredScenarios > 0);
    assert.ok(catalog.acceptance.clients.includes("Microsoft.Graph 5.99.0"), "the clients the matrix's evidence names are kept when the suite names none");
    assert.ok(catalog.entries.every((entry) => entry.apiVersion === "v1.0"));
  });
});
