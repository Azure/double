import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const require = createRequire(new URL("../../portal/package.json", import.meta.url));
const { chromium } = require("playwright-core");
export const source = "https://azure.microsoft.com/en-us/products/";
export const documentationSource = "https://learn.microsoft.com/en-us/azure/";
const output = new URL("../../docs/services/azure-inventory.json", import.meta.url);
const supplemental = new URL("./supplemental.json", import.meta.url);

export async function products(html, documentation = false) {
  const browser = await chromium.launch({ executablePath: process.env.PORTAL_BROWSER });
  try {
    const context = await browser.newContext({ javaScriptEnabled: false, serviceWorkers: "block" });
    await context.route("**/*", (route) => route.abort());
    const page = await context.newPage();
    return await page.evaluate(({ html, documentation }) => {
      const document = new DOMParser().parseFromString(html, "text/html");
      const cards = [...document.querySelectorAll(documentation ? '#product-directory [data-bi-name="product-card"]' : ".card")]
        .filter((card) => documentation || card.querySelector("h3") || [...card.querySelectorAll("a")].some((link) => link.textContent.trim() === "Product"));
      if (!cards.length) throw new Error("The Azure directory contains no product cards.");
      const found = new Map();
      for (const card of cards) {
        const heading = card.querySelector(documentation ? "a.card-title" : "h3");
        if (!heading?.textContent.trim()) throw new Error("A product card has no heading.");
        const links = [...card.querySelectorAll("a")].filter((link) => documentation ? link.matches(".card-title") : link.textContent.trim() === "Product");
        if (links.length !== 1) throw new Error(`Expected one Product link for ${heading.textContent.trim()}.`);
        const href = links[0].getAttribute("href");
        if (!href?.trim()) throw new Error(`A product link has no destination: ${heading.textContent.trim()}.`);
        const url = new URL(href, documentation ? "https://learn.microsoft.com/en-us/azure/" : "https://azure.microsoft.com/en-us/products/");
        if (url.protocol !== "https:") throw new Error(`Not an HTTPS product: ${url.href}`);
        url.hash = "";
        url.search = "";
        url.pathname = url.pathname.replace(/\/+$/, "");
        const id = url.href;
        const name = heading.textContent.trim().replace(/\s+/g, " ");
        const names = found.get(id) ?? new Set();
        names.add(name);
        found.set(id, names);
      }
      return [...found].map(([id, names]) => {
        const [name, ...aliases] = [...names].sort();
        return { id, name, source: id, ...(aliases.length ? { aliases } : {}) };
      }).sort((a, b) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
    }, { html, documentation });
  } finally {
    await browser.close();
  }
}

export function snapshot(entries, additions, asOf, html, docs = [], docsHtml = "", mappings = {}) {
  const date = new Date(asOf);
  if (!/^\d{4}-\d{2}-\d{2}$/.test(asOf) || Number.isNaN(date.valueOf()) || date.toISOString().slice(0, 10) !== asOf) {
    throw new Error("The snapshot date must be YYYY-MM-DD.");
  }
  const services = new Map(structuredClone(entries).map((entry) => [entry.id, entry]));
  for (const entry of additions) {
    if (services.has(entry.id)) throw new Error(`A supplemental service duplicates ${entry.id}.`);
    services.set(entry.id, structuredClone(entry));
  }
  const nameKey = (name) => name.toLowerCase().replace(/\([^)]*\)/g, "").replace(/^(microsoft |azure )+/g, "").replace(/[^a-z0-9]/g, "");
  const names = new Map();
  for (const entry of services.values()) {
    for (const name of [entry.name, ...(entry.aliases ?? [])]) {
      const key = nameKey(name);
      if (names.has(key) && names.get(key) !== entry.id) throw new Error(`Ambiguous product name: ${name}.`);
      names.set(key, entry.id);
    }
  }
  for (const entry of docs) {
    const mapped = mappings[entry.id];
    if (mapped?.exclude) continue;
    const id = mapped?.id ?? (services.has(entry.id) ? entry.id : names.get(nameKey(entry.name)));
    if (mapped && (!mapped.reason || !services.has(id))) throw new Error(`Invalid documentation mapping for ${entry.id}.`);
    if (id) {
      const existing = services.get(id);
      existing.documentation = [...new Set([...(existing.documentation ?? []), entry.id])].sort();
    } else {
      services.set(entry.id, { ...entry, documentation: [entry.id], reason: "Listed separately in the Azure documentation product directory." });
    }
  }
  return {
    as_of: asOf,
    directory: { url: source, sha256: createHash("sha256").update(html).digest("hex"), count: entries.length },
    documentation: { url: documentationSource, sha256: createHash("sha256").update(docsHtml).digest("hex"), count: docs.length, excluded: docs.filter((entry) => mappings[entry.id]?.exclude).map((entry) => ({ id: entry.id, reason: mappings[entry.id].exclude })) },
    services: [...services.values()].sort((a, b) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0),
  };
}

async function main(args) {
  const flags = new Map();
  for (let i = 0; i < args.length; i += 2) {
    if (!["--html", "--docs-html", "--as-of"].includes(args[i]) || !args[i + 1] || flags.has(args[i])) {
      throw new Error("Usage: node factory/inventory/refresh.mjs [--html FILE --docs-html FILE] [--as-of YYYY-MM-DD]");
    }
    flags.set(args[i], args[i + 1]);
  }
  const response = flags.has("--html") ? null : await fetch(source, { signal: AbortSignal.timeout(60000) });
  if (response && !response.ok) throw new Error(`Azure directory returned HTTP ${response.status}.`);
  const html = flags.has("--html") ? await readFile(flags.get("--html"), "utf8") : await response.text();
  const entries = await products(html);
  if (entries.length < 100) throw new Error(`Only ${entries.length} Azure products found; inspect the source before updating.`);
  const additions = JSON.parse(await readFile(supplemental, "utf8"));
  const docsResponse = flags.has("--docs-html") ? null : await fetch(documentationSource, { signal: AbortSignal.timeout(60000) });
  if (docsResponse && !docsResponse.ok) throw new Error(`Azure documentation directory returned HTTP ${docsResponse.status}.`);
  const docsHtml = flags.has("--docs-html") ? await readFile(flags.get("--docs-html"), "utf8") : await docsResponse.text();
  const docs = await products(docsHtml, true);
  if (docs.length < 100) throw new Error(`Only ${docs.length} documentation products found; inspect the source before updating.`);
  const mappings = JSON.parse(await readFile(new URL("./documentation-mappings.json", import.meta.url), "utf8"));
  const inventory = snapshot(entries, additions, flags.get("--as-of") ?? new Date().toISOString().slice(0, 10), html, docs, docsHtml, mappings);
  await writeFile(output, `${JSON.stringify(inventory, null, 2)}\n`);
  console.log(`${inventory.services.length} known services as of ${inventory.as_of}: reconciled ${entries.length} directory products, ${docs.length} documentation entries, and ${additions.length} supplemental services.`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main(process.argv.slice(2)).catch((error) => { console.error(error.message); process.exitCode = 1; });
}
