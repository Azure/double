// Captures the Management page screenshots that docs/portal.md references:
//   docs/images/portal-management-light-1280.png
//   docs/images/portal-management-dark-1280.png
//   docs/images/portal-management-versions-light.png
//   docs/images/portal-management-versions-dark.png
//
// Usage: AZURE_DOUBLE=path/to/azure-double(.exe) node portal/scripts/capture-management-screenshots.mjs
// portal/browser.mjs chooses the browser. It needs portal/dist and an azure-double binary built
// from the same sources. The data is fictional.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { chromium } from "playwright-core";
import { launchBrowser } from "../browser.mjs";
import { cli, startInstance } from "../tests/management/harness.mjs";
import { drawCallouts } from "./callouts.mjs";
import { image } from "./output.mjs";

const repoRoot = new URL("../../", import.meta.url);
const azureDouble = process.env.AZURE_DOUBLE;
if (!azureDouble) throw new Error("set AZURE_DOUBLE to a built azure-double executable");

const form = (command) => `form[data-command="azure-double ${command}"]`;
const requestList = form("request list");
// The numbers match the list under the screenshot in docs/portal.md.
const requestCallouts = [
  { number: 1, selector: `${requestList} h3 code` },
  { number: 2, selector: `${requestList} .request code` },
  { number: 3, selector: `${requestList} div:has(> input[name="status"])` },
  { number: 4, selector: `${requestList} [data-command-line]` },
  { number: 5, selector: `${requestList} button[type="submit"]` },
  { number: 6, selector: `${requestList} [role="status"]` },
];

const cleanups = [];
const scope = { after: (fn) => cleanups.push(fn) };

async function openManagement(browser, portal, colorScheme) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, colorScheme });
  await page.goto(new URL("management.html", portal).href);
  await page.waitForFunction(() => document.querySelector("#operations-summary")?.dataset.state === "ready");
  return page;
}

// A page-coordinate clip around the elements `selectors` match, with a margin that fits badges.
const around = (page, selectors, above = 24) => page.evaluate(({ list, margin }) => {
  const rects = list.map((selector) => document.querySelector(selector).getBoundingClientRect());
  const left = Math.min(...rects.map((rect) => rect.left)) + scrollX - 24;
  const top = Math.min(...rects.map((rect) => rect.top)) + scrollY - margin;
  const right = Math.max(...rects.map((rect) => rect.right)) + scrollX + 40;
  const bottom = Math.max(...rects.map((rect) => rect.bottom)) + scrollY + 16;
  return { x: left, y: top, width: right - left, height: bottom - top };
}, { list: selectors, margin: above });

async function shootRequest(browser, portal, scheme) {
  const page = await openManagement(browser, portal, scheme);
  const section = page.locator(requestList);
  // The two refusals the guide lists. The browser's own request for /favicon.ico can be skipped
  // or late, so it's sent here too, after the page has loaded.
  await page.waitForLoadState("networkidle");
  const paths = ["/favicon.ico", "/missing.html"];
  for (const path of paths) assert.equal((await fetch(new URL(path.slice(1), portal))).status, 404);
  await section.locator('[name="status"]').fill("404");
  await section.locator('[name="limit"]').fill("2");
  await section.locator('button[type="submit"]').click();
  await section.locator('[role="status"] td', { hasText: "/missing.html" }).first().waitFor();
  const rows = section.locator('[role="status"] tbody tr');
  assert.equal(await rows.count(), paths.length);
  for (const path of paths) assert.equal(await rows.filter({ hasText: path }).count(), 1, path);
  await page.evaluate((selector) => {
    const heading = [...document.querySelectorAll("h2")].find((h2) => h2.textContent === "Request");
    heading.id = "docs-request-heading";
    document.activeElement?.blur();
    document.querySelector(selector).scrollIntoView();
  }, requestList);
  await page.evaluate(drawCallouts, requestCallouts);
  const clip = await around(page, ["#docs-request-heading", requestList]);
  await page.screenshot({ path: image(`portal-management-${scheme}-1280.png`), fullPage: true, clip });
  await page.close();
}

