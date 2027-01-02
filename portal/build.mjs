import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { fileURLToPath, pathToFileURL } from "node:url";
import { resolve } from "node:path";
import { webDarkTheme, webLightTheme } from "@fluentui/tokens";
import { build } from "esbuild";

const root = new URL("./", import.meta.url);
// `cargo xtask portal-assets --check` passes an absolute override path here so
// it can compare a throwaway copy of the output instead of the real
// `portal/dist`; everyone else (including `npm run build`) gets the default.
const distOverride = process.argv[2];
const dist = distOverride ? pathToFileURL(`${resolve(distOverride)}/`) : new URL("dist/", root);
const areas = `<section aria-labelledby="management-areas">
        <h2 id="management-areas">Management areas</h2>
        <div id="areas-content"><p>Loading the management areas…</p></div>
      </section>`;
const status = '<div id="page-status" role="status" aria-live="polite" data-state="loading">Loading…</div>';
// Each page: its file, its title and navigation label, its content, and the page script, if any,
// built from pages/<name>.js.
const pages = [
  ["index.html", "Overview", `<p>Use the navigation to explore this local portal.</p>\n      ${areas}`],
  // The category names come from the Azure product categories,
  // https://azure.microsoft.com/products/category. The page names the source without linking it,
  // so nothing on it leads off the machine.
  ["all-services.html", "All services",
    `<p>Every service this build of Azure Double includes, grouped under category names from the Azure product categories, whether this instance runs it, and the option that starts it when it doesn't. Each running service lists the Resource Manager resource types it serves in resource groups, with how many of each are listed, from resource groups whose subscription allows reads; open a type to see its resources across every subscription.</p>
      ${status}`, "all-services"],
  ["services.html", "Services",
    `<p>What this instance of Azure Double runs and why. Azure Double always starts the platform core, then the services you ask for with <code>--service</code>, and the services they need. This page lists each running service and why it started, the optional integrations between running services, and the services that aren't running, each with the option that starts it.</p>
      ${status}`, "services"],
  ["management.html", "Management",
    `<p>Every change the installed services can make, each with the command that makes the same change.</p>
      <p id="operations-summary" role="status" aria-live="polite" data-state="loading">Loading the management operations…</p>
      <div id="operations"></div>`, "management"],
  ["directory.html", "Directory",
    `<p>The tenants, users, groups, applications, and service principals the directory service holds, in their Microsoft Graph form, and the Azure subscriptions in each tenant.</p>
      ${status}`, "directory"],
  ["faults.html", "Faults",
    `<p>Rules that answer matching requests with an error, such as Microsoft Graph's 429 Too Many Requests, or hold them for a delay, so you can test how your app retries and copes with a slow service.</p>
      ${status}`, "faults"],
  ["flags.html", "Feature flags",
    `<p>Flags that keep functionality in preview off until you turn it on. Functionality in preview is experimental: it can change or go away in any release.</p>
      ${status}`, "flags"],
  ["devops.html", "Azure DevOps",
    `<p>Local pull requests and real packaged extensions. This is Azure Double's extension host, not the Azure DevOps website or Marketplace.</p>
      <div id="devops-app"></div>`, "devops"],
  ["about.html", "About", "<p>Azure Double provides local test doubles for Azure applications.</p>"],
];

// Fluent 2 tokens as CSS custom properties. The dark values apply when the operating system
// prefers a dark appearance.
function themeCss() {
  const declarations = (entries, indent) => entries.map(([name, value]) => `${indent}--${name}: ${value};`).join("\n");
  const dark = Object.entries(webDarkTheme).filter(([name, value]) => webLightTheme[name] !== value);
  return `:root {\n${declarations(Object.entries(webLightTheme), "  ")}\n}\n`
    + `@media (prefers-color-scheme: dark) {\n  :root {\n${declarations(dark, "    ")}\n  }\n}\n`;
}

// Every built text file has LF line endings, whatever the checkout uses, so the assets the
// executable embeds are the same on every platform.
const lf = (text) => text.replaceAll("\r\n", "\n");
const write = (name, text) => writeFile(new URL(name, dist), lf(text));

await rm(dist, { recursive: true, force: true });
await mkdir(dist, { recursive: true });
const bundle = { absWorkingDir: fileURLToPath(root), bundle: true, minify: true, legalComments: "external", format: "iife" };
// navigation.js defines the Fluent UI components the pages use, the link for the Workspace links
// and the switch for the Feature flags page, in one bundle so they share one component runtime.
// Every page loads it before it draws.
const components = ["link", "switch"].map((name) => `import "@fluentui/web-components/${name}/define.js";\n`).join("");
await build({
  ...bundle, stdin: { contents: components, resolveDir: fileURLToPath(root), sourcefile: "components.js" },
  outfile: fileURLToPath(new URL("navigation.js", dist)),
});
// search.js runs the search box at the top of every page.
const scripts = [...pages.filter((page) => page[3]).map(([, , , script]) => `pages/${script}.js`), "pages/search.js"];
await build({ ...bundle, entryPoints: scripts, outdir: fileURLToPath(dist), target: "es2022" });
await write("shell.css", themeCss() + await readFile(new URL("shell.css", root), "utf8"));
await write("portal.js", await readFile(new URL("portal.js", root), "utf8"));
await write("notices.txt", await readFile(new URL("../THIRD-PARTY-NOTICES.txt", root), "utf8"));
const template = await readFile(new URL("shell.html", root), "utf8");
for (const [file, title, content, script] of pages) {
  const links = pages.map(([href, label]) => {
    const current = href === file ? ' aria-current="page"' : "";
    return `<fluent-link role="link" aria-label="${label}" href="./${href}"${current}>${label}</fluent-link>`;
  });
  const html = template.replaceAll("{{title}}", title)
    .replace("{{navigation}}", links.join("\n"))
    .replace(/^([ \t]*)\{\{scripts\}\}(\r?\n)/m, (_, indent, end) =>
      script ? `${indent}<script src="./${script}.js" defer></script>${end}` : "")
    .replace("{{content}}", content);
  await write(file, html);
}
if (!distOverride) await import("./extensions/build.mjs");
