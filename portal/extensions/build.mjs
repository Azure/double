// Builds the extension host into portal/extensions/dist and the modules that providers contribute
// into portal/extensions/modules.
//
// The host is one script the shell loads; it defines the Fluent components the modules use.
// Each module is a separate ES module the host imports only when its provider is installed and a
// person reaches it. The modules use the components the host defines, so they bundle none.
// dist is separate from portal/dist so the shell's assets stay the shell's. dist holds only the
// files the host crate serves itself. A module's files go to modules/<folder> until a provider
// declares them, because a file in dist that nothing serves is a defect the crate's test finds.
//
// A folder under portal/extensions that holds a module.json is a module. The manifest names the
// pieces the build needs, and no list of modules lives in this file:
//
//   entries   the scripts the host imports, relative to the folder; each is bundled
//   assets    files copied as they are, relative to the folder
//   generate  a script that exports generate({ out }) and writes data files into out; they are
//             built to modules/<folder>/data
//
//   node extensions/build.mjs                  writes dist and modules
//   node extensions/build.mjs --check          builds in memory and compares it with both
//   node extensions/build.mjs --check --dist <folder> --modules <folder>
//                                              compares it with other folders of output
//
// The check is the repeatable test for stale output: a clean build of the sources must equal, byte
// for byte, the files committed under dist and modules. It lists each file that differs, is
// missing, or is not made by the build, and exits 1.

import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { build } from "esbuild";

const root = fileURLToPath(new URL("./", import.meta.url));
const committed = join(root, "dist");
const committedModules = join(root, "modules");
const base = { absWorkingDir: root, bundle: true, minify: true, legalComments: "external", target: "es2022", write: false };
const lf = async (path) => Buffer.from((await readFile(path, "utf8")).replaceAll("\r\n", "\n"));

/** The folders that hold a module.json, with the manifest each holds. */
export async function discoverModules() {
  const found = [];
  for (const entry of await readdir(root, { withFileTypes: true })) {
    if (!entry.isDirectory() || entry.name === "dist" || entry.name === "modules" || entry.name === "node_modules") continue;
    let text;
    try {
      text = await readFile(join(root, entry.name, "module.json"), "utf8");
    } catch (error) {
      if (error.code === "ENOENT") continue;
      throw error;
    }
    const manifest = JSON.parse(text);
    for (const key of ["entries", "assets"]) {
      if (manifest[key] !== undefined && !(Array.isArray(manifest[key]) && manifest[key].every((item) => typeof item === "string"))) {
        throw new Error(`${entry.name}/module.json: ${key} is a list of paths.`);
      }
    }
    found.push({ folder: entry.name, entries: manifest.entries ?? [], assets: manifest.assets ?? [], generate: manifest.generate ?? null });
  }
  return found.sort((a, b) => a.folder.localeCompare(b.folder));
}

/**
 * Builds every output file in memory: `{ dist, modules }`, each a map of a path under that folder
 * to the file's bytes.
 */
export async function buildFiles() {
  const dist = new Map();
  const modules = new Map();
  const collect = (files, folder, result) => {
    for (const file of result.outputFiles) {
      files.set(relative(folder, file.path).split(sep).join("/"), Buffer.from(file.contents));
    }
  };
  collect(dist, committed, await build({ ...base, format: "iife", entryPoints: ["host.js"], outfile: "dist/host.js" }));
  // Every built text file has LF line endings, whatever the checkout uses.
  dist.set("host.css", await lf(join(root, "host.css")));
  for (const module of await discoverModules()) {
    if (module.entries.length > 0) {
      collect(modules, committedModules, await build({
        ...base, format: "esm", entryPoints: module.entries.map((entry) => `${module.folder}/${entry}`), outdir: "modules", outbase: ".",
      }));
    }
    for (const asset of module.assets) modules.set(`${module.folder}/${asset}`, await lf(join(root, module.folder, asset)));
    if (module.generate) {
      const { generate } = await import(pathToFileURL(join(root, module.folder, module.generate)).href);
      const scratch = await mkdtemp(join(tmpdir(), `${module.folder}-`));
      try {
        await generate({ out: scratch });
        for (const [name, bytes] of await filesIn(scratch)) modules.set(`${module.folder}/data/${name}`, bytes);
      } finally {
        await rm(scratch, { recursive: true, force: true });
      }
    }
  }
  return { dist, modules };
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

/**
 * Compares a clean build with the files in `folder` and, for the modules, in `modulesFolder`.
 * Returns one line for each fault.
 */
export async function compareWith(folder, modulesFolder = committedModules) {
  const built = await buildFiles();
  const faults = [];
  let count = 0;
  for (const [files, where, prefix] of [[built.dist, folder, ""], [built.modules, modulesFolder, "modules/"]]) {
    const existing = await filesIn(where);
    for (const [name, bytes] of files) {
      if (!existing.has(name)) faults.push(`${prefix}${name} is missing`);
      else if (!bytes.equals(existing.get(name))) faults.push(`${prefix}${name} differs from a clean build`);
    }
    for (const name of existing.keys()) {
      if (!files.has(name)) faults.push(`${prefix}${name} is not made by the build`);
    }
    count += files.size;
  }
  return { faults, count };
}

async function write() {
  const built = await buildFiles();
  for (const [files, folder] of [[built.dist, committed], [built.modules, committedModules]]) {
    await rm(folder, { recursive: true, force: true });
    for (const [name, bytes] of files) {
      const target = join(folder, name);
      await mkdir(dirname(target), { recursive: true });
      await writeFile(target, bytes);
    }
  }
}

const direct = process.argv[1] !== undefined && pathToFileURL(resolve(process.argv[1])).href === import.meta.url;
if (direct && process.argv.includes("--check")) {
  const argument = (name, fallback) => {
    const at = process.argv.indexOf(name);
    return at >= 0 && process.argv[at + 1] ? resolve(process.argv[at + 1]) : fallback;
  };
  const { faults, count } = await compareWith(argument("--dist", committed), argument("--modules", committedModules));
  if (faults.length === 0) {
    process.stdout.write(`The extension build output is current: ${count} files match a clean build.\n`);
  } else {
    process.stderr.write(`${faults.join("\n")}\nThe extension build output is stale. Run "node build.mjs" in the portal folder and commit the result.\n`);
    process.exitCode = 1;
  }
} else {
  await write();
}
