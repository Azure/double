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
const services = `<section aria-labelledby="services">
        <h2 id="services">Services</h2>
        <div class="empty">
          <p class="empty-title">No services installed</p>
          <p>Installed services appear here.</p>
        </div>
      </section>`;
const pages = [
  ["index.html", "Overview", `<p>Use the navigation to explore this local portal.</p>\n      ${services}`],
  ["about.html", "About", "<p>Azure Double provides local test doubles for Azure applications.</p>"],
];

// `portal/dist` is tracked `-text` and embedded byte for byte, so its content must not depend
// on how the checkout converted line endings in the (`text=auto`) source files this reads.
// Normalizing every text source to `\n` here, rather than in the comparison `--check` runs,
// keeps the build's own output deterministic across platforms.
function toLf(text) {
  return text.replace(/\r\n/g, "\n");
}

async function writeNormalized(from, to) {
  await writeFile(to, toLf(await readFile(from, "utf8")));
}

// Fluent 2 tokens as CSS custom properties. The dark values apply when the operating system
// prefers a dark appearance.
function themeCss() {
  const declarations = (entries, indent) => entries.map(([name, value]) => `${indent}--${name}: ${value};`).join("\n");
  const dark = Object.entries(webDarkTheme).filter(([name, value]) => webLightTheme[name] !== value);
  return `:root {\n${declarations(Object.entries(webLightTheme), "  ")}\n}\n`
    + `@media (prefers-color-scheme: dark) {\n  :root {\n${declarations(dark, "    ")}\n  }\n}\n`;
}

await rm(dist, { recursive: true, force: true });
await mkdir(dist, { recursive: true });
await build({
  absWorkingDir: fileURLToPath(root),
  entryPoints: ["@fluentui/web-components/link/define.js"],
  outfile: fileURLToPath(new URL("navigation.js", dist)),
  bundle: true,
  minify: true,
  legalComments: "external",
  format: "iife",
});
await writeFile(new URL("shell.css", dist), themeCss() + toLf(await readFile(new URL("shell.css", root), "utf8")));
await writeNormalized(new URL("portal.js", root), new URL("portal.js", dist));
await writeNormalized(new URL("../THIRD-PARTY-NOTICES.txt", root), new URL("notices.txt", dist));
const template = toLf(await readFile(new URL("shell.html", root), "utf8"));
for (const [file, title, content] of pages) {
  const links = pages.map(([href, label]) => {
    const current = href === file ? ' aria-current="page"' : "";
    return `<fluent-link role="link" aria-label="${label}" href="./${href}"${current}>${label}</fluent-link>`;
  });
  const html = template.replaceAll("{{title}}", title)
    .replace("{{navigation}}", links.join("\n"))
    .replace("{{content}}", content);
  await writeFile(new URL(file, dist), html);
}
