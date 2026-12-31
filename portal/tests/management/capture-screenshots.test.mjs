// Runs each documentation capture script against the real azure-double executable, writes its
// pictures to the scratch folder that PORTAL_SCREENSHOT_DIR names, and checks that every one it
// should write is there and that docs/images is untouched. Set AZURE_DOUBLE to the executable;
// portal/browser.mjs chooses the browser.
import assert from "node:assert/strict";
import { execFile, spawnSync } from "node:child_process";
import { mkdtemp, readdir, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const scripts = fileURLToPath(new URL("../../scripts/", import.meta.url));
const docsImages = fileURLToPath(new URL("../../../docs/images/", import.meta.url));

// Each documentation picture with its size and the time it was last written.
const documented = async () => Promise.all((await readdir(docsImages)).sort().map(async (name) => {
  const { size, mtimeMs } = await stat(join(docsImages, name));
  return { name, size, mtimeMs };
}));

// What each script writes. A new capture script adds its entry here.
const PICTURES = {
  "capture-devops-demo.mjs": ["request-review-demo.gif"],
  "capture-directory-screenshots.mjs": [
    "portal-directory-group-kind-light.png",
    "portal-directory-light-1280.png",
    "portal-directory-subscriptions-light-1280.png",
  ],
  "capture-docs-screenshots.mjs": [
    "portal-about-light-1280.png",
    "portal-overview-dark-1280.png",
    "portal-overview-high-contrast-1280.png",
    "portal-overview-light-1280.png",
    "portal-skip-link-focus.png",
  ],
  "capture-faults-screenshots.mjs": [
    "portal-fault-integer-refusal.png",
    "portal-faults-light-1280.png",
  ],
  "capture-management-screenshots.mjs": [
    "portal-management-dark-1280.png",
    "portal-management-light-1280.png",
    "portal-management-versions-dark.png",
    "portal-management-versions-light.png",
  ],
};

const present = (await readdir(scripts)).filter((name) => name.startsWith("capture-"));
// Scripts listed above that aren't in the repository yet. Every other one has to be present, so
// its test fails if the test image stops copying it. Remove a name when its script lands.
const NOT_LANDED = ["capture-devops-demo.mjs"];
// The DevOps demo also needs ffmpeg and the extension's release package, so it runs only with both.
const lacksDemoTools = !process.env.REQUEST_REVIEW_VSIX || spawnSync("ffmpeg", ["-version"]).status !== 0;

test("every capture script has its pictures listed", () => {
  assert.deepEqual(present.filter((name) => !(name in PICTURES)), []);
});

for (const [script, pictures] of Object.entries(PICTURES)) {
  const skip = (NOT_LANDED.includes(script) && !present.includes(script))
    || (script === "capture-devops-demo.mjs" && lacksDemoTools);
  test(`${script} writes its pictures`, { skip, timeout: 180_000 }, async (t) => {
    const scratch = await mkdtemp(join(tmpdir(), "capture-screenshots-"));
    t.after(() => rm(scratch, { recursive: true, force: true }));
    const before = await documented();
    await promisify(execFile)(process.execPath, [join(scripts, script)], {
      env: { ...process.env, PORTAL_SCREENSHOT_DIR: scratch },
      timeout: 170_000,
    });
    assert.deepEqual(await documented(), before, "the script wrote to docs/images");
    assert.deepEqual((await readdir(scratch)).sort(), pictures);
    for (const picture of pictures) assert.ok((await stat(join(scratch, picture))).size > 0, picture);
  });
}
