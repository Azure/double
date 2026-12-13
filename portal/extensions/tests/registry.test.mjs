import assert from "node:assert/strict";
import { test } from "node:test";
import { createRegistry, rankMatch, runSearch } from "../registry.js";
import { GOLDEN } from "./samples.mjs";

// The golden descriptor lists two providers, `sample` and `other`, as the server emits them.
const sample = GOLDEN;

test("an empty descriptor contributes nothing", () => {
  const registry = createRegistry({ extensions: [] });
  assert.deepEqual(registry.headerActions, []);
  assert.deepEqual(registry.blades, []);
  assert.deepEqual(registry.searchProviders, []);
  assert.deepEqual(registry.problems, []);
});

test("a missing descriptor contributes nothing and is not a failure", () => {
  for (const descriptor of [undefined, null, {}, { extensions: "none" }]) {
    const registry = createRegistry(descriptor);
    assert.deepEqual(registry.headerActions, []);
    assert.deepEqual(registry.searchProviders, []);
  }
});

test("each listed provider contributes its parts, in listing order", () => {
  const registry = createRegistry(sample);
  assert.deepEqual(registry.problems, []);
  assert.deepEqual(registry.headerActions.map((a) => `${a.provider}/${a.id}`), ["sample/inbox"]);
  assert.deepEqual(registry.blades.map((b) => `${b.provider}/${b.id}`), ["sample/tags", "sample/rules", "other/access"]);
  assert.deepEqual(registry.searchProviders.map((s) => `${s.provider}/${s.id}`), ["sample/names", "other/people"]);
});

test("a shared blade applies to every resource type and a typed blade only to its type", () => {
  const registry = createRegistry(sample);
  const names = (type) => registry.bladesFor(type).map((b) => b.id);
  assert.deepEqual(names("Microsoft.KeyVault/vaults"), ["tags", "access", "rules"]);
  assert.deepEqual(names("microsoft.keyvault/VAULTS"), ["tags", "access", "rules"]);
  assert.deepEqual(names("Microsoft.Storage/storageAccounts"), ["tags", "access"]);
  assert.deepEqual(names(undefined), ["tags", "access"]);
});

test("a provider contributes at most one header action", () => {
  const registry = createRegistry({
    extensions: [{
      provider: "sample",
      headerAction: { id: "inbox", label: "Inbox", module: "./extensions/sample/inbox.js" },
      headerActions: [{ id: "second", label: "Second", module: "./extensions/sample/second.js" }],
    }],
  });
  assert.deepEqual(registry.headerActions.map((a) => a.id), ["inbox"]);
  assert.equal(registry.problems.length, 1);
  assert.match(registry.problems[0], /header action/);
});

test("a module outside the provider's own folder is refused", () => {
  const bad = ["../other/x.js", "./extensions/other/x.js", "https://example.invalid/x.js", "//example.invalid/x.js", "./extensions/sample/../other/x.js", "./extensions/sample/x.js?a=1"];
  for (const module of bad) {
    const registry = createRegistry({ extensions: [{ provider: "sample", headerAction: { id: "a", label: "A", module } }] });
    assert.deepEqual(registry.headerActions, [], module);
    assert.equal(registry.problems.length, 1, module);
  }
});

test("a duplicate blade id in one provider keeps the first", () => {
  const blade = (title) => ({ id: "tags", title, summary: "s", appliesTo: "all", module: "./extensions/sample/tags.js" });
  const registry = createRegistry({ extensions: [{ provider: "sample", blades: [blade("First"), blade("Second")] }] });
  assert.deepEqual(registry.blades.map((b) => b.title), ["First"]);
  assert.equal(registry.problems.length, 1);
});

test("a module that is not a script is refused, and the provider's other parts still apply", () => {
  const registry = createRegistry({
    extensions: [{
      provider: "sample",
      headerAction: { id: "inbox", label: "Inbox", module: "./extensions/sample/inbox.css" },
      blades: [
        { id: "tags", title: "Tags", summary: "s", appliesTo: "all", module: "./extensions/sample/data.json" },
        { id: "rules", title: "Rules", summary: "s", appliesTo: "all", module: "./extensions/sample/rules.js" },
        { id: "more", title: "More", summary: "s", appliesTo: "all", module: "./extensions/sample/more.mjs" },
        { id: "map", title: "Map", summary: "s", appliesTo: "all", module: "./extensions/sample/rules.js.map" },
      ],
      search: [{ id: "names", scope: "Resources", label: "Names", module: "./extensions/sample/names" }],
    }],
  });
  assert.deepEqual(registry.headerActions, []);
  assert.deepEqual(registry.blades.map((b) => b.id), ["rules", "more"]);
  assert.deepEqual(registry.searchProviders, []);
  assert.equal(registry.problems.length, 4);
  for (const problem of registry.problems) assert.match(problem, /script/);
});

