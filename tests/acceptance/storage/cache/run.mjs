// Saves and restores caches with the released client of GitHub Actions. actions.mjs holds the command
// line.
import assert from "node:assert";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readdir, readFile, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { restoreCache, saveCache } from "@actions/cache";
import { main, storageRequests } from "./actions.mjs";
import { bytes, sasUrl, withContainer } from "./fixture.mjs";
import { ENTRY_ID, startCacheService } from "./cache-service.mjs";

const MIB = 1024 * 1024;
const BLOB = "cache/entry";
const KEY = "linux-modules";
const PATHS = ["modules"];

const sha256 = (content) => createHash("sha256").update(content).digest("hex");

// Runs `test` with a new container, a cache service whose addresses are for a blob in it, and an empty
// workspace, which is the current directory as in a GitHub job. `values` change the signature of each
// address.
async function withCache(test, values = {}) {
  await withContainer(async (container) => {
    const service = await startCacheService((permissions) =>
      sasUrl(container, { blobName: BLOB, permissions, ...values }));
    const folder = await realpath(await mkdtemp(join(tmpdir(), "cache-")));
    const workspace = join(folder, "workspace");
    const before = process.cwd();
    try {
      await mkdir(workspace);
      process.env.ACTIONS_CACHE_SERVICE_V2 = "true";
      process.env.GITHUB_WORKSPACE = workspace;
      process.env.RUNNER_TEMP = join(folder, "temp");
      process.chdir(workspace);
      await test({ blob: container.getBlobClient(BLOB), service });
    } finally {
      process.chdir(before);
      await service.stop();
      await rm(folder, { recursive: true });
    }
  });
}

// Writes `files`, a map of paths to contents, in the workspace.
async function write(files) {
  for (const [path, content] of Object.entries(files)) {
    await mkdir(dirname(path), { recursive: true });
    await writeFile(path, content);
  }
}

// Saves `files`, checks the stored blob, removes the files, restores the cache, and compares every file.
// Returns the size of the archive and the requests that the client sent to Blob Storage. The client
// reports a failure only in its output and its return value, which is why both values are checked.
async function roundTrip({ blob, service }, files) {
  await write(files);
  const saving = await storageRequests(async () => assert.strictEqual(await saveCache(PATHS, KEY), ENTRY_ID));
  const { size } = service.entry();
  assert.strictEqual((await blob.getProperties()).contentLength, size);

  for (const path of PATHS) await rm(path, { recursive: true });
  const restoring = await storageRequests(async () => assert.strictEqual(await restoreCache(PATHS, KEY), KEY));
  const entries = await readdir(".", { recursive: true, withFileTypes: true });
  assert.strictEqual(entries.filter((entry) => entry.isFile()).length, Object.keys(files).length);
  for (const [path, content] of Object.entries(files)) {
    assert.strictEqual(sha256(await readFile(path)), sha256(content), path);
  }
  assert.deepStrictEqual(service.calls, ["CreateCacheEntry", "FinalizeCacheEntryUpload", "GetCacheEntryDownloadURL"]);
  assert.deepStrictEqual(restoring.map(({ method, status }) => [method, status]), [["GET", 200]]);
  return { size, saving };
}

const tests = {
  // The client uploads an archive of more than 128 MiB in blocks of 64 MiB, so this one takes three.
  "cache-130-mib": () =>
    withCache(async (cache) => {
      const { size, saving } = await roundTrip(cache, { "modules/data.bin": bytes(130 * MIB) });
      assert.ok(size > 128 * MIB, `The archive has ${size} bytes.`);
      const sent = saving.map(({ comp, status }) => `${comp} ${status}`);
      assert.deepStrictEqual(sent, ["block 201", "block 201", "block 201", "blocklist 201"]);
    }),

  // The client uploads an archive of up to 128 MiB in one request.
  "cache-20-mib": () =>
    withCache(async (cache) => {
      const { size, saving } = await roundTrip(cache, { "modules/data.bin": bytes(20 * MIB) });
      assert.ok(size >= 20 * MIB, `The archive has ${size} bytes.`);
      assert.deepStrictEqual(saving, [{ method: "PUT", comp: null, length: size, status: 201, code: undefined }]);
    }),

  "cache-compressed-files": () =>
    withCache(async (cache) => {
      const text = "Hello World\n".repeat(1000);
      const files = { "modules/hello.txt": text, "modules/nested/data.bin": bytes(1000) };
      const { size } = await roundTrip(cache, files);
      assert.ok(size < text.length, "The archive wasn't compressed.");
    }),

  "cache-expired-address-refused": () =>
    withCache(async ({ blob, service }) => {
      await write({ "modules/data.bin": bytes(1000) });
      const saving = await storageRequests(async () => assert.strictEqual(await saveCache(PATHS, KEY), -1));
      assert.deepStrictEqual(saving.map(({ status, code }) => [status, code]), [[403, "AuthenticationFailed"]]);
      assert.strictEqual(await blob.exists(), false);
      assert.deepStrictEqual(service.calls, ["CreateCacheEntry"]);
    }, { expiresOn: new Date(Date.now() - 60 * 60 * 1000) }),
};

await main(tests);
