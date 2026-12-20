// Captures the Overview, About, skip link, and Appearance screenshots that docs/portal.md
// references, with numbered callouts
// drawn as a DOM overlay (not baked into the raster image by hand), so every callout box is
// positioned from the real element it points at.
//
// Usage: AZURE_DOUBLE=path/to/azure-double(.exe) node portal/scripts/capture-docs-screenshots.mjs
// portal/browser.mjs chooses the browser.
//
// Requires `cargo xtask portal-assets` to have built portal/dist, and an azure-double binary
// built from the same sources (so the live status the page shows matches what's documented).
import { mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { launchBrowser } from "../browser.mjs";
import { startPortal, themes } from "../launch.mjs";

const repoRoot = new URL("../../", import.meta.url);
const imagesDir = new URL("docs/images/", repoRoot);
const azureDouble = process.env.AZURE_DOUBLE;
if (!azureDouble) throw new Error("set AZURE_DOUBLE to a built azure-double executable");

// One list per screenshot, with one entry per callout: the number shown in the circle and a
// selector for the element it must fully enclose, or `selectors` for several elements whose
// union it encloses. `edge: "bottom"` encloses only the element's bottom border. Each list
// matches the numbered list under its screenshot in docs/portal.md exactly, in order.
const currentPage = '.rail [aria-current="page"]';
const notice = '[role="note"][aria-label="Test double"]';
const managementAreas = 'section[aria-labelledby="management-areas"]';
const overviewCallouts = [
  { number: 1, selector: 'header nav[aria-label="Home"] a' },
  { number: 2, selector: '.rail p' },
  { number: 3, selector: currentPage },
  { number: 4, selector: notice },
  { number: 5, selector: "main h1" },
  { number: 6, selector: managementAreas },
  { number: 7, selector: "section:has(#runtime-heading)" },
];
const darkCallouts = [
  { number: 1, selector: currentPage },
  { number: 2, selector: notice },
  { number: 3, selector: managementAreas },
];
const contrastCallouts = [
  { number: 1, selector: "body > header", edge: "bottom" },
  { number: 2, selector: currentPage },
  { number: 3, selector: notice },
  { number: 4, selector: managementAreas },
];
const aboutCallouts = [
  { number: 1, selector: '.rail [aria-current="page"]' },
  { number: 2, selectors: ["main h1", "main h1 + p"] },
  { number: 3, selector: "section:has(#runtime-heading)" },
];

// Draws a red 2px box fully around each callout's element (or, when `selectors` names more
// than one, the union of all of them) and a numbered red circle at its top-right corner, as
// fixed-position overlay nodes appended to <body>. Runs inside the page.
function drawCallouts(callouts) {
  const overlay = document.createElement("div");
  overlay.id = "docs-callout-overlay";
  // forced-color-adjust keeps the callouts red in a contrast theme, which would otherwise repaint
  // them in its own colors like the page.
  overlay.style.cssText = "position:absolute;inset:0;z-index:999999;pointer-events:none;forced-color-adjust:none;";
  for (const { number, selector, selectors, edge } of callouts) {
    const targets = (selectors ?? [selector]).map((sel) => {
      const target = document.querySelector(sel);
      if (!target) throw new Error(`callout ${number}: no element matches ${sel}`);
      return target;
    });
    const rects = targets.map((target) => {
      const rect = target.getBoundingClientRect();
      if (edge !== "bottom") return rect;
      const border = parseFloat(getComputedStyle(target).borderBottomWidth) || 1;
      return { left: rect.left, right: rect.right, top: rect.bottom - border, bottom: rect.bottom };
    });
    const union = {
      left: Math.min(...rects.map((rect) => rect.left)),
      top: Math.min(...rects.map((rect) => rect.top)),
      right: Math.max(...rects.map((rect) => rect.right)),
      bottom: Math.max(...rects.map((rect) => rect.bottom)),
    };
    // The box and its badge stay inside the page, so a full-width element such as the top bar
    // doesn't widen the screenshot.
    const pageWidth = document.documentElement.clientWidth;
    const pad = 4;
    const left = Math.max(0, union.left + scrollX - pad);
    const top = union.top + scrollY - pad;
    const width = Math.min(pageWidth, union.right + scrollX + pad) - left;
    const height = union.bottom - union.top + pad * 2;
    const frame = document.createElement("div");
    frame.style.cssText = `position:absolute;left:${left}px;top:${top}px;width:${width}px;height:${height}px;border:2px solid #c00000;box-sizing:border-box;`;
    overlay.appendChild(frame);
    const badgeSize = 24;
    // Clamp so the badge for a box flush with the page edge (for example the skip link, which
    // sits at the very top-left when focused) isn't cropped out of the screenshot.
    const badgeLeft = Math.min(pageWidth - badgeSize, Math.max(0, left + width - badgeSize / 2));
    const badgeTop = Math.max(0, top - badgeSize / 2);
    const badge = document.createElement("div");
    badge.textContent = String(number);
    badge.style.cssText = [
      "position:absolute",
      `left:${badgeLeft}px`,
      `top:${badgeTop}px`,
      `width:${badgeSize}px`,
      `height:${badgeSize}px`,
      "border-radius:50%",
      "background:#c00000",
      "color:#ffffff",
      "font:bold 14px/24px sans-serif",
      "text-align:center",
    ].join(";");
    overlay.appendChild(badge);
  }
  document.body.appendChild(overlay);
}

async function waitForStatus(page) {
  await page.waitForFunction(() =>
    document.querySelector("#runtime-summary")?.textContent.startsWith("Ready"));
  await page.waitForLoadState("networkidle");
}

// Opens a browser with the switches that set an operating system theme (as the browser tests
// and the AI-Scan check do), runs `shoot` on a 1280 x 720 page, and closes the browser.
async function inTheme(theme, contextOptions, shoot) {
  const browser = await launchBrowser(chromium, { args: themes[theme] });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 720 }, ...contextOptions });
    await shoot(page);
  } finally {
    await browser.close();
  }
}

