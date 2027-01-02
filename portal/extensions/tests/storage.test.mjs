import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { SCHEMES, axeViolations, launch, openPortal } from "./harness.mjs";
import { installed, pageAddress } from "./samples.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const path = "/api/management/storage/accounts";
const descriptor = installed({
  provider: "storage", title: "Storage", summary: "Local storage resources.",
  pages: [{
    id: "accounts", title: "Storage accounts", module: "./extensions/storage/accounts.js",
    summary: "Filter local accounts by tag and select accounts to manage together.",
  }],
});
const accounts = ["lake", "photos", "archive"].map((name, index) => ({
  etag: `"${index + 1}"`,
  account: {
    name, location: "westus", kind: "StorageV2", sku: { name: "Standard_LRS" },
    id: `/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/${name}`,
    tags: { Team: index === 2 ? "Red" : "Blue" },
  },
}));

async function open(t, options = {}) {
  const { page } = await openPortal(browser, t, {
    descriptor, path: `index.html${pageAddress("storage", "accounts")}`,
    routes: { [`GET ${path}`]: () => [200, accounts] }, ...options,
  });
  return page;
}

for (const scheme of SCHEMES) {
  test(`Storage accounts: filters, column choices and confirmation are accessible in ${scheme}`, async (t) => {
    const page = await open(t, { scheme, reducedMotion: "reduce" });
    const button = (name) => page.getByRole("button", { name, exact: true });
    const check = (name) => page.getByRole("checkbox", { name, exact: true });
    await check("Select archive").waitFor();
    assert.deepEqual(await axeViolations(page), []);
    assert.ok(await button("Move").isDisabled());
    assert.match(await button("Move").getAttribute("title"), /not available/i);
    await check("Select archive").check();
    await button("Add filter").click();
    await page.getByLabel("Tag name").selectOption({ label: "Team" });
    await page.getByLabel("Tag value").selectOption({ label: "Blue" });
    await button("Apply filter").click();
    assert.ok(await button("Remove filter: Team == Blue").isVisible());
    assert.equal(await check("Select archive").count(), 0);
    assert.ok(await button("Delete").isDisabled());
    await button("Edit columns").click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel("Location").uncheck();
    assert.deepEqual(await axeViolations(page), []);
    await button("Apply").click();
    assert.equal(await page.getByRole("columnheader", { name: "Location" }).count(), 0);
    await check("Select all visible accounts").press("Space");
    await button("Delete").click();
    assert.match(await dialog.innerText(), /lake/);
    assert.match(await dialog.innerText(), /photos/);
    assert.doesNotMatch(await dialog.innerText(), /archive/);
    assert.ok(await dialog.getByRole("button", { name: "Delete" }).isDisabled());
    assert.deepEqual(await axeViolations(page), []);
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "hidden" });
    assert.ok(await button("Delete").evaluate((node) => node.matches(":focus")));
    await button("Remove filter: Team == Blue").click();
    assert.ok(await check("Select archive").isVisible());
  });
}

test("a bulk delete uses the listed versions and identifies a changed account", async (t) => {
  const deletes = [];
  const page = await open(t, { routes: {
    [`GET ${path}`]: () => [200, accounts.filter(({ account }) => !deletes.length || account.name !== "lake")],
    [`DELETE ${path}/*`]: (request, url) => {
      deletes.push([url.pathname, request.headers["if-match"]]);
      return url.pathname.endsWith("/lake") ? [204] : [412, { error: { code: "PreconditionFailed", message: "Refresh first." } }];
    },
  } });
  await page.getByLabel("Select lake").check();
  await page.getByLabel("Select photos").check();
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  assert.deepEqual(deletes, []);
  await page.getByLabel("Confirm deletion").fill("delete");
  assert.ok(await page.getByRole("dialog").getByRole("button", { name: "Delete" }).isDisabled());
  await page.getByLabel("Confirm deletion").fill("DELETE");
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await page.getByRole("alert").getByText(/photos.*Refresh first/).waitFor();
  assert.deepEqual(deletes.sort(), [[`${path}/lake`, '"1"'], [`${path}/photos`, '"2"']]);
  assert.equal(await page.getByLabel("Select lake").count(), 0);
  assert.ok(await page.getByLabel("Select archive").isVisible());
  assert.match(await page.getByRole("region", { name: "Notifications" }).innerText(), /1 failed/);
});

