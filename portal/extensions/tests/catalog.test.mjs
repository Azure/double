// Behavior of the service catalog in a real browser: what a person sees when they open it from the
// portal's header, how the version choice changes the rows, and what happens when a record or a
// whole file is wrong. Each test opens the built portal from the fixture server with the catalog
// provider installed and drives it with the keyboard and pointer.
//
//   node --test --test-concurrency=1 extensions/tests/catalog.test.mjs   (PORTAL_BROWSER set)

import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { SCHEMES, WAIT, axeViolations, contrastOf, launch, openPortal } from "./harness.mjs";
import { DESCRIPTOR, GAMMA, catalogRoutes } from "./catalog-samples.mjs";
import { installed } from "./samples.mjs";
import { pick, selectedText } from "./dropdown.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const catalogOptions = (extra = {}) => ({ descriptor: installed(DESCRIPTOR), routes: catalogRoutes(extra.files), ...extra.open });

async function openCatalog(t, extra = {}) {
  const opened = await openPortal(browser, t, catalogOptions(extra));
  await opened.page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click();
  await opened.page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog?.open === true, undefined, { timeout: WAIT });
  await opened.page.locator(".cat-service").first().waitFor();
  return opened;
}

const drawer = (page) => page.locator("fluent-drawer[data-surface=catalog]");
const rowIds = (page) => page.locator(".cat-service:not([hidden]) tr[data-id]").evaluateAll((rows) => rows.map((row) => row.dataset.id));
const chooseVersion = (page, text) => pick(page.locator(".cat-version"), text);
const openService = async (page, title) => {
  await page.locator("fluent-tab", { hasText: title }).click();
  await page.locator(`.cat-service[data-title='${title}']`).waitFor();
};

describe("opening the catalog", () => {
  test("a header action opens a panel with a title, one explanation, and the experimental notice", async (t) => {
    const { page, errors } = await openCatalog(t);
    assert.equal(await page.locator("header [data-extension-slot='catalog/catalog'] fluent-button").innerText(), "Service catalog");
    assert.equal(await drawer(page).locator("h2").innerText(), "Service catalog");
    assert.equal(await drawer(page).locator("p.cat-lede").count(), 1);
    assert.match(await drawer(page).locator("p.cat-lede").innerText(), /Fully emulated.*Served, no client result recorded.*Discovered, not yet covered/s);
    assert.match(await drawer(page).locator(".cat-note").innerText(), /Experimental.*not for production/is);
    assert.match(await page.locator("body").innerText(), /For development and testing only/);
    assert.deepEqual(errors, []);
  });

  test("the version drop-down defaults to the latest API version", async (t) => {
    const { page } = await openCatalog(t);
    assert.equal(await page.locator(".cat-version").evaluate((element) => element.value), "api:2025-06");
    assert.equal(await selectedText(page.locator(".cat-version")), "API version 2025-06 (latest)");
    assert.equal(await page.getByRole("combobox", { name: "API or SDK version" }).count(), 1);
  });

  test("the services are listed, each with its name, and one with no record says so", async (t) => {
    const { page } = await openCatalog(t);
    assert.deepEqual(await page.locator("fluent-tab").allInnerTexts(), ["Alpha Store", "Beta Topic", "Gamma Queue"]);
    await openService(page, "Beta Topic");
    assert.match(await page.locator(".cat-service[data-title='Beta Topic']").innerText(), /No catalog record yet/);
    assert.equal(await page.locator(".cat-service[data-title='Beta Topic'] tr").count(), 0);
  });

  test("the five surfaces are headings, in order, whether or not they have rows", async (t) => {
    const { page } = await openCatalog(t);
    assert.deepEqual(await page.locator(".cat-service[data-title='Alpha Store'] h4").allInnerTexts(), [
      "Control plane", "Data plane operations and behavior", "Observable side effects",
      "Simulated external triggers", "Cross-cutting interactions",
    ]);
    assert.match(await page.locator(".cat-service[data-title='Alpha Store'] section[data-surface='control-plane']").innerText(), /Nothing in this group applies to the selected version/);
  });
});

