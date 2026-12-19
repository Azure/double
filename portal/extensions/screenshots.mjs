// Writes the documentation screenshots of the portal's extension surfaces into docs/images.
//
// Each screenshot is a real render of the built portal from the fixture server, with the reduced
// motion preference set so a panel is captured at rest. Run it from the portal folder with
// PORTAL_BROWSER set to a Chromium-based browser's executable:
//   node extensions/screenshots.mjs

import { mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { launch, openPortal } from "./tests/harness.mjs";
import { OTHER, SAMPLE, STORAGE, VAULT, installed, pageAddress } from "./tests/samples.mjs";

const out = fileURLToPath(new URL("../../docs/images/", import.meta.url));
await mkdir(out, { recursive: true });

const cleanups = [];
const scope = { after: (fn) => cleanups.push(fn) };
const browser = await launch();

// Draws one numbered marker beside each listed control. The markers are popovers, so they sit
// above an open drawer in the top layer, and they do not take part in layout or focus.
async function annotate(page, selectors) {
  await page.evaluate((list) => {
    list.forEach((selector, index) => {
      const target = document.querySelector(selector);
      if (!target) throw new Error(`No element matches ${selector}`);
      const box = target.getBoundingClientRect();
      const marker = document.createElement("div");
      marker.setAttribute("popover", "manual");
      marker.setAttribute("aria-hidden", "true");
      marker.textContent = String(index + 1);
      marker.style.cssText = [
        "position:fixed", "inset:auto", "margin:0", "padding:0", "border:2px solid #ffffff",
        `left:${Math.max(2, box.left - 28)}px`, `top:${Math.max(2, box.top + Math.min(box.height, 24) / 2 - 11)}px`,
        "width:22px", "height:22px", "border-radius:50%", "box-sizing:border-box",
        "background:#a4262c", "color:#ffffff", "font:700 12px/18px 'Segoe UI',sans-serif",
        "text-align:center", "pointer-events:none",
      ].join(";");
      document.body.append(marker);
      marker.showPopover();
    });
  }, selectors);
}

async function shoot(name, options, prepare, clip, callouts = []) {
  const { page } = await openPortal(browser, scope, { reducedMotion: "reduce", ...options });
  await prepare(page);
  // Let the tab indicator and any transition settle before the picture is taken.
  await page.waitForTimeout(700);
  if (callouts.length > 0) await annotate(page, callouts);
  await page.screenshot({ path: `${out}${name}.png`, clip });
  console.log(`wrote docs/images/${name}.png`);
}

const focusHeaderAction = async (page) => {
  for (let step = 0; step < 3; step += 1) await page.keyboard.press("Tab");
};

const openPanel = (resource, blade) => async (page) => {
  await page.evaluate((target) => window.portalExtensions.openResource(target), resource);
  await page.waitForFunction(() => document.querySelector("fluent-drawer[data-surface=resource]")?.dialog?.open === true);
  await page.locator("fluent-tab").first().waitFor();
  if (blade) await page.locator("fluent-tab", { hasText: blade }).click();
  await page.locator(".ext-blade [data-blade]").waitFor();
};
const openEmpty = async (page) => {
  await page.evaluate((target) => window.portalExtensions.openResource(target), STORAGE);
  await page.getByText("No installed service adds a view for this resource type").waitFor();
};

// A page a provider contributes: the rail entry, the heading and summary, the grouped controls with
// one description showing, and the table. The tooltip opens because the keyboard reaches the search box.
const openBoard = async (page) => {
  await page.locator(".ext-page [data-control='search']").waitFor();
  await page.locator("table").waitFor();
  await page.locator(".ext-page [data-control='search']").focus();
  await page.locator("fluent-tooltip:popover-open").waitFor();
};

// What the server sends when it left a provider out. The names are fictional.
const REFUSED = [
  { provider: "tasks", problem: "tasks: the module \"board.css\" must be a script that ends in `.js` or `.mjs`" },
  { provider: "reports", problem: "reports: the module \"summary.js\" is not one of its files" },
];
const refusedNotice = async (page) => {
  await page.locator("[data-extension-notice='refused']").waitFor();
};

try {
  for (const scheme of ["light", "dark"]) {
    await shoot(`portal-extensions-header-${scheme}-1280`, { descriptor: installed(SAMPLE, OTHER), scheme }, focusHeaderAction, { x: 0, y: 0, width: 1280, height: 96 }, [".ext-header-tools fluent-button"]);
    await shoot(`portal-extensions-panel-${scheme}-1280`, { descriptor: installed(SAMPLE, OTHER), scheme }, openPanel(VAULT, "Rules"), undefined,
      [".ext-panel-title", ".ext-type", ".ext-lede", "fluent-tablist", ".ext-blade-summary", ".ext-blade [data-blade]"]);
    await shoot(`portal-extensions-empty-${scheme}-1280`, { descriptor: installed({ ...SAMPLE, blades: [SAMPLE.blades[1]] }), scheme }, openEmpty, undefined, [".ext-empty"]);
    await shoot(`portal-extensions-refused-${scheme}-1280`, { descriptor: { extensions: [SAMPLE], refused: REFUSED }, scheme }, refusedNotice,
      { x: 0, y: 0, width: 1280, height: 320 }, ["main > aside[role='note']", "[data-extension-notice] [slot='icon']", ".ext-refused-explain", ".ext-refused-list li"]);
  }
  for (const scheme of ["light", "dark"]) {
    await shoot(`portal-extensions-page-${scheme}-1280`, { descriptor: installed(SAMPLE, OTHER), scheme, height: 1120, path: `index.html${pageAddress("sample", "board")}` }, openBoard, undefined,
      [".ext-rail-group fluent-link", ".ext-page h1", ".ext-page-summary", ".ext-group:nth-of-type(1) legend", ".ext-page [data-control='search']", "table"]);
  }
  await shoot("portal-extensions-page-dark-390", { descriptor: installed(SAMPLE, OTHER), scheme: "dark", width: 390, height: 900, path: `index.html${pageAddress("sample", "board")}` }, openBoard);
  await shoot("portal-extensions-panel-dark-390", { descriptor: installed(SAMPLE, OTHER), scheme: "dark", width: 390, height: 800 }, openPanel(VAULT, "Access"));
} finally {
  for (const cleanup of cleanups.reverse()) await cleanup();
  await browser.close();
}
