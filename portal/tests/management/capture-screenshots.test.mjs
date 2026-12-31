// Runs each documentation capture script against the real azure-double executable, writes its
// pictures to a scratch folder, and checks that every one it should write is there. Set
// AZURE_DOUBLE to the executable; portal/browser.mjs chooses the browser.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readdir, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const scripts = fileURLToPath(new URL("../../scripts/", import.meta.url));

// What each script writes. A new capture script adds its entry here.
const PICTURES = {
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

test("every capture script has its pictures listed", () => {
  assert.deepEqual(present.filter((name) => !(name in PICTURES)), []);
});

for (const [script, pictures] of Object.entries(PICTURES)) {
  test(`${script} writes its pictures`, { skip: !existsSync(join(scripts, script)), timeout: 180_000 }, async (t) => {
    const scratch = await mkdtemp(join(tmpdir(), "capture-screenshots-"));
    t.after(() => rm(scratch, { recursive: true, force: true }));
    await promisify(execFile)(process.execPath, [join(scripts, script)], {
      env: { ...process.env, PORTAL_SCREENSHOT_DIR: scratch },
      timeout: 170_000,
    });
    assert.deepEqual((await readdir(scratch)).sort(), pictures);
    for (const picture of pictures) assert.ok((await stat(join(scratch, picture))).size > 0, picture);
  });
}
