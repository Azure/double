// The version 2 coverage view in a real browser: rows grouped by the six concepts, the three columns
// (target, built, verified), per-plane API and SDK filters, the icons and their accessible names, the
// links to details, and what a person sees when a record is wrong. The records come from a
// hand-written fixture built from the coverage format document's examples.
//
//   node --test --test-concurrency=1 extensions/tests/catalog-coverage-v2-browser.test.mjs   (PORTAL_BROWSER set)

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, describe, test } from "node:test";
import { SCHEMES, WAIT, accessibleNodes, axeViolations, contrastOf, focusRingOf, launch, openPortal } from "./harness.mjs";
import { ALPHA, DESCRIPTOR, catalogRoutes } from "./catalog-samples.mjs";
import { optionTexts, pick, selectedText } from "./dropdown.mjs";
import { installed } from "./samples.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const fixture = () => JSON.parse(readFileSync(new URL("./fixtures/provider-record-v2.json", import.meta.url), "utf8"));
const bundleOf = (record, extra = []) => ({
  schema: 1,
  services: [...extra.map((item) => ({ id: item.entry.id, title: item.entry.title })), { id: "example-secrets", title: "Example Secrets (illustrative)" }],
  records: { ...Object.fromEntries(extra.map((item) => [item.entry.id, item.record])), "example-secrets": record },
});

async function openCoverage(t, { record = fixture(), extra = [], open = {} } = {}) {
  const opened = await openPortal(browser, t, { descriptor: installed(DESCRIPTOR), routes: catalogRoutes({ "all.json": bundleOf(record, extra) }), ...open });
  await opened.page.locator("[data-extension-slot='catalog/catalog'] fluent-button").click();
  await opened.page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog?.open === true, undefined, { timeout: WAIT });
  await opened.page.locator(".cat-service").first().waitFor();
  return opened;
}

const ids = (page) => page.locator(".cat-service tr[data-id]").evaluateAll((list) => list.map((row) => row.dataset.id.split("/").pop()));
const row = (page, ref) => page.locator(`.cat-service tr[data-id$='${ref}']`);
const api = (page, plane) => page.locator(`.cat2-api[data-domain='example-secrets/${plane}']`);
const sdk = (page, plane) => page.locator(`.cat2-sdk[data-domain='example-secrets/${plane}']`);
const PYTHON = "azure-keyvault-secrets 4.12.0 (python)";

