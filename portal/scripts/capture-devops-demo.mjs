// Records the demo that docs/services/azure-devops/extensions.md references:
//   docs/services/azure-devops/images/request-review-demo.gif
//
// Usage: AZURE_DOUBLE=path/to/azure-double(.exe) node portal/scripts/capture-devops-demo.mjs
// portal/browser.mjs chooses the browser. It needs portal/dist, an azure-double binary built from
// the same sources, and ffmpeg on PATH. It downloads the Request Review 0.1.1 release package and
// checks its hash; set REQUEST_REVIEW_VSIX to a copy of that package to run without the download.
// The pull request is the fictional fixture the DevOps tests use.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { launchBrowser } from "../browser.mjs";
import { PREFIX, startInstance } from "../tests/management/harness.mjs";
import { drawCallouts } from "./callouts.mjs";
import { image } from "./output.mjs";

const PACKAGE = "dblock.request-review-v0.1.1";
const RELEASE = `https://github.com/dblock/ado-request-review/releases/download/v0.1.1/${PACKAGE}.zip`;
const SHA256 = "9eb63bd78c196958ec6fb9f32baa94744452598bb4d44c7fa198a20d6b59b8ce";
const GIF = "request-review-demo.gif";
const output = process.env.PORTAL_SCREENSHOT_DIR
  ? image(GIF)
  : fileURLToPath(new URL(`../../docs/services/azure-devops/images/${GIF}`, import.meta.url));
const scenarioFile = new URL("../../tests/clients/azure-devops/review-scenario.json", import.meta.url);

const executable = process.env.AZURE_DOUBLE;
assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");

async function releasePackage() {
  const local = process.env.REQUEST_REVIEW_VSIX;
  let bytes;
  if (local) {
    bytes = await readFile(local);
  } else {
    const response = await fetch(RELEASE);
    assert.ok(response.ok, `${RELEASE} answered ${response.status}.`);
    bytes = Buffer.from(await response.arrayBuffer());
  }
  assert.equal(createHash("sha256").update(bytes).digest("hex"), SHA256, "This isn't the Request Review 0.1.1 package.");
  return bytes;
}

async function post(url, body, headers = {}) {
  const response = await fetch(url, { method: "POST", headers: { "content-type": "application/json", ...headers }, body: JSON.stringify(body) });
  assert.ok(response.ok, `${url} answered ${response.status}.`);
  return response.json();
}

// Creates the project and imports the fictional pull request, and returns its page address.
async function seed({ portal, endpoints: { devOps } }) {
  const authorization = "Bearer azure-double-local";
  const queued = await post(new URL("fabrikam/_apis/projects?api-version=7.1", devOps), {
    name: "Review Sandbox",
    capabilities: {
      versioncontrol: { sourceControlType: "Git" },
      processTemplate: { templateTypeId: "6b724908-ef14-45cf-84f8-768b5384da45" },
    },
  }, { authorization });
  const operation = await fetch(`${queued.url}?api-version=7.1`, { headers: { authorization } });
  const projectId = (await operation.json()).resultUrl.resultUrl.split("/").at(-1);
  const scenario = JSON.parse(await readFile(scenarioFile, "utf8"));
  await post(new URL(`${PREFIX}/devops/scenarios/fabrikam/${projectId}`, portal), { scenario });
  const page = new URL("devops.html", portal);
  page.search = new URLSearchParams({
    organization: "fabrikam", projectId, repositoryId: scenario.repository.id,
    pullRequestId: scenario.pullRequest.pullRequestId,
  });
  return page.href;
}

// Each entry is a picture and the seconds the demo holds it.
const frames = [];

const cleanups = [];
const scope = { after: (fn) => cleanups.push(fn) };
const vsix = await releasePackage();
const browser = await launchBrowser(chromium);
try {
  const address = await seed(await startInstance(scope, ["--devops-port", "0"], executable));
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, colorScheme: "light" });
  const page = await context.newPage();
  await page.goto(address);

  // Frames the page content without the top bar and menu, from the test-double notice down.
  async function shot(seconds, target, number, targetFrame = page) {
    await page.evaluate(() => { document.activeElement?.blur(); scrollTo(0, 0); });
    if (target) {
      await target.evaluate((element) => { element.dataset.docs = "target"; });
      await targetFrame.evaluate(drawCallouts, [{ number, selector: '[data-docs="target"]' }]);
    }
    const notice = await page.getByRole("note", { name: "Test double" }).boundingBox();
    frames.push({ seconds, png: await page.screenshot({ clip: { x: notice.x - 12, y: notice.y - 8, width: 880, height: 756 } }) });
    if (target) {
      await targetFrame.evaluate(() => document.getElementById("docs-callout-overlay").remove());
      await target.evaluate((element) => { delete element.dataset.docs; });
    }
  }

  const file = page.getByLabel("VSIX package");
  await file.waitFor();
  const form = page.locator("form").filter({ has: file });
  await shot(0.8, form, 1);
  await file.setInputFiles({ name: `${PACKAGE}.vsix`, mimeType: "application/zip", buffer: vsix });
  await shot(3, form, 1);
  await page.getByRole("button", { name: "Install extension" }).click();
  const tab = page.getByRole("tab", { name: "Reviewers" });
  await tab.waitFor();
  await page.getByText("Request Review 0.1.1 installed locally.", { exact: true }).waitFor();
  await shot(3, tab, 2);

  const extension = page.frameLocator('iframe[title="Request Review"]');
  const all = extension.getByRole("button", { name: "Re-request from all who voted" });
  await tab.click();
  await all.waitFor();
  const inside = await (await page.locator('iframe[title="Request Review"]').elementHandle()).contentFrame();
  await shot(3, all, 3, inside);
  await all.click();
  await extension.getByText(/Review re-requested from/).waitFor();
  await shot(3);
  await page.reload();
  await tab.click();
  for (const reviewer of ["Avery Green", "Casey Reed"]) {
    await extension.getByRole("button", { name: `Request again from ${reviewer}`, exact: true }).waitFor();
  }
  await shot(3);
} finally {
  await browser.close();
  for (const cleanup of cleanups.reverse()) await cleanup();
}

const rate = 5;
const ffmpeg = spawnSync("ffmpeg", [
  "-v", "error", "-y", "-f", "image2pipe", "-framerate", String(rate), "-i", "-",
  "-vf", "split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=none", "-loop", "0", output,
], { input: Buffer.concat(frames.flatMap(({ seconds, png }) => Array(Math.round(seconds * rate)).fill(png))), stdio: ["pipe", "inherit", "inherit"] });
assert.equal(ffmpeg.status, 0, ffmpeg.error?.message ?? "ffmpeg failed.");
