// Checks how the Management page behaves when there is nothing to manage, when the listing fails,
// and when an input is wrong before anything is sent. Run with `npm run test:management`.

import assert from "node:assert/strict";
import test from "node:test";
import { PREFIX, cli, getJson, launch, openManagement, portalRun, startInstance } from "./harness.mjs";
import { openPage } from "./pages.mjs";

const IMPORT = "azure-double example item import";

test("management_page_without_operations_says_so", async (t) => {
  const instance = await startInstance(t);
  const context = await launch(t);
  await context.route(`**${PREFIX}`, (route) => route.fulfill({
    status: 200, contentType: "application/json", body: JSON.stringify({ operations: [] }),
  }));
  const { page, requests } = await openManagement(t, instance.portal, context);
  assert.equal(await page.locator("#operations-summary").innerText(), "0 operations");
  assert.ok(await page.getByText("No management operations", { exact: true }).isVisible());
  assert.equal(await page.locator("main form, main button, main table").count(), 0);
  assert.deepEqual(requests, []);
});

test("management_page_reports_a_failed_listing", async (t) => {
  const instance = await startInstance(t);
  const context = await launch(t);
  await context.route(`**${PREFIX}`, (route) => route.fulfill({
    status: 503, contentType: "application/json",
    body: JSON.stringify({ error: { code: "Unavailable", message: "The catalog is starting." } }),
  }));
  const { page } = await openPage(t, instance.portal, "management.html", context);
  const summary = page.locator("#operations-summary");
  assert.equal(await summary.getAttribute("data-state"), "error");
  assert.equal(await summary.innerText(), "Couldn't load the management operations. Unavailable: The catalog is starting.");
  assert.equal(await page.locator("main form").count(), 0);
});

test("document_field_reads_a_file", async (t) => {
  const instance = await startInstance(t);
  const { page } = await openManagement(t, instance.portal);
  const form = page.locator(`form[data-command="${IMPORT}"]`);
  // A byte order mark, as some Windows editors write, is read past, as the command line reads past it.
  await form.getByLabel("items file").setInputFiles({
    name: "colors.json", mimeType: "application/json", buffer: Buffer.from('\uFEFF{ "delta": "gold" }'),
  });
  // The page reads the file after the change event, so the text arrives a moment later.
  const items = form.locator('textarea[name="items"]');
  await page.waitForFunction((box) => box.value !== "", await items.elementHandle());
  assert.equal(await items.inputValue(), '{ "delta": "gold" }');
  assert.equal(await form.locator("[data-command-line]").innerText(), `${IMPORT} --items colors.json`);
  const ran = await portalRun(page, IMPORT, { items: await items.inputValue() });
  assert.equal(ran.outcome, "ok", ran.text);
  // The table shows a list as one line of JSON text, not as an array.
  assert.deepEqual(ran.value, [{ name: "delta", value: "gold", tags: '["gold"]', etag: '"1"' }]);
  const listed = await cli(["example", "item", "list", "--output", "json"], instance.portal);
  assert.deepEqual(JSON.parse(listed.stdout), [{ name: "delta", value: "gold", tags: ["gold"], etag: '"1"' }]);
});

test("document_field_shows_a_file_that_reads_slowly", async (t) => {
  const instance = await startInstance(t);
  const context = await launch(t);
  // A slow disk or a large file: the browser's file read takes 3 seconds before it answers.
  await context.addInitScript(() => {
    const read = Blob.prototype.text;
    File.prototype.text = function () {
      return new Promise((resolve) => setTimeout(resolve, 3000)).then(() => read.call(this));
    };
  });
  const { page } = await openManagement(t, instance.portal, context);
  const form = page.locator(`form[data-command="${IMPORT}"]`);
  await form.getByLabel("items file").setInputFiles({
    name: "colors.json", mimeType: "application/json", buffer: Buffer.from('{ "delta": "gold" }'),
  });
  const items = form.locator('textarea[name="items"]');
  await page.waitForFunction((box) => box.value !== "", await items.elementHandle());
  assert.equal(await items.inputValue(), '{ "delta": "gold" }');
  assert.equal(await form.locator("[data-command-line]").innerText(), `${IMPORT} --items colors.json`);
});

test("wrong_input_is_refused_before_sending", async (t) => {
  const instance = await startInstance(t);
  const { page, requests } = await openManagement(t, instance.portal);
  const notJson = await portalRun(page, IMPORT, { items: "{ nope" });
  assert.equal(notJson.outcome, "error");
  assert.match(notJson.text, /^--items needs a JSON file \(.+\)\.$/);
  const missing = await portalRun(page, "azure-double example item show", {});
  assert.equal(missing.outcome, "error");
  assert.equal(missing.text, 'Missing a value for "--name".');
  const ran = await cli(["example", "item", "show"], instance.portal);
  assert.equal(ran.code, 2);
  assert.match(ran.stderr, /^Missing a value for "--name"\./);
  assert.deepEqual(requests, []);
  assert.deepEqual(await getJson(instance.portal, `${PREFIX}/example/items`), { status: 200, body: [] });
});

test("each_form_shows_its_command", async (t) => {
  const instance = await startInstance(t);
  const { page } = await openManagement(t, instance.portal);
  const set = page.locator('form[data-command="azure-double example item set"]');
  const line = set.locator("[data-command-line]");
  assert.equal(await line.innerText(), "azure-double example item set");
  await set.locator('[name="name"]').fill("alpha two");
  await set.locator('[name="value"]').fill("it's blue");
  await set.locator('[name="if-match"]').fill("1");
  assert.equal(await line.innerText(), `azure-double example item set --name 'alpha two' --value 'it'"'"'s blue' --if-match 1`);
  const imported = page.locator(`form[data-command="${IMPORT}"]`);
  await imported.locator('textarea[name="items"]').fill('{ "gamma": "teal" }');
  assert.equal(await imported.locator("[data-command-line]").innerText(), `${IMPORT} --items items.json`);
});
