import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import { createServer, request } from "node:http";
import test from "node:test";
import { webDarkTheme, webLightTheme } from "@fluentui/tokens";
import { chromium } from "playwright-core";
import { launchBrowser } from "../browser.mjs";
import { startPortal, themes } from "../launch.mjs";
import { contrast, readRing } from "./focus.mjs";

const dist = new URL("../dist/", import.meta.url);
const prefix = "/forwarded/portal/";

// Serves the portal beneath a path prefix, as a port forwarder that mounts it at a path does.
async function forward(t, origin) {
  const portal = new URL(origin);
  const server = createServer((req, res) => {
    if (!req.url.startsWith(prefix)) return res.writeHead(404).end();
    const path = "/" + req.url.slice(prefix.length);
    const upstream = request({ host: portal.hostname, port: portal.port, path, method: req.method }, (reply) => {
      res.writeHead(reply.statusCode, reply.headers);
      reply.pipe(res);
    });
    upstream.on("error", () => res.writeHead(502).end());
    upstream.end();
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }));
  return `http://127.0.0.1:${server.address().port}${prefix}`;
}

// Starts the real portal behind a forwarded prefix and opens a browser in the named operating
// system theme. A file named by `slowAsset` arrives 300 ms late.
async function openPortal(t, theme, slowAsset) {
  const portal = await startPortal();
  t.after(() => portal.stop());
  const base = await forward(t, portal.url);
  const browser = await launchBrowser(chromium, { args: themes[theme] });
  t.after(() => browser.close());
  // The page reads the theme from the browser's operating system settings, not from emulation.
  const context = await browser.newContext({
    serviceWorkers: "block", colorScheme: "no-override", forcedColors: "no-override", contrast: "no-override",
  });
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

function eachTheme(name, check) {
  test(name, async (t) => {
    for (const theme of Object.keys(themes)) {
      await t.test(theme, (t) => check(t, theme));
    }
  });
}

const rgb = (hex) => `rgb(${hex.match(/\w\w/g).map((pair) => parseInt(pair, 16)).join(", ")})`;

// Resolves a CSS color as the page renders it, including system colors in forced colors mode.
const resolve = (page, color) => page.evaluate((value) => {
  const probe = document.body.appendChild(document.createElement("span"));
  probe.style.color = value;
  const resolved = getComputedStyle(probe).color;
  probe.remove();
  return resolved;
}, color);

eachTheme("notice_visible_on_every_page", async (t, theme) => {
  const { page, base, pages, waitForStatus } = await openPortal(t, theme);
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
  const { page, base, waitForStatus } = await openPortal(t, "light");
  await page.goto(base + "index.html");
  await waitForStatus();
  assert.match(await page.locator("#runtime-summary").innerText(), /^Ready · Azure Double \d/);
  assert.match(await page.locator("#runtime-address").innerText(), /^http:\/\/127\.0\.0\.1:\d+\/$/);
  assert.equal(await page.locator("#runtime-capabilities").innerText(), "directory check");
});

eachTheme("keyboard_reaches_every_control", async (t, theme) => {
  const { page, base, pages, waitForStatus } = await openPortal(t, theme);
  for (const file of pages) {
    await page.goto(base + file);
    await waitForStatus();
    // The observability header action joins the page once the host has started it.
    await page.evaluate(() => window.portalExtensions.ready);
    const name = await page.getByRole("heading", { level: 1 }).innerText();
    const current = page.getByRole("navigation", { name: "Portal" }).getByRole("link", { name, exact: true });
    assert.equal(await current.getAttribute("aria-current"), "page");
    const navigation = page.getByRole("navigation", { name: "Portal" }).getByRole("link", { name: /.+/ });
    const labels = await navigation.allInnerTexts();
    assert.deepEqual(labels, ["Overview", "All services", "Services", "Management", "Directory", "Faults", "Feature flags", "Azure DevOps", "About", "Observability"]);
    // The search box has no text of its own; its accessible name stands for it.
    const order = ["Skip to content", "Azure Double", "Search this local cloud", "Observe services", ...labels];
    for (const [key, sequence] of [["Tab", order], ["Shift+Tab", order.toReversed()]]) {
      for (const label of sequence) {
        await page.keyboard.press(key);
        const focused = page.locator(":focus-visible").last();
        assert.equal((await focused.innerText()).trim() || await focused.getAttribute("aria-label"), label);
        const style = await focused.evaluate((el) => {
          const { outlineStyle, outlineWidth } = getComputedStyle(el);
          return { outlineStyle, outlineWidth };
        });
        assert.notEqual(style.outlineStyle, "none", `${label} in ${theme}`);
        assert.ok(parseFloat(style.outlineWidth) >= 2, `${label} in ${theme}: ${style.outlineWidth}`);
      }
      if (key === "Tab") {
        // After the navigation, focus moves into the page's own controls, or past the end of a page
        // that has none.
        await page.keyboard.press("Tab");
        assert.equal(await page.evaluate(() => document.activeElement === document.body
          || document.querySelector("main").contains(document.activeElement)), true, `${file} in ${theme}`);
      }
    }
    await page.keyboard.press("Enter");
    assert.equal(await page.locator("main:focus").count(), 1);
  }
  await Promise.all([page.waitForEvent("load"), page.getByRole("link", { name: "Overview", exact: true }).click()]);
  await waitForStatus();
  assert.equal(page.url(), base + "index.html");
  await Promise.all([page.waitForEvent("load"), page.getByRole("link", { name: "About", exact: true }).click()]);
  await waitForStatus();
  assert.equal(page.url(), base + "about.html");
  await waitForStatus();
});

test("workspace_link_works_as_soon_as_it_appears", async (t) => {
  const { page, base, waitForStatus } = await openPortal(t, "light", "navigation.js");
  await page.goto(base + "index.html", { waitUntil: "commit" });
  await Promise.all([
    page.waitForURL(base + "about.html"),
    page.getByRole("link", { name: "About", exact: true }).click(),
  ]);
  await waitForStatus();
  assert.ok(await page.getByRole("heading", { name: "About", level: 1 }).isVisible());
});

eachTheme("focus_ring_contrasts_with_its_background", async (t, theme) => {
  const { page, base, pages, waitForStatus } = await openPortal(t, theme);
  for (const file of pages) {
    await page.goto(base + file);
    await waitForStatus();
    const reached = [];
    const check = (ring) => {
      assert.notEqual(ring.outline, "none", `${theme} ${file} ${ring.label}`);
      assert.ok(ring.edges.length > 0, `${theme} ${file} ${ring.label}: no edge in view`);
      for (const { edge, background } of ring.edges) {
        const ratio = contrast(ring.outline, background);
        assert.ok(ratio >= 3, `${theme} ${file} ${ring.label} ${edge}: ${ring.outline} on ${background} is ${ratio.toFixed(2)}:1`);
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

test("translucent_focus_outline_is_blended_before_its_contrast_is_measured", () => {
  assert.equal(contrast("rgba(0, 0, 0, 0.5)", "rgb(255, 255, 255)").toFixed(2), "3.98");
  assert.equal(contrast("rgb(0, 0, 0)", "rgb(255, 255, 255)").toFixed(2), "21.00");
});

test("translucent_background_is_blended_over_what_is_under_it", async (t) => {
  const browser = await launchBrowser(chromium);
  t.after(() => browser.close());
  const page = await browser.newPage();
  const ring = "outline: 3px solid rgb(0, 0, 0); outline-offset: 2px";
  await page.setContent(`<body style="margin: 0; background: rgb(0, 0, 0)">
    <div style="padding: 40px; background: rgba(255, 255, 255, 0.5)"><button style="${ring}">Half</button></div>
    <div style="padding: 40px; background: rgba(255, 255, 255, 0)"><button style="${ring}">Clear</button></div></body>`);
  for (const [label, painted] of [["Half", "rgb(127.5, 127.5, 127.5)"], ["Clear", "rgb(0, 0, 0)"]]) {
    await page.getByRole("button", { name: label }).focus();
    const { edges } = await page.evaluate(readRing);
    assert.deepEqual(edges.map(({ background }) => background), [painted, painted, painted, painted], label);
  }
});

eachTheme("theme_follows_the_os", async (t, theme) => {
  const { page, base, pages, waitForStatus } = await openPortal(t, theme);
  const fluent = { light: webLightTheme, dark: webDarkTheme }[theme];
  for (const file of pages) {
    await page.goto(base + file);
    await waitForStatus();
    await page.waitForFunction(() => customElements.get("fluent-link"));
    const body = await page.locator("body").evaluate((el) => {
      const { color, backgroundColor } = getComputedStyle(el);
      return { color, backgroundColor };
    });
    const link = page.getByRole("navigation", { name: "Portal" }).getByRole("link", { name: "About", exact: true });
    const linkColor = await link.evaluate((el) => getComputedStyle(el).color);
    const header = await page.locator("header").evaluate((el) => getComputedStyle(el).backgroundColor);
    const current = await page.locator(".rail [aria-current]").evaluate((el) => {
      const { borderInlineStartWidth, borderInlineStartColor, backgroundColor } = getComputedStyle(el);
      return { width: parseFloat(borderInlineStartWidth), color: borderInlineStartColor, backgroundColor };
    });
    assert.ok(current.width >= 3, `${file}: the current page keeps its marker`);
    if (fluent) {
      assert.equal(body.backgroundColor, rgb(fluent.colorNeutralBackground1), file);
      assert.equal(body.color, rgb(fluent.colorNeutralForeground1), file);
      assert.equal(linkColor, rgb(fluent.colorBrandForegroundLink), file);
      assert.equal(header, rgb(fluent.colorBrandBackground), file);
      assert.equal(current.color, rgb(fluent.colorBrandStroke1), file);
    } else {
      assert.equal(await page.evaluate(() => matchMedia("(forced-colors: active)").matches), true);
      assert.equal(body.backgroundColor, await resolve(page, "Canvas"), file);
      assert.equal(body.color, await resolve(page, "CanvasText"), file);
      assert.equal(linkColor, await resolve(page, "LinkText"), file);
      assert.equal(current.color, await resolve(page, "Highlight"), file);
    }
  }
});

eachTheme("management_areas_list_what_the_instance_declares", async (t, theme) => {
  const { page, base, waitForStatus } = await openPortal(t, theme);
  await page.goto(base + "index.html");
  await waitForStatus();
  const areas = () => page.getByRole("region", { name: "Management areas" });
  assert.equal(await areas().getByRole("heading", { level: 2, name: "Management areas" }).count(), 1);
  // Grouped as the Management page groups its forms: by the first word of each operation's noun,
  // in the order the listing declares them.
  const { operations } = await (await fetch(new URL("api/management", base))).json();
  const groups = new Map();
  for (const { noun } of operations) {
    const area = noun.split(" ")[0];
    groups.set(area, (groups.get(area) ?? 0) + 1);
  }
  const expected = [...groups].map(([area, n]) =>
    `${area[0].toUpperCase()}${area.slice(1)} · ${n} management operation${n === 1 ? "" : "s"}`);
  assert.ok(expected.includes("Tenant · 9 management operations"), expected.join("; "));
  assert.deepEqual(await areas().getByRole("listitem").allInnerTexts(), expected);
  assert.equal(await areas().getByText("No management areas").count(), 0);

  // Overview shows the list again when the navigation brings it back from About.
  await Promise.all([page.waitForURL(base + "about.html"), page.getByRole("link", { name: "About", exact: true }).click()]);
  await waitForStatus();
  assert.equal(await areas().count(), 0);
  await Promise.all([page.waitForURL(base + "index.html"), page.getByRole("link", { name: "Overview", exact: true }).click()]);
  await waitForStatus();
  await areas().getByRole("listitem").first().waitFor();
  assert.deepEqual(await areas().getByRole("listitem").allInnerTexts(), expected);

  // The link opens the Management page, which loads as its own document.
  await Promise.all([page.waitForURL(base + "management.html"),
    areas().getByRole("link", { name: "Open Management", exact: true }).click()]);
  await waitForStatus();
  assert.ok(await page.getByRole("heading", { name: "Management", level: 1 }).isVisible());
});

test("management_areas_say_none_only_when_nothing_is_declared", async (t) => {
  const { page, base, waitForStatus } = await openPortal(t, "light");
  const areas = page.getByRole("region", { name: "Management areas" });
  await page.route("**/api/management", (route) => route.fulfill({ json: { operations: [] } }));
  await page.goto(base + "index.html");
  await waitForStatus();
  assert.ok(await areas.getByText("No management areas", { exact: true }).isVisible());
  assert.match(await areas.ariaSnapshot(), /appear here/i);
  assert.equal(await areas.getByRole("listitem").count(), 0);

  // A listing that can't be read says so, and doesn't claim that nothing is declared.
  await page.unroute("**/api/management");
  await page.route("**/api/management", (route) => route.abort("aborted"));
  await page.goto(base + "index.html");
  await waitForStatus();
  await areas.getByText("The management areas are unavailable.", { exact: true }).waitFor();
  assert.equal(await areas.getByText("No management areas").count(), 0);
});

test("local_files_navigate_offline", async (t) => {
  const browser = await launchBrowser(chromium);
  t.after(() => browser.close());
  const context = await browser.newContext({ offline: true, serviceWorkers: "block" });
  const page = await context.newPage();
  await page.goto(new URL("index.html", dist).href);
  await page.getByRole("region", { name: "Management areas" })
    .getByText("Start the portal server to see the management areas.", { exact: true }).waitFor();
  await page.getByRole("link", { name: "About", exact: true }).click();
  // The click returns once the navigation starts; wait for About to load before reading it.
  await page.waitForURL((url) => url.href === new URL("about.html", dist).href);
  assert.equal(page.url(), new URL("about.html", dist).href);
  assert.ok(await page.getByRole("heading", { name: "About", level: 1 }).isVisible());
  const notice = page.getByRole("note", { name: "Test double" });
  assert.ok(await notice.isVisible());
  assert.match(await notice.innerText(), /not.*production/i);
});
