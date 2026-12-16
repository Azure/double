// The check that the committed extension build output is what the sources build to.
//
// `node extensions/build.mjs --check` builds the host in memory, as a clean build would, and
// compares every byte with the files in `extensions/dist`. A stale, missing, or extra file fails
// the check and is named, so a change to a source that was not followed by a build cannot be
// committed unnoticed. These tests run the check on the committed output and on copies that have
// each kind of fault.
//
//   node --test extensions/tests/build.test.mjs

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cp, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const build = fileURLToPath(new URL("../build.mjs", import.meta.url));
const committed = fileURLToPath(new URL("../dist", import.meta.url));
const committedModules = fileURLToPath(new URL("../modules", import.meta.url));

const check = (...args) => spawnSync(process.execPath, [build, "--check", ...args], { encoding: "utf8" });

async function copyOfBuild(t) {
  const copy = await mkdtemp(join(tmpdir(), "extension-dist-"));
  t.after(() => rm(copy, { recursive: true, force: true }));
  await cp(committed, copy, { recursive: true });
  return copy;
}

async function copyOfModules(t) {
  const copy = await mkdtemp(join(tmpdir(), "extension-modules-"));
  t.after(() => rm(copy, { recursive: true, force: true }));
  await cp(committedModules, copy, { recursive: true });
  return copy;
}

test("dist holds only the files the host serves, and a module's files are built apart from it", async () => {
  const folders = (await readdir(committed, { withFileTypes: true })).filter((entry) => entry.isDirectory()).map((entry) => entry.name);
  assert.deepEqual(folders, [], "a module's files belong under modules until a provider declares them");
  const modules = (await readdir(committedModules, { withFileTypes: true })).filter((entry) => entry.isDirectory()).map((entry) => entry.name);
  assert.ok(modules.includes("catalog"), "the catalog's module.json makes the build produce modules/catalog");
});

test("a stale file under modules fails the check and names the file", async (t) => {
  const copy = await copyOfModules(t);
  const script = await readFile(join(copy, "catalog/catalog.js"));
  await writeFile(join(copy, "catalog/catalog.js"), Buffer.concat([script, Buffer.from("\n// an edit that no build made\n")]));
  const result = check("--modules", copy);
  assert.equal(result.status, 1, `${result.stdout}${result.stderr}`);
  assert.match(result.stderr, /modules\/catalog\/catalog\.js differs from a clean build/);
});

test("a module file that no build makes fails the check and names the file", async (t) => {
  const copy = await copyOfModules(t);
  await writeFile(join(copy, "catalog/left-over.js"), "export {};\n");
  const result = check("--modules", copy);
  assert.equal(result.status, 1, `${result.stdout}${result.stderr}`);
  assert.match(result.stderr, /modules\/catalog\/left-over\.js is not made by the build/);
});

test("the committed build output is what a clean build of the sources produces", () => {
  const result = check();
  assert.equal(result.status, 0, `${result.stdout}${result.stderr}`);
  assert.match(result.stdout, /is current/);
});

test("a copy of the output that is current passes", async (t) => {
  const result = check("--dist", await copyOfBuild(t));
  assert.equal(result.status, 0, `${result.stdout}${result.stderr}`);
});

test("output that differs from the sources fails the check and names the file", async (t) => {
  const copy = await copyOfBuild(t);
  const script = await readFile(join(copy, "host.js"));
  await writeFile(join(copy, "host.js"), Buffer.concat([script, Buffer.from("\n// an edit that no build made\n")]));
  const result = check("--dist", copy);
  assert.equal(result.status, 1, `${result.stdout}${result.stderr}`);
  assert.match(result.stderr, /host\.js differs from a clean build/);
  assert.doesNotMatch(result.stderr, /host\.css/, "only the stale file is named");
});

test("output with a missing file fails the check and names the file", async (t) => {
  const copy = await copyOfBuild(t);
  await rm(join(copy, "host.css"));
  const result = check("--dist", copy);
  assert.equal(result.status, 1, `${result.stdout}${result.stderr}`);
  assert.match(result.stderr, /host\.css is missing/);
});

test("output with a file that no build makes fails the check and names the file", async (t) => {
  const copy = await copyOfBuild(t);
  await writeFile(join(copy, "left-over.js"), "export {};\n");
  const result = check("--dist", copy);
  assert.equal(result.status, 1, `${result.stdout}${result.stderr}`);
  assert.match(result.stderr, /left-over\.js is not made by the build/);
});

test("a missing output folder fails the check", async (t) => {
  const copy = await copyOfBuild(t);
  const gone = join(copy, "absent");
  const result = check("--dist", gone);
  assert.equal(result.status, 1, `${result.stdout}${result.stderr}`);
  assert.match(result.stderr, /host\.js is missing/);
});