test("the providers the server refused are kept, as text, for the portal to explain", () => {
  const registry = createRegistry({
    extensions: [],
    refused: [
      { provider: "mail", problem: "mail: the module \"x.css\" must be a script" },
      { provider: "Bad Name", problem: "the provider name must be a lowercase word" },
      { provider: 42, problem: "not a provider" },
      { provider: "no-problem" },
      null,
      "text",
    ],
  });
  assert.deepEqual(registry.refused, [
    { provider: "mail", problem: "mail: the module \"x.css\" must be a script" },
    { provider: "Bad Name", problem: "the provider name must be a lowercase word" },
  ]);
  for (const descriptor of [undefined, {}, { extensions: [], refused: "none" }]) {
    assert.deepEqual(createRegistry(descriptor).refused, []);
  }
});

test("an exact match ranks before a prefix, a word prefix, and a substring", () => {
  const rank = (title) => rankMatch("vault", { title });
  const order = [rank("vault"), rank("Vault"), rank("vaults-prod"), rank("my vault"), rank("myvault")];
  assert.equal(order[0], order[1], "case does not matter");
  assert.ok(order[1] < order[2], "exact before prefix");
  assert.ok(order[2] < order[3], "prefix before word prefix");
  assert.ok(order[3] < order[4], "word prefix before substring");
  assert.equal(rankMatch("vault", { title: "storage" }), null);
});

test("a match in the subtitle or a keyword ranks below any match in the title", () => {
  const title = rankMatch("alex", { title: "Mail from alexander" });
  const subtitle = rankMatch("alex", { title: "Account", subtitle: "alex@contoso.example" });
  const keyword = rankMatch("alex", { title: "Account", keywords: ["alex"] });
  assert.ok(title < subtitle);
  assert.ok(subtitle <= keyword);
});

test("an empty query matches nothing", () => {
  assert.equal(rankMatch("", { title: "vault" }), null);
  assert.equal(rankMatch("   ", { title: "vault" }), null);
});

function modules(table, calls = []) {
  return async (provider) => {
    calls.push(`${provider.provider}/${provider.id}`);
    const run = table[`${provider.provider}/${provider.id}`];
    if (!run) throw new Error(`no module for ${provider.provider}/${provider.id}`);
    return { search: run };
  };
}

test("a search returns the results of two providers, grouped by scope, exact match first", async () => {
  const registry = createRegistry(sample);
  const load = modules({
    "sample/names": async () => [
      { id: "r1", title: "contoso-vault-prod", href: "#r1" },
      { id: "r2", title: "contoso", href: "#r2" },
    ],
    "other/people": async () => [
      { id: "u1", title: "Contoso Admin", subtitle: "admin@contoso.example", href: "#u1" },
    ],
  });
  const result = await runSearch(registry, "contoso", { load });
  assert.deepEqual(result.errors, []);
  assert.deepEqual(result.groups.map((g) => g.scope), ["Resources", "Users"]);
  assert.deepEqual(result.groups[0].results.map((r) => r.id), ["r2", "r1"], "exact match before prefix inside a scope");
  assert.equal(result.groups[0].results[0].provider, "sample");
  assert.equal(result.groups[1].results[0].provider, "other");
});

test("the group with the best match comes first, whatever the registration order", async () => {
  const registry = createRegistry(sample);
  const load = modules({
    "sample/names": async () => [{ id: "r1", title: "the contoso account", href: "#r1" }],
    "other/people": async () => [{ id: "u1", title: "contoso", href: "#u1" }],
  });
  const result = await runSearch(registry, "contoso", { load });
  assert.deepEqual(result.groups.map((g) => g.scope), ["Users", "Resources"]);
});

test("results that do not match the query are dropped unless the provider matched them itself", async () => {
  const registry = createRegistry(sample);
  const load = modules({
    "sample/names": async () => [
      { id: "r1", title: "unrelated", href: "#r1" },
      { id: "r2", title: "also unrelated", matched: true, href: "#r2" },
    ],
    "other/people": async () => [],
  });
  const result = await runSearch(registry, "vault", { load });
  assert.deepEqual(result.groups.map((g) => g.results.map((r) => r.id)), [["r2"]]);
});

test("a provider that fails is reported and the other provider's results still return", async () => {
  const registry = createRegistry(sample);
  const load = modules({
    "sample/names": async () => { throw new Error("names are unavailable"); },
    "other/people": async () => [{ id: "u1", title: "contoso", href: "#u1" }],
  });
  const result = await runSearch(registry, "contoso", { load });
  assert.deepEqual(result.groups.map((g) => g.scope), ["Users"]);
  assert.deepEqual(result.errors.map((e) => [e.provider, e.id, e.message]), [["sample", "names", "names are unavailable"]]);
});

test("a malformed result is skipped and neither hides the provider's other results nor another provider's", async () => {
  const registry = createRegistry(sample);
  const load = modules({
    "sample/names": async () => [
      { id: "bad", title: "unrelated", keywords: "contoso vault", href: "#bad" },
      { id: "worse", title: 42, href: "#worse" },
      null,
      { id: "r1", title: "contoso vault", href: "#r1" },
    ],
    "other/people": async () => [{ id: "u1", title: "contoso", href: "#u1" }],
  });
  const result = await runSearch(registry, "contoso", { load });
  assert.deepEqual(result.errors, []);
  assert.deepEqual(result.groups.map((g) => [g.scope, g.results.map((r) => r.id)]), [["Users", ["u1"]], ["Resources", ["r1"]]]);
});

