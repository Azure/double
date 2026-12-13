// The version 2 coverage view in a real browser: the three columns (target, built, verified) per
// service and API/SDK choice, the icons and their accessible names, the links to details, and what a
// person sees when a record is wrong. The records come from a hand-written fixture built from the
// coverage format document's examples.
//
//   node --test --test-concurrency=1 extensions/tests/catalog-coverage-v2-browser.test.mjs   (PORTAL_BROWSER set)

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, describe, test } from "node:test";
import { SCHEMES, WAIT, axeViolations, contrastOf, launch, openPortal } from "./harness.mjs";
import { ALPHA, DESCRIPTOR, catalogRoutes } from "./catalog-samples.mjs";
import { installed } from "./samples.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const fixture = () => JSON.parse(readFileSync(new URL("./fixtures/provider-record-v2.json", import.meta.url), "utf8"));
const bundleOf = (record, extra = []) => ({
  schema: 1,
  index: { schema: 1, services: [...extra.map((item) => item.entry), { id: "example-secrets", title: "Example Secrets (illustrative)", file: "example-secrets.json" }] },
  records: { ...Object.fromEntries(extra.map((item) => [item.entry.id, item.record])), "example-secrets": record },
});

async function openCoverage(t, { record = fixture(), extra = [], open = {} } = {}) {
  const opened = await openPortal(browser, t, { descriptor: installed(DESCRIPTOR), routes: catalogRoutes({ "all.json": bundleOf(record, extra) }), ...open });
  await opened.page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click();
  await opened.page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog?.open === true, undefined, { timeout: WAIT });
  await opened.page.locator(".cat-service").first().waitFor();
  return opened;
}

const rows = (page) => page.locator(".cat-service tr[data-id]").evaluateAll((list) => list.map((row) => row.dataset.id));
const row = (page, ref) => page.locator(`.cat-service tr[data-id$='${ref}']`);

describe("the three columns", () => {
  test("nothing prints a stray word where a part is absent, and the Known label is not broken across lines", async (t) => {
    const { page } = await openCoverage(t);
    assert.doesNotMatch(await page.locator(".cat-service").innerText(), /\b(null|undefined)\b/);
    const box = await page.locator(".cat2 td.cat2-target").first().boundingBox();
    assert.ok(box.width >= 72, `target column is ${box.width}px wide`);
    const known = await page.locator(".cat2 td.cat2-target .cat2-known").first().evaluate((element) => element.getBoundingClientRect().height);
    assert.ok(known < 30, `Known is ${known}px tall`);
  });

  test("each surface table has target, built and verified columns beside the operation", async (t) => {
    const { page, errors } = await openCoverage(t);
    const headings = await page.locator(".cat-service section[data-surface='data-plane'] thead th").allInnerTexts();
    assert.deepEqual(headings, ["Operation or behavior", "Target", "Built", "Verified"]);
    assert.deepEqual(await page.locator(".cat-service h4").allInnerTexts(), [
      "Control plane", "Data plane operations and behavior", "Observable side effects", "Simulated external triggers", "Cross-cutting interactions", "Evidence behind the icons",
    ]);
    assert.deepEqual(errors, []);
  });

  test("the SetSecret row is partial for the released client and full for the build, each in its own cell", async (t) => {
    const { page } = await openCoverage(t);
    const set = row(page, "SetSecret");
    assert.match(await set.locator("td.cat2-target").innerText(), /Known/);
    assert.equal(await set.locator("td.cat2-built .cat2-icon").getAttribute("data-icon"), "full");
    assert.deepEqual(await set.locator("td.cat2-verified .cat2-icon").evaluateAll((list) => list.map((item) => item.dataset.icon)), ["partial", "partial"]);
    assert.match(await set.locator("td.cat2-verified").innerText(), /Released-client passed/);
    assert.match(await set.locator("td.cat2-verified").innerText(), /challenge-resource verification/i);
  });

  test("the vault row is known and not built, so it reads none in both columns, with its reason", async (t) => {
    const { page } = await openCoverage(t);
    await page.locator(".cat2-api").selectOption({ label: "2024-11-01" });
    const vault = row(page, "Vaults_CreateOrUpdate");
    assert.match(await vault.locator("td.cat2-target").innerText(), /Known/);
    assert.equal(await vault.locator("td.cat2-built .cat2-icon").getAttribute("data-icon"), "none");
    assert.equal(await vault.locator("td.cat2-verified .cat2-icon").getAttribute("data-icon"), "none");
    assert.match(await vault.innerText(), /outside the secrets unit/i);
  });
});

