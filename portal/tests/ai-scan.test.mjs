import assert from "node:assert/strict";
import { mkdtemp, readdir, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { themes } from "../launch.mjs";

const portal = new URL("../", import.meta.url);

test("ai_scan_passes_every_page", async () => {
  const { scan, exitCodeFor } = await import("../ai-scan.mjs");
  const report = await scan(new URL("ai-scan-report/", portal));
  assert.equal(exitCodeFor(report), 0);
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

test("known_violation_makes_the_check_exit_1", async (t) => {
  const { scan, exitCodeFor } = await import("../ai-scan.mjs");
  const server = createServer((req, res) => {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end('<!doctype html><html lang="en"><head><title>Fixture</title></head><body><main><img src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"></main></body></html>');
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }));
  const directory = await mkdtemp(join(tmpdir(), "ai-scan-fixture-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const report = await scan(pathToFileURL(`${directory}/`), {
    origin: `http://127.0.0.1:${server.address().port}/`,
    routes: ["/"],
  });
  assert.deepEqual(report.errors, []);
  for (const theme of Object.keys(themes)) {
    const [page] = report.themes[theme];
    assert.equal(page.succeeded, true, theme);
    assert.ok(page.violations.some((violation) => violation.id === "image-alt"), theme);
  }
  assert.equal(exitCodeFor(report), 1);
});

test("a_page_that_cannot_load_makes_the_check_exit_1", async (t) => {
  const { scan, exitCodeFor } = await import("../ai-scan.mjs");
  const server = createServer((req, res) => {
    if (req.url === "/broken.html") return res.writeHead(500).end("Fixture load error");
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end('<!doctype html><html lang="en"><head><title>Fixture</title></head><body><main><h1>Fixture</h1><a href="/broken.html">Broken page</a></main></body></html>');
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }));
  const directory = await mkdtemp(join(tmpdir(), "ai-scan-load-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const report = await scan(pathToFileURL(`${directory}/`), {
    origin: `http://127.0.0.1:${server.address().port}/`,
    routes: ["/broken.html"],
  });
  assert.ok(report.errors.some((error) => error.includes("browser-errors")));
  assert.equal(exitCodeFor(report), 1);
});

test("an_ai_scan_error_makes_the_command_exit_1", async (t) => {
  const { spawn } = await import("node:child_process");
  const directory = await mkdtemp(join(tmpdir(), "ai-scan-error-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const child = spawn(process.execPath, ["ai-scan.mjs", `${directory}/`], {
    cwd: portal,
    env: { ...process.env, PORTAL_BROWSER: join(directory, "missing-browser") },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  child.stdout.on("data", (data) => { output += data; });
  child.stderr.on("data", (data) => { output += data; });
  const code = await new Promise((resolve, reject) => child.once("error", reject).once("close", resolve));
  assert.equal(code, 1, output);
  const { readFile } = await import("node:fs/promises");
  const report = JSON.parse(await readFile(join(directory, "summary.json"), "utf8"));
  assert.ok(report.errors.some((error) => error.includes("ai-cli-errors")));
  assert.ok(Object.values(report.themes).every((pages) => pages.length === 0));
});
