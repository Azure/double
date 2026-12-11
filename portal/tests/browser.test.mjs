import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { createServer } from "node:http";
import test from "node:test";
import { chromium } from "playwright-core";

const dist = new URL("../dist/", import.meta.url);
const prefix = "/forwarded/portal/";
const types = { html: "text/html", css: "text/css", js: "text/javascript" };

async function openPortal(t) {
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
  page.on("pageerror", (e) => failures.push(e.message));
  page.on("requestfailed", (req) => failures.push(req.url()));
  page.on("response", (res) => { if (!res.ok()) failures.push(res.url()); });
  page.setDefaultTimeout(5000);
  const pages = (await readdir(dist)).filter((file) => file.endsWith(".html")).sort();
  assert.ok(pages.includes("index.html"));
  t.after(() => assert.deepEqual(failures, []));
  return { page, base, pages };
}

test("notice_visible_on_every_page", async (t) => {
  const { page, base, pages } = await openPortal(t);
  const accessibility = await page.context().newCDPSession(page);
  for (const file of pages) {
    await page.goto(base + file);
    const notice = page.getByRole("note", { name: "Test double" });
    assert.equal(await notice.count(), 1, file);
    assert.ok(await notice.isVisible(), file);
    assert.match(await notice.ariaSnapshot(), /development and testing/i);
    assert.match(await notice.ariaSnapshot(), /not.*production/i);
    const { nodes } = await accessibility.send("Accessibility.getFullAXTree");
    assert.ok(nodes.some((n) => !n.ignored && n.role.value === "note" && n.name.value === "Test double"));
  }
});

test("keyboard_reaches_every_control", async (t) => {
  const { page, base, pages } = await openPortal(t);
  for (const file of pages) {
    await page.goto(base + file);
    const name = await page.getByRole("heading", { level: 1 }).innerText();
    const current = page.getByRole("navigation", { name: "Portal" }).getByRole("link", { name, exact: true });
    assert.equal(await current.getAttribute("aria-current"), "page");
    const navigation = page.getByRole("navigation", { name: "Portal" }).getByRole("link", { name: /.+/ });
    const labels = await navigation.allInnerTexts();
    assert.deepEqual(labels.slice(0, 2), ["Overview", "About"]);
    const order = ["Skip to content", "Azure Double", ...labels];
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
  await page.getByRole("link", { name: "About", exact: true }).click();
  assert.equal(page.url(), base + "about.html");
});
