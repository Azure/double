import assert from "node:assert/strict";
import { mkdir, mkdtemp, readdir, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { themes } from "../launch.mjs";

const portal = new URL("../", import.meta.url);
const reports = new URL("ai-scan-report/", portal);

async function fixtureDirectory(t) {
  await mkdir(reports, { recursive: true });
  const directory = await mkdtemp(fileURLToPath(new URL("fixture-", reports)));
  t.after(() => rm(directory, { recursive: true, force: true }));
  return directory;
}

test("ai_scan_passes_every_page", async () => {
  const { scan, exitCodeFor } = await import("../ai-scan.mjs");
  const report = await scan(reports);
  assert.equal(exitCodeFor(report), 0);
  assert.deepEqual(report.errors, []);
  assert.match(report.axe, /^\d+\.\d+\.\d+$/);
  const pages = (await readdir(new URL("dist/", portal))).filter((file) => file.endsWith(".html"));
  const routes = ["/", ...pages.map((file) => `/${file}`)].sort();
  assert.deepEqual(Object.keys(report.themes), Object.keys(themes));
  for (const [theme, results] of Object.entries(report.themes)) {
    const scanned = results.map((result) => result.path);
    assert.deepEqual([...new Set(scanned.map((path) => path.split("?")[0]))].sort(), routes, theme);
    // The All services page links each resource type to its view, which the scan follows.
    assert.ok(scanned.includes("/all-services.html?type=Microsoft.KeyVault%2Fvaults"), theme);
    for (const result of results) {
      assert.equal(result.succeeded, true, `${theme} ${result.path}`);
      assert.deepEqual(result.violations, [], `${theme} ${result.path}`);
    }
  }
});

for (const [name, frame] of [
  ["known_violation_makes_the_check_exit_1", false],
  ["same_origin_frame_violation_reports_its_qualified_target_and_exits_1", true],
]) {
  test(name, async (t) => {
    const { scan, exitCodeFor } = await import("../ai-scan.mjs");
    const server = createServer((req, res) => {
      const body = frame && req.url === "/"
        ? '<iframe id="embedded" title="Fixture details" src="/embedded.html"></iframe>'
        : '<img id="missing-alt" src="data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7">';
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end(`<!doctype html><html lang="en"><head><title>Fixture</title></head><body><main><h1>Fixture</h1>${body}</main></body></html>`);
    });
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    t.after(() => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }));
    const directory = await fixtureDirectory(t);
    const report = await scan(pathToFileURL(`${directory}/`), {
      origin: `http://127.0.0.1:${server.address().port}/`,
      routes: ["/"],
    });
    assert.deepEqual(report.errors, []);
    for (const theme of Object.keys(themes)) {
      assert.equal(report.themes[theme].length, 1, theme);
      const [page] = report.themes[theme];
      assert.equal(page.succeeded, true, theme);
      const violation = page.violations.find(({ id }) => id === "image-alt");
      assert.deepEqual(violation?.targets, [frame ? ["#embedded", "#missing-alt"] : ["#missing-alt"]], theme);
    }
    assert.equal(exitCodeFor(report), 1);
  });
}

test("linked_directory_editor_keeps_its_query_and_is_scanned", async (t) => {
  const { scan, exitCodeFor } = await import("../ai-scan.mjs");
  const editor = "/directory.html?collection=users&id=example";
  const server = createServer((req, res) => {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    const body = req.url === editor
      ? '<input id="missing-label" type="text">'
      : `<a href="${editor.replaceAll("&", "&amp;")}">Open editor</a>`;
    res.end(`<!doctype html><html lang="en"><head><title>Fixture</title></head><body><main><h1>Fixture</h1>${body}</main></body></html>`);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }));
  const directory = await fixtureDirectory(t);
  const report = await scan(pathToFileURL(`${directory}/`), {
    origin: `http://127.0.0.1:${server.address().port}/`,
    routes: ["/directory.html"],
  });
  assert.deepEqual(report.errors, []);
  for (const [theme, pages] of Object.entries(report.themes)) {
    assert.deepEqual(pages.map(({ path }) => path).sort(), ["/", "/directory.html", editor], theme);
    const page = pages.find(({ path }) => path === editor);
    assert.deepEqual(page.violations.find(({ id }) => id === "label")?.targets, [["#missing-label"]], theme);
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
  const directory = await fixtureDirectory(t);
  const report = await scan(pathToFileURL(`${directory}/`), {
    origin: `http://127.0.0.1:${server.address().port}/`,
    routes: ["/broken.html"],
  });
  for (const theme of Object.keys(themes)) {
    const broken = report.themes[theme].find(({ path }) => path === "/broken.html");
    assert.equal(broken?.succeeded, false, theme);
    assert.ok(report.errors.some((error) => error.includes(`${theme} /broken.html: HTTP 500`)), theme);
  }
  assert.equal(exitCodeFor(report), 1);
});

test("an_ai_scan_error_makes_the_command_exit_1", async (t) => {
  const { spawn } = await import("node:child_process");
  const directory = await fixtureDirectory(t);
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
  for (const theme of Object.keys(themes)) {
    assert.ok(report.errors.some((error) => error.startsWith(`${theme}: `) && error.includes("missing-browser")), theme);
  }
  assert.ok(Object.values(report.themes).every((pages) => pages.length === 0));
});