describe("choosing a version", () => {
  test("choosing another API version changes the rows", async (t) => {
    const { page } = await openCatalog(t);
    assert.deepEqual(await rowIds(page), ["widget-v2", "widget-v2-labels"]);
    await chooseVersion(page, "API version 2024-01");
    assert.deepEqual(await rowIds(page), ["create-store", "list-widgets", "create-widget", "widget-mail", "widget-timer"].sort((a, b) => order.indexOf(a) - order.indexOf(b)));
  });

  test("choosing an SDK version shows what that client was accepted on", async (t) => {
    const { page } = await openCatalog(t);
    await chooseVersion(page, "SDK Alpha.Client 3.1.0");
    const emulated = await page.locator(".cat-service:not([hidden]) tr[data-state='emulated']").evaluateAll((rows) => rows.map((row) => row.dataset.id));
    assert.deepEqual(emulated.sort(), ["create-widget", "list-widgets"]);
  });
});

// The order rows appear in under their headings: by surface, then in the record's order.
const order = ["create-store", "list-widgets", "create-widget", "widget-mail", "widget-timer", "metrics"];

describe("counts", () => {
  test("coverage counts and released-client acceptance are separate and never added together", async (t) => {
    const { page } = await openCatalog(t);
    await chooseVersion(page, "API version 2024-01");
    const service = page.locator(".cat-service[data-title='Alpha Store']");
    assert.equal(await service.locator(".cat-count[data-state='emulated']").innerText(), "Fully emulated: 2");
    assert.equal(await service.locator(".cat-count[data-state='served']").innerText(), "Served, no client result recorded: 1");
    assert.equal(await service.locator(".cat-count[data-state='discovered']").innerText(), "Discovered, not yet covered: 2");
    const acceptance = await service.locator(".cat-acceptance").innerText();
    assert.match(acceptance, /Released-client acceptance/);
    assert.match(acceptance, /2 of 5 required scenarios/);
    assert.match(acceptance, /Alpha\.Client 3\.1\.0/);
    assert.equal(await service.locator(".cat-counts .cat-acceptance").count(), 0, "acceptance sits outside the coverage counts");
    assert.doesNotMatch(await service.locator(".cat-counts").innerText(), /acceptance|required/i);
  });

  test("a row shows its state in words, with its source as a link", async (t) => {
    const { page } = await openCatalog(t);
    await chooseVersion(page, "API version 2024-01");
    const row = page.locator("tr[data-id='widget-mail']");
    assert.match(await row.innerText(), /Discovered, not yet covered/);
    assert.match(await row.innerText(), /Needs a fake mail system/);
    const emulated = page.locator("tr[data-id='list-widgets']");
    assert.match(await emulated.innerText(), /Fully emulated/);
    assert.equal(await emulated.locator(".cat-state").getAttribute("data-state"), "emulated");
    assert.equal(await emulated.locator("a").getAttribute("href"), "https://example.test/docs/list-widgets");
    assert.equal(await emulated.locator("a").getAttribute("rel"), "noopener noreferrer");
  });
});

describe("when something is wrong", () => {
  test("a malformed record is skipped and reported on the page, and the rest of the service shows", async (t) => {
    const { page } = await openCatalog(t);
    await openService(page, "Gamma Queue");
    assert.match(await page.locator(".cat-service[data-title='Gamma Queue']").innerText(), /No rows match the selected version/);
    await chooseVersion(page, "API version 2024-01");
    const service = page.locator(".cat-service[data-title='Gamma Queue']");
    assert.deepEqual(await service.locator("tr[data-id]").evaluateAll((rows) => rows.map((row) => row.dataset.id)), ["send"]);
    const report = await service.locator(".cat-skipped").innerText();
    assert.match(report, /5 records were skipped/);
    assert.match(report, /broken-state/);
    assert.match(report, /state/i);
  });

  test("a file that cannot be read shows an explanation for that service only", async (t) => {
    const { page } = await openCatalog(t, { files: { "gamma.json": () => [500, { error: "boom" }] } });
    await openService(page, "Gamma Queue");
    assert.match(await page.locator(".cat-service[data-title='Gamma Queue'] [role=alert]").innerText(), /could not be read/i);
    await openService(page, "Alpha Store");
    assert.ok((await rowIds(page)).length > 0);
  });

  test("a file that is not a catalog shows an explanation for that service only", async (t) => {
    const { page } = await openCatalog(t, { files: { "gamma.json": { schema: 9, entries: [] } } });
    await openService(page, "Gamma Queue");
    assert.match(await page.locator(".cat-service[data-title='Gamma Queue'] [role=alert]").innerText(), /schema/i);
  });

  test("an index that cannot be read says so, and the rest of the portal still works", async (t) => {
    const opened = await openPortal(browser, t, catalogOptions({ files: { "index.json": () => [500, { error: "boom" }] } }));
    const { page } = opened;
    await page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click();
    await page.locator(".cat-error").waitFor();
    assert.match(await page.locator(".cat-error").innerText(), /catalog could not be read/i);
    await page.keyboard.press("Escape");
    await page.getByRole("navigation", { name: "Home" }).waitFor();
  });

  test("an index with no services explains what to do", async (t) => {
    const { page } = await openPortal(browser, t, catalogOptions({ files: { "index.json": { schema: 1, services: [] } } }))
      .then(async (opened) => { await opened.page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click(); return opened; });
    await page.locator(".cat-empty").waitFor();
    assert.match(await page.locator(".cat-empty").innerText(), /No services are registered/);
  });

  test("when the catalog's script is missing the header says it is unavailable and the portal works", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed({ ...DESCRIPTOR, headerAction: { ...DESCRIPTOR.headerAction, module: "./extensions/catalog/absent.js" } }) });
    assert.match(await page.locator("header .ext-unavailable").innerText(), /Service catalog is unavailable/);
    await page.getByRole("navigation", { name: "Home" }).waitFor();
  });
});

