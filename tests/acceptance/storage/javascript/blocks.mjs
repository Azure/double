// Blobs uploaded in blocks: Put Block stages a block, and Put Block List makes the blob from a list of
// them. Each case in pack.json links Microsoft's page for what it expects.
import assert from "node:assert";
import { createHash } from "node:crypto";
import { bytes, refusal, signedContainer, uniqueName, withContainer } from "./fixture.mjs";

const id = (text) => Buffer.from(text).toString("base64");

const withBlob = (test) =>
  withContainer(async (containerClient, service) => {
    const blob = containerClient.getBlockBlobClient(uniqueName("blob"));
    await test({ blob, containerClient, service });
  });

export const stage = (blob, name, content) => blob.stageBlock(id(name), content, content.length);

export const commit = (blob, names, options) => blob.commitBlockList(names.map(id), options);

const content = async (blob) => {
  const chunks = [];
  for await (const chunk of (await blob.download()).readableStreamBody) chunks.push(chunk);
  return Buffer.concat(chunks);
};

export const text = async (blob) => (await content(blob)).toString();

// The status and the code of each refusal.
export async function refusals(...operations) {
  const answers = [];
  for (const operation of operations) {
    const error = await refusal(operation);
    answers.push([error.statusCode, error.response.headers.get("x-ms-error-code")]);
  }
  return answers;
}

const INVALID_LIST = [400, "InvalidBlockList"];
// The IDs in the list have another length than those of the blob's blocks, or Put Blob made the blob.
const OTHER_LENGTH = [400, "InvalidBlobOrBlock"];
const NOT_FOUND = [404, "BlobNotFound"];

