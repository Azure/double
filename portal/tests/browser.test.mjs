import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { createServer } from "node:http";
import test from "node:test";
import { chromium } from "playwright-core";

const dist = new URL("../dist/", import.meta.url);
const prefix = "/forwarded/portal/";
const types = { html: "text/html", css: "text/css", js: "text/javascript" };

// Opens the built portal behind a forwarded prefix. A file named by `slowAsset` arrives 300 ms late.
async function openPortal(t, slowAsset) {
  const server = createServer(async (req, res) => {
    if (req.url === `${prefix}api/status`) {
      res.writeHead(200, { "Content-Type": "application/json" });
      return res.end(JSON.stringify({
        status: "ready",
        version: "0.1.0",
        portal: { status: "running", address: `http://127.0.0.1:${server.address().port}/` },
        capabilities: ["directory check"],
      }));
    }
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
  await context.route("**/*", async (route) => {
    const url = route.request().url();
    if (!url.startsWith(base)) {
      failures.push(url);
      return route.abort();
    }
    if (url === base + slowAsset) await new Promise((resolve) => setTimeout(resolve, 300));
    return route.continue();
  });
  const page = await context.newPage();
  page.on("pageerror", (e) => failures.push(e.message));
  page.on("requestfailed", (req) => {
    if (req.failure()?.errorText !== "net::ERR_ABORTED") failures.push(req.url());
  });
  page.on("response", (res) => { if (!res.ok()) failures.push(`${res.status()} ${res.url()}`); });
  page.setDefaultTimeout(5000);
  const waitForStatus = async () => {
    await page.waitForFunction(() =>
      document.querySelector("#runtime-summary")?.textContent.startsWith("Ready"));
    await page.waitForLoadState("networkidle");
  };
  const pages = (await readdir(dist)).filter((file) => file.endsWith(".html")).sort();
  assert.ok(pages.includes("index.html"));
  t.after(() => assert.deepEqual(failures, []));
  return { page, base, pages, waitForStatus };
}

test("notice_visible_on_every_page", async (t) => {
  const { page, base, pages, waitForStatus } = await openPortal(t);
  const accessibility = await page.context().newCDPSession(page);
  for (const file of pages) {
    await page.goto(base + file);
    await waitForStatus();
    const notice = page.getByRole("note", { name: "Test double" });
    assert.equal(await notice.count(), 1, file);
    assert.ok(await notice.isVisible(), file);
    assert.match(await notice.ariaSnapshot(), /development and testing/i);
    assert.match(await notice.ariaSnapshot(), /not.*production/i);
    const { nodes } = await accessibility.send("Accessibility.getFullAXTree");
    assert.ok(nodes.some((n) => !n.ignored && n.role.value === "note" && n.name.value === "Test double"));
  }
});

test("live_runtime_status_is_visible", async (t) => {
  const { page, base, waitForStatus } = await openPortal(t);
  await page.goto(base + "index.html");
  await waitForStatus();
  assert.match(await page.locator("#runtime-summary").innerText(), /^Ready · Azure Double \d/);
  assert.match(await page.locator("#runtime-address").innerText(), /^http:\/\/127\.0\.0\.1:\d+\/$/);
  assert.equal(await page.locator("#runtime-capabilities").innerText(), "directory check");
});

test("keyboard_reaches_every_control", async (t) => {
  const { page, base, pages, waitForStatus } = await openPortal(t);
  for (const file of pages) {
    await page.goto(base + file);
    await waitForStatus();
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
  await Promise.all([page.waitForURL(base + "about.html"), page.getByRole("link", { name: "About", exact: true }).click()]);
  await waitForStatus();
  await Promise.all([page.waitForURL(base + "index.html"), page.getByRole("link", { name: "Overview", exact: true }).click()]);
  await waitForStatus();
  assert.equal(page.url(), base + "index.html");
});

test("workspace_link_works_as_soon_as_it_appears", async (t) => {
  const { page, base, waitForStatus } = await openPortal(t, "navigation.js");
  await page.goto(base + "index.html", { waitUntil: "commit" });
  await Promise.all([page.waitForURL(base + "about.html"), page.getByRole("link", { name: "About", exact: true }).click()]);
  await waitForStatus();
  assert.ok(await page.getByRole("heading", { name: "About", level: 1 }).isVisible());
});

test("workspace_navigation_uses_history_without_reloading", async (t) => {
  const { page, base, waitForStatus } = await openPortal(t);
  await page.goto(base + "index.html");
  await waitForStatus();
  let loads = 0;
  page.on("load", () => { loads += 1; });
  await Promise.all([
    page.waitForURL(base + "about.html"),
    page.getByRole("link", { name: "About", exact: true }).click(),
  ]);
  await waitForStatus();
  assert.equal(await page.getByRole("heading", { name: "About", level: 1 }).isVisible(), true);
  await Promise.all([
    page.waitForURL(base + "index.html"),
    page.getByRole("link", { name: "Overview", exact: true }).click(),
  ]);
  await waitForStatus();
  assert.equal(await page.getByRole("heading", { name: "Overview", level: 1 }).isVisible(), true);
  assert.equal(loads, 0);
});

// WCAG 2.2 contrast ratio of two opaque sRGB colors.
function contrast(first, second) {
  const luminance = (color) => {
    const [r, g, b] = color.match(/[\d.]+/g).slice(0, 3).map((value) => {
      const channel = value / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const [lighter, darker] = [luminance(first), luminance(second)].sort((a, b) => b - a);
  return (lighter + 0.05) / (darker + 0.05);
}

// Reads the focused element's outline color and, at the middle of each edge of the outline inside
// the viewport, the background of the element painted under it. The page itself is white.
function readRing() {
  const focused = document.activeElement;
  if (focused === document.body) return null;
  const label = focused.localName === "main" ? "main" : focused.innerText.trim();
  const style = getComputedStyle(focused);
  if (style.outlineStyle === "none") return { label, outline: "none", edges: [] };
  const box = focused.getBoundingClientRect();
  const out = parseFloat(style.outlineOffset) + parseFloat(style.outlineWidth) / 2;
  const [midX, midY] = [box.left + box.width / 2, box.top + box.height / 2];
  const points = { top: [midX, box.top - out], right: [box.right + out, midY], bottom: [midX, box.bottom + out], left: [box.left - out, midY] };
  const edges = [];
  for (const [edge, [x, y]] of Object.entries(points)) {
    if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
    let under = document.elementsFromPoint(x, y).find((element) => element === focused || !focused.contains(element));
    while (under && getComputedStyle(under).backgroundColor === "rgba(0, 0, 0, 0)") under = under.parentElement;
    edges.push({ edge, background: under ? getComputedStyle(under).backgroundColor : "rgb(255, 255, 255)" });
  }
  return { label, outline: style.outlineColor, edges };
}

test("focus_ring_contrasts_with_its_background", async (t) => {
  const { page, base, pages, waitForStatus } = await openPortal(t);
  for (const file of pages) {
    await page.goto(base + file);
    await waitForStatus();
    const reached = [];
    const check = (ring) => {
      assert.notEqual(ring.outline, "none", `${file} ${ring.label}`);
      for (const { edge, background } of ring.edges) {
        const ratio = contrast(ring.outline, background);
        assert.ok(ratio >= 3, `${file} ${ring.label} ${edge}: ${ring.outline} on ${background} is ${ratio.toFixed(2)}:1`);
      }
    };
    for (;;) {
      await page.keyboard.press("Tab");
      const ring = await page.evaluate(readRing);
      if (!ring) break;
      reached.push(ring.label);
      check(ring);
    }
    assert.ok(reached.includes("Skip to content"), file);
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    const main = await page.evaluate(readRing);
    assert.equal(main?.label, "main", file);
    check(main);
  }
});

test("local_files_navigate_offline", async (t) => {
  const browser = await chromium.launch({ executablePath: process.env.PORTAL_BROWSER });
  t.after(() => browser.close());
  const context = await browser.newContext({ offline: true, serviceWorkers: "block" });
  const page = await context.newPage();
  await page.goto(new URL("index.html", dist).href);
  await Promise.all([page.waitForEvent("load"), page.getByRole("link", { name: "About", exact: true }).click()]);
  assert.equal(page.url(), new URL("about.html", dist).href);
  assert.ok(await page.getByRole("heading", { name: "About", level: 1 }).isVisible());
  const notice = page.getByRole("note", { name: "Test double" });
  assert.ok(await notice.isVisible());
  assert.match(await notice.innerText(), /not.*production/i);
});
