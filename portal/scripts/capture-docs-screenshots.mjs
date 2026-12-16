// Captures the portal screenshots that docs/portal.md references, with numbered callouts
// drawn as a DOM overlay (not baked into the raster image by hand), so every callout box is
// positioned from the real element it points at.
//
// Usage: AZURE_DOUBLE=path/to/azure-double(.exe) PORTAL_BROWSER=path/to/msedge(.exe) \
//   node portal/scripts/capture-docs-screenshots.mjs
//
// Requires `cargo xtask portal-assets` to have built portal/dist, and an azure-double binary
// built from the same sources (so the live status the page shows matches what's documented).
import { spawn } from "node:child_process";
import { mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const repoRoot = new URL("../../", import.meta.url);
const imagesDir = new URL("docs/images/", repoRoot);
const azureDouble = process.env.AZURE_DOUBLE;
const browserPath = process.env.PORTAL_BROWSER;
if (!azureDouble) throw new Error("set AZURE_DOUBLE to a built azure-double executable");
if (!browserPath) throw new Error("set PORTAL_BROWSER to a Chromium-based browser executable (for example msedge.exe)");

// One entry per callout: the number shown in the circle, a selector for the element it must
// fully enclose, and (for About) which pages it applies to. Matches the numbered lists in
// docs/portal.md exactly, in order.
const overviewCallouts = [
  { number: 1, selector: 'header nav[aria-label="Home"] a' },
  { number: 2, selector: '.rail p' },
  { number: 3, selector: '.rail [aria-current="page"]' },
  { number: 4, selector: '[role="note"][aria-label="Test double"]' },
  { number: 5, selector: "main h1" },
  { number: 6, selector: "section:has(#runtime-heading)" },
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
  overlay.style.cssText = "position:absolute;inset:0;z-index:999999;pointer-events:none;";
  for (const { number, selector, selectors } of callouts) {
    const targets = (selectors ?? [selector]).map((sel) => {
      const target = document.querySelector(sel);
      if (!target) throw new Error(`callout ${number}: no element matches ${sel}`);
      return target;
    });
    const rects = targets.map((target) => target.getBoundingClientRect());
    const union = {
      left: Math.min(...rects.map((rect) => rect.left)),
      top: Math.min(...rects.map((rect) => rect.top)),
      right: Math.max(...rects.map((rect) => rect.right)),
      bottom: Math.max(...rects.map((rect) => rect.bottom)),
    };
    const pad = 4;
    const left = union.left + scrollX - pad;
    const top = union.top + scrollY - pad;
    const width = union.right - union.left + pad * 2;
    const height = union.bottom - union.top + pad * 2;
    const frame = document.createElement("div");
    frame.style.cssText = `position:absolute;left:${left}px;top:${top}px;width:${width}px;height:${height}px;border:2px solid #c00000;box-sizing:border-box;`;
    overlay.appendChild(frame);
    const badgeSize = 24;
    // Clamp so the badge for a box flush with the page edge (for example the skip link, which
    // sits at the very top-left when focused) isn't cropped out of the screenshot.
    const badgeLeft = Math.max(0, left + width - badgeSize / 2);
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

async function main() {
  await mkdir(fileURLToPath(imagesDir), { recursive: true });

  const server = spawn(azureDouble, ["portal", "start", "--port", "0", "--output", "json"], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const ready = await new Promise((resolve, reject) => {
    let out = "";
    server.stdout.on("data", (chunk) => {
      out += chunk;
      const line = out.split("\n").find((l) => l.trim().startsWith("{"));
      if (line) resolve(JSON.parse(line));
    });
    server.on("exit", (code) => reject(new Error(`azure-double exited early with code ${code}`)));
    setTimeout(() => reject(new Error("timed out waiting for the portal readiness line")), 10000);
  });

  const browser = await chromium.launch({ executablePath: browserPath });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
    await page.emulateMedia({ colorScheme: "light" });

    await page.goto(ready.url);
    await waitForStatus(page);
    await page.evaluate(drawCallouts, overviewCallouts);
    await page.screenshot({ path: fileURLToPath(new URL("portal-overview-light-1280.png", imagesDir)), fullPage: true });

    await Promise.all([
      page.waitForURL(/about\.html$/),
      page.getByRole("link", { name: "About", exact: true }).click(),
    ]);
    await waitForStatus(page);
    await page.evaluate(drawCallouts, aboutCallouts);
    await page.screenshot({ path: fileURLToPath(new URL("portal-about-light-1280.png", imagesDir)), fullPage: true });

    await page.goto(ready.url);
    await waitForStatus(page);
    await page.keyboard.press("Tab");
    await page.evaluate(drawCallouts, [{ number: 1, selector: "a.skip:focus" }]);
    await page.screenshot({ path: fileURLToPath(new URL("portal-skip-link-focus.png", imagesDir)) });
  } finally {
    await browser.close();
    server.kill();
  }
}

await main();