export const tests = {
  // The list decides the order of the content, not the order in which the blocks arrived.
  "blocks-commit": () =>
    withBlob(async ({ blob }) => {
      await stage(blob, "2", "World");
      await stage(blob, "1", "Hello ");
      const options = { blobHTTPHeaders: { blobContentType: "text/plain" }, metadata: { key: "value" } };
      const { etag } = await commit(blob, ["1", "2"], options);
      const properties = await blob.getProperties();
      assert.strictEqual(properties.etag, etag);
      assert.strictEqual(properties.contentType, "text/plain");
      assert.strictEqual(properties.contentLength, 11);
      assert.strictEqual(properties.contentMD5, undefined);
      assert.deepStrictEqual(properties.metadata, { key: "value" });
      assert.strictEqual(await text(blob), "Hello World");
    }),

  // Azure accepts a delete of a blob that has only staged blocks, and drops them.
  "blocks-uncommitted-blob-missing": () =>
    withBlob(async ({ blob, containerClient }) => {
      await stage(blob, "1", "Hello World");
      assert.deepStrictEqual(await refusals(() => blob.getProperties(), () => blob.download()), [NOT_FOUND, NOT_FOUND]);
      const { value } = await containerClient.listBlobsFlat().byPage().next();
      assert.deepStrictEqual(value.segment.blobItems, []);
      await blob.delete();
      assert.deepStrictEqual(await refusals(() => blob.delete(), () => commit(blob, ["1"])), [NOT_FOUND, INVALID_LIST]);
    }),

  // A list can name the blocks that the blob has, beside new ones. Those it leaves out are gone. The
  // properties and the metadata are those of the last list.
  "blocks-commit-again": () =>
    withBlob(async ({ blob, containerClient }) => {
      await stage(blob, "1", "Hello ");
      await stage(blob, "2", "World");
      await commit(blob, ["1", "2"], { blobHTTPHeaders: { blobContentType: "text/plain" }, metadata: { key: "value" } });
      await stage(blob, "3", "Azure");
      assert.strictEqual(await text(blob), "Hello World");
      await commit(blob, ["1", "3", "1"]);
      assert.strictEqual(await text(blob), "Hello AzureHello ");
      const properties = await blob.getProperties();
      assert.deepStrictEqual([properties.contentType, properties.metadata], ["application/octet-stream", {}]);
      const { value } = await containerClient.listBlobsFlat().byPage().next();
      assert.strictEqual(value.segment.blobItems.length, 1);
      assert.deepStrictEqual(await refusals(() => commit(blob, ["2"])), [INVALID_LIST]);
      assert.strictEqual(await text(blob), "Hello AzureHello ");
    }),

  "blocks-staged-again": () =>
    withBlob(async ({ blob }) => {
      await stage(blob, "1", "first");
      await stage(blob, "1", "second");
      await commit(blob, ["1"]);
      assert.strictEqual(await text(blob), "second");
      await stage(blob, "1", "third");
      await commit(blob, ["1"]);
      assert.strictEqual(await text(blob), "third");
    }),

  // A refused list leaves the staged blocks. An accepted one drops those it doesn't name.
  "blocks-unknown-refused": () =>
    withBlob(async ({ blob }) => {
      await stage(blob, "1", "Hello World");
      await stage(blob, "2", "test content");
      assert.deepStrictEqual(await refusals(() => commit(blob, ["1", "3"])), [INVALID_LIST]);
      await commit(blob, ["1"]);
      assert.deepStrictEqual(await refusals(() => commit(blob, ["2"])), [INVALID_LIST]);
      assert.strictEqual(await text(blob), "Hello World");
    }),

  "blocks-invalid-id-refused": () =>
    withBlob(async ({ blob }) => {
      await stage(blob, "1", "Hello World");
      const staged = (value) => () => blob.stageBlock(value, "Hello World", 11);
      assert.deepStrictEqual(
        await refusals(
          staged(id("12")), staged("not base64"), staged(id("1".repeat(65))),
          () => commit(blob, ["12"]), () => commit(blob, ["1", "12"]), () => blob.commitBlockList(["not base64"]),
        ),
        [
          OTHER_LENGTH, [400, "InvalidQueryParameterValue"], [400, "OutOfRangeInput"],
          OTHER_LENGTH, INVALID_LIST, [400, "InvalidBlockId"],
        ],
      );
      await commit(blob, ["1"]);
      // The next staged block can have an ID of another length, and then a list can't name the committed block.
      await stage(blob, "12", "test content");
      assert.deepStrictEqual(await refusals(() => commit(blob, ["1"]), () => commit(blob, ["1", "12"])),
        [OTHER_LENGTH, INVALID_LIST]);
      await commit(blob, ["12"]);
      assert.strictEqual(await text(blob), "test content");
    }),

  "blocks-empty-refused": () =>
    withBlob(async ({ blob }) => {
      assert.deepStrictEqual(await refusals(() => stage(blob, "1", "")), [[400, "InvalidHeaderValue"]]);
    }),

  "blocks-upload-drops-staged": () =>
    withBlob(async ({ blob }) => {
      await stage(blob, "1", "Hello World");
      await blob.upload("test content", 12);
      assert.deepStrictEqual(await refusals(() => commit(blob, ["1"])), [OTHER_LENGTH]);
      // No staged block is left to fix the length of an ID.
      await stage(blob, "12", "Hello World");
      assert.strictEqual(await text(blob), "test content");
      await commit(blob, ["12"]);
      assert.strictEqual(await text(blob), "Hello World");
    }),

  "blocks-delete-drops-staged": () =>
    withBlob(async ({ blob }) => {
      await stage(blob, "1", "Hello World");
      await commit(blob, ["1"]);
      await stage(blob, "2", "test content");
      await blob.delete();
      assert.deepStrictEqual(await refusals(() => commit(blob, ["1"]), () => commit(blob, ["2"])), [INVALID_LIST, INVALID_LIST]);
    }),

  "blocks-if-none-match": () =>
    withBlob(async ({ blob }) => {
      const conditions = { ifNoneMatch: "*" };
      await stage(blob, "1", "Hello World");
      await commit(blob, ["1"], { conditions });
      await stage(blob, "2", "test content");
      assert.deepStrictEqual(await refusals(() => commit(blob, ["2"], { conditions })), [[409, "BlobAlreadyExists"]]);
      assert.strictEqual(await text(blob), "Hello World");
      await commit(blob, ["2"]);
      assert.strictEqual(await text(blob), "test content");
    }),

  "blocks-missing-container-refused": () =>
    withBlob(async ({ service }) => {
      const blob = service.getContainerClient(uniqueName("missing")).getBlockBlobClient("blob");
      assert.deepStrictEqual(await refusals(() => stage(blob, "1", "Hello World"), () => commit(blob, ["1"])),
        [[404, "ContainerNotFound"], [404, "ContainerNotFound"]]);
    }),

  // Only a blob from a single upload has an MD5, so the MD5 shows that the client sent one request.
  "blob-upload-17-mib": () =>
    withBlob(async ({ blob }) => {
      const source = bytes(17 * 1024 * 1024);
      await blob.uploadData(source);
      const { contentMD5 } = await blob.getProperties();
      assert.ok(createHash("md5").update(source).digest().equals(contentMD5 ?? Buffer.alloc(0)));
      assert.ok(source.equals(await content(blob)));
    }),

  "blocks-17-mib": () =>
    withBlob(async ({ blob }) => {
      const source = bytes(17 * 1024 * 1024);
      await stage(blob, "1", source);
      await commit(blob, ["1"]);
      assert.ok(source.equals(await content(blob)));
    }),

  // What the clients of GitHub Actions do: upload a file in blocks with only a signature.
  "blob-sas-blocks": () =>
    withBlob(async ({ blob, containerClient }) => {
      const signed = async (permissions) =>
        (await signedContainer(containerClient, { blobName: blob.name, permissions })).getBlockBlobClient(blob.name);
      const create = await signed("c");
      await stage(create, "1", "Hello World");
      await commit(create, ["1"]);
      const write = await signed("w");
      const read = await signed("r");
      const answers = await refusals(
        () => stage(create, "2", "test content"), () => commit(create, ["1"]),
        () => commit(create, ["1"], { conditions: { ifNoneMatch: "*" } }),
        () => stage(read, "2", "test content"), () => commit(read, ["1"]),
      );
      assert.strictEqual(await text(blob), "Hello World");
      await stage(write, "2", "test content");
      await commit(write, ["2"]);
      assert.strictEqual(await text(blob), "test content");
      const overwrite = [403, "UnauthorizedBlobOverwrite"];
      const mismatch = [403, "AuthorizationPermissionMismatch"];
      assert.deepStrictEqual(answers, [overwrite, overwrite, overwrite, mismatch, mismatch]);
    }),
};
