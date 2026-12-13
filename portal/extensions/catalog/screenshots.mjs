// Writes the documentation screenshots of the service catalog into docs/images.
//
// Each picture is a real render of the built portal from the fixture server, using the real
// records the build generates. Run it from the portal folder with PORTAL_BROWSER
// set to a Chromium-based browser's executable:
//   node extensions/catalog/screenshots.mjs

import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { generate } from "./generate.mjs";
import { fileURLToPath } from "node:url";
import { launch, openPortal } from "../tests/harness.mjs";
import { DESCRIPTOR } from "../tests/catalog-samples.mjs";
import { installed } from "../tests/samples.mjs";

const out = fileURLToPath(new URL("../../../docs/images/", import.meta.url));
await mkdir(out, { recursive: true });

const cleanups = [];
const scope = { after: (fn) => cleanups.push(fn) };
const browser = await launch();

// Numbered markers are popovers, so they sit above the open drawer and take no part in layout.
async function annotate(page, selectors) {
  await page.evaluate((list) => {
    list.forEach((selector, index) => {
      const target = document.querySelector(selector);
      if (!target) throw new Error(`No element matches ${selector}`);
      const box = target.getBoundingClientRect();
      const marker = document.createElement("div");
      marker.setAttribute("popover", "manual");
      marker.setAttribute("aria-hidden", "true");
      marker.textContent = String(index + 1);
      marker.style.cssText = [
        "position:fixed", "inset:auto", "margin:0", "padding:0", "border:2px solid #ffffff",
        `left:${Math.max(2, box.left - 28)}px`, `top:${Math.max(2, box.top + Math.min(box.height, 24) / 2 - 11)}px`,
        "width:22px", "height:22px", "border-radius:50%", "box-sizing:border-box",
        "background:#a4262c", "color:#ffffff", "font:700 12px/18px 'Segoe UI',sans-serif",
        "text-align:center", "pointer-events:none",
      ].join(";");
      document.body.append(marker);
      marker.showPopover();
    });
  }, selectors);
}

// The real catalog, from the records this repository generates: Microsoft Graph, which has a
// record, and the sign-in authority, which has none yet.
const open = async (scheme) => {
  const { page } = await openPortal(browser, scope, { descriptor: installed(DESCRIPTOR), scheme, reducedMotion: "reduce", width: 1280, height: 900 });
  await page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click();
  await page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog?.open === true);
  await page.locator(".cat-service").first().waitFor();
  return page;
};
const shoot = async (page, name, callouts) => {
  await page.waitForTimeout(700);
  await annotate(page, callouts);
  await page.screenshot({ path: `${out}${name}.png` });
  console.log(`wrote docs/images/${name}.png`);
};

// A provider page in the operations-matrix layout, read from a copy of the real page excerpt the
// tests pin, shows the three things kept apart: built operations, discovered gaps, and no API version.
const workRoot = await mkdtemp(join(tmpdir(), "catalog-shots-"));
cleanups.push(() => rm(workRoot, { recursive: true, force: true }));
const fixtures = new URL("../tests/fixtures/", import.meta.url);
await mkdir(join(workRoot, "docs/providers/key-vault"), { recursive: true });
await copyFile(new URL("key-vault-page.md", fixtures), join(workRoot, "docs/providers/key-vault/README.md"));
await writeFile(join(workRoot, "own.json"), JSON.stringify({ services: [{ id: "key-vault", title: "Azure Key Vault", doc: "docs/providers/key-vault/README.md" }] }));
await generate({ root: workRoot, services: join(workRoot, "own.json"), surfaces: join(workRoot, "none.json"), out: join(workRoot, "out") });
const keyVaultBundle = JSON.parse(await readFile(join(workRoot, "out/all.json"), "utf8"));
const openKeyVault = async (scheme) => {
  const { page } = await openPortal(browser, scope, { descriptor: installed(DESCRIPTOR), scheme, reducedMotion: "reduce", width: 1280, height: 900,
    routes: { "GET /extensions/catalog/data/all.json": () => [200, keyVaultBundle] } });
  await page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click();
  await page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog?.open === true);
  await page.locator(".cat-service tr[data-id]").first().waitFor();
  return page;
};

try {
  // The version 2 view, from the hand-written fixture the tests read: the three columns, and the
  // details an icon links to.
  const v2 = JSON.parse(await readFile(new URL("../tests/fixtures/provider-record-v2.json", import.meta.url), "utf8"));
  const v2Bundle = { schema: 1, index: { schema: 1, services: [{ id: "example-secrets", title: "Example Secrets (illustrative)", file: "example-secrets.json" }] }, records: { "example-secrets": v2 } };
  for (const scheme of ["light", "dark"]) {
    const { page } = await openPortal(browser, scope, { descriptor: installed(DESCRIPTOR), scheme, reducedMotion: "reduce", width: 1280, height: 900,
      routes: { "GET /extensions/catalog/data/all.json": () => [200, v2Bundle] } });
    await page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click();
    await page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog?.open === true);
    await page.locator(".cat2 tr[data-id]").first().waitFor();
    await shoot(page, `portal-catalog-coverage-v2-${scheme}-1280`, [".cat2 .cat2-plane", ".cat2 .cat2-legend", ".cat2 section[data-concept='Service surfaces'] h4", ".cat2 section[data-concept='Service surfaces'] thead th:nth-child(2)", ".cat2 tr[data-id$='SetSecret'] .cat2-built .cat2-icon", ".cat2 tr[data-id$='Vaults_CreateOrUpdate'] a[href^='https://example.test/issues']"]);
    await page.evaluate(() => document.querySelectorAll("body > div[popover]").forEach((marker) => marker.remove()));
    await page.locator(".cat2 tr[data-id$='SetSecret'] .cat2-verified a.cat2-icon").first().click();
    await shoot(page, `portal-catalog-coverage-v2-details-${scheme}-1280`, [".cat2-detail[open] summary", ".cat2-detail[open] .cat2-evidence"]);
  }
  for (const scheme of ["light", "dark"]) {
    const vault = await openKeyVault(scheme);
    await shoot(vault, `portal-catalog-key-vault-${scheme}-1280`, ["[data-extension-slot='catalog/catalog'] fluent-button", ".cat-version", ".cat-count", ".cat-acceptance", ".cat-service section[data-surface] h4"]);
  }
  for (const scheme of ["light", "dark"]) {
    const graph = await open(scheme);
    await graph.locator("fluent-tab", { hasText: "Microsoft Graph" }).click();
    await graph.locator(".cat-service[data-title='Microsoft Graph'] tr[data-id]").first().waitFor();
    await shoot(graph, `portal-catalog-graph-${scheme}-1280`, ["[data-extension-slot='catalog/catalog'] fluent-button", ".cat-note", ".cat-version", "fluent-tablist", ".cat-count", ".cat-acceptance", ".cat-classified", ".cat-service section[data-surface] h4"]);
    const none = await open(scheme);
    await none.locator("fluent-tab", { hasText: "Entra" }).click();
    await none.locator(".cat-norecord").waitFor();
    await shoot(none, `portal-catalog-no-record-${scheme}-1280`, ["fluent-tablist", ".cat-norecord"]);
  }
} finally {
  for (const cleanup of cleanups.reverse()) await cleanup();
  await browser.close();
}