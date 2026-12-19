// Checks the management pages with content in them, in each operating system theme: every control
// is reached by keyboard with a focus ring of at least 3:1 against what is next to it (WCAG 2.2
// SC 1.4.11 and 2.4.7), axe-core finds nothing after each interaction, and the scanner passes every page.

import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { contrast, readRing } from "../focus.mjs";
import { TENANT, resetDirectory, seed, startWithContent } from "./directory.mjs";
import { cli } from "./harness.mjs";
import { browserIn, openPage, press, settled } from "./pages.mjs";

const axeSource = createRequire(import.meta.url).resolve("axe-core/axe.min.js");
const PAGES = ["management.html", "directory.html", "faults.html", "flags.html"];
const COLLECTIONS = ["Users", "Groups", "Applications", "Service principals", "App role assignments", "Permission grants", "Subscriptions",
  "Tenant settings"];

// The seed tenant has no subscription, so one is added for the Subscriptions editor to open.
async function startWithSubscription(t) {
  const instance = await startWithContent(t);
  const document = await seed();
  document.subscriptions = [{ subscriptionId: "f0c2d8a4-6c1e-4a52-9a43-2a4b0d1c7e01", displayName: "Contoso Test" }];
  await resetDirectory(instance.portal, document);
  return instance;
}

// Presses Tab until focus leaves `within` (or the page), checking each focus ring, and returns the
// controls in `within` that focus never reached.
async function tabThrough(page, theme, file, within = "body") {
  const failures = [];
  for (let step = 0; step < 400; step += 1) {
    await page.keyboard.press("Tab");
    const inside = await page.evaluate((selector) => {
      const focused = document.activeElement;
      if (focused === document.body || !focused.closest(selector)) return false;
      focused.dataset.reached = "";
      return true;
    }, within);
    if (!inside) break;
    const ring = await page.evaluate(readRing);
    const where = `${theme} ${file} ${ring.label || await page.evaluate(() => document.activeElement.outerHTML.slice(0, 80))}`;
    if (ring.outline === "none") { failures.push(`${where}: no outline`); continue; }
    const width = await page.evaluate(() => parseFloat(getComputedStyle(document.activeElement).outlineWidth));
    if (width < 2) failures.push(`${where}: ${width}px outline`);
    if (ring.edges.length === 0) failures.push(`${where}: no edge in view`);
    for (const { edge, background } of ring.edges) {
      const ratio = contrast(ring.outline, background);
      if (ratio < 3) failures.push(`${where} ${edge}: ${ring.outline} on ${background} is ${ratio.toFixed(2)}:1`);
    }
  }
  const missed = await page.evaluate((selector) => [...document.querySelector(selector).querySelectorAll(
    "a[href], button, input:not([type=hidden]), select, textarea, summary, [tabindex]:not([tabindex='-1']), fluent-link[href], fluent-switch",
  )].filter((element) => !element.disabled && !element.closest("[inert]") && element.checkVisibility() && !("reached" in element.dataset))
    .map((element) => element.outerHTML.slice(0, 100)), within);
  return [...failures, ...missed.map((html) => `${theme} ${file}: never reached ${html}`)];
}

test("keyboard_reaches_every_control_with_a_visible_ring", async (t) => {
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const instance = await startWithSubscription(t);
      const context = await browserIn(t, theme);
      const failures = [];
      for (const file of PAGES) {
        const { page } = await openPage(t, instance.portal, file, context);
        failures.push(...await tabThrough(page, theme, file));
        await page.close();
      }
      const { page } = await openPage(t, instance.portal, "directory.html", context);
      for (const collection of COLLECTIONS) {
        await page.getByLabel("Collection", { exact: true }).selectOption({ label: collection });
        await settled(page);
        await press(page, page.getByRole("button", { name: /^Edit / }).first());
        failures.push(...await tabThrough(page, theme, `directory.html ${collection} editor`, "#editor"));
      }
      assert.deepEqual(failures, []);
    });
  }
});

// What `main` shows: its text and the controls in it, and whether it is still the element the page
// script filled in.
function shown(page) {
  return page.evaluate(() => {
    const main = document.querySelector("main");
    return {
      kept: main.dataset.probe === "kept",
      text: main.innerText,
      controls: main.querySelectorAll("a[href], button, input, select, textarea").length,
    };
  });
}

// The first request the page sends within a second, or null when it sends none.
function nextRequest(page) {
  return page.waitForRequest(() => true, { timeout: 1000 })
    .then((request) => `${request.method()} ${request.url()}`, () => null);
}

