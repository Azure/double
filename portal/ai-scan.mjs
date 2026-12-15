// Runs the AI-Scan accessibility check on every portal page in each operating system theme.
// Usage: node ai-scan.mjs [report directory]. AZURE_DOUBLE names the azure-double executable and
// PORTAL_BROWSER names a Chromium-based browser. Exits with status 1 when any page fails.
import { spawn } from "node:child_process";
import { createWriteStream } from "node:fs";
import { mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { startPortal, themes } from "./launch.mjs";

const require = createRequire(import.meta.url);
const cli = require.resolve("accessibility-insights-scan/dist/ai-scan-cli.js");
const dist = new URL("dist/", import.meta.url);

async function run(args, log) {
  const output = createWriteStream(log);
  const child = spawn(process.execPath, [cli, ...args], { stdio: ["ignore", "pipe", "pipe"] });
  child.stdout.pipe(output, { end: false });
  child.stderr.pipe(output, { end: false });
  const code = await new Promise((resolve, reject) => child.once("error", reject).once("close", resolve));
  await new Promise((resolve) => output.end(resolve));
  return code;
}

async function readJson(url) {
  return JSON.parse(await readFile(url, "utf8"));
}

// AI-Scan exits with status 0 even when it cannot open a page, so the check reads its result files.
async function scanTheme(origin, routes, switches, output, log) {
  await rm(output, { recursive: true, force: true });
  const browserOptions = switches.length ? ["--browserOptions", ...switches.map((s) => s.replace(/^--/, ""))] : [];
  const code = await run([
    "--crawl", "--url", origin, "--inputUrls", ...routes.map((route) => new URL(route, origin).href),
    "--output", fileURLToPath(output), "--chromePath", process.env.PORTAL_BROWSER, ...browserOptions,
  ], log);
  const errors = (await readdir(output).catch(() => [])).filter((file) => file.startsWith("ai-cli-"));
  if (code !== 0) errors.push(`ai-scan exited with status ${code}`);
  const results = new URL("key_value_stores/scan-results/", output);
  const files = await readdir(results).catch(() => []);
  const pages = [];
  let axe;
  for (const file of files.filter((name) => name.endsWith(".data.json"))) {
    const data = await readJson(new URL(file, results));
    const scan = data.succeeded ? await readJson(new URL(file.replace(".data.json", ".axe.json"), results)) : {};
    axe ??= scan.testEngine?.version;
    pages.push({
      path: new URL(data.url).pathname,
      succeeded: data.succeeded,
      violations: (scan.violations ?? []).map(({ id, help, nodes }) => ({ id, help, targets: nodes.map((n) => n.target) })),
      needsReview: (scan.incomplete ?? []).map(({ id, nodes }) => ({ id, targets: nodes.map((n) => n.target) })),
    });
  }
  return { pages: pages.sort((a, b) => a.path.localeCompare(b.path)), errors, axe };
}

/** Scans the built portal, or a supplied origin and routes, and writes summary.json. */
export async function scan(report, { origin, routes: given } = {}) {
  const browser = process.env.PORTAL_BROWSER;
  if (!browser) throw new Error("set PORTAL_BROWSER to the path of a Chromium-based browser");
  const routes = given ?? (await readdir(dist)).filter((file) => file.endsWith(".html")).sort();
  const portal = origin ? undefined : await startPortal();
  try {
    const summary = {
      aiScan: (await readJson(new URL("../package.json", pathToFileURL(cli)))).version,
      axe: undefined,
      themes: {},
      errors: [],
    };
    await mkdir(report, { recursive: true });
    for (const [theme, switches] of Object.entries(themes)) {
      const name = theme.replaceAll(" ", "-");
      const output = new URL(`${name}/`, report);
      const { pages, errors, axe } = await scanTheme(origin ?? portal.url, routes, switches, output, new URL(`${name}.log`, report));
      summary.axe ??= axe;
      summary.themes[theme] = pages;
      summary.errors.push(...errors.map((error) => `${theme}: ${error}`));
    }
    await writeFile(new URL("summary.json", report), `${JSON.stringify(summary, null, 2)}\n`);
    return summary;
  } finally {
    await portal?.stop();
  }
}

/** Returns the command's status for scanner errors, failed loads, and accessibility violations. */
export function exitCodeFor(summary) {
  const failed = summary.errors.length > 0 || Object.values(summary.themes).some((pages) =>
    pages.length === 0 || pages.some((page) => !page.succeeded || page.violations.length > 0));
  return failed ? 1 : 0;
}

function print(summary) {
  const lines = [`AI-Scan ${summary.aiScan} with axe-core ${summary.axe}`];
  for (const [theme, pages] of Object.entries(summary.themes)) {
    for (const page of pages) {
      const review = page.needsReview.map((item) => item.id).join(", ");
      lines.push(`${theme} ${page.path}: ${page.succeeded ? `${page.violations.length} failures` : "not scanned"}`
        + (review ? `; needs review: ${review}` : ""));
    }
  }
  lines.push(...summary.errors);
  console.log(lines.join("\n"));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const report = pathToFileURL(`${process.argv[2] ?? "ai-scan-report"}/`);
  const summary = await scan(report);
  print(summary);
  process.exitCode = exitCodeFor(summary);
}