describe("icons and details", () => {
  test("every icon has an accessible name that says what it is and which row and pair it is for", async (t) => {
    const { page } = await openCoverage(t);
    const names = await page.locator(".cat-service tr[data-id] .cat2-icon").evaluateAll((list) => list.map((item) => item.getAttribute("aria-label") ?? item.textContent));
    assert.ok(names.length >= 6, String(names.length));
    for (const name of names) assert.match(name, /^(Full|None|Partial)\b.*(Built|Verified)/s, name);
    const set = row(page, "SetSecret").locator("td.cat2-verified .cat2-icon").first();
    assert.match(await set.getAttribute("aria-label"), /Partial.*Verified.*Set a secret.*Azure\.Security\.KeyVault\.Secrets 4\.12\.0.*7\.6/s);
  });

  test("an icon is a link to a details section that exists, and following it opens and focuses that section", async (t) => {
    const { page } = await openCoverage(t);
    const link = row(page, "SetSecret").locator("td.cat2-verified a.cat2-icon").first();
    const target = (await link.getAttribute("href")).slice(1);
    assert.equal(await page.locator(`[id='${target}']`).count(), 1);
    await link.focus();
    await page.keyboard.press("Enter");
    const details = page.locator(`[id='${target}']`);
    assert.equal(await details.evaluate((element) => element.open), true);
    assert.equal(await page.evaluate(() => document.activeElement?.tagName), "SUMMARY");
    const text = await details.innerText();
    assert.match(text, /set-secret-returns-created-version/);
    assert.match(text, /secret-version-lifecycle/);
    assert.match(text, /disables challenge-resource verification/);
    assert.match(text, /sha256:0{64}/);
  });

  test("details name what is missing instead of leaving it out", async (t) => {
    const { page } = await openCoverage(t);
    await page.locator(".cat2-api").selectOption({ label: "7.6" });
    const details = page.locator("details[id$='setsecret']");
    await details.locator("summary").click();
    assert.match(await details.innerText(), /Assertion: Not recorded/);
  });

  test("a version with no recorded evidence is partial with the reason shown, and still links to details", async (t) => {
    const { page } = await openCoverage(t);
    await page.locator(".cat2-api").selectOption({ label: "7.5" });
    const set = row(page, "SetSecret");
    assert.match(await set.locator("td.cat2-built").innerText(), /Nothing is recorded for this API version/);
    assert.match(await set.locator("td.cat2-verified").innerText(), /No evidence is recorded for this API version/);
    assert.equal(await set.locator("td.cat2-verified .cat2-icon").getAttribute("data-icon"), "partial");
    assert.equal(await set.locator("td.cat2-verified a.cat2-icon").count(), 1);
  });
});

describe("the API and SDK choices", () => {
  test("the API choice defaults to the version most rows use, newest first, and names the unrecorded group apart", async (t) => {
    const { page } = await openCoverage(t);
    assert.equal(await page.locator(".cat2-api").evaluate((element) => element.selectedOptions[0].textContent), "7.6");
    assert.deepEqual(await page.locator(".cat2-api option").allInnerTexts(), ["7.6", "7.5", "2024-11-01", "API version not recorded"]);
    assert.deepEqual((await rows(page)).map((id) => id.split("/").pop()), ["SetSecret", "ExampleGet", "soft-delete-retention"]);
  });

  test("choosing another API version changes the rows, and an empty list is not a wildcard", async (t) => {
    const { page } = await openCoverage(t);
    await page.locator(".cat2-api").selectOption({ label: "7.5" });
    assert.deepEqual((await rows(page)).map((id) => id.split("/").pop()), ["SetSecret", "soft-delete-retention"]);
    await page.locator(".cat2-api").selectOption({ label: "API version not recorded" });
    assert.deepEqual((await rows(page)).map((id) => id.split("/").pop()), ["private-endpoint-resolution"]);
  });

  test("choosing an SDK keeps only rows that name it and only that pair's evidence", async (t) => {
    const { page } = await openCoverage(t);
    assert.deepEqual(await page.locator(".cat2-sdk option").allInnerTexts(), ["Any SDK", "Azure.Security.KeyVault.Secrets 4.12.0 (dotnet)", "azure-keyvault-secrets 4.12.0 (python)"]);
    await page.locator(".cat2-sdk").selectOption({ label: "azure-keyvault-secrets 4.12.0 (python)" });
    assert.deepEqual((await rows(page)).map((id) => id.split("/").pop()), ["SetSecret"]);
    assert.equal(await row(page, "SetSecret").locator("td.cat2-verified .cat2-icon").count(), 1);
    assert.match(await row(page, "SetSecret").locator("td.cat2-verified").innerText(), /Undetermined/);
  });

  test("changing the API version resets an SDK the new version does not name", async (t) => {
    const { page } = await openCoverage(t);
    await page.locator(".cat2-sdk").selectOption({ label: "azure-keyvault-secrets 4.12.0 (python)" });
    await page.locator(".cat2-api").selectOption({ label: "2024-11-01" });
    assert.equal(await page.locator(".cat2-sdk").evaluate((element) => element.selectedOptions[0].textContent), "Any SDK");
  });

  test("both choices have a name and a description a screen reader reads", async (t) => {
    const { page } = await openCoverage(t);
    for (const selector of [".cat2-api", ".cat2-sdk"]) {
      assert.match(await page.locator(selector).getAttribute("aria-label"), /version|SDK/i);
      const describedby = await page.locator(selector).getAttribute("aria-describedby");
      assert.ok(describedby && (await page.locator(`#${describedby}`).count()) === 1, selector);
    }
  });
});