// The skip link (WCAG 2.2 SC 2.4.1) moves focus past the navigation and leaves the page as it is,
// and Back from it returns to the same page as it is, with no request.
test("skip_link_keeps_what_the_page_shows", async (t) => {
  const instance = await startWithSubscription(t);
  const context = await browserIn(t);
  for (const file of [...PAGES, `directory.html?tenant=${TENANT}&collection=users`]) {
    const { page } = await openPage(t, instance.portal, file, context);
    await page.evaluate(() => { document.querySelector("main").dataset.probe = "kept"; });
    const before = await shown(page);
    assert.ok(before.controls > 0, file);

    await page.keyboard.press("Tab");
    assert.equal(await page.evaluate(() => document.activeElement.textContent.trim()), "Skip to content", file);
    const skipped = nextRequest(page);
    await page.keyboard.press("Enter");
    assert.equal(await skipped, null, `${file}: the skip link sent a request`);
    assert.equal(await page.evaluate(() => document.activeElement.localName), "main", file);
    assert.deepEqual(await shown(page), before, `${file} after the skip link`);

    const back = nextRequest(page);
    await page.goBack();
    assert.equal(await back, null, `${file}: Back sent a request`);
    assert.equal(await page.evaluate(() => location.hash), "", file);
    assert.deepEqual(await shown(page), before, `${file} after Back`);
    await page.close();
  }
});

async function axe(page, where) {
  await page.addScriptTag({ path: axeSource });
  const { violations } = await page.evaluate(() => window.axe.run(document));
  return violations.map(({ id, nodes }) => `${where}: ${id} at ${nodes.map((node) => node.target.join(" ")).join(", ")}`);
}

test("axe_finds_nothing_after_each_interaction", async (t) => {
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const instance = await startWithSubscription(t);
      const context = await browserIn(t, theme);
      const found = [];
      const management = (await openPage(t, instance.portal, "management.html", context)).page;
      for (const [command, fill] of [
        ["azure-double tenant list", {}],
        ["azure-double tenant show", { tenant: "96105bea-7666-4165-8e4e-220407addb9b" }],
        ["azure-double fault show", { name: "missing" }],
      ]) {
        const form = management.locator(`form[data-command="${command}"]`);
        for (const [name, value] of Object.entries(fill)) await form.locator(`[name="${name}"]`).fill(value);
        await press(management, form.locator("button[type=submit]"));
      }
      found.push(...await axe(management, `${theme} management.html with results`));
      const directory = (await openPage(t, instance.portal, "directory.html", context)).page;
      for (const collection of COLLECTIONS) {
        await directory.getByLabel("Collection", { exact: true }).selectOption({ label: collection });
        await settled(directory);
        await press(directory, directory.getByRole("button", { name: /^Edit / }).first());
        found.push(...await axe(directory, `${theme} directory.html ${collection} editor`));
      }
      await press(directory, directory.getByRole("button", { name: "Delete tenant" }));
      found.push(...await axe(directory, `${theme} directory.html after a delete`));
      const faults = (await openPage(t, instance.portal, "faults.html", context)).page;
      found.push(...await axe(faults, `${theme} faults.html`));
      const flags = (await openPage(t, instance.portal, "flags.html", context)).page;
      const toggle = flags.getByRole("switch", { name: "test", exact: true });
      await press(flags, toggle);
      found.push(...await axe(flags, `${theme} flags.html after a change`));
      // The command line changes the flag, so the page's next change is at an old version and refused.
      const set = await cli(["flag", "set", "--name", "test", "--on", "false"], instance.portal);
      assert.equal(set.code, 0, set.stderr);
      await press(flags, toggle);
      found.push(...await axe(flags, `${theme} flags.html after a refused change`));
      assert.deepEqual(found, []);
    });
  }
});

test("ai_scan_passes_pages_with_content", async (t) => {
  const instance = await startWithSubscription(t);
  const { scan } = await import("../../ai-scan.mjs");
  const report = await scan(new URL("../../ai-scan-report/with-content/", import.meta.url), {
    origin: instance.portal,
  });
  const editors = (await seed()).users.map(({ id }) =>
    `/directory.html?${new URLSearchParams({ tenant: TENANT, collection: "users", id })}`);
  assert.deepEqual(report.errors, []);
  for (const [theme, results] of Object.entries(report.themes)) {
    for (const path of [...PAGES.map((file) => `/${file}`), ...editors]) {
      const result = results.find((entry) => entry.path === path);
      assert.equal(result?.succeeded, true, `${theme} ${path}`);
      assert.deepEqual(result.violations, [], `${theme} ${path}`);
    }
  }
});