describe("where the surfaces came from", () => {
  test("a service whose surfaces the catalog's own rules placed says so, and one the factory placed does not", async (t) => {
    const { page } = await openCatalog(t);
    const alpha = page.locator(".cat-service[data-title='Alpha Store']");
    assert.match(await alpha.locator(".cat-classified").innerText(), /classified by hand/i);
    await openService(page, "Gamma Queue");
    assert.equal(await page.locator(".cat-service[data-title='Gamma Queue'] .cat-classified").count(), 0);
  });

  test("a surface the record calls not applicable, or discovered and not covered, shows its reason instead of an empty note", async (t) => {
    const { page } = await openCatalog(t);
    await openService(page, "Gamma Queue");
    const gamma = page.locator(".cat-service[data-title='Gamma Queue']");
    assert.match(await gamma.locator("section[data-surface='side-effect']").innerText(), /Not applicable to this service: Sending a message calls no system outside Azure\./);
    assert.match(await gamma.locator("section[data-surface='external-trigger']").innerText(), /Discovered, not yet covered: A dead-letter timer is known but not modeled\./);
    assert.doesNotMatch(await gamma.locator("section[data-surface='side-effect']").innerText(), /does not say whether/);
    assert.match(await gamma.locator("section[data-surface='cross-cutting']").innerText(), /The factory record does not say whether this group applies/);
  });
});

describe("rows with no recorded API version, and scenario-only results", () => {
  test("a row with no recorded API version shows only under the not-recorded choice, never under a version", async (t) => {
    const { page } = await openCatalog(t);
    await chooseVersion(page, "API version not recorded");
    assert.deepEqual(await rowIds(page), ["metrics"]);
  });

  test("when no row names an API version, the only choice is not-recorded and it is not called the latest", async (t) => {
    const { page } = await openCatalog(t, { files: { "all.json": { schema: 1, services: [{ id: "gamma", title: "Gamma Queue" }], records: { gamma: { ...GAMMA, entries: GAMMA.entries.map((entry) => ({ ...entry, apiVersion: null })) } } } } });
    assert.equal(await selectedText(page.locator(".cat-version")), "API version not recorded");
  });

  test("a scenario pass with no recorded API version and client is said to be uncounted, and is not added to the passes", async (t) => {
    const only = { ...GAMMA, entries: [{ ...GAMMA.entries[0], apiVersion: "2025-06", acceptance: { result: "scenario-only", clients: [] } }] };
    const { page } = await openCatalog(t, { files: { "gamma.json": only } });
    await openService(page, "Gamma Queue");
    const text = await page.locator(".cat-service[data-title='Gamma Queue'] .cat-acceptance").innerText();
    assert.match(text, /1 row has a scenario pass with no recorded API version and client, so it is not counted as a pass\./);
    assert.match(text, /0 of \d+ required scenarios/);
  });
});

describe("explaining what is shown", () => {
  test("one skipped record is described in the singular, and the service says what the acceptance line counts when it has no required scenarios", async (t) => {
    const one = { ...GAMMA, entries: GAMMA.entries.slice(0, 2), acceptance: { requiredScenarios: 0, passedRecorded: 0, clients: [] } };
    const { page } = await openCatalog(t, { files: { "gamma.json": one } });
    await openService(page, "Gamma Queue");
    const service = page.locator(".cat-service[data-title='Gamma Queue']");
    assert.match(await service.locator(".cat-skipped").innerText(), /1 record was skipped because it could not be read\./);
    assert.match(await service.locator(".cat-acceptance").innerText(), /No required scenarios are recorded for this service\./);
  });
});