describe("when a record is wrong", () => {
  test("a row with an unknown icon is left out and reported, and the rest of the service and portal stay", async (t) => {
    const record = fixture();
    record.rows[2].cells[0].verified[0].icon = "green";
    const { page, errors } = await openCoverage(t, { record, extra: [{ entry: { id: "alpha", title: "Alpha Store", file: "alpha.json" }, record: ALPHA }] });
    await page.locator("fluent-tab", { hasText: "Example Secrets" }).click();
    await page.locator(".cat-service[data-title='Example Secrets (illustrative)'] .cat2-api").waitFor();
    assert.equal(await page.locator(".cat-service tr[data-id$='ExampleGet']").count(), 0);
    const report = await page.locator(".cat-skipped").innerText();
    assert.match(report, /Get an example/);
    assert.match(report, /icon/i);
    assert.ok((await rows(page)).length >= 2);
    await page.locator("fluent-tab", { hasText: "Alpha Store" }).click();
    await page.locator(".cat-service[data-title='Alpha Store'] .cat-count").first().waitFor();
    assert.deepEqual(errors, []);
  });

  test("notes about links, anchors and surfaces are shown and the row stays", async (t) => {
    const record = fixture();
    record.rows[0].target.source = "javascript:alert(1)";
    delete record.rows[0].anchor;
    const again = await openCoverage(t, { record });
    assert.equal(await again.page.locator(".cat-service tr[data-id$='SetSecret']").count(), 1);
    const report = await again.page.locator(".cat-skipped").innerText();
    assert.match(report, /link/i);
    assert.match(report, /anchor/i);
    assert.equal(await again.page.locator(".cat-service tr[data-id$='SetSecret'] td.cat2-verified a.cat2-icon").count(), 0);
  });

  test("a version 1 record in the same bundle still renders as version 1, and a version 2 record is shown as version 2", async (t) => {
    const { page } = await openCoverage(t, { extra: [{ entry: { id: "alpha", title: "Alpha Store", file: "alpha.json" }, record: ALPHA }] });
    await page.locator(".cat-service[data-title='Alpha Store'] tr[data-id]").first().waitFor();
    assert.ok((await page.locator(".cat-service[data-title='Alpha Store'] th", { hasText: "State" }).count()) > 0);
    assert.equal(await page.locator(".cat-service[data-title='Alpha Store'] .cat2-api").count(), 0);
    await page.locator("fluent-tab", { hasText: "Example Secrets" }).click();
    await page.locator(".cat-service[data-title='Example Secrets (illustrative)'] .cat2-api").waitFor();
    assert.ok((await page.locator(".cat-service[data-format='2'] th", { hasText: "Verified" }).count()) > 0);
  });
});

describe("keyboard and accessibility", () => {
  test("focus reaches the API choice, then the SDK choice, then the first icon, in that order", async (t) => {
    const { page } = await openCoverage(t);
    const trail = [];
    for (let step = 0; step < 24; step += 1) {
      await page.keyboard.press("Tab");
      trail.push(await page.evaluate(() => {
        const element = document.activeElement;
        return element?.classList?.contains("cat2-api") ? "api" : element?.classList?.contains("cat2-sdk") ? "sdk" : element?.classList?.contains("cat2-icon") ? "icon" : element?.getAttribute?.("aria-label") ?? element?.tagName ?? "";
      }));
      if (trail.at(-1) === "icon") break;
    }
    const at = (name) => trail.indexOf(name);
    assert.ok(at("api") >= 0 && at("sdk") > at("api") && at("icon") > at("sdk"), trail.join(" | "));
  });

  for (const scheme of SCHEMES) {
    test(`the coverage view, with its details open, has no WCAG 2.2 AA violations that axe finds in the ${scheme} theme at 1280 pixels`, async (t) => {
      const { page } = await openCoverage(t, { open: { scheme, width: 1280, height: 900 } });
      assert.deepEqual(await axeViolations(page), []);
      await page.locator("details.cat2-detail summary").first().click();
      assert.deepEqual(await axeViolations(page), []);
      await page.locator(".cat2-api").selectOption({ label: "API version not recorded" });
      assert.deepEqual(await axeViolations(page), []);
    });

    test(`icon labels contrast at least 4.5 to 1 in the ${scheme} theme`, async (t) => {
      const { page } = await openCoverage(t, { open: { scheme } });
      const labels = page.locator(".cat2-icon-label");
      assert.ok((await labels.count()) > 0);
      for (const index of [0, (await labels.count()) - 1]) assert.ok(await contrastOf(labels.nth(index)) >= 4.5, `label ${index} in ${scheme}`);
      await page.locator(".cat2-api").selectOption({ label: "2024-11-01" });
      assert.ok(await contrastOf(page.locator(".cat2-icon[data-icon='none'] .cat2-icon-label").first()) >= 4.5, `none in ${scheme}`);
    });
  }
});
