// Uploads and downloads artifacts with the released client of GitHub Actions. actions.mjs holds the
// command line.
import assert from "node:assert";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { DefaultArtifactClient } from "@actions/artifact";
import { main, storageRequests } from "./actions.mjs";
import { bytes, refusal, sasUrl, withContainer } from "./fixture.mjs";
import { ARTIFACT_ID, startResultsService } from "./results-service.mjs";

const BLOB = "run/job/artifact.zip";
const UPLOAD = ["CreateArtifact", "FinalizeArtifact"];
const DOWNLOAD = ["ListArtifacts", "GetSignedArtifactURL"];

const sha256 = (content) => createHash("sha256").update(content).digest("hex");

// Runs `test` with a new container, a results service whose addresses are for a blob in it, and an
// empty folder. `values` change the signature of each address.
async function withArtifacts(test, values = {}) {
  await withContainer(async (container) => {
    const service = await startResultsService((permissions) =>
      sasUrl(container, { blobName: BLOB, permissions, ...values }));
    const folder = await mkdtemp(join(tmpdir(), "artifact-"));
    try {
      await test({ blob: container.getBlobClient(BLOB), service, folder });
    } finally {
      await service.stop();
      await rm(folder, { recursive: true });
    }
  });
}

// Writes `files`, a map of paths to contents, and uploads them as one artifact.
async function upload(folder, files, options) {
  const root = join(folder, "in");
  const paths = Object.keys(files).map((path) => join(root, path));
  for (const [index, content] of Object.values(files).entries()) {
    await mkdir(dirname(paths[index]), { recursive: true });
    await writeFile(paths[index], content);
  }
  return new DefaultArtifactClient().uploadArtifact("files", paths, root, options);
}

// Uploads `files`, checks the stored blob, downloads the artifact, and compares every file.
async function roundTrip({ blob, service, folder }, files, options) {
  const { id, size, digest } = await upload(folder, files, options);
  assert.strictEqual(id, ARTIFACT_ID);
  assert.strictEqual(service.artifact().hash, `sha256:${digest}`);

  const { contentLength, contentType } = await blob.getProperties();
  assert.strictEqual(contentLength, size);
  assert.strictEqual(contentType, "application/zip");

  const path = join(folder, "out");
  const found = await new DefaultArtifactClient().downloadArtifact(id, { path, expectedHash: `sha256:${digest}` });
  assert.strictEqual(found.digestMismatch, false);
  const entries = await readdir(path, { recursive: true, withFileTypes: true });
  assert.strictEqual(entries.filter((entry) => entry.isFile()).length, Object.keys(files).length);
  for (const [name, content] of Object.entries(files)) {
    assert.strictEqual(sha256(await readFile(join(path, name))), sha256(content), name);
  }
  assert.deepStrictEqual(service.calls, [...UPLOAD, ...DOWNLOAD]);
  return size;
}

const tests = {
  // The client uploads blocks of 8 MiB, so the archive takes seven.
  "artifact-50-mib": () =>
    withArtifacts(async (artifacts) => {
      const length = 50 * 1024 * 1024;
      const requests = await storageRequests(async () => {
        const size = await roundTrip(artifacts, { "data.bin": bytes(length) }, { compressionLevel: 0 });
        assert.ok(size > length, "The artifact was compressed.");
      });
      const blocks = requests.filter(({ comp }) => comp === "block").length;
      assert.ok(blocks >= 7, `The client sent ${blocks} blocks.`);
    }),

  "artifact-compressed-files": () =>
    withArtifacts(async (artifacts) => {
      const text = "Hello World\n".repeat(1000);
      const size = await roundTrip(artifacts, { "hello.txt": text, "nested/data.bin": bytes(1000) });
      assert.ok(size < text.length, "The artifact wasn't compressed.");
    }),

  "artifact-expired-address-refused": () =>
    withArtifacts(async ({ blob, service, folder }) => {
      const error = await refusal(() => upload(folder, { "data.bin": bytes(1000) }));
      assert.strictEqual(error.statusCode, 403);
      assert.strictEqual(error.code, "AuthenticationFailed");
      assert.strictEqual(await blob.exists(), false);
      assert.deepStrictEqual(service.calls, ["CreateArtifact"]);
    }, { expiresOn: new Date(Date.now() - 60 * 60 * 1000) }),
};

await main(tests);
