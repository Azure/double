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
import { applyCaseVersions, generate, parseDocument, parseSuite } from "../catalog/generate.mjs";
import { selectRows, validateCatalog } from "../catalog/model.js";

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

// The one recorded pass, `read-things`, declares two versions, so it becomes two rows.
const PACK = { scenarios: [{ case: { id: "read-things", api_version: "v9.0, v9.1" } }] };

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

  test("a matrix with status icons and a Note column reads as the one in words does", () => {
    const NOTED = [
      ["| Behavior | Status | Evidence or reason |", "| Behavior | Status | Note | Evidence or reason |"],
      ["\n|---|---|---|\n| `read-things`", "\n|---|---|---|---|\n| `read-things`"],
      ["` | Supported |", "` | ✅ |  |"],
      ["| Not implemented |", "| ❌ | not implemented |"],
      ["| Unsupported |", "| ❌ | unsupported |"],
      ["(../authority/README.md) |", "(../authority/README.md) |  |"],
    ].reduce((page, [words, icons]) => {
      assert.ok(page.includes(words), words);
      return page.replaceAll(words, icons);
    }, DOC);
    const noted = parseDocument(NOTED, RULES);
    assert.deepEqual(noted, parsed);
    assert.deepEqual(applyCaseVersions(noted.entries, PACK), applyCaseVersions(parsed.entries, PACK));
  });

  test("empty coverage-matrix markers hold no matrix yet", () => {
    const empty = parseDocument(["<!-- coverage-matrix:start -->", "", "<!-- coverage-matrix:end -->"].join("\n"), RULES);
    assert.deepEqual(empty.problems, []);
    assert.deepEqual(empty.entries, []);
    const unread = parseDocument(["<!-- coverage-matrix:start -->", "Not a table.", "<!-- coverage-matrix:end -->"].join("\n"), RULES);
    assert.match(unread.problems[0], /doesn't start with a header the catalog reads/);
  });

  test("the note tells a scenario of the pack from an item that no scenario covers", () => {
    const rows = [
      ["`never-created`", "❌", "not implemented", true],
      ["`missing-parent`", "open", "not compared", true],
      ["`regions`", "❌", "unsupported", false],
      ["`references`", "🟡", "partial", false],
      ["`listener`", "🟡", "not tested", false],
      ["`old-links`", "open", "no scenario", false],
    ];
    const read = parseDocument([
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Note | Evidence or reason |",
      "|---|---|---|---|",
      ...rows.map(([behavior, status, note]) => `| ${behavior} | ${status} | ${note} | Why. Source: https://example.test/why |`),
      "<!-- coverage-matrix:end -->",
    ].join("\n"), RULES);
    assert.deepEqual(read.problems, []);
    assert.deepEqual(read.entries.map((entry) => [entry.state, entry.reason]), rows.map(() => ["discovered", "Why."]));
    // A case's version labels only a row that names a scenario.
    const pack = { scenarios: rows.map(([behavior]) => ({ case: { id: behavior.replaceAll("`", ""), api_version: "v9.1" } })) };
    assert.deepEqual(applyCaseVersions(read.entries, pack).map((entry) => entry.apiVersion), rows.map(([, , , scenario]) => (scenario ? "v9.1" : null)));
  });

  test("a page reads one table per protocol, in either layout", () => {
    const read = parseDocument([
      "<!-- coverage-matrix:start -->",
      "Over `amqp`:",
      "",
      "| Behavior | Status | Note | Evidence or reason |",
      "|---|---|---|---|",
      "| `send-message` | ✅ |  | Required. Acceptance: passed. |",
      "",
      "Over `http`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `send-message` | Supported | Required. Acceptance: passed. |",
      "| `list-queues` | Not implemented | Later. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n"), RULES);
    assert.deepEqual(read.problems, []);
    assert.deepEqual(read.entries.map((entry) => [entry.name, entry.state]), [["Send message", "emulated"], ["List queues", "discovered"]]);
  });

  test("a status and note that don't go together are reported and not read", () => {
    for (const [status, note] of [["✅", "partial"], ["🟡", ""], ["❌", ""], ["Supported", ""], ["open", "partial"], ["", "✅"], ["❌ not implemented", ""]]) {
      const read = parseDocument([
        "<!-- coverage-matrix:start -->",
        "| Behavior | Status | Note | Evidence or reason |",
        "|---|---|---|---|",
        `| \`write-things\` | ${status} | ${note} | Why. |`,
        "<!-- coverage-matrix:end -->",
      ].join("\n"), RULES);
      assert.deepEqual(read.entries, [], `${status} ${note}`);
      assert.ok(read.problems[0].startsWith(`write-things: status "${status} | ${note}" isn't one`), read.problems[0]);
    }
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

  test("a matrix with one table per protocol is read whole, and a scenario in two tables is one record", () => {
    const page = [
      "<!-- coverage-matrix:start -->",
      "Over `amqp`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `send-message` | Supported | Required. Acceptance: not run. |",
      "| `rg-delete` | Supported | Required. Acceptance: not run. |",
      "",
      "Over `http`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `rg-delete` | Supported | Required. Acceptance: not run. |",
      "| `list-queues` | Not implemented | Paging is undefined. Source: https://example.test/paging. |",
      "",
      "Not tied to one protocol:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| Scenarios need roles. | Unsupported | Not modeled. Sources: https://example.test/roles |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    assert.deepEqual(read.entries.map((entry) => entry.id).sort(), ["list-queues", "rg-delete", "scenarios-need-roles", "send-message"]);
  });

  test("an operation another service provides keeps a row for each protocol, while a scenario copied across tables is one record", () => {
    const create = "| `CREATE` | Provided by [Fictional Files](../files/README.md) | Fictional Files serves this operation; this service's build doesn't implement it. |";
    const page = [
      "<!-- coverage-matrix:start -->",
      "Over `http`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      create,
      "| `open-share` | Supported | Required. Acceptance: not run. |",
      "",
      "Over `smb`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      create,
      "| `open-share` | Supported | Required. Acceptance: not run. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    const provided = read.entries.filter((entry) => entry.reason?.startsWith("Provided by Fictional Files."));
    assert.deepEqual(provided.map((entry) => entry.name).sort(), ["CREATE over http", "CREATE over smb"]);
    assert.equal(new Set(provided.map((entry) => entry.id)).size, 2);
    assert.equal(read.entries.filter((entry) => entry.id === "open-share").length, 1);
  });

  test("an operation another service provides keeps its row when the service's own operations matrix lists the same name", () => {
    const page = [
      "<!-- operations-matrix:start -->",
      "| Operation | Plane | Source | Status | Evidence |",
      "|---|---|---|---|---|",
      "| `PUT /shares/{share}` (`CREATE`) | Data | https://example.test/create | Implemented | Tested. |",
      "<!-- operations-matrix:end -->",
      "",
      "<!-- coverage-matrix:start -->",
      "Over `smb`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `CREATE` | Provided by [Fictional Files](../files/README.md) | Fictional Files serves this operation; this service's build doesn't implement it. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    const local = read.entries.filter((entry) => entry.request === "PUT /shares/{share}");
    assert.deepEqual(local.map((entry) => [entry.name, entry.state]), [["CREATE", "emulated"]]);
    const provided = read.entries.filter((entry) => entry.reason?.startsWith("Provided by Fictional Files."));
    assert.deepEqual(provided.map((entry) => [entry.name, entry.state]), [["CREATE over smb", "discovered"]]);
    assert.notEqual(provided[0].id, local[0].id);
  });

  const sharesMatrix = (operation) => [
    "<!-- operations-matrix:start -->",
    "| Operation | Plane | Source | Status | Evidence |",
    "|---|---|---|---|---|",
    operation,
    "<!-- operations-matrix:end -->",
    "",
  ];

  test("an unsupported row named like a local operation keeps its own row and reason", () => {
    const page = [
      ...sharesMatrix("| `PUT /shares/{share}` (`create`) | Data | https://example.test/create | Implemented | Tested. |"),
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| Create | Unsupported | Creating with a template isn't modeled. Source: https://example.test/template |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    const ids = read.entries.map((entry) => entry.id);
    assert.equal(new Set(ids).size, ids.length, ids.join(", "));
    const unsupported = read.entries.filter((entry) => entry.reason === "Creating with a template isn't modeled.");
    assert.equal(unsupported.length, 1, ids.join(", "));
    assert.equal(unsupported[0].state, "discovered");
    assert.deepEqual(read.entries.filter((entry) => entry.request).map((entry) => [entry.id, entry.state]), [["create", "emulated"]]);
  });

  test("an unsupported row not tied to one protocol reads as it does in a matrix of one table, and a row under another protocol stays its own", () => {
    const page = (coverage) => [
      ...sharesMatrix("| `PUT /shares/{share}` (`create`) | Data | https://example.test/create | Not implemented | Out of scope. |"),
      "<!-- coverage-matrix:start -->",
      ...coverage,
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const row = "| `create` | Unsupported | No use case creates a share. Source: https://example.test/create |";
    const header = ["| Behavior | Status | Evidence or reason |", "|---|---|---|"];
    const single = parseDocument(page([...header, row]), RULES);
    const mixed = parseDocument(page(["Over `smb`:", "", ...header, "| `open-share` | Supported | Required. Acceptance: not run. |", "", "Not tied to one protocol:", "", ...header, row]), RULES);
    for (const read of [single, mixed]) {
      assert.deepEqual(read.problems, []);
      const create = read.entries.filter((entry) => entry.id.startsWith("create"));
      assert.deepEqual(create.map((entry) => [entry.id, entry.request]), [["create", "PUT /shares/{share}"]]);
    }
    const other = parseDocument(page(["Over `smb`:", "", ...header, row]), RULES);
    assert.deepEqual(other.problems, []);
    const create = other.entries.filter((entry) => entry.id.startsWith("create"));
    assert.equal(create.length, 2, create.map((entry) => entry.id).join(", "));
    assert.equal(new Set(create.map((entry) => entry.id)).size, 2);
    assert.deepEqual(create.filter((entry) => !entry.request).map((entry) => entry.reason), ["No use case creates a share."]);
  });

  test("a delegated row with the exact ID of a local operation gets an ID of its own", () => {
    const page = [
      ...sharesMatrix("| `PUT /shares/{share}` (`create`) | Data | https://example.test/create | Implemented | Tested. |"),
      "<!-- coverage-matrix:start -->",
      "Over `smb`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `create` | Provided by [Fictional Files](../files/README.md) | Fictional Files serves this operation; this service's build doesn't implement it. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    const ids = read.entries.map((entry) => entry.id);
    assert.equal(ids.length, 2);
    assert.equal(new Set(ids).size, 2, ids.join(", "));
    assert.equal(read.entries.find((entry) => entry.request === "PUT /shares/{share}").id, "create");
  });

  test("a scenario shown only under another protocol keeps its row and its pass, and the same-named HTTP operation keeps its own result", () => {
    const page = [
      ...sharesMatrix("| `PUT /shares/{share}` (`create`) | Data | https://example.test/create | Implemented | Tested. |"),
      "<!-- coverage-matrix:start -->",
      "Over `http`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `open-share` | Supported | Required. Acceptance: passed with http-client 1.0 on runner web. |",
      "",
      "Over `smb`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `create` | Supported | Required. Acceptance: passed with smb-client 2.0 on runner files. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    const local = read.entries.filter((entry) => entry.request === "PUT /shares/{share}");
    assert.deepEqual(local.map((entry) => entry.acceptance), [{ result: "not-recorded", clients: [] }]);
    const smb = read.entries.filter((entry) => !entry.request && entry.acceptance.clients.includes("smb-client 2.0"));
    assert.equal(smb.length, 1);
    assert.equal(smb[0].state, "emulated");
    assert.notEqual(smb[0].id, local[0].id);
  });

  test("a scenario in the HTTP table, or in a matrix of one table, still joins the HTTP operation it names", () => {
    const supported = "| `create` | Supported | Required. Acceptance: passed with http-client 1.0 on runner web. |";
    const operation = sharesMatrix("| `PUT /shares/{share}` (`create`) | Data | https://example.test/create | Implemented | Tested. |");
    const header = ["| Behavior | Status | Evidence or reason |", "|---|---|---|"];
    const pages = {
      single: [...operation, "<!-- coverage-matrix:start -->", ...header, supported, "<!-- coverage-matrix:end -->"],
      tables: [...operation, "<!-- coverage-matrix:start -->", "Over `http`:", "", ...header, supported, "", "Over `smb`:", "", ...header, supported, "<!-- coverage-matrix:end -->"],
    };
    for (const [label, lines] of Object.entries(pages)) {
      const read = parseDocument(lines.join("\n"), RULES);
      assert.deepEqual(read.problems, [], label);
      assert.deepEqual(read.entries.map((entry) => [entry.id, entry.acceptance]), [["create", { result: "passed", clients: ["http-client 1.0"] }]], label);
    }
  });

  test("a scenario that shares its ID with a versioned HTTP operation keeps its case versions under an ID no operation row uses", () => {
    const page = [
      "Serves API versions `7.4` and `7.5`.",
      "",
      ...sharesMatrix("| `PUT /shares/{share}` (`create`) | Data | https://example.test/create | Implemented | Tested. |"),
      "<!-- coverage-matrix:start -->",
      "Over `smb`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `create` | Supported | Required. Acceptance: not run. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const pack = { scenarios: [{ case: { id: "create", api_version: "7.4" } }] };
    const entries = applyCaseVersions(parseDocument(page, RULES).entries, pack);
    const ids = entries.map((entry) => entry.id);
    assert.equal(new Set(ids).size, ids.length, ids.join(", "));
    assert.deepEqual(entries.filter((entry) => entry.request).map((entry) => entry.id), ["create@7.4", "create@7.5"]);
    const scenario = entries.filter((entry) => !entry.request);
    assert.deepEqual(scenario.map((entry) => entry.apiVersion), ["7.4"]);
  });

  test("a delegated row named like a local scenario takes none of the scenario's case versions", () => {
    const page = [
      "<!-- coverage-matrix:start -->",
      "Over `http`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `create` | Supported | Required. Acceptance: not run. |",
      "",
      "Over `smb`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `create` | Provided by [Fictional Files](../files/README.md) | Fictional Files serves this operation; this service's build doesn't implement it. |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const pack = { scenarios: [{ case: { id: "create", api_version: "7.4, 7.5" } }] };
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    const entries = applyCaseVersions(read.entries, pack);
    const delegated = entries.filter((entry) => entry.reason?.startsWith("Provided by Fictional Files."));
    assert.equal(delegated.length, 1, entries.map((entry) => entry.id).join(", "));
    assert.ok(!delegated[0].id.includes("@"), delegated[0].id);
    assert.equal(delegated[0].apiVersion, read.entries.find((entry) => entry.reason?.startsWith("Provided by")).apiVersion);
    assert.notEqual(delegated[0].apiVersion, "7.4");
    const local = entries.filter((entry) => entry.state === "emulated");
    assert.deepEqual(local.map((entry) => [entry.id, entry.apiVersion]), [["create@7.4", "7.4"], ["create@7.5", "7.5"]]);

    // Alone, the delegated row gets the bare ID, and still takes no case versions.
    const alone = page.split("\n").filter((line) => !line.includes("| `create` | Supported")).join("\n");
    const only = applyCaseVersions(parseDocument(alone, RULES).entries, pack);
    assert.deepEqual(only.map((entry) => [entry.id, entry.apiVersion]), [["create", null]]);
  });

  test("an unsupported row named like a scenario takes none of the scenario's case versions", () => {
    const page = [
      "<!-- coverage-matrix:start -->",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      "| `create` | Supported | Required. Acceptance: not run. |",
      "| `create` | Not implemented | Planned. Source: https://example.test/create |",
      "| Create | Unsupported | Creating with a template isn't modeled. Source: https://example.test/template |",
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    const pack = { scenarios: [{ case: { id: "create", api_version: "7.4, 7.5" } }] };
    const read = parseDocument(page, RULES);
    assert.deepEqual(read.problems, []);
    const entries = applyCaseVersions(read.entries, pack);
    const unsupported = entries.filter((entry) => entry.reason === "Creating with a template isn't modeled.");
    assert.equal(unsupported.length, 1, entries.map((entry) => entry.id).join(", "));
    assert.ok(!unsupported[0].id.includes("@"), unsupported[0].id);
    assert.equal(unsupported[0].apiVersion, read.entries.find((entry) => entry.reason === unsupported[0].reason).apiVersion);
    const scenarios = entries.filter((entry) => entry.state === "emulated" || entry.reason === "Planned.");
    assert.deepEqual(scenarios.map((entry) => entry.apiVersion), ["7.4", "7.5", "7.4", "7.5"]);
  });

  test("rows with the same label but different reasons are kept, in one table or across protocol tables", () => {
    const limit = "| Limits | Unsupported | Throttling isn't modeled. Source: https://example.test/limits |";
    const quota = "| Limits | Unsupported | Quotas aren't modeled. Source: https://example.test/quotas |";
    const single = ["<!-- coverage-matrix:start -->", "| Behavior | Status | Evidence or reason |", "|---|---|---|", limit, quota, "<!-- coverage-matrix:end -->"].join("\n");
    const reasons = (page) => parseDocument(page, RULES).entries.map((entry) => entry.reason).sort();
    assert.deepEqual(reasons(single), ["Quotas aren't modeled.", "Throttling isn't modeled."]);
    const named = [
      "<!-- coverage-matrix:start -->",
      "Over `amqp`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      limit,
      "",
      "Over `http`:",
      "",
      "| Behavior | Status | Evidence or reason |",
      "|---|---|---|",
      limit,
      quota,
      "<!-- coverage-matrix:end -->",
    ].join("\n");
    assert.deepEqual(reasons(named), ["Quotas aren't modeled.", "Throttling isn't modeled."]);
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
    assert.match(read.problems[0], /a header the catalog reads/);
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

  test("a served operation gets a row at each API version the page serves, with no client result", () => {
    const doc = [
      "Serves API versions `7.4`, `7.5` and `2026-04-01`. A request at API version `7.1` gets 400.",
      "",
      "<!-- operations-matrix:start -->",
      "| Operation | Plane | Source | Status | Evidence |",
      "|---|---|---|---|---|",
      "| `PUT /secrets/{secret-name}` (`SetSecret`) | Data | https://example.test/set | Implemented | Tested. |",
      "| `PUT /vaults/{vault-name}` (`Vaults_CreateOrUpdate`) | Control | https://example.test/vault | Not implemented | Out of scope. |",
      "<!-- operations-matrix:end -->",
    ].join("\n");
    const entries = parseDocument(doc, RULES).entries;
    const set = entries.filter((entry) => entry.name === "SetSecret");
    assert.deepEqual(set.map((entry) => entry.apiVersion), ["7.4", "7.5", "2026-04-01"]);
    for (const row of set) assert.deepEqual(row.acceptance, { result: "not-recorded", clients: [] });
    assert.deepEqual(entries.filter((entry) => entry.name === "Vaults_CreateOrUpdate").map((entry) => entry.apiVersion), [null]);
  });
  test("a served operation's row at one version links that version's source, or none", () => {
    const doc = [
      "Serves API versions `7.4`, `7.5` and `2026-04-01`.","","<!-- operations-matrix:start -->","| Operation | Plane | Source | Status | Evidence |","|---|---|---|---|---|",
      "| `PUT /secrets/{secret-name}` (`SetSecret`) | Data | https://example.test/sdk/_generated/v7_4/operations.py#L43, [Published specification](https://example.test/specs/stable/7.5/secrets.json) | Implemented | Tested. |",
      "<!-- operations-matrix:end -->",
    ].join("\n");
    const sources = Object.fromEntries(parseDocument(doc, RULES).entries.map((entry) => [entry.apiVersion, entry.source]));
    assert.deepEqual(sources, {
      "7.4": "https://example.test/sdk/_generated/v7_4/operations.py#L43",
      "7.5": "https://example.test/specs/stable/7.5/secrets.json",
      "2026-04-01": null,
    });
  });
  test("a served operation whose specifications are at versions the page doesn't list gets one row at the newest", () => {
    const doc = [
      "Serves API versions `7.4`, `7.5` and `2026-04-01`.","","<!-- operations-matrix:start -->","| Operation | Plane | Source | Status | Evidence |","|---|---|---|---|---|",
      "| `GET /vaults/{vault-name}` (`Vaults_Get`) | Control | [Published specification](https://example.test/specs/resource-manager/stable/2026-05-15/vaults.json), [Published specification](https://example.test/specs/resource-manager/stable/2023-07-01/vaults.json) | Implemented | Tested. |",
      "<!-- operations-matrix:end -->",
    ].join("\n");
    const entries = parseDocument(doc, RULES).entries;
    assert.deepEqual(entries.map((entry) => [entry.id, entry.apiVersion, entry.source]), [
      ["Vaults_Get", "2026-05-15", "https://example.test/specs/resource-manager/stable/2026-05-15/vaults.json"],
    ]);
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

describe("labeling rows with their cases' API versions", () => {
  const doc = [
    "The Python client sets `api_version` to `7.1`. Another client sends API version `7.1`.",
    "",
    "<!-- coverage-matrix:start -->",
    "| Behavior | Status | Evidence or reason |",
    "|---|---|---|",
    "| `old-version-error` | Supported | Required. Acceptance: not run. |",
    "| `write-things` | Supported | Required. Acceptance: not run. |",
    "| `page-things` | Supported | Required. Acceptance: not run. |",
    "| `omit-version` | Not implemented | No client omits it. |",
    "| `unlisted` | Supported | Required. Acceptance: not run. |",
    "<!-- coverage-matrix:end -->",
  ].join("\n");
  const pack = {
    scenarios: [
      { case: { id: "old-version-error", api_version: "7.1" } },
      { case: { id: "write-things", api_version: "2026-04-01" } },
      { case: { id: "page-things", api_version: "2026-04-01, 7.5" } },
      { case: { id: "omit-version", api_version: "omitted" } },
    ],
  };
  const entries = applyCaseVersions(parseDocument(doc, RULES).entries, pack);
  const version = (id) => entries.find((entry) => entry.id === id)?.apiVersion;

  test("a version that the page mentions for one case doesn't label the other cases", () => {
    assert.equal(version("old-version-error"), "7.1");
    assert.equal(version("write-things"), "2026-04-01");
  });

  test("a case with several versions becomes one row per version", () => {
    assert.equal(version("page-things"), undefined);
    assert.equal(version("page-things@2026-04-01"), "2026-04-01");
    assert.equal(version("page-things@7.5"), "7.5");
  });

  test("a case that omits the version, and a row with no case, keep what the page gives", () => {
    assert.equal(version("omit-version"), null);
    assert.equal(version("unlisted"), "7.1");
  });

  test("a pass that names its clients but no API version doesn't credit the one version a case declares", () => {
    const single = { scenarios: [{ case: { id: "read-things", api_version: "v9.1" } }] };
    const row = applyCaseVersions(parseDocument(DOC, RULES).entries, single).find((entry) => entry.id === "read-things");
    assert.equal(row.apiVersion, "v9.1");
    assert.deepEqual(row.acceptance, { result: "scenario-only", clients: [] });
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
    await writeFile(join(root, "tests/acceptance/fictional/suite.toml"), `pack = "pack.json"\n${SUITE}`);
    await writeFile(join(root, "tests/acceptance/fictional/pack.json"), JSON.stringify(PACK));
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
    assert.deepEqual(
      catalog.entries.filter((entry) => entry.id.startsWith("read-things")).map((entry) => [entry.id, entry.acceptance]),
      [
        ["read-things@v9.0", { result: "scenario-only", clients: [] }],
        ["read-things@v9.1", { result: "scenario-only", clients: [] }],
      ],
      "a scenario-level pass names no version, so no version row claims it",
    );
    assert.equal(catalog.entries.filter((entry) => entry.state === "emulated").length, 5);
  });

  test("a suite in a folder of the service's folder adds its scenarios and clients", async (t) => {
    const root = await repo(t);
    const nested = join(root, "tests/acceptance/fictional/more");
    await mkdir(nested);
    await writeFile(join(nested, "suite.toml"), 'required = ["read-things", "list-things"]\n\n[[client]]\n[client.versions]\n"Fictional.More" = "4.0.0"\n');
    const out = join(root, "out");
    await generate({ root, surfaces: join(root, "surfaces.json"), out });
    const catalog = JSON.parse(await readFile(join(out, "all.json"), "utf8")).records.fictional;
    assert.equal(catalog.acceptance.requiredScenarios, 4);
    assert.deepEqual(catalog.acceptance.clients, ["Fictional.Sdk 2.0.0", "Fictional.Other 3.0.0", "Fictional.More 4.0.0"]);
    assert.deepEqual(catalog.generatedFrom.slice(1), ["tests/acceptance/fictional/suite.toml", "tests/acceptance/fictional/more/suite.toml"]);
  });

  test("a matrix on a service folder's root page gives no coverage", async (t) => {
    const root = await mkdtemp(join(tmpdir(), "catalog-guide-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const folder = join(root, "docs/services/fictional");
    const out = join(root, "out");
    await mkdir(folder, { recursive: true });
    await writeFile(join(folder, "README.md"), DOC);

    await generate({ root, out });

    const bundle = JSON.parse(await readFile(join(out, "all.json"), "utf8"));
    assert.deepEqual(bundle.services, [{ id: "fictional", title: "Fictional" }]);
    assert.equal(bundle.records.fictional, undefined);
  });

  test("a service folder's tested-clients page gives its coverage, and its root page its title", async (t) => {
    const root = await mkdtemp(join(tmpdir(), "catalog-evidence-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const folder = join(root, "docs/services/fictional");
    const out = join(root, "out");
    await mkdir(folder, { recursive: true });
    await writeFile(join(folder, "README.md"), "# Fictional Service\n\nSee the tested-clients page for coverage.\n");
    await writeFile(join(folder, "clients.md"), DOC.replace(/^# .*$/m, "# Tested clients"));

    await generate({ root, out });

    const bundle = JSON.parse(await readFile(join(out, "all.json"), "utf8"));
    assert.deepEqual(bundle.services, [{ id: "fictional", title: "Fictional Service" }]);
    assert.equal(bundle.records.fictional.generatedFrom[0], "docs/services/fictional/clients.md");
    assert.ok(bundle.records.fictional.entries.some((entry) => entry.id === "read-things"));
  });

  test("a service folder's Operations page gives its operations, its tested-clients page its matrix, and its Connect a client guide its version", async (t) => {
    const root = await mkdtemp(join(tmpdir(), "catalog-operations-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const folder = join(root, "docs/services/fictional");
    const out = join(root, "out");
    await mkdir(folder, { recursive: true });
    const [top, matrix] = DOC.split("<!-- coverage-matrix:start -->");
    await writeFile(join(folder, "README.md"), "# Fictional Service\n");
    const version = "Emulates API version `v9.0` of Fictional.";
    await writeFile(join(folder, "operations.md"), top.replace(/^# .*$/m, "# Operations").replace(version, ""));
    await writeFile(join(folder, "connect.md"), `# Connect a client\n\n${version}\n`);
    await writeFile(join(folder, "clients.md"), `# Tested clients\n\n<!-- coverage-matrix:start -->${matrix}`);

    await generate({ root, out });

    const record = JSON.parse(await readFile(join(out, "all.json"), "utf8")).records.fictional;
    assert.deepEqual(record.generatedFrom, ["docs/services/fictional/clients.md", "docs/services/fictional/operations.md"]);
    const entry = (id) => record.entries.find((item) => item.id === id);
    assert.equal(entry("things.List")?.state, "emulated");
    assert.equal(entry("throttle-things")?.apiVersion, "v9.0");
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
  const STATES = {
    Supported: "emulated", "Not implemented": "discovered", Unsupported: "discovered",
    "✅": "emulated", "🟡": "discovered", "❌": "discovered", open: "discovered",
  };
  // Each generated matrix row, as [name, status], read from the page between the markers.
  const matrixRows = (markdown) => markdown.replace(/\r\n/g, "\n").split("<!-- coverage-matrix:start -->\n")[1].split("<!-- coverage-matrix:end -->")[0]
    .split("\n").slice(2).filter(Boolean).map((line) => line.split(/(?<!\\)\|/).slice(1, 3).map((cell) => cell.trim()));
  // A matrix row that names an operation of the operations matrix is read into that operation's
  // rows, so it has no coverage record of its own.
  const operationKey = (id) => id.split("@")[0].toLowerCase().replaceAll("_", "-");
  const readPage = async (path) => {
    const markdown = await readFile(join(repoRoot, path), "utf8");
    const parsed = parseDocument(markdown, {});
    const operations = new Set(parsed.entries.filter((entry) => "request" in entry && /^[A-Za-z]+_[A-Za-z]+/.test(entry.id)).map((entry) => operationKey(entry.id)));
    const rows = matrixRows(markdown).filter(([behavior]) => !operations.has(operationKey(behavior.replace(/`/g, ""))));
    return { rows, parsed, coverage: parsed.entries.filter((entry) => !("request" in entry)) };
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
    const page = await readPage("factory/fixtures/prompts/service-build/docs/services/resource-groups/clients.md");
    assertEveryRow(page);
    assert.deepEqual(page.coverage.map((entry) => entry.state), ["emulated", "discovered", "emulated", "emulated", "emulated", "emulated", "discovered", "discovered"]);
  });

  test("every row of the Microsoft Graph matrix becomes a record with its status", async () => {
    const page = await readPage("docs/services/graph/clients.md");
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
    const page = await readPage("docs/services/key-vault/clients.md");
    assertEveryRow(page);
    assert.equal(page.coverage.length, 52);
    assert.equal(page.coverage.filter((entry) => entry.state === "emulated").length, 33);
    const provided = page.coverage.filter((entry) => entry.reason?.startsWith("Provided by Microsoft Entra ID."));
    assert.deepEqual(provided.map((entry) => entry.name), ["POST /{tenant}/oauth2/v2.0/token", "GET /{tenant}/v2.0/.well-known/openid-configuration", "GET /{tenant}/.well-known/openid-configuration"]);
    const resourceManager = page.coverage.filter((entry) => entry.reason?.startsWith("Provided by Azure Resource Manager."));
    assert.deepEqual(resourceManager.map((entry) => entry.name), ["GET /metadata/endpoints", "ResourceGroups_CreateOrUpdate", "ResourceGroups_Get", "Subscriptions_List", "Tenants_List"]);
    assert.ok(page.coverage.every((entry) => !/answers 501.*(metadata\/endpoints|every request)/.test(entry.reason ?? "")));
    assert.ok(page.coverage.filter((entry) => entry.name.startsWith("ResourceGroups_")).every((entry) => !/answers `?501/.test(entry.reason ?? "")));
    assert.equal(page.coverage.find((entry) => entry.id === "vaults-list")?.state, "discovered");
  });

  test("the emitted Key Vault catalog lists each served vault operation once, on the control plane at 2026-05-15, and Resource Manager operations on the control plane", async (t) => {
    const out = await mkdtemp(join(tmpdir(), "catalog-vaults-"));
    t.after(() => rm(out, { recursive: true, force: true }));
    await generate({ root: repoRoot, out });
    const entries = JSON.parse(await readFile(join(out, "all.json"), "utf8")).records["key-vault"].entries;
    for (const operation of ["Vaults_CreateOrUpdate", "Vaults_Get", "Vaults_Delete"]) {
      const rows = entries.filter((entry) => operationKey(entry.id) === operationKey(operation));
      assert.deepEqual(rows.map((entry) => [entry.id, entry.surface, entry.apiVersion, entry.state]), [[operation, "control-plane", "2026-05-15", "emulated"]], operation);
    }
    const discovered = entries.filter((entry) => operationKey(entry.id) === "vaults-getdeleted");
    assert.deepEqual(discovered.map((entry) => [entry.surface, entry.state]), [["control-plane", "discovered"]]);
    for (const id of ["vaults-list", "resourcegroups-get", "subscriptions-list", "get-metadata-endpoints"]) {
      assert.equal(entries.find((entry) => entry.id === id)?.surface, "control-plane", id);
    }
  });

  test("the emitted Compute catalog puts the claims retry under sign-in and scale set operations on the control plane", async (t) => {
    const out = await mkdtemp(join(tmpdir(), "catalog-compute-"));
    t.after(() => rm(out, { recursive: true, force: true }));
    await generate({ root: repoRoot, out });
    const entries = JSON.parse(await readFile(join(out, "all.json"), "utf8")).records.compute.entries;
    const surface = (id) => entries.find((entry) => entry.id === id)?.surface;
    assert.equal(surface("compute-claims-retry"), "cross-cutting");
    assert.equal(surface("subscription-pages"), "control-plane");
    assert.equal(surface("update-tags-and-capacity"), "control-plane");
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
    assert.equal(vault.acceptance.requiredScenarios, 27);
    assert.equal(vault.acceptance.passedRecorded, 0);
    const pack = JSON.parse(await readFile(join(repoRoot, "tests/acceptance/key-vault/pack.json"), "utf8"));
    for (const id of required) {
      const rows = vault.entries.filter((entry) => entry.id === id || entry.id.startsWith(`${id}@`));
      const declared = pack.scenarios.find(({ case: item }) => item.id === id).case.api_version;
      assert.deepEqual(rows.map((entry) => entry.apiVersion), declared.split(",").map((value) => value.trim()), id);
      for (const row of rows) assert.equal(row.acceptance.result, "not-recorded", id);
    }
  });

  test("Key Vault's version filter shows Set Secret at each served version, with that version's source, and not at 7.1", async (t) => {
    const out = await mkdtemp(join(tmpdir(), "catalog-vault-filter-"));
    t.after(() => rm(out, { recursive: true, force: true }));
    await generate({ root: repoRoot, out });
    const { catalog } = validateCatalog(JSON.parse(await readFile(join(out, "all.json"), "utf8")).records["key-vault"]);
    const served = (version) => selectRows(catalog, { kind: "api", value: version }).filter((row) => row.request && row.state === "emulated");
    for (const version of ["7.4", "7.5", "2026-04-01"]) {
      const rows = served(version);
      assert.equal(rows.length, 12, version);
      const set = rows.find((row) => row.name === "SetSecret");
      assert.ok(set, version);
      assert.deepEqual(set.acceptance, { result: "not-recorded", clients: [] }, version);
      assert.ok(set.source.includes(`/stable/${version}/`) || set.source.includes(`/v${version.replace(/[.-]/g, "_")}/`), `${version}: ${set.source}`);
    }
    assert.deepEqual(served("7.1"), []);
  });
});
