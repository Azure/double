import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import test from "node:test";
import { chromium } from "playwright-core";

const dist = new URL("../dist/", import.meta.url);
const routes = [["index.html", "Overview"], ["about.html", "About"]];
const prefix = "/forwarded/portal/";
const types = { html: "text/html", css: "text/css", js: "text/javascript" };

test("both pages keep navigation, notice and keyboard focus under a forwarded prefix", async (t) => {
  const server = createServer(async (req, res) => {
    const name = req.url.slice(prefix.length) || "index.html";
    if (req.url.startsWith(prefix) && /^[\w.-]+$/.test(name)) {
      try {
        const bytes = await readFile(new URL(name, dist));
        res.writeHead(200, { "Content-Type": types[name.split(".").pop()] });
        return res.end(bytes);
      } catch { /* Missing built asset. */ }
    }
    res.writeHead(404).end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => server.close());
  const base = `http://127.0.0.1:${server.address().port}${prefix}`;
  const browser = await chromium.launch({ executablePath: process.env.PORTAL_BROWSER });
  t.after(() => browser.close());
  const context = await browser.newContext({ serviceWorkers: "block" });
  const failures = [];
  await context.route("**/*", (route) => {
    if (route.request().url().startsWith(base)) return route.continue();
    failures.push(route.request().url());
    return route.abort();
  });
  const page = await context.newPage();
  const accessibility = await context.newCDPSession(page);
  page.on("pageerror", (e) => failures.push(e.message));
  page.on("requestfailed", (req) => failures.push(req.url()));
  page.on("response", (res) => { if (!res.ok()) failures.push(res.url()); });
  for (const [file, name] of routes) {
    await page.goto(base + file);
    assert.equal(await page.getByRole("heading", { name, exact: true }).count(), 1);
    const notice = page.getByRole("note", { name: "Test double" });
    assert.match(await notice.ariaSnapshot(), /development and testing/i);
    assert.match(await notice.ariaSnapshot(), /not.*production/i);
    const { nodes } = await accessibility.send("Accessibility.getFullAXTree");
    assert.ok(nodes.some((n) => !n.ignored && n.role.value === "note" && n.name.value === "Test double"));
    const current = page.getByRole("navigation", { name: "Portal" }).getByRole("link", { name, exact: true });
    assert.equal(await current.getAttribute("aria-current"), "page");
    const order = ["Skip to content", "Azure Double", "Overview", "About"];
    for (const [key, sequence] of [["Tab", order], ["Shift+Tab", order.toReversed()]]) {
      for (const label of sequence) {
        await page.keyboard.press(key);
        const focused = page.locator(":focus-visible").last();
        assert.equal((await focused.innerText()).trim(), label);
        assert.notEqual(await focused.evaluate((el) => getComputedStyle(el).outlineStyle), "none");
      }
      if (key === "Tab") {
        await page.keyboard.press("Tab");
        assert.equal(await page.evaluate(() => document.activeElement === document.body), true);
      }
    }
    await page.keyboard.press("Enter");
    assert.equal(await page.locator("main:focus").count(), 1);
  }
  await page.getByRole("link", { name: "Overview", exact: true }).click();
  assert.equal(page.url(), base + "index.html");
  assert.deepEqual(failures, []);

  const offline = await browser.newContext({ offline: true });
  const local = await offline.newPage();
  await local.goto(new URL("index.html", dist).href);
  await local.getByRole("link", { name: "About", exact: true }).click();
  assert.equal(await local.getByRole("heading", { name: "About" }).count(), 1);
  assert.equal(await local.evaluate(() => navigator.onLine), false);
});
