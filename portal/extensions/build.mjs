// Builds the extension host and the modules providers contribute into portal/extensions/dist.
//
// The host is one script the shell loads; it defines the Fluent components the modules use.
// Each module is a separate ES module the host imports only when its provider is installed and a
// person reaches it. The modules use the components the host defines, so they bundle none.
// dist is separate from portal/dist so the shell's assets stay the shell's.
//
//   node extensions/build.mjs                  writes dist
//   node extensions/build.mjs --check          builds in memory and compares it with dist
//   node extensions/build.mjs --check --dist <folder>
//                                              compares it with another folder of output
//
// The check is the repeatable test for stale output: a clean build of the sources must equal, byte
// for byte, the files committed under dist. It lists each file that differs, is missing, or is not
// made by the build, and exits 1.

import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { build } from "esbuild";
import { generate } from "./catalog/generate.mjs";

const root = fileURLToPath(new URL("./", import.meta.url));
const committed = join(root, "dist");
const base = { absWorkingDir: root, bundle: true, minify: true, legalComments: "external", target: "es2022", write: false };

// A provider's modules, by the path under its folder. A file a module imports, such as mail/api.js,
// is bundled into each module that uses it.
export const MODULES = ["catalog/catalog.js"];

/** Builds every output file in memory: a map of the path under dist to the file's bytes. */
export async function buildFiles() {
  const files = new Map();
  const collect = (result) => {
    for (const file of result.outputFiles) {
      files.set(relative(committed, file.path).split(sep).join("/"), Buffer.from(file.contents));
    }
  };
  collect(await build({ ...base, format: "iife", entryPoints: ["host.js"], outfile: "dist/host.js" }));
  // Every built text file has LF line endings, whatever the checkout uses.
  files.set("host.css", Buffer.from((await readFile(join(root, "host.css"), "utf8")).replaceAll("\r\n", "\n")));
  if (MODULES.length > 0) {
    collect(await build({ ...base, format: "esm", entryPoints: MODULES, outdir: "dist", outbase: "." }));
  }
  // The service catalog's styles and the data files it reads, generated from the services' documentation.
  files.set("catalog/catalog.css", Buffer.from((await readFile(join(root, "catalog/catalog.css"), "utf8")).replaceAll("\r\n", "\n")));
  const scratch = await mkdtemp(join(tmpdir(), "catalog-"));
  try {
    await generate({ out: scratch });
    for (const [name, bytes] of await filesIn(scratch)) files.set(`catalog/data/${name}`, bytes);
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
  return files;
}

async function filesIn(folder) {
  const found = new Map();
  let entries;
  try {
    entries = await readdir(folder, { recursive: true, withFileTypes: true });
  } catch (error) {
    if (error.code === "ENOENT") return found;
    throw error;
  }
  for (const entry of entries) {
    if (!entry.isFile()) continue;
    const path = join(entry.parentPath, entry.name);
    found.set(relative(folder, path).split(sep).join("/"), await readFile(path));
  }
  return found;
}

/** Compares a clean build with the files in `folder`. Returns one line for each fault. */
export async function compareWith(folder) {
  const built = await buildFiles();
  const existing = await filesIn(folder);
  const faults = [];
  for (const [name, bytes] of built) {
    if (!existing.has(name)) faults.push(`${name} is missing`);
    else if (!bytes.equals(existing.get(name))) faults.push(`${name} differs from a clean build`);
  }
  for (const name of existing.keys()) {
    if (!built.has(name)) faults.push(`${name} is not made by the build`);
  }
  return { faults, count: built.size };
}

async function write() {
  const files = await buildFiles();
  await rm(committed, { recursive: true, force: true });
  for (const [name, bytes] of files) {
    const target = join(committed, name);
    await mkdir(dirname(target), { recursive: true });
    await writeFile(target, bytes);
  }
}

const direct = process.argv[1] !== undefined && pathToFileURL(resolve(process.argv[1])).href === import.meta.url;
if (direct && process.argv.includes("--check")) {
  const at = process.argv.indexOf("--dist");
  const folder = at >= 0 && process.argv[at + 1] ? resolve(process.argv[at + 1]) : committed;
  const { faults, count } = await compareWith(folder);
  if (faults.length === 0) {
    process.stdout.write(`The extension build output is current: ${count} files match a clean build.\n`);
  } else {
    process.stderr.write(`${faults.join("\n")}\nThe extension build output is stale. Run "node build.mjs" in the portal folder and commit the result.\n`);
    process.exitCode = 1;
  }
} else {
  await write();
}
