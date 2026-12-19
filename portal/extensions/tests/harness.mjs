// Opens the portal's pages from the fixture server in a headless Chromium-based browser.
// Set PORTAL_BROWSER to the browser's executable, as the portal's other browser tests do.

import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { chromium } from "playwright-core";
import { contrast, readRing } from "../../tests/focus.mjs";
import { startFixture } from "./fixture-server.mjs";

// How long a page may take to show what it loads or finish what a control started. A page that
// never settles still fails.
export const WAIT = 15_000;
export const SCHEMES = ["light", "dark"];

const require = createRequire(import.meta.url);
const axePath = require.resolve("axe-core/axe.min.js");

export async function launch() {
  assert.ok(process.env.PORTAL_BROWSER, "Set PORTAL_BROWSER to a Chromium-based browser's executable.");
  return chromium.launch({ executablePath: process.env.PORTAL_BROWSER, headless: true });
}

/**
 * Starts a fixture server and opens `path` in a new page. `scheme` is the color scheme the
 * browser prefers, `width` and `height` the window, and `reducedMotion` and `forcedColors` the
 * other media preferences a person can set. `wait` is the host promise to wait for before the
 * page is handed back: `"ready"` (the header actions have settled) or `"started"` (the host's
 * API is published). Returns `{ page, fixture, errors }`; `errors` holds
 * the page errors and console errors the page raised.
 */
export async function openPortal(browser, t, options = {}) {
  const {
    path = "index.html", scheme = "light", width = 1280, height = 800,
    reducedMotion = "no-preference", forcedColors = "none", wait = "ready", ...fixtureOptions
  } = options;
  const fixture = await startFixture(fixtureOptions);
  const context = await browser.newContext({
    colorScheme: scheme, viewport: { width, height }, reducedMotion, forcedColors,
    locale: "en-US", timezoneId: "UTC", serviceWorkers: "block",
  });
  t.after(async () => { await context.close(); await fixture.stop(); });
  const page = await context.newPage();
  page.setDefaultTimeout(WAIT);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => { if (message.type() === "error") errors.push(message.text()); });
  await page.goto(`${fixture.origin}/${path}`);
  // `ready` settles once every header action has mounted or failed; `started` settles as soon as
  // the host has read the descriptor and published its API, which a stalled action does not delay.
  await page.evaluate((name) => window.portalExtensions?.[name], wait);
  return { page, fixture, errors, context };
}

/**
 * Reads the browser's accessibility tree and returns `"role: name"` lines for the nodes a screen
 * reader would expose. Fluent components set their roles through the platform's internals, so the
 * tree is the way to see what a person using assistive technology is given.
 */
export async function accessibleNodes(page, context) {
  const session = await context.newCDPSession(page);
  try {
    const { nodes } = await session.send("Accessibility.getFullAXTree");
    return nodes
      .filter((node) => !node.ignored && node.role?.value && node.role.value !== "none" && node.role.value !== "generic")
      .map((node) => `${node.role.value}: ${node.name?.value ?? ""}`);
  } finally {
    await session.detach();
  }
}

/**
 * Like `accessibleNodes`, but for the nodes whose role is one of `roles`, with the description a
 * screen reader reads after the name. Returns `{ role, name, description }` for each.
 */
export async function accessibleDetails(page, context, roles) {
  const session = await context.newCDPSession(page);
  try {
    const { nodes } = await session.send("Accessibility.getFullAXTree");
    return nodes
      .filter((node) => !node.ignored && roles.includes(node.role?.value))
      .map((node) => ({ role: node.role.value, name: node.name?.value ?? "", description: node.description?.value ?? "" }));
  } finally {
    await session.detach();
  }
}

/**
 * Measures the focus outline of the element that has keyboard focus against what is painted next
 * to it, at the middle of each edge. Returns `{ label, outline, lowest }`; `lowest` is the least
 * contrast ratio of the edges, or 0 when the element shows no outline (WCAG 2.4.7, 1.4.11, 2.4.13).
 */
export async function focusRingOf(page) {
  const ring = await page.evaluate(readRing);
  assert.ok(ring, "no element has keyboard focus");
  if (ring.outline === "none" || ring.edges.length === 0) return { label: ring.label, outline: ring.outline, lowest: 0 };
  const lowest = Math.min(...ring.edges.map((edge) => contrast(ring.outline, edge.background)));
  return { label: ring.label, outline: ring.outline, lowest };
}

/** Runs axe-core on the page and returns the violations as short text lines. */
export async function axeViolations(page, scope) {
  await page.addScriptTag({ path: axePath });
  const result = await page.evaluate(async (selector) => {
    const context = selector ? { include: [selector] } : document;
    const { violations } = await axe.run(context, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"] } });
    return violations.map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join("; ")})`);
  }, scope);
  return result;
}

/**
 * Measures the WCAG 2.2 contrast ratio of an element's text (or, for an icon, its stroke) against
 * what is painted behind it, using the colors the browser computed. `selector` is a Playwright
 * locator expression; the element may be inside a shadow root. `use` is `"color"` (the default),
 * `"stroke"`, `"fill"`, or `"border"` (the bottom border, the edge a control draws to show where it
 * is); with `outside`, the backdrop is what is painted around the element, not behind it.
 */
export async function contrastOf(locator, { use = "color", outside = false } = {}) {
  return locator.evaluate((element, { which, around }) => {
    const parse = (value) => {
      const match = value.match(/rgba?\(([^)]+)\)/);
      if (!match) return null;
      const [r, g, b, a = 1] = match[1].split(/[ ,/]+/).filter(Boolean).map(Number);
      return { r, g, b, a };
    };
    const over = (top, bottom) => ({
      r: top.r * top.a + bottom.r * (1 - top.a),
      g: top.g * top.a + bottom.g * (1 - top.a),
      b: top.b * top.a + bottom.b * (1 - top.a),
      a: 1,
    });
    const parentOf = (node) => node.parentElement ?? node.getRootNode()?.host ?? null;
    const backdrop = () => {
      const layers = [];
      for (let node = around ? parentOf(element) : element; node; node = parentOf(node)) {
        const color = parse(getComputedStyle(node).backgroundColor);
        if (color && color.a > 0) {
          layers.push(color);
          if (color.a === 1) break;
        }
      }
      let base = { r: 255, g: 255, b: 255, a: 1 };
      if (layers.length && layers.at(-1).a === 1) base = layers.pop();
      return layers.reverse().reduce((under, layer) => over(layer, under), base);
    };
    const style = getComputedStyle(element);
    const paint = { stroke: style.stroke, fill: style.fill, border: style.borderBottomColor }[which] ?? style.color;
    const fore = parse(paint);
    const back = backdrop();
    const front = fore.a < 1 ? over(fore, back) : fore;
    const luminance = ({ r, g, b }) => {
      const [x, y, z] = [r, g, b].map((value) => {
        const channel = value / 255;
        return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * x + 0.7152 * y + 0.0722 * z;
    };
    const [hi, lo] = [luminance(front), luminance(back)].sort((a, b) => b - a);
    return (hi + 0.05) / (lo + 0.05);
  }, { which: use, around: outside });
}
