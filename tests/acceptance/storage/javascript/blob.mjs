// Ported from Azurite's Blob Storage tests (https://github.com/Azure/Azurite, commit
// b84d407df0df5901a4ab8cb2141db6bbde408d8d), Copyright (c) Microsoft Corporation, MIT license in
// LICENSE beside this file. Each group names its Azurite file, and pack.json links each test's line.
import assert from "node:assert";
import { createWriteStream, promises as fs } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pipeline } from "node:stream/promises";
import { AnonymousCredential } from "@azure/storage-blob";
import { assertNoCredential, blobService, bytes, refusal, uniqueName, withContainer } from "./fixture.mjs";

const CONTENT = "Hello World";

const base64encode = (text) => Buffer.from(text).toString("base64");

// The beforeEach of blob/apis/blob.test.ts.
const withBlob = (test) =>
  withContainer(async (containerClient) => {
    const blobClient = containerClient.getBlobClient(uniqueName("blob"));
    const blockBlobClient = blobClient.getBlockBlobClient();
    await blockBlobClient.upload(CONTENT, CONTENT.length);
    await test({ containerClient, blobClient, blockBlobClient });
  });

const withBlockBlob = (test) =>
  withContainer(async (containerClient) => {
    const blobClient = containerClient.getBlobClient(uniqueName("blob"));
    await test({ containerClient, blobClient, blockBlobClient: blobClient.getBlockBlobClient() });
  });

function bodyToString(response, length) {
  if (response.contentLength === 0) return Promise.resolve("");
  return new Promise((resolve, reject) => {
    response.readableStreamBody.on("readable", () => {
      const chunk = response.readableStreamBody.read(length);
      if (chunk) resolve(chunk.toString());
    });
    response.readableStreamBody.on("error", reject);
  });
}

const sameRequestId = (result) =>
  assert.equal(result._response.request.headers.get("x-ms-client-request-id"), result.clientRequestId);

async function assertInvalidMetadata(upload) {
  for (const name of ["1invalid", "invalid.name", "invalid-name"]) {
    const error = await refusal(() => upload({ [name]: "value" }));
    assert.deepStrictEqual(error.statusCode, 400);
    assert.strictEqual(error.code, "InvalidMetadata");
  }
}

async function assertNoVersionId(read) {
  await withBlob(async ({ blobClient, blockBlobClient }) => {
    const upload = await blockBlobClient.upload("test content", 12);
    assert.strictEqual(upload.versionId, undefined);
    const result = await read(blobClient);
    assert.strictEqual(result.versionId, undefined);
  });
}

// An Azurite test of blob/authentication.test.ts that expects the container request to be refused.
async function assertContainerRefused(options) {
  const service = await blobService(options);
  const containerClient = service.getContainerClient(uniqueName("1container-with-dash"));
  const error = await refusal(() => containerClient.create());
  assert.strictEqual(error.statusCode, 403);
}