// The part of a form the comparison picture shows, from `first` to the Run button, and where
// its numbered marker goes: beside `mark`.
async function shootForm(page, command, first, mark) {
  // A small margin above, so the field before `first` doesn't show cut off.
  const clip = await around(page, [first, "[data-command-line]", 'button[type="submit"]'].map((part) => `${form(command)} ${part}`), 4);
  const box = await page.locator(`${form(command)} ${mark}`).boundingBox();
  const scroll = await page.evaluate(() => ({ x: scrollX, y: scrollY }));
  const png = await page.screenshot({ fullPage: true, clip });
  return {
    src: `data:image/png;base64,${png.toString("base64")}`,
    width: clip.width,
    // Where the numbered marker goes, as a share of the picture's height.
    top: (box.y + scroll.y + box.height / 2 - clip.y) / clip.height,
  };
}

// Puts the two forms side by side under short explanations, with a marker on the line to compare.
async function compare(browser, portal, scheme) {
  const page = await openManagement(browser, portal, scheme);
  const importForm = page.locator(form("devops scenario import"));
  await importForm.locator('[name="organization"]').fill("fabrikam");
  await importForm.locator('[name="projectId"]').fill("10000000-0000-4000-8000-000000000001");
  await importForm.locator('input[type="file"]').setInputFiles({
    name: "orchard.json",
    mimeType: "application/json",
    buffer: await readFile(new URL("tests/clients/azure-devops/review-scenario.json", repoRoot)),
  });
  await importForm.locator('[data-command-line]', { hasText: "orchard.json" }).waitFor();
  const faultForm = page.locator(form("fault set"));
  await faultForm.locator('[name="name"]').fill("orchard");
  await faultForm.locator('[name="path"]').fill("/v1.0/users");
  await faultForm.locator('[name="count"]').fill("3");
  await faultForm.locator('[name="if-match"]').fill("1");
  await page.evaluate(() => document.activeElement?.blur());

  const left = await shootForm(page, "devops scenario import", "h3", "[data-command-line]");
  const right = await shootForm(page, "fault set", 'div:has(> input[name="count"])', 'input[name="if-match"]');
  await page.close();

  const dark = scheme === "dark";
  const card = (number, title, text, shot) => `<section><h2>${number} · ${title}</h2><p>${text}</p>
    <figure><img src="${shot.src}" width="${shot.width}" alt=""><b style="top:${shot.top * 100}%">${number}</b></figure></section>`;
  const sheet = await browser.newPage({ viewport: { width: 1760, height: 800 }, colorScheme: scheme });
  await sheet.setContent(`<!doctype html><style>
    body { margin:0; padding:32px 40px; font-family:"Segoe UI",sans-serif;
      background:${dark ? "#101a26" : "#ecf3fb"}; color:${dark ? "#e8f0fa" : "#102a43"}; }
    header { display:flex; justify-content:space-between; letter-spacing:1px; font-size:18px; }
    h1 { font-size:38px; margin:12px 0 24px; }
    main { display:grid; grid-template-columns:1fr 1fr; gap:32px; align-items:start; }
    h2 { font-size:26px; margin:0 0 8px; }
    p { font-size:20px; line-height:29px; margin:0 0 20px; min-height:58px; }
    figure { position:relative; margin:0 0 0 24px; }
    img { display:block; max-width:100%; height:auto; }
    b { position:absolute; left:-24px; transform:translateY(-50%); width:36px; height:36px; border-radius:50%;
      background:#0b57a4; color:#fff; border:3px solid #fff; font-size:20px; line-height:36px; text-align:center; }
  </style>
  <header><span>AZURE DOUBLE &nbsp;/&nbsp; MANAGEMENT</span><span>Fictional data · Two views of the same page</span></header>
  <h1>When do you need a version?</h1>
  <main>
    ${card(1, "Import a DevOps scenario", "Choose a scenario file. The command follows the file picker directly. Import has no Version field and takes no If-Match header.", left)}
    ${card(2, "Update a fault rule", "Enter the version from fault show or fault list. The command adds --if-match. Leave Version blank to create a new rule.", right)}
  </main>`, { waitUntil: "load" });
  await sheet.screenshot({ path: image(`portal-management-versions-${scheme}.png`), fullPage: true });
  await sheet.close();
}

const browser = await launchBrowser(chromium);
try {
  const { portal } = await startInstance(scope, ["--devops-port", "0"], azureDouble);
  const created = await cli(["fault", "set", "--name", "orchard", "--path", "/v1.0/users", "--count", "1"], portal, azureDouble);
  assert.equal(created.code, 0, created.stderr);
  for (const scheme of ["light", "dark"]) {
    await shootRequest(browser, portal, scheme);
    await compare(browser, portal, scheme);
  }
} finally {
  await browser.close();
  for (const cleanup of cleanups.reverse()) await cleanup();
}
