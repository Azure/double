import assert from "node:assert/strict";
import test from "node:test";
import { products, snapshot } from "./refresh.mjs";

const card = (name, url) => `<div class="card"><h3>${name}</h3><a href="${url}">Product</a></div>`;

test("the public directory parser deduplicates categories and ignores navigation and pricing", async () => {
  const html = `<nav><a href="/irrelevant">Product</a></nav>${card("Azure A &amp; B", "/en-us/products/a/")}${card("Azure A &amp; B", "/en-us/products/a")}${card("Azure C", "/en-us/products/c")}`;
  const found = await products(html);
  assert.equal(found.length, 2);
  assert.deepEqual(found[0], {
    id: "https://azure.microsoft.com/en-us/products/a",
    name: "Azure A & B",
    source: "https://azure.microsoft.com/en-us/products/a",
  });
  assert.deepEqual(found, await products(html));
});

test("changed or incomplete product-card markup fails instead of silently shrinking the inventory", async () => {
  await assert.rejects(products("<h3>No product cards</h3>"), /no product cards/);
  await assert.rejects(products('<div class="card"><h3>Missing link</h3></div>'), /one Product link/);
  await assert.rejects(products(card("Valid", "/valid") + '<div class="card"><h4>Changed heading</h4><a href="/lost">Product</a></div>'), /no heading/);
  for (const href of ["", 'href=""', 'href=" "']) {
    await assert.rejects(products(`<div class="card"><h3>Missing destination</h3><a ${href}>Product</a></div>`), /no destination/);
  }
  const aliases = await products(card("A", "/a") + card("Different", "/a"));
  assert.equal(aliases.length, 1);
  assert.deepEqual(aliases[0].aliases, ["Different"]);
});

test("the documentation directory discovers omissions and reconciles aliases without counting categories", async () => {
  const html = '<section id="product-directory"><div data-bi-name="product-card"><a class="card-title" href="new/">Azure New</a></div></section>';
  const docs = await products(html, true);
  assert.equal(docs[0].id, "https://learn.microsoft.com/en-us/azure/new");
  await assert.rejects(products(html.replace('class="card-title"', ""), true), /no heading/);
  for (const href of ["", 'href=""', 'href=" "']) {
    await assert.rejects(products(html.replace('href="new/"', href), true), /no destination/);
  }
  const entries = [{ id: "https://example.com/a", name: "Azure A", source: "https://example.com/a" }];
  const additionalDocs = [
    { id: "https://example.com/docs/a", name: "A", source: "https://example.com/docs/a" },
    { id: "https://example.com/docs/renamed", name: "Renamed", source: "https://example.com/docs/renamed" },
    { id: "https://example.com/docs/category", name: "Category", source: "https://example.com/docs/category" },
  ];
  const mappings = {
    "https://example.com/docs/renamed": { id: entries[0].id, reason: "A renamed entry." },
    "https://example.com/docs/category": { exclude: "A collection, not a service." },
  };
  const inventory = snapshot(entries, [], "2026-12-12", "products", [...docs, ...additionalDocs], html, mappings);
  assert.equal(inventory.services.length, 2);
  assert.equal(inventory.documentation.count, 4);
  assert.equal(inventory.documentation.excluded.length, 1);
  assert.deepEqual(inventory.services[0].documentation, additionalDocs.slice(0, 2).map((entry) => entry.id));
  assert.equal(entries[0].documentation, undefined, "snapshot must not mutate the source entries");
  assert.throws(() => snapshot(entries, [], "2026-12-12", "", additionalDocs, "", { "https://example.com/docs/a": { id: "missing", reason: "Bad mapping." } }), /Invalid documentation mapping/);
});

test("the dated snapshot retains sourced additions and has deterministic ordering and provenance", () => {
  const entries = [{ id: "https://example.com/b", name: "B", source: "https://example.com/b" }];
  const extra = [{ id: "https://example.com/a", name: "A", source: "https://example.com/a", reason: "A separate documented service." }];
  const inventory = snapshot(entries, extra, "2026-12-12", "source HTML");
  assert.equal(inventory.directory.count, 1);
  assert.match(inventory.directory.sha256, /^[0-9a-f]{64}$/);
  assert.deepEqual(inventory.services.map((service) => service.name), ["A", "B"]);
  assert.deepEqual(inventory, snapshot(entries, extra, "2026-12-12", "source HTML"));
  assert.throws(() => snapshot(entries, entries, "2026-12-12", ""), /duplicates/);
  assert.throws(() => snapshot(entries, [], "2026-02-30", ""), /snapshot date/);
});
