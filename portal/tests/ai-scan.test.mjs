import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import test from "node:test";
import { themes } from "../launch.mjs";

const portal = new URL("../", import.meta.url);

test("ai_scan_passes_every_page", async () => {
  const { scan } = await import("../ai-scan.mjs");
  const report = await scan(new URL("ai-scan-report/", portal));
  assert.deepEqual(report.errors, []);
  assert.match(report.aiScan, /^\d+\.\d+\.\d+$/);
  assert.match(report.axe, /^\d+\.\d+\.\d+$/);
  const pages = (await readdir(new URL("dist/", portal))).filter((file) => file.endsWith(".html"));
  const routes = ["/", ...pages.map((file) => `/${file}`)].sort();
  assert.deepEqual(Object.keys(report.themes), Object.keys(themes));
  for (const [theme, results] of Object.entries(report.themes)) {
    assert.deepEqual(results.map((result) => result.path).sort(), routes, theme);
    for (const result of results) {
      assert.equal(result.succeeded, true, `${theme} ${result.path}`);
      assert.deepEqual(result.violations, [], `${theme} ${result.path}`);
    }
  }
});
