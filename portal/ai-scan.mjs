// Runs the accessibility check on every portal page in each operating system theme.
// Usage: node ai-scan.mjs [report directory]. AZURE_DOUBLE names the azure-double executable and
// PORTAL_BROWSER names a Chromium-based browser. Exits with status 1 when any page fails.
import { mkdir, readdir, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import axe from "axe-core";
import { chromium } from "playwright-core";
import { axeOptions } from "./axe-config.mjs";
import { startPortal, themes } from "./launch.mjs";

const dist = new URL("dist/", import.meta.url);
const viewport = { width: 1920, height: 1080 };

function scanUrls(origin, routes) {
  const base = new URL(origin);
  if (!["http:", "https:"].includes(base.protocol) || !["127.0.0.1", "[::1]", "localhost"].includes(base.hostname)) {
    throw new Error("the accessibility check requires a loopback portal URL");
  }
  return [base, ...routes.map((route) => new URL(route, base))].map((url) => {
    if (url.origin !== base.origin) throw new Error("scan routes must use the portal origin");
    url.hash = "";
    return url;
  });
}

async function scanPage(context, url) {
  const page = await context.newPage();
  try {
    const response = await page.goto(url.href, { waitUntil: "networkidle" });
    if (!response) throw new Error("no response from the browser");
    if (new URL(response.url()).origin !== url.origin) throw new Error("page redirected outside the portal origin");
    if (!response.ok()) throw new Error(`HTTP ${response.status()}`);

    // Keep animations from changing the colors or focus appearance during the checks.
    await page.addStyleTag({ content: `
      *, *::before, *::after {
        transition-delay: 0s !important;
        transition-duration: 0s !important;
        animation-delay: -0.0001s !important;
        animation-duration: 0s !important;
        animation-play-state: paused !important;
        caret-color: transparent !important;
      }` });
    await page.evaluate(() => document.fonts.ready.then(() => undefined));
    return await page.evaluate(async (options) => {
      const links = Array.from(document.querySelectorAll("a[href]"), (link) => link.href);
      return { result: await window.axe.run(document, options), links };
    }, axeOptions);
  } finally {
    await page.close();
  }
}

async function scanTheme(executablePath, switches, urls) {
  const browser = await chromium.launch({
    executablePath, args: ["--window-size=1920,1080", ...switches],
  });
  try {
    const context = await browser.newContext({
      viewport, deviceScaleFactor: 1, bypassCSP: true, serviceWorkers: "block",
      colorScheme: "no-override", forcedColors: "no-override", contrast: "no-override",
    });
    const origin = urls[0].origin;
    await context.route("**/*", (route) =>
      new URL(route.request().url()).origin === origin ? route.continue() : route.abort());
    await context.addInitScript({ content: `${axe.source}
      window.axe.configure({ allowedOrigins: ["<same_origin>"] });` });
    const results = [];
    const pages = new Set(urls.map((url) => url.pathname));
    const pending = new Map(urls.map((url) => [url.href, url]));
    for (const url of pending.values()) {
      const path = url.pathname + url.search;
      try {
        const { result, links } = await scanPage(context, url);
        results.push({ path, result });
        // Directory links open editors on the same page at distinct query URLs.
        for (const link of links) {
          if (!URL.canParse(link)) continue;
          const target = new URL(link);
          if (target.origin !== origin || !pages.has(target.pathname)) continue;
          target.hash = "";
          if (!pending.has(target.href)) pending.set(target.href, target);
        }
      } catch (error) {
        results.push({ path, error: error.message });
      }
    }
    return results.sort((a, b) => a.path.localeCompare(b.path));
  } finally {
    await browser.close();
  }
}

function pageSummary({ path, result }) {
  return {
    path,
    succeeded: Boolean(result),
    violations: (result?.violations ?? []).map(({ id, help, nodes }) => ({ id, help, targets: nodes.map((n) => n.target) })),
    needsReview: (result?.incomplete ?? []).map(({ id, nodes }) => ({ id, targets: nodes.map((n) => n.target) })),
  };
}

function writeJson(file, value) {
  return writeFile(file, `${JSON.stringify(value, null, 2)}\n`);
}

/** Scans the built portal, or a supplied origin and routes, and writes summary.json. */
export async function scan(report, { origin, routes: given } = {}) {
  const browser = process.env.PORTAL_BROWSER;
  if (!browser) throw new Error("set PORTAL_BROWSER to the path of a Chromium-based browser");
  const routes = given ?? (await readdir(dist)).filter((file) => file.endsWith(".html")).sort();
  const portal = origin ? undefined : await startPortal();
  try {
    const urls = scanUrls(origin ?? portal.url, routes);
    const summary = { axe: axe.version, themes: {}, errors: [] };
    await mkdir(report, { recursive: true });
    for (const [theme, switches] of Object.entries(themes)) {
      const name = theme.replaceAll(" ", "-");
      let results = [];
      try {
        results = await scanTheme(browser, switches, urls);
      } catch (error) {
        summary.errors.push(`${theme}: ${error.message}`);
      }
      for (const { path, error } of results) {
        if (error) summary.errors.push(`${theme} ${path}: ${error}`);
      }
      summary.themes[theme] = results.map(pageSummary);
      await writeJson(new URL(`${name}.json`, report), results);
    }
    await writeJson(new URL("summary.json", report), summary);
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
  const lines = [`Portal accessibility check with axe-core ${summary.axe}`];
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
