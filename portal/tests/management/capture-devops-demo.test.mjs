// Runs the Request Review demo recorder against the real azure-double executable, writes the
// recording to a scratch folder, and decodes it. It needs AZURE_DOUBLE, portal/dist and ffmpeg,
// and the recorder downloads the release package unless REQUEST_REVIEW_VSIX names a copy.
import assert from "node:assert/strict";
import { execFile, spawnSync } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const script = fileURLToPath(new URL("../../scripts/capture-devops-demo.mjs", import.meta.url));
const skip = spawnSync("ffmpeg", ["-version"]).status !== 0 && "ffmpeg isn't on PATH";

test("the DevOps demo recorder writes a readable GIF with each step", { skip, timeout: 180_000 }, async (t) => {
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