test("sorting retains selection and Assign tags preserves unrelated tags and versions", async (t) => {
  const updates = [];
  const page = await open(t, { routes: {
    [`GET ${path}`]: () => [200, accounts],
    [`PUT ${path}/*/tags`]: (request, url, body) => {
      updates.push([url.pathname, request.headers["if-match"], body.tags]);
      return [200, accounts[0]];
    },
  } });
  const command = (name) => page.getByRole("button", { name, exact: true });
  await page.getByLabel("Select lake").check();
  await page.getByLabel("Select archive").check();
  const heading = page.getByRole("columnheader", { name: "Name", exact: true });
  await heading.getByRole("button").click();
  assert.equal(await heading.getAttribute("aria-sort"), "ascending");
  assert.deepEqual(await page.getByRole("rowheader").allTextContents(), ["archive", "lake", "photos"]);
  await heading.getByRole("button").press("Enter");
  assert.equal(await heading.getAttribute("aria-sort"), "descending");
  assert.ok(await page.getByLabel("Select lake").isChecked());
  await command("Assign tags").click();
  await page.getByLabel("Tag name").fill("Owner");
  await page.getByLabel("Tag value").fill("Design");
  assert.deepEqual(await axeViolations(page), []);
  await command("Save").click();
  await page.getByText("2 saved · 0 failed").waitFor();
  assert.deepEqual(updates.sort(), [
    [`${path}/archive/tags`, '"3"', { Team: "Red", Owner: "Design" }],
    [`${path}/lake/tags`, '"1"', { Team: "Blue", Owner: "Design" }],
  ]);
});

test("reduced motion suppresses shimmer, count animation, pane slide and toast transitions", async (t) => {
  let ready;
  const pending = new Promise((resolve) => { ready = resolve; });
  const page = await open(t, { reducedMotion: "reduce", routes: {
    [`GET ${path}`]: async () => { await pending; return [200, accounts]; },
  } });
  const still = async () => assert.deepEqual(await page.evaluate(() =>
    document.querySelector(".resource-list").getAnimations({ subtree: true }).map((a) => a.animationName)), []);
  await page.getByText("Loading resources…").waitFor();
  await still();
  ready();
  await page.getByLabel("Select lake").check();
  await still();
  await page.getByRole("button", { name: "Edit columns" }).click();
  await still();
  await page.getByRole("button", { name: "Apply", exact: true }).click();
  await page.getByText("Columns saved.").waitFor();
  await still();
});

test("a failed read is not an empty list and Refresh retries it", async (t) => {
  let retry = false;
  const page = await open(t, { routes: {
    [`GET ${path}`]: () => retry ? [200, []] : [503, { error: { code: "Unavailable", message: "Start Storage." } }],
  } });
  await page.getByText(/Start Storage/).waitFor();
  retry = true;
  await page.getByRole("button", { name: "Refresh" }).click();
  await page.getByText("No storage accounts").waitFor();
  assert.deepEqual(await axeViolations(page), []);
});

test("long tags stay inside the table at narrow widths and a reduced-motion panel opens without animation", async (t) => {
  const row = { ...accounts[0], account: { ...accounts[0].account, tags: { ["a".repeat(120)]: "" } } };
  const page = await open(t, {
    width: 390, reducedMotion: "reduce", routes: { [`GET ${path}`]: () => [200, [row]] },
  });
  await page.getByLabel("Select lake").waitFor();
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await page.getByRole("button", { name: "Edit columns" }).click();
  const dialog = page.getByRole("dialog");
  assert.equal(await dialog.evaluate((node) => getComputedStyle(node).animationName), "none");
  await dialog.getByLabel("Location").uncheck();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  assert.ok(await page.getByRole("columnheader", { name: "Location" }).isVisible());
});