const image = (name) => fileURLToPath(new URL(name, imagesDir));

async function main() {
  await mkdir(fileURLToPath(imagesDir), { recursive: true });

  const portal = await startPortal(azureDouble);
  try {
    await inTheme("light", { colorScheme: "light" }, async (page) => {
      await page.goto(portal.url);
      await waitForStatus(page);
      await page.evaluate(drawCallouts, overviewCallouts);
      await page.screenshot({ path: image("portal-overview-light-1280.png"), fullPage: true });

      await Promise.all([
        page.waitForURL(/about\.html$/),
        page.getByRole("link", { name: "About", exact: true }).click(),
      ]);
      await waitForStatus(page);
      await page.evaluate(drawCallouts, aboutCallouts);
      await page.screenshot({ path: image("portal-about-light-1280.png"), fullPage: true });

      await page.goto(portal.url);
      await waitForStatus(page);
      await page.keyboard.press("Tab");
      await page.evaluate(drawCallouts, [{ number: 1, selector: "a.skip:focus" }]);
      await page.screenshot({ path: image("portal-skip-link-focus.png") });
    });

    // The Appearance screenshots: Overview again in the dark theme, then in a light contrast
    // theme, which the browser applies in its forced-colors mode.
    const fromTheSystem = { colorScheme: "no-override", forcedColors: "no-override", contrast: "no-override" };
    await inTheme("dark", fromTheSystem, async (page) => {
      await page.goto(portal.url);
      await waitForStatus(page);
      await page.evaluate(drawCallouts, darkCallouts);
      await page.screenshot({ path: image("portal-overview-dark-1280.png"), fullPage: true });
    });
    await inTheme("high contrast", fromTheSystem, async (page) => {
      await page.goto(portal.url);
      await waitForStatus(page);
      if (!(await page.evaluate(() => matchMedia("(forced-colors: active)").matches))) {
        throw new Error("the contrast theme's forced-colors mode isn't active");
      }
      await page.evaluate(drawCallouts, contrastCallouts);
      await page.screenshot({ path: image("portal-overview-high-contrast-1280.png"), fullPage: true });
    });
  } finally {
    await portal.stop();
  }
}

await main();
