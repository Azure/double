// Uploads and downloads artifacts with the released client of GitHub Actions. `--results <file>` runs
// every test and writes the results the acceptance check reads, a scenario ID runs that test alone, and
// `--versions <package>...` prints the installed version of each package.
import assert from "node:assert";
import { createHash } from "node:crypto";
import { subscribe, unsubscribe } from "node:diagnostics_channel";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { DefaultArtifactClient } from "@actions/artifact";
import { bytes, refusal, sasUrl, signatures, withContainer } from "./fixture.mjs";
import { ARTIFACT_ID, startResultsService } from "./results-service.mjs";

const TIMEOUT = 120_000;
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

// Runs `test` and returns the number of blocks that its clients sent.
async function countBlocks(test) {
  let blocks = 0;
  const count = ({ request }) => {
    const { searchParams } = new URL(request.path, "http://localhost");
    if (request.method === "PUT" && searchParams.get("comp") === "block") blocks += 1;
  };
  subscribe("http.client.request.start", count);
  try {
    await test();
  } finally {
    unsubscribe("http.client.request.start", count);
  }
  return blocks;
}

const tests = {
  // The client uploads blocks of 8 MiB, so the archive takes seven.
  "artifact-50-mib": () =>
    withArtifacts(async (artifacts) => {
      const length = 50 * 1024 * 1024;
      const blocks = await countBlocks(async () => {
        const size = await roundTrip(artifacts, { "data.bin": bytes(length) }, { compressionLevel: 0 });
        assert.ok(size > length, "The artifact was compressed.");
      });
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

// `text` without the signatures this run made, as they are or escaped once or twice. Each is a
// credential of a local account.
function redact(text) {
  for (const signature of signatures) {
    const escaped = encodeURIComponent(signature);
    for (const form of [signature, escaped, encodeURIComponent(escaped)]) text = text.replaceAll(form, "{signature}");
  }
  return text;
}

// The client writes its progress and the signature of each address to the output, as commands for a
// GitHub runner. They are shown, without the signatures, only when a test fails. The output stays
// captured after a test, because a client that timed out can still write.
let output = "";
function capture() {
  const print = process.stdout.write.bind(process.stdout);
  process.stdout.write = (text) => {
    output += text;
    return true;
  };
  return print;
}

async function run(id, print) {
  output = "";
  let timer;
  const expired = new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error(`Timed out after ${TIMEOUT / 1000} seconds.`)), TIMEOUT);
  });
  const result = { id, outcome: "passed", tests: [`run.mjs::${id}`] };
  try {
    await Promise.race([tests[id](), expired]);
  } catch (error) {
    result.outcome = "failed";
    result.detail = redact(`${error.stack ?? error}\n${output}`).slice(0, 3000);
  } finally {
    clearTimeout(timer);
  }
  print(`${result.outcome === "passed" ? "PASS" : "FAIL"} ${id}${result.detail ? `\n${result.detail}` : ""}\n`);
  return result;
}

async function version(name) {
  const manifest = new URL(`./node_modules/${name}/package.json`, import.meta.url);
  return JSON.parse(await readFile(manifest, "utf8")).version;
}

const [first, ...rest] = process.argv.slice(2);
if (first === "--versions") {
  for (const name of rest) console.log(await version(name));
} else if (first === "--results") {
  const cases = [];
  const print = capture();
  for (const id of Object.keys(tests)) cases.push(await run(id, print));
  await writeFile(rest[0], JSON.stringify({ cases }, null, 2));
  // A test that timed out can leave a request open.
  process.exit(0);
} else if (Object.hasOwn(tests, first ?? "")) {
  process.exit((await run(first, capture())).outcome === "failed" ? 1 : 0);
} else {
  console.error(`Name a scenario: ${Object.keys(tests).join(", ")}.`);
  process.exit(2);
}
