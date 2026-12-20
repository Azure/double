// Keyboard and axe-core checks that the management page tests share: Tab through a page checking
// each focus ring (WCAG 2.2 SC 1.4.11 and 2.4.7), and run axe-core on what a page shows.

import { createRequire } from "node:module";
import { contrast, readRing } from "../focus.mjs";

const axeSource = createRequire(import.meta.url).resolve("axe-core/axe.min.js");

// Presses Tab until focus leaves `within` (or the page), checking each focus ring, and returns the
// controls in `within` that focus never reached.
export async function tabThrough(page, theme, file, within = "body") {
  const failures = [];
  for (let step = 0; step < 400; step += 1) {
    await page.keyboard.press("Tab");
    const inside = await page.evaluate((selector) => {
      const focused = document.activeElement;
      if (focused === document.body || !focused.closest(selector)) return false;
      focused.dataset.reached = "";
      return true;
    }, within);
    if (!inside) break;
    const ring = await page.evaluate(readRing);
    const where = `${theme} ${file} ${ring.label || await page.evaluate(() => document.activeElement.outerHTML.slice(0, 80))}`;
    if (ring.outline === "none") { failures.push(`${where}: no outline`); continue; }
    const width = await page.evaluate(() => parseFloat(getComputedStyle(document.activeElement).outlineWidth));
    if (width < 2) failures.push(`${where}: ${width}px outline`);
    if (ring.edges.length === 0) failures.push(`${where}: no edge in view`);
    for (const { edge, background } of ring.edges) {
      const ratio = contrast(ring.outline, background);
      if (ratio < 3) failures.push(`${where} ${edge}: ${ring.outline} on ${background} is ${ratio.toFixed(2)}:1`);
    }
  }
  const missed = await page.evaluate((selector) => [...document.querySelector(selector).querySelectorAll(
    "a[href], button, input:not([type=hidden]), select, textarea, summary, [tabindex]:not([tabindex='-1']), fluent-link[href], fluent-switch",
  )].filter((element) => !element.disabled && !element.closest("[inert]") && element.checkVisibility() && !("reached" in element.dataset))
    .map((element) => element.outerHTML.slice(0, 100)), within);
  return [...failures, ...missed.map((html) => `${theme} ${file}: never reached ${html}`)];
}

// The axe-core violations on the page as it is now, each named with `where`.
export async function axe(page, where) {
  await page.addScriptTag({ path: axeSource });
  const { violations } = await page.evaluate(() => window.axe.run(document));
  return violations.map(({ id, nodes }) => `${where}: ${id} at ${nodes.map((node) => node.target.join(" ")).join(", ")}`);
}