describe("controls", () => {
  test("the version drop-down has a name and a description that a screen reader reaches, and says it is closed", async (t) => {
    const { page } = await openCatalog(t);
    const version = page.getByRole("combobox", { name: "API or SDK version" });
    assert.equal(await version.count(), 1);
    await page.waitForFunction(() => document.querySelector(".cat-version")?.control?.hasAttribute("aria-describedby"), undefined, { timeout: WAIT });
    const described = await page.locator(".cat-version").evaluate((element) => document.getElementById(element.control.getAttribute("aria-describedby"))?.textContent ?? "");
    assert.match(described, /API version|SDK version/);
    assert.equal(await page.locator(".cat-version").evaluate((element) => element.control.getAttribute("aria-expanded")), "false");
  });
  test("the services hint is plain text on the page, with no help button", async (t) => {
    const { page } = await openCatalog(t);
    assert.match(await drawer(page).locator(".cat-services-hint").innerText(), /Each tab is one emulated service/);
    assert.equal(await drawer(page).locator("button.cat-hint").count(), 0);
  });

  test("the version can be chosen with the keyboard alone", async (t) => {
    const { page } = await openCatalog(t);
    await page.getByRole("combobox", { name: "API or SDK version" }).focus();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    assert.equal(await selectedText(page.locator(".cat-version")), "API version 2024-01");
    assert.ok((await rowIds(page)).includes("list-widgets"));
  });

  test("focus moves through the close button, the version, the services, then the table links, and Escape returns it to the header", async (t) => {
    const { page } = await openCatalog(t);
    const trail = [];
    for (let step = 0; step < 6; step += 1) {
      trail.push(await page.evaluate(() => {
        let active = document.activeElement;
        while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
        const host = document.activeElement?.closest?.("fluent-dropdown") ?? document.activeElement;
        return `${host?.tagName.toLowerCase()}:${host?.getAttribute("aria-label") ?? host?.className ?? host?.textContent?.trim().slice(0, 20)}`;
      }));
      await page.keyboard.press("Tab");
    }
    const joined = trail.join(" | ");
    assert.ok(joined.indexOf("close") >= 0 || joined.indexOf("Close") >= 0, joined);
    assert.ok(joined.indexOf("fluent-dropdown") >= 0, joined);
    assert.ok(joined.indexOf("fluent-dropdown") < joined.indexOf("fluent-tab:"), joined);
    await page.keyboard.press("Escape");
    await page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog?.open !== true);
    assert.match(await page.evaluate(() => document.activeElement?.closest("[data-extension-slot]")?.dataset.extensionSlot ?? ""), /catalog\/catalog/);
  });
});

describe("accessibility", () => {
  for (const scheme of SCHEMES) {
    test(`the open catalog has no WCAG 2.2 AA violations that axe finds in the ${scheme} theme at 1280 pixels`, async (t) => {
      const { page } = await openCatalog(t, { open: { scheme, width: 1280, height: 900 } });
      assert.deepEqual(await axeViolations(page), []);
      await openService(page, "Gamma Queue");
      assert.deepEqual(await axeViolations(page), []);
      await openService(page, "Beta Topic");
      assert.deepEqual(await axeViolations(page), []);
    });

    test(`state text and body text contrast at least 4.5 to 1 in the ${scheme} theme`, async (t) => {
      const { page } = await openCatalog(t, { open: { scheme } });
      await chooseVersion(page, "API version 2024-01");
      for (const selector of [".cat-lede", ".cat-note", "tr[data-id='list-widgets'] .cat-state fluent-badge", "tr[data-id='widget-mail'] .cat-state fluent-badge", ".cat-count[data-state='emulated']", ".cat-count[data-state='served']", ".cat-acceptance"]) {
        const ratio = await contrastOf(page.locator(selector).first());
        assert.ok(ratio >= 4.5, `${selector} measures ${ratio.toFixed(2)}`);
      }
    });
  }

  test("with reduced motion the catalog opens without animation", async (t) => {
    const { page } = await openCatalog(t, { open: { reducedMotion: "reduce" } });
    assert.equal(await page.evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches), true);
    assert.equal(await page.locator(".cat-service").first().evaluate((element) => getComputedStyle(element).animationName), "none");
  });
});
