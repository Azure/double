// The extension host in the portal that the Azure Double executable serves, not the fixture
// server: an installed provider's header action appears in the header and works, with the
// portal's own links first in the keyboard order.
//
// Run from the portal folder with AZURE_DOUBLE_EXAMPLE set to the
// azure-double-example-with-faults executable; portal/browser.mjs chooses the browser:
//   node --test --test-concurrency=1 extensions/tests/executable.test.mjs

import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { WAIT, launch } from "./harness.mjs";
import { startInstance } from "../../tests/management/harness.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

test("the example provider's header action appears in the executable's portal and announces its provider", async (t) => {
  const { portal } = await startInstance(t);
  const context = await browser.newContext({ serviceWorkers: "block" });
  t.after(() => context.close());
  const page = await context.newPage();
  page.setDefaultTimeout(WAIT);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  // The browser asks for /favicon.ico on its own, and the portal names no icon.
  page.on("console", (message) => {
    const url = message.location().url ?? "";
    if (message.type() === "error" && !url.endsWith("/favicon.ico")) errors.push(`${message.text()} ${url}`);
  });
  await page.goto(portal);
  await page.evaluate(() => window.portalExtensions.ready);

  const registry = await page.evaluate(() => window.portalExtensions.registry);
  assert.deepEqual(registry.providers.map((provider) => provider.provider).sort(), ["example", "observability"]);
  assert.deepEqual(registry.refused, []);
  const action = page.locator('header [data-extension-slot="example/about"] fluent-button');
  assert.equal(await action.getAttribute("aria-label"), "Example provider");

  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "Example provider");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.body.textContent.includes("The example provider is installed."));
  assert.deepEqual(errors, []);
});