describe("grouping and the three columns", () => {
  test("nothing prints a stray word where a part is absent, and the Known label is not broken across lines", async (t) => {
    const { page } = await openCoverage(t);
    assert.doesNotMatch(await page.locator(".cat-service").innerText(), /\b(null|undefined)\b/);
    const box = await page.locator(".cat2 td.cat2-target").first().boundingBox();
    assert.ok(box.width >= 72, `target column is ${box.width}px wide`);
    const known = await page.locator(".cat2 td.cat2-target .cat2-known").first().evaluate((element) => element.getBoundingClientRect().height);
    assert.ok(known < 30, `Known is ${known}px tall`);
  });

  test("rows are grouped under the six concepts, never under the five surfaces", async (t) => {
    const { page, errors } = await openCoverage(t);
    assert.deepEqual(await page.locator(".cat-service h4").allInnerTexts(), [
      "Service surfaces", "Shared platform", "Geography and resilience", "Ambient conditions", "World outside Azure", "Harness", "Evidence behind the icons",
    ]);
    const headings = await page.locator(".cat-service section[data-concept='Service surfaces'] thead th").allInnerTexts();
    assert.deepEqual(headings, ["Operation or behavior", "Target", "Built", "Verified"]);
    assert.deepEqual(await page.locator("section[data-concept='Service surfaces'] tr[data-id]").evaluateAll((list) => list.map((item) => item.dataset.id.split("/").pop())),
      ["SetSecret", "Vaults_CreateOrUpdate", "ExampleGet", "soft-delete-retention"]);
    assert.deepEqual(errors, []);
  });

  test("the surface and the plane stay as a small tag on the row, as metadata", async (t) => {
    const { page } = await openCoverage(t);
    assert.equal((await row(page, "SetSecret").locator("th .cat2-tag").innerText()).trim(), "Data plane");
    assert.equal((await row(page, "soft-delete-retention").locator("th .cat2-tag").innerText()).trim(), "Capabilities · Data plane");
  });

  test("a group with nothing says why", async (t) => {
    const { page } = await openCoverage(t);
    assert.match(await page.locator("section[data-concept='Harness'] .cat-surface-note").innerText(), /Nothing is recorded in this group for this service/);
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

  test("the vault gap row is none in both columns, with its reason and its tracked issue link", async (t) => {
    const { page } = await openCoverage(t);
    const vault = row(page, "Vaults_CreateOrUpdate");
    assert.equal(await vault.locator("td.cat2-built .cat2-icon").getAttribute("data-icon"), "none");
    assert.equal(await vault.locator("td.cat2-verified .cat2-icon").getAttribute("data-icon"), "none");
    assert.match(await vault.innerText(), /outside the secrets unit/i);
    assert.match(await vault.locator("td.cat2-built").innerText(), /Known gap: The secrets unit does not create vaults/);
    const issue = vault.locator("td.cat2-built a", { hasText: "Tracked issue" });
    assert.equal(await issue.getAttribute("href"), "https://example.test/issues/101");
    assert.match(await issue.getAttribute("aria-label"), /Tracked issue for the gap in Create or update a vault/);
  });

  test("a role row shows its pinned definition, the planes it needs enforced and partial for the build, never full", async (t) => {
    const { page } = await openCoverage(t);
    const role = row(page, "00000000-0000-0000-0000-00000000a001");
    assert.match(await role.locator("td.cat2-target").innerText(), /control plane and data plane/);
    assert.equal(await role.locator("td.cat2-built .cat2-icon").getAttribute("data-icon"), "partial");
    await role.locator("td.cat2-built a.cat2-icon").click();
    assert.match(await page.locator("details[id$='role-a001']").innerText(), /Role definition ID: 00000000-0000-0000-0000-00000000a001[\s\S]*Description: Reads secrets in an example vault[\s\S]*Enforcement: Listed, not enforced[\s\S]*Control plane: not enforced[\s\S]*Data plane: not enforced/);
  });

  test("the summary counts known target rows, and says it is not a count of icons or of support", async (t) => {
    const { page } = await openCoverage(t);
    assert.match(await page.locator(".cat2-summary").innerText(), /^6 known target rows are in view .*not icons and not support/s);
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

  test("no cell is text only: every built and verified cell has an icon with a visible word", async (t) => {
    const { page } = await openCoverage(t);
    const cells = await page.locator(".cat-service tr[data-id] td.cat2-built, .cat-service tr[data-id] td.cat2-verified").evaluateAll(
      (list) => list.map((cell) => cell.querySelectorAll(".cat2-icon .cat2-icon-label").length));
    assert.ok(cells.length > 0);
    for (const count of cells) assert.ok(count >= 1);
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

  test("details show the two proofs for a full row: the assertion and the independent negative control", async (t) => {
    const { page } = await openCoverage(t);
    const details = page.locator("details[id$='exampleget']");
    await details.locator("summary").click();
    const text = await details.innerText();
    assert.match(text, /Assertion: get-example-returns-body/);
    assert.match(text, /Negative control: tests\/acceptance\/examples\/run\.py::test_get_accepts_and_closes \(rejected-as-expected\)/);
  });

  test("details name what is missing instead of leaving it out", async (t) => {
    const { page } = await openCoverage(t);
    const details = page.locator("details[id$='setsecret']");
    await details.locator("summary").click();
    assert.match(await details.innerText(), /Assertion: Not recorded/);
  });

  test("a version with no recorded evidence is partial with the reason shown, and still links to details", async (t) => {
    const { page } = await openCoverage(t);
    await pick(api(page, "data"), "7.5");
    const set = row(page, "SetSecret");
    assert.match(await set.locator("td.cat2-built").innerText(), /Nothing is recorded for this API version/);
    assert.match(await set.locator("td.cat2-verified").innerText(), /No evidence is recorded for this SDK on this API version/);
    assert.equal(await set.locator("td.cat2-verified .cat2-icon").getAttribute("data-icon"), "partial");
    assert.equal(await set.locator("td.cat2-verified a.cat2-icon").count(), 1);
  });
});

describe("the API and SDK filters, one pair per plane", () => {
  test("each plane has its own pair, scoped by name, and a role list has none", async (t) => {
    const { page } = await openCoverage(t);
    assert.deepEqual(await page.locator(".cat2-api").evaluateAll((list) => list.map((item) => item.getAttribute("aria-label"))),
      ["API version for Data plane", "API version for Control plane", "API version for Capabilities"]);
    assert.deepEqual(await page.locator(".cat2-sdk").evaluateAll((list) => list.map((item) => item.getAttribute("aria-label"))),
      ["SDK for Data plane", "SDK for Control plane", "SDK for Capabilities"]);
  });

  test("a plane lists only its own versions, newest first, and defaults to its newest", async (t) => {
    const { page } = await openCoverage(t);
    assert.deepEqual(await optionTexts(api(page, "data")), ["7.6", "7.5"]);
    assert.equal(await selectedText(api(page, "data")), "7.6");
    assert.deepEqual(await optionTexts(api(page, "control")), ["2024-11-01"]);
    assert.deepEqual(await optionTexts(api(page, "capability")), ["API version not recorded"]);
  });

  test("choosing another API version for one plane changes only that plane's rows", async (t) => {
    const { page } = await openCoverage(t);
    await pick(api(page, "data"), "7.5");
    assert.deepEqual(await ids(page), ["SetSecret", "Vaults_CreateOrUpdate", "soft-delete-retention", "private-endpoint-resolution", "00000000-0000-0000-0000-00000000a001"]);
  });

  test("choosing an SDK keeps only rows that name that exact pair and only that pair's evidence", async (t) => {
    const { page } = await openCoverage(t);
    assert.deepEqual(await optionTexts(sdk(page, "data")), ["Any SDK", "Azure.Security.KeyVault.Secrets 4.12.0 (dotnet)", PYTHON]);
    await pick(sdk(page, "data"), PYTHON);
    assert.deepEqual(await ids(page), ["SetSecret", "Vaults_CreateOrUpdate", "soft-delete-retention", "private-endpoint-resolution", "00000000-0000-0000-0000-00000000a001"]);
    assert.equal(await row(page, "SetSecret").locator("td.cat2-verified .cat2-icon").count(), 1);
    assert.match(await row(page, "SetSecret").locator("td.cat2-verified").innerText(), /Undetermined/);
  });

  test("changing the API version resets an SDK that version does not list", async (t) => {
    const { page } = await openCoverage(t);
    await pick(sdk(page, "data"), PYTHON);
    await pick(api(page, "data"), "7.5");
    assert.equal(await selectedText(sdk(page, "data")), "Any SDK");
  });

  test("every filter has a name, and a tooltip that describes it", async (t) => {
    const { page } = await openCoverage(t);
    for (const selector of [".cat2-api", ".cat2-sdk"]) {
      for (const element of await page.locator(selector).all()) {
        assert.match(await element.getAttribute("aria-label"), /version|SDK/i);
        const id = await element.getAttribute("id");
        assert.equal(await page.locator(`fluent-tooltip[anchor='${id}']`).count(), 1, selector);
      }
    }
  });

  test("a plane that mixes version schemes has no default and says so", async (t) => {
    const record = fixture();
    record.rows[2].target.api_versions = ["2024-11-01"];
    record.rows[2].target.tuples = [];
    record.rows[2].cells = [];
    const { page } = await openCoverage(t, { record });
    assert.equal(await selectedText(api(page, "data")), "Choose an API version");
    assert.match(await page.locator(".cat-service").innerText(), /more than one version scheme, so no release is chosen for you/);
    assert.equal(await row(page, "SetSecret").count(), 0);
  });
});

describe("when a record is wrong", () => {
  test("a row with an unknown icon is left out and reported, a preview note says it is not accepted, and the rest of the service and portal stay", async (t) => {
    const record = fixture();
    record.rows[2].cells[0].verified[0].icon = "green";
    const { page, errors } = await openCoverage(t, { record, extra: [{ entry: { id: "alpha", title: "Alpha Store", file: "alpha.json" }, record: ALPHA }] });
    await page.locator("fluent-tab", { hasText: "Example Secrets" }).click();
    await page.locator(".cat-service[data-title='Example Secrets (illustrative)'] .cat2-api").first().waitFor();
    assert.equal(await page.locator(".cat-service tr[data-id$='ExampleGet']").count(), 0);
    const report = await page.locator(".cat-skipped").innerText();
    assert.match(report, /Get an example/);
    assert.match(report, /icon/i);
    assert.match(report, /not accepted and the earlier catalog source stays in use/);
    assert.ok((await ids(page)).length >= 2);
    await page.locator("fluent-tab", { hasText: "Alpha Store" }).click();
    await page.locator(".cat-service[data-title='Alpha Store'] .cat-count").first().waitFor();
    assert.deepEqual(errors, []);
  });

  test("notes about links and anchors are shown and the row stays, without a link to details", async (t) => {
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

  test("a gap with no issue link yet is shown as such, not hidden", async (t) => {
    const record = fixture();
    delete record.rows[1].gap.issue;
    const again = await openCoverage(t, { record });
    assert.match(await again.page.locator(".cat-service tr[data-id$='Vaults_CreateOrUpdate'] td.cat2-built").innerText(), /No issue link yet/);
    assert.match(await again.page.locator(".cat-skipped").innerText(), /no issue link/i);
  });

  test("a valid record shows no validation note", async (t) => {
    const { page } = await openCoverage(t);
    assert.equal(await page.locator(".cat-skipped").count(), 0);
  });

  test("a version 1 record in the same bundle still renders as version 1, and a version 2 record is shown as version 2", async (t) => {
    const { page } = await openCoverage(t, { extra: [{ entry: { id: "alpha", title: "Alpha Store", file: "alpha.json" }, record: ALPHA }] });
    await page.locator(".cat-service[data-title='Alpha Store'] tr[data-id]").first().waitFor();
    assert.ok((await page.locator(".cat-service[data-title='Alpha Store'] th", { hasText: "State" }).count()) > 0);
    assert.equal(await page.locator(".cat-service[data-title='Alpha Store'] .cat2-api").count(), 0);
    await page.locator("fluent-tab", { hasText: "Example Secrets" }).click();
    await page.locator(".cat-service[data-title='Example Secrets (illustrative)'] .cat2-api").first().waitFor();
    assert.ok((await page.locator(".cat-service[data-format='2'] th", { hasText: "Verified" }).count()) > 0);
  });
});

describe("keyboard and accessibility", () => {
  test("focus reaches the data plane API choice, then its SDK choice, before any later filter or icon", async (t) => {
    const { page } = await openCoverage(t);
    const trail = [];
    for (let step = 0; step < 30; step += 1) {
      await page.keyboard.press("Tab");
      trail.push(await page.evaluate(() => {
        const active = document.activeElement;
        const element = active?.closest?.("fluent-dropdown") ?? active;
        const where = element?.dataset?.domain?.split("/")[1] ?? "";
        return element?.classList?.contains("cat2-api") ? `api:${where}` : element?.classList?.contains("cat2-sdk") ? `sdk:${where}` : element?.classList?.contains("cat2-icon") ? "icon" : element?.getAttribute?.("aria-label") ?? element?.tagName ?? "";
      }));
      if (trail.at(-1) === "icon") break;
    }
    const at = (name) => trail.indexOf(name);
    assert.ok(at("api:data") >= 0 && at("sdk:data") > at("api:data") && at("api:control") > at("sdk:data") && at("icon") > at("sdk:capability"), trail.join(" | "));
  });

  for (const scheme of SCHEMES) {
    test(`the coverage view, with its details open, has no WCAG 2.2 AA violations that axe finds in the ${scheme} theme at 1280 pixels`, async (t) => {
      const { page } = await openCoverage(t, { open: { scheme, width: 1280, height: 900 } });
      assert.deepEqual(await axeViolations(page), []);
      await page.locator("details.cat2-detail summary").first().click();
      assert.deepEqual(await axeViolations(page), []);
      await pick(api(page, "data"), "7.5");
      assert.deepEqual(await axeViolations(page), []);
    });

    test(`the view with a rejected record's notes has no axe violations in the ${scheme} theme`, async (t) => {
      const record = fixture();
      record.rows[0].target.source = "javascript:alert(1)";
      delete record.rows[1].gap.issue;
      const { page } = await openCoverage(t, { record, open: { scheme, width: 1280, height: 900 } });
      assert.deepEqual(await axeViolations(page), []);
    });

    test(`icon labels contrast at least 4.5 to 1 in the ${scheme} theme`, async (t) => {
      const { page } = await openCoverage(t, { open: { scheme } });
      const labels = page.locator(".cat2-icon-label");
      assert.ok((await labels.count()) > 0);
      for (const index of [0, (await labels.count()) - 1]) assert.ok(await contrastOf(labels.nth(index)) >= 4.5, `label ${index} in ${scheme}`);
      assert.ok(await contrastOf(page.locator(".cat2-icon[data-icon='none'] .cat2-icon-label").first()) >= 4.5, `none in ${scheme}`);
    });
  }
});

// What a keyboard and the accessibility tree give a person, as far as a machine can check. The
// reading order of a screen reader and Windows high contrast themselves still need a person.
describe("the field shapes the format owner named", () => {
  test("a product-interface line that claims released-client passed shows neither that level nor a full mark", async (t) => {
    const record = fixture();
    const line = record.rows[2].cells[0].verified[0];
    line.kind = "product-interface";
    const { page } = await openCoverage(t, { record });
    const target = row(page, "ExampleGet");
    await page.locator("details[id^='cov-']").evaluateAll((list) => list.forEach((item) => { item.open = true; }));
    const text = await page.locator(".cat-service").innerText();
    const details = await page.locator("details", { hasText: "Get an example" }).first().innerText();
    assert.doesNotMatch(details, /released-client passed/i);
    assert.match(text, /Product interface evidence/);
    assert.equal(await target.locator(".cat2-verified [data-icon='full']").count(), 0);
  });

  test("a line with no valid kind is shown as evidence kind unknown, not as a released client", async (t) => {
    const record = fixture();
    delete record.rows[2].cells[0].verified[0].kind;
    const { page } = await openCoverage(t, { record });
    const cell = await row(page, "ExampleGet").locator(".cat2-verified").innerText();
    assert.match(cell, /Evidence kind unknown/);
    assert.doesNotMatch(cell, /Released-client passed/i);
  });

  test("an unsafe owner anchor on a row that is not shared is not a link", async (t) => {
    const record = fixture();
    record.rows[0].scope = { disposition: "emulate", reason: "x", owner: { provider: "p", row: "p/data/X", concern: "service-surfaces.data-plane", api_version: "1", anchor: "javascript:alert(1)" } };
    const { page } = await openCoverage(t, { record });
    assert.equal(await page.locator(".cat2-scope a[href^='javascript'], .cat2-scope a[aria-label^='Owner']").count(), 0);
  });

  test("a product-interface line is labelled as such and never shown as released-client passed", async (t) => {
    const { page } = await openCoverage(t);
    const text = await row(page, "soft-delete-retention").innerText();
    assert.match(text, /Product interface evidence, not a released client/);
    assert.doesNotMatch(text, /Released-client passed/i);
  });

  test("a shared-service owner is a named link to the owner's provider page row", async (t) => {
    const record = fixture();
    record.rows[4].scope = { disposition: "provided-by-shared-service", reason: "The shared network service supplies this.", owner: { provider: "shared-network", row: "shared-network/data/ExampleGet", concern: "shared-platform.network-access", api_version: "7.6", anchor: "docs/providers/shared-network/README.md#shared-network-data-exampleget" } };
    record.rows[4].concerns = ["shared-platform.network-access"];
    delete record.rows[4].gap;
    const ownerRecord = fixture();
    ownerRecord.provider = "shared-network";
    ownerRecord.rows = [ownerRecord.rows[2]];
    Object.assign(ownerRecord.rows[0], { service: "shared-network", id: "shared-network/data/ExampleGet", concerns: ["shared-platform.network-access"], concept: "Shared platform", surface: "data-plane" });
    const { page } = await openCoverage(t, { record, extra: [{ entry: { id: "shared-network", title: "Shared network", file: "shared-network.json" }, record: ownerRecord }] });
    const link = page.locator(".cat2-scope a[aria-label^='Owner']").first();
    await page.locator("fluent-tab", { hasText: "Example Secrets" }).click();
    await link.waitFor();
    assert.equal(await link.getAttribute("href"), "docs/providers/shared-network/README.md#shared-network-data-exampleget");
    assert.match(await link.getAttribute("aria-label"), /Owner's row for .*shared-network\/data\/ExampleGet/);
    assert.deepEqual(await axeViolations(page), []);
  });
});

describe("keyboard order, the accessibility tree and forced colors", () => {
  const stopsOf = async (page) => {
    // The drawer can receive focus before its opening transition brings the controls into view.
    await page.waitForFunction(() => {
      const dialog = document.querySelector("fluent-drawer[data-surface=catalog]")?.dialog;
      return dialog?.open && dialog.getAnimations().every((animation) => animation.playState === "finished");
    }, undefined, { timeout: WAIT });

    const stops = [];
    let inside = false;
    for (let step = 0; step < 150; step += 1) {
      await page.keyboard.press("Tab");
      const stop = await page.evaluate(() => {
        const element = document.activeElement;
        const root = document.querySelector(".cat-service");
        const order = [...root.querySelectorAll("a[href], summary, button, [tabindex]")].filter((item) => item.getAttribute("tabindex") !== "-1" && item.getClientRects().length > 0 && !item.closest("details:not([open]) > :not(summary)"));
        const index = order.indexOf(element);
        return {
          inside: index >= 0, index, tag: element.tagName.toLowerCase(), positive: Number(element.getAttribute("tabindex") ?? 0) > 0,
          name: element.getAttribute("aria-label") ?? element.textContent.trim().replace(/\s+/g, " "), total: order.length,
          scrolled: (() => { const box = element.getBoundingClientRect(); return box.width > 0 && box.height > 0; })(),
        };
      });
      if (stop.inside) { inside = true; stop.ring = (await focusRingOf(page)).lowest; stops.push(stop); } else if (inside) break;
    }
    return stops;
  };

  const enforcedRecord = () => {
    const record = fixture();
    record.rows[5].enforcement = [{ plane: "control", scope: "/", state: "enforced", evidence: "https://example.test/evidence/control" }, { plane: "data", scope: "/", state: "enforced", evidence: "https://example.test/evidence/data" }];
    return record;
  };

  test("tab visits every control of the catalog once, in the order they are drawn, each named, visible and with a focus ring", async (t) => {
    const { page } = await openCoverage(t);
    const stops = await stopsOf(page);
    assert.ok(stops.length >= 12, `only ${stops.length} stops`);
    assert.equal(stops.length, stops[0].total, "tab skipped a control or visited one twice");
    assert.deepEqual(stops.map((stop) => stop.index), stops.map((_, index) => index), "tab order differs from the drawn order");
    for (const stop of stops) {
      assert.equal(stop.positive, false, `${stop.name} sets a positive tabindex`);
      assert.ok(stop.name.length > 0 && stop.scrolled, `a stop has no name or no size: ${JSON.stringify(stop)}`);
      assert.ok(stop.ring >= 3, `${stop.name} shows a focus ring of ${stop.ring} to 1`);
    }
  });

  test("the role row's icons are tab stops in the order source, built, verified, each with a visible focus ring, and Enter opens and focuses its details", async (t) => {
    const { page } = await openCoverage(t);
    const stops = await stopsOf(page);
    const names = stops.map((stop) => stop.name);
    const at = (pattern) => names.findIndex((name) => pattern.test(name));
    const [source, built, verified] = [at(/^Source for Example Secrets Reader/), at(/^Partial\. Built for Example Secrets Reader/), at(/^Partial\. Verified evidence for Example Secrets Reader/)];
    assert.ok(source >= 0 && built === source + 1 && verified === built + 1, `${source} ${built} ${verified}`);
    for (const index of [source, built, verified]) assert.ok(stops[index].ring >= 3, `${names[index]}: ring ${stops[index].ring}`);
    await row(page, "00000000-0000-0000-0000-00000000a001").locator("td.cat2-built a.cat2-icon").click();
    assert.match(await page.evaluate(() => document.activeElement.closest("details")?.id ?? document.activeElement.id), /role-a001$/);
  });

  test("the accessibility tree names every icon and gives the enforcement labels as text", async (t) => {
    const { page, context } = await openCoverage(t);
    await page.locator("details[id$='role-a001'] summary").click();
    const listed = await accessibleNodes(page, context);
    assert.ok(listed.some((line) => line === "StaticText: Listed, not enforced"), "no 'Listed, not enforced' in the tree");
    const links = listed.filter((line) => line.startsWith("link: ") && /(Built|Verified)/.test(line));
    assert.ok(links.length >= 6, String(links.length));
    for (const line of links) assert.match(line, /^link: (Full|None|Partial)\b/, line);
    assert.equal(listed.some((line) => /^(link|button|combobox|StaticText): ?$/.test(line)), false, "an unnamed control or text node is exposed");

    const full = await openCoverage(t, { record: enforcedRecord() });
    await full.page.locator("details[id$='role-a001'] summary").click();
    const names = await accessibleNodes(full.page, full.context);
    assert.ok(names.some((line) => line === "StaticText: Enforced"), "no 'Enforced' in the tree");
    assert.equal(names.some((line) => line === "StaticText: Listed, not enforced"), false);
  });

  test("with forced colors active, each icon keeps its word and its mark, and the three icons paint differently", async (t) => {
    const { page } = await openCoverage(t, { open: { forcedColors: "active" } });
    assert.equal(await page.evaluate(() => matchMedia("(forced-colors: active)").matches), true);
    const kinds = {};
    for (const kind of ["full", "none", "partial"]) {
      const icon = page.locator(`.cat-service tr[data-id] .cat2-icon[data-icon='${kind}']`).first();
      await icon.waitFor();
      kinds[kind] = {
        word: (await icon.locator(".cat2-icon-label").innerText()).trim(),
        mark: (await icon.locator(".cat2-icon-mark").innerText()).trim(),
        border: await icon.locator(".cat2-icon-mark").evaluate((mark) => getComputedStyle(mark).borderTopWidth),
        label: await contrastOf(icon.locator(".cat2-icon-label")),
        picture: (await icon.screenshot()).toString("base64"),
      };
    }
    assert.deepEqual(Object.values(kinds).map((kind) => kind.word), ["Full", "None", "Partial"]);
    assert.equal(new Set(Object.values(kinds).map((kind) => kind.mark)).size, 3, "the marks are not three different shapes");
    assert.equal(new Set(Object.values(kinds).map((kind) => kind.picture)).size, 3, "two icons look the same in forced colors");
    for (const [kind, value] of Object.entries(kinds)) {
      assert.notEqual(value.border, "0px", `${kind} mark has no border`);
      assert.ok(value.label >= 4.5, `${kind} label contrast ${value.label}`);
    }
  });

  test("with forced colors active, the role labels, the filters and the links are still shown and axe finds no violation", async (t) => {
    const { page } = await openCoverage(t, { open: { forcedColors: "active" } });
    const stops = await stopsOf(page);
    assert.ok(stops.length >= 12);
    for (const stop of stops) assert.ok(stop.ring >= 3, `${stop.name}: ring ${stop.ring} in forced colors`);
    await page.locator("details[id$='role-a001'] summary").click();
    assert.match(await page.locator("details[id$='role-a001']").innerText(), /Enforcement: Listed, not enforced/);
    for (const select of await page.locator(".cat2-api, .cat2-sdk").all()) {
      const box = await select.boundingBox();
      assert.ok(box && box.width > 40 && box.height > 16);
      assert.notEqual(await select.evaluate((element) => getComputedStyle(element.control ?? element).borderTopStyle), "none");
    }
    assert.deepEqual(await axeViolations(page), []);
  });
});