export const tests = {
  // blob/apis/blob.test.ts
  "blob-version-id-absent-on-download": () => assertNoVersionId((blobClient) => blobClient.download()),

  "blob-version-id-absent-with-empty-version": () =>
    assertNoVersionId((blobClient) => blobClient.withVersion("").download()),

  "blob-version-id-absent-on-properties": () => assertNoVersionId((blobClient) => blobClient.getProperties()),

  "blob-delete": () =>
    withBlob(async ({ blobClient }) => {
      sameRequestId(await blobClient.delete());
    }),

  "blob-download-default": () =>
    withBlob(async ({ blobClient }) => {
      const result = await blobClient.download(0);
      assert.deepStrictEqual(await bodyToString(result, CONTENT.length), CONTENT);
      assert.equal(result.contentRange, undefined);
      sameRequestId(result);
    }),

  "blob-missing-properties-content-type": () =>
    withBlob(async ({ containerClient }) => {
      const missing = containerClient.getBlobClient("UN_EXIST_BLOB_");
      const head = await refusal(() => missing.getProperties());
      assert.strictEqual(head.statusCode, 404);
      assert.ok(!head.response.headers.get("content-type"));
      const get = await refusal(() => missing.download(0, 0));
      assert.strictEqual(get.statusCode, 404);
      assert.notEqual(get.response.headers.get("content-type"), undefined);
    }),

  "blob-invalid-metadata-name": () =>
    withBlob(({ blockBlobClient }) =>
      assertInvalidMetadata((metadata) => blockBlobClient.upload(CONTENT, CONTENT.length, { metadata }))),

  // blob/apis/blockblob.test.ts
  "blockblob-upload-empty": () =>
    withBlockBlob(async ({ blobClient, blockBlobClient }) => {
      await blockBlobClient.upload("", 0);
      const result = await blobClient.download(0);
      assert.deepStrictEqual(await bodyToString(result, 0), "");
    }),

  "blockblob-invalid-metadata-name": () =>
    withBlockBlob(({ blockBlobClient }) =>
      assertInvalidMetadata((metadata) => blockBlobClient.upload("b", 1, { metadata }))),

  "blockblob-upload-chinese-string": () =>
    withBlockBlob(async ({ blobClient, blockBlobClient }) => {
      const body = uniqueName("randomstring你好");
      await blockBlobClient.upload(body, Buffer.byteLength(body));
      const result = await blobClient.download(0);
      assert.deepStrictEqual(await bodyToString(result, Buffer.byteLength(body)), body);
    }),

  "blockblob-upload-buffer-stream-download": () =>
    withBlockBlob(async ({ blobClient, blockBlobClient }) => {
      const body = uniqueName("randomstring");
      await blockBlobClient.upload(Buffer.from(body), body.length);
      const result = await blobClient.download(0);
      sameRequestId(result);
      const chunks = [];
      for await (const chunk of result.readableStreamBody) chunks.push(chunk.toString());
      assert.deepStrictEqual(chunks.join(""), body);
    }),

  "blockblob-upload-string": () =>
    withBlockBlob(async ({ blobClient, blockBlobClient }) => {
      const body = uniqueName("randomstring");
      const uploaded = await blockBlobClient.upload(body, body.length);
      sameRequestId(uploaded);
      assert.strictEqual(uploaded.version, "2026-10-06");
      const result = await blobClient.download(0);
      assert.deepStrictEqual(await bodyToString(result, body.length), body);
      sameRequestId(result);
      assert.strictEqual(result.version, "2026-10-06");
    }),

  // blob/apis/container.test.ts
  "container-list-blobs-flat": () =>
    withContainer(async (containerClient) => {
      const blobClients = [];
      for (let i = 0; i < 3; i++) {
        const blobClient = containerClient.getBlobClient(uniqueName(`blockblob${i}/${i}`));
        await blobClient.getBlockBlobClient().upload("", 0, { metadata: { keya: "a", keyb: "c" } });
        blobClients.push(blobClient);
      }
      const result = (await containerClient.listBlobsFlat().byPage().next()).value;
      assert.ok(result.serviceEndpoint.length > 0);
      assert.strictEqual(result.containerName, containerClient.containerName);
      assert.deepStrictEqual(result.continuationToken, "");
      assert.deepStrictEqual(result.segment.blobItems.length, blobClients.length);
      for (const [i, blobClient] of blobClients.entries()) {
        const item = result.segment.blobItems[i];
        assert.strictEqual(item.name, blobClient.name);
        const properties = await blobClient.getProperties();
        assert.equal(properties.etag, `"${item.properties.etag}"`);
        assert.deepStrictEqual(item.snapshot, undefined);
        assert.deepStrictEqual(item.metadata, undefined);
      }
    }),

  "container-list-blobs-in-order": () =>
    withContainer(async (containerClient) => {
      const names = [1, 2, 3].map((i) => `blockblob${i}/abc-00${i}`);
      for (const name of names) {
        await containerClient.getBlockBlobClient(name).upload("", 0);
      }
      const result = (await containerClient.listBlobsFlat({ prefix: "blockblob" }).byPage().next()).value;
      assert.ok(result.serviceEndpoint.length > 0);
      assert.strictEqual(result.containerName, containerClient.containerName);
      sameRequestId(result);
      assert.deepStrictEqual(result.segment.blobItems.map((item) => item.name), names);
    }),

  // blob/apis/service.test.ts
  "service-list-containers-in-order": async () => {
    const service = await blobService();
    const prefix = uniqueName("container");
    const containers = ["cc", "aa", "bb"].map((suffix) => service.getContainerClient(`${prefix}${suffix}`));
    for (const container of containers) await container.create();
    const result = (await service.listContainers({ prefix }).byPage().next()).value;
    assert.equal(result.containerItems.length, 3);
    assert.ok(result.containerItems[0].name.endsWith("aa"));
    assert.ok(result.containerItems[1].name.endsWith("bb"));
    assert.ok(result.containerItems[2].name.endsWith("cc"));
    for (const container of containers) await container.delete();
  },

  // blob/authentication.test.ts
  "blob-wrong-account-key-refused": () => assertContainerRefused({ secret: "invalidkey" }),

  "blob-wrong-account-name-refused": () => assertContainerRefused({ name: "invalid" }),

  "blob-anonymous-refused": () =>
    withBlob(async ({ containerClient, blobClient }) => {
      const service = await blobService({ credential: new AnonymousCredential() });
      const container = service.getContainerClient(containerClient.containerName);
      const blob = container.getBlobClient(blobClient.name);
      await assertNoCredential(() => service.getContainerClient(uniqueName("1container-with-dash")).create());
      await assertNoCredential(() => container.listBlobsFlat().byPage().next());
      await assertNoCredential(() => blob.download());
      await assertNoCredential(() => blob.getProperties());
    }),

  "blob-shared-key-accepted": async () => {
    const service = await blobService();
    const containerClient = service.getContainerClient(uniqueName("1container-with-dash"));
    await containerClient.create();
    await containerClient.delete();
  },

  // blob/apis/blockblob.test.ts
  "blockblob-stage-block-crc64": () =>
    withBlockBlob(async ({ blockBlobClient }) => {
      const body = "HelloWorld";
      const result = await blockBlobClient.stageBlock(base64encode("1"), body, body.length);
      assert.equal(result._response.status, 201);
      assert.strictEqual(Buffer.from(result.xMsContentCrc64).toString("base64"), "8R2aIe9T07E=");
    }),

  "blockblob-commit-version-id-absent": () =>
    withBlockBlob(async ({ blobClient, blockBlobClient }) => {
      const body = "HelloWorld";
      await blockBlobClient.stageBlock(base64encode("1"), body, body.length);
      await blockBlobClient.stageBlock(base64encode("2"), body, body.length);
      const commit = await blockBlobClient.commitBlockList([base64encode("1"), base64encode("2")]);
      assert.strictEqual(commit.versionId, undefined);
      const properties = await blockBlobClient.getProperties();
      assert.strictEqual(properties.versionId, undefined);
      const download = await blobClient.download(0);
      assert.strictEqual(download.versionId, undefined);
    }),

  "blockblob-commit-empty-if-none-match": () =>
    withBlockBlob(async ({ blockBlobClient }) => {
      await blockBlobClient.commitBlockList([]);
      const error = await refusal(() => blockBlobClient.commitBlockList([], { conditions: { ifNoneMatch: "*" } }));
      assert.deepStrictEqual(error.statusCode, 409);
    }),

  // blob/blockblob.highlevel.test.ts
  "blockblob-upload-file": () =>
    withBlockBlob(async ({ blockBlobClient }) => {
      const folder = await fs.mkdtemp(join(tmpdir(), "azurite-"));
      try {
        const source = join(folder, "upload");
        const target = join(folder, "download");
        await fs.writeFile(source, bytes(15 * 1024 * 1024));
        await blockBlobClient.uploadFile(source, { blockSize: 4 * 1024 * 1024, concurrency: 20 });
        const response = await blockBlobClient.download(0);
        await pipeline(response.readableStreamBody, createWriteStream(target));
        assert.ok((await fs.readFile(target)).equals(await fs.readFile(source)));
      } finally {
        await fs.rm(folder, { recursive: true, force: true });
      }
    }),
};