test("a provider that is not in the descriptor is never loaded and contributes nothing", async () => {
  const registry = createRegistry({ extensions: [sample.extensions[1]] });
  const calls = [];
  const load = modules({
    "sample/names": async () => [{ id: "r1", title: "contoso", href: "#r1" }],
    "other/people": async () => [{ id: "u1", title: "contoso", href: "#u1" }],
  }, calls);
  const result = await runSearch(registry, "contoso", { load });
  assert.deepEqual(calls, ["other/people"]);
  assert.deepEqual(result.groups.map((g) => g.scope), ["Users"]);
});

test("a search with no providers or no query returns no groups", async () => {
  const none = await runSearch(createRegistry({ extensions: [] }), "contoso", { load: modules({}) });
  assert.deepEqual(none.groups, []);
  const blank = await runSearch(createRegistry(sample), "  ", { load: modules({}) });
  assert.deepEqual(blank.groups, []);
});

test("a search stops waiting for a provider that is too slow", async () => {
  const registry = createRegistry(sample);
  const load = modules({
    "sample/names": () => new Promise(() => {}),
    "other/people": async () => [{ id: "u1", title: "contoso", href: "#u1" }],
  });
  const result = await runSearch(registry, "contoso", { load, timeoutMs: 20 });
  assert.deepEqual(result.groups.map((g) => g.scope), ["Users"]);
  assert.equal(result.errors.length, 1);
  assert.match(result.errors[0].message, /did not answer/);
});

test("the limit caps the results of each scope", async () => {
  const registry = createRegistry({ extensions: [sample.extensions[0]] });
  const load = modules({
    "sample/names": async () => Array.from({ length: 12 }, (_, i) => ({ id: `r${i}`, title: `contoso ${i}`, href: `#r${i}` })),
  });
  const result = await runSearch(registry, "contoso", { load, limit: 5 });
  assert.equal(result.groups[0].results.length, 5);
  assert.equal(result.groups[0].total, 12);
});

test("the descriptor the server emits for the installed providers is accepted whole", async () => {
  // The same file is the expected output of the Rust registry's descriptor, so the two sides
  // cannot drift apart without a test failing.
  const registry = createRegistry(GOLDEN);
  assert.deepEqual(registry.problems, []);
  assert.deepEqual(registry.refused, []);
  assert.deepEqual(registry.providers.map((provider) => provider.provider), ["sample", "other"]);
  assert.deepEqual(registry.headerActions.map((action) => `${action.provider}/${action.id}`), ["sample/inbox"]);
  assert.deepEqual(registry.bladesFor("Microsoft.KeyVault/vaults").map((blade) => `${blade.provider}/${blade.id}`), ["sample/tags", "other/access", "sample/rules"]);
  assert.deepEqual(registry.searchProviders.map((search) => `${search.provider}/${search.id}`), ["sample/names", "other/people"]);
});

test("a page is listed with its provider, title, summary and module, in listing order", () => {
  const registry = createRegistry(GOLDEN);
  assert.deepEqual(registry.pages, [{
    provider: "sample",
    id: "board",
    title: "Board",
    summary: "Every task on the board, in one list, with the controls that filter it.",
    module: "./extensions/sample/board.js",
  }]);
});

test("a page needs a title, a summary, a script of its own folder and an id that no page of the provider uses", () => {
  const page = (id, extra) => ({ id, title: "Board", summary: "Every task.", module: "./extensions/sample/board.js", ...extra });
  const registry = createRegistry({
    extensions: [{
      provider: "sample",
      pages: [
        page("board"),
        page("no-title", { title: " " }),
        page("no-summary", { summary: "" }),
        page("css", { module: "./extensions/sample/board.css" }),
        page("away", { module: "./extensions/other/board.js" }),
        page("board", { title: "Again" }),
        page("Bad Id"),
        page("more"),
      ],
    }],
  });
  assert.deepEqual(registry.pages.map((entry) => entry.id), ["board", "more"]);
  assert.equal(registry.pages[0].title, "Board", "the first declaration of an id applies");
  assert.equal(registry.problems.length, 6);
});

test("a page may use the id of a blade because each kind has its own ids", () => {
  const registry = createRegistry({
    extensions: [{
      provider: "sample",
      blades: [{ id: "tags", title: "Tags", summary: "s", appliesTo: "all", module: "./extensions/sample/tags.js" }],
      pages: [{ id: "tags", title: "Tags", summary: "Every tag.", module: "./extensions/sample/tags.js" }],
    }],
  });
  assert.deepEqual(registry.problems, []);
  assert.equal(registry.blades.length, 1);
  assert.equal(registry.pages.length, 1);
});

test("a descriptor that lists no pages, or a provider that is not listed, contributes no page", () => {
  assert.deepEqual(createRegistry({ extensions: [{ provider: "sample" }] }).pages, []);
  assert.deepEqual(createRegistry({ extensions: [], refused: [{ provider: "sample", problem: "sample: refused" }] }).pages, []);
  assert.deepEqual(createRegistry(undefined).pages, []);
});
