// Runs the Request Review demo recorder against the real azure-double executable, writes the
// recording to a scratch folder, and decodes it. It needs AZURE_DOUBLE, portal/dist, ffmpeg on
// PATH, and REQUEST_REVIEW_VSIX naming a copy of the release package, so that it runs without a
// network. It fails without them.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const script = fileURLToPath(new URL("../../scripts/capture-devops-demo.mjs", import.meta.url));
test("the DevOps demo recorder writes a readable GIF with each step", { timeout: 180_000 }, async (t) => {
  assert.ok(process.env.REQUEST_REVIEW_VSIX, "Set REQUEST_REVIEW_VSIX to the Request Review 0.1.1 package.");
  const scratch = await mkdtemp(join(tmpdir(), "capture-devops-demo-"));
  t.after(() => rm(scratch, { recursive: true, force: true }));
  const run = promisify(execFile);
  await run(process.execPath, [script], { env: { ...process.env, PORTAL_SCREENSHOT_DIR: scratch }, timeout: 170_000 });

  const { stdout } = await run("ffmpeg", ["-v", "error", "-xerror", "-i", join(scratch, "request-review-demo.gif"), "-f", "framemd5", "-"]);
  const steps = [];
  for (const line of stdout.split("\n").filter((line) => line && !line.startsWith("#"))) {
    const picture = line.split(",").at(-1).trim();
    if (steps.at(-1)?.picture === picture) steps.at(-1).frames += 1;
    else steps.push({ picture, frames: 1 });
  }
  // At 5 frames a second: the empty form for 0.8 seconds, then five steps of 3 seconds each.
  assert.deepEqual(steps.map((step) => step.frames), [4, 15, 15, 15, 15, 15]);
});
