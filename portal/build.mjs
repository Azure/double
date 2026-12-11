import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const root = new URL("./", import.meta.url);
const dist = new URL("dist/", root);
const pages = [
  ["index.html", "Overview", "Use the navigation to explore this local portal."],
  ["about.html", "About", "Azure Double provides local test doubles for Azure applications."],
];

await rm(dist, { recursive: true, force: true });
await mkdir(dist);
await build({
  absWorkingDir: fileURLToPath(root),
  entryPoints: ["@fluentui/web-components/link/define.js"],
  outfile: "dist/navigation.js",
  bundle: true,
  minify: true,
  legalComments: "external",
  format: "iife",
});
await copyFile(new URL("shell.css", root), new URL("shell.css", dist));
await copyFile(new URL("portal.js", root), new URL("portal.js", dist));
await copyFile(new URL("../THIRD-PARTY-NOTICES.txt", root), new URL("notices.txt", dist));
const template = await readFile(new URL("shell.html", root), "utf8");
for (const [file, title, description] of pages) {
  const links = pages.map(([href, label]) => {
    const current = href === file ? ' aria-current="page"' : "";
    return `<fluent-link role="link" aria-label="${label}" href="./${href}"${current}>${label}</fluent-link>`;
  });
  const html = template.replaceAll("{{title}}", title)
    .replace("{{navigation}}", links.join("\n"))
    .replace("{{description}}", description);
  await writeFile(new URL(file, dist), html);
}
