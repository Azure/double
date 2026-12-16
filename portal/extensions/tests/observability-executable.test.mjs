// The observability view in a real browser against the real server: the page opens from the header
// button, and requests made with plain HTTP calls show up as hubs, service boxes, dots that end
// green or red, and a resource that floats into the service that owns it. Nothing here is a
// fixture.
//
// Run from the portal folder with AZURE_DOUBLE_EXAMPLE set to the
// azure-double-example-with-faults executable; portal/browser.mjs chooses the browser. Set
// OBSERVABILITY_SHOTS to a folder to keep a screenshot per color scheme:
//   node --test --test-concurrency=1 extensions/tests/observability-executable.test.mjs

import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { after, before, describe, test } from "node:test";
import { SCHEMES, WAIT, launch } from "./harness.mjs";
import { startInstance } from "../../tests/management/harness.mjs";

const SHOTS = process.env.OBSERVABILITY_SHOTS;
const RESOURCE = "/subscriptions/00000000-0000-4000-8000-000000000001/resourceGroups/demo/providers/Contoso.Example/widgets/alpha";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

for (const scheme of SCHEMES) {
  describe(`the observability view on the real server in ${scheme}`, () => {
    test("draws the hubs and services, a dot per request in its result color, and the example provider's resource", async (t) => {
      const { portal, endpoints } = await startInstance(t);
      const call = (host, method, path) => fetch(new URL(path, endpoints[host]), {
        method, body: method === "PUT" ? "{}" : undefined, headers: { "content-type": "application/json" },
      });
      const context = await browser.newContext({ colorScheme: scheme, viewport: { width: 1280, height: 800 }, locale: "en-US", serviceWorkers: "block" });
      t.after(() => context.close());
      const page = await context.newPage();
      page.setDefaultTimeout(WAIT);
      const failures = [];
      page.on("pageerror", (error) => failures.push(error.message));
      page.on("response", (response) => { if (!response.ok()) failures.push(`${response.status()} ${response.url()}`); });
      await page.goto(portal);
      await page.evaluate(() => window.portalExtensions.ready);

      const action = page.locator("header [data-extension-slot='observability/observe'] fluent-button");
      await action.waitFor();
      assert.equal((await action.textContent()).trim(), "Observe services");
      await action.click();
      await page.locator(".og-canvas").waitFor();
      const node = (id) => page.locator(`.og-node[data-node='${id}']`);
      for (const id of ["clients", "arm", "entra", "example", "monitor"]) await node(id).waitFor();
      assert.equal(await node("example").getAttribute("data-state"), "on");
      assert.equal(await node("arm").getAttribute("data-state"), "on");

      // The first poll is the baseline, so the requests below are the ones that draw dots.
      await page.waitForTimeout(1500);
      await page.getByRole("button", { name: /^example: show resources/ }).click();
      assert.equal((await call("resourceManager", "GET", "/example/v1.0/origins")).status, 200);
      assert.equal((await call("resourceManager", "GET", "/no-such-path")).status, 501);
      assert.equal((await call("keyVault", "GET", "/example/v1.0/host")).status, 200);
      assert.equal((await call("resourceManager", "PUT", `${RESOURCE}?api-version=2024-01-01`)).status, 200);

      await page.locator(".og-dot[data-result='ok']").first().waitFor();
      await page.locator(".og-dot[data-result='bad']").first().waitFor();
      const resource = page.locator("[data-resource]").filter({ hasText: "alpha" });
      await resource.waitFor();
      assert.equal(await resource.locator("title").textContent(), "Contoso.Example/widgets");
      assert.ok(await node("example").locator("[data-resource]").count() >= 1, "the resource is inside the example's box");

      if (SHOTS) {
        await mkdir(SHOTS, { recursive: true });
        await page.screenshot({ path: `${SHOTS}/observability-real-${scheme}.png` });
      }

      // Choosing a dot opens the raw trace of the request it stands for.
      await page.locator(".og-dot").first().dispatchEvent("click");
      const blade = page.locator("[data-surface='trace']");
      await blade.locator("pre").waitFor();
      const trace = JSON.parse(await blade.locator("pre").innerText());
      assert.ok(Number.isInteger(trace.sequence) && typeof trace.path === "string", "the trace is a monitor entry");
      assert.match(await blade.locator("[data-field='correlation']").innerText(), /^Correlation ID: (none|[0-9a-f-]{36})$/);

      await page.keyboard.press("Escape");
      await blade.waitFor({ state: "detached" });
      const inside = () => page.evaluate(() => {
        const canvas = document.querySelector(".og-canvas").getBoundingClientRect();
        return [...document.querySelectorAll(".og-node")].filter((node) => {
          const box = node.getBoundingClientRect();
          return box.left < canvas.left - 0.5 || box.right > canvas.right + 0.5 || box.top < canvas.top - 0.5 || box.bottom > canvas.bottom + 0.5;
        }).map((node) => node.dataset.node);
      });
      assert.deepEqual(await inside(), [], "every node is inside the canvas at 1280 by 800");
      await page.setViewportSize({ width: 1920, height: 1080 });
      await page.waitForTimeout(400);
      assert.deepEqual(await inside(), [], "every node is inside the canvas at 1920 by 1080");
      assert.deepEqual(failures.filter((failure) => !failure.endsWith("/favicon.ico")), []);
    });
  });
}
