// Shared access signatures: requests to a blob or a container that a signature in the address
// authorizes instead of the account key. The signatures come from the released client too. Each
// case in pack.json links Microsoft's page for what it expects.
import assert from "node:assert";
import { get, refusal, sasUrl, signedContainer, uniqueName, withContainer } from "./fixture.mjs";

const CONTENT = "Hello World";
const HOUR = 60 * 60 * 1000;

// Runs `test` with a container that holds one blob, both with the account key's authority.
const withBlob = (test) =>
  withContainer(async (containerClient) => {
    const blob = containerClient.getBlockBlobClient(uniqueName("blob"));
    await blob.upload(CONTENT, CONTENT.length);
    await test({ containerClient, blob });
  });

// The blob `name` as a client sees it that has only a signature with `permissions` for it.
const signedBlob = async (containerClient, name, permissions, values) => {
  const container = await signedContainer(containerClient, { blobName: name, permissions, ...values });
  return container.getBlockBlobClient(name);
};

const text = async (blob) => {
  const chunks = [];
  for await (const chunk of (await blob.download()).readableStreamBody) chunks.push(chunk);
  return Buffer.concat(chunks).toString();
};

async function assertRefused(operation, status, code) {
  const error = await refusal(operation);
  // A HEAD answer has no body, so the client sets no `error.code` for it.
  assert.deepStrictEqual([error.statusCode, error.response.headers.get("x-ms-error-code")], [status, code], error.message);
}

const assertUnauthenticated = (operation) => assertRefused(operation, 403, "AuthenticationFailed");

const assertNotPermitted = (operation) => assertRefused(operation, 403, "AuthorizationPermissionMismatch");

export const tests = {
  "blob-sas-read": () =>
    withBlob(async ({ containerClient, blob }) => {
      const signed = await signedBlob(containerClient, blob.name, "r");
      const { contentLength } = await signed.getProperties();
      assert.strictEqual(contentLength, CONTENT.length);
      assert.strictEqual(await text(signed), CONTENT);
    }),

  // A browser or an HTTP library that follows a signed address sends no x-ms-version.
  "blob-sas-read-without-version": () =>
    withBlob(async ({ containerClient, blob }) => {
      const answer = await get(await sasUrl(containerClient, { blobName: blob.name, permissions: "r" }));
      assert.deepStrictEqual([answer.status, answer.body], [200, CONTENT]);
      assert.strictEqual(answer.headers["x-ms-version"], "2026-10-06");
    }),

  "blob-sas-write": () =>
    withContainer(async (containerClient) => {
      const name = uniqueName("blob");
      const signed = await signedBlob(containerClient, name, "w");
      await signed.upload("test content", 12);
      await signed.upload(CONTENT, CONTENT.length);
      assert.strictEqual(await text(containerClient.getBlockBlobClient(name)), CONTENT);
    }),

  "blob-sas-create": () =>
    withContainer(async (containerClient) => {
      const name = uniqueName("blob");
      const signed = await signedBlob(containerClient, name, "c");
      await signed.upload(CONTENT, CONTENT.length);
      await assertRefused(() => signed.upload("test content", 12), 403, "UnauthorizedBlobOverwrite");
      const conditions = { ifNoneMatch: "*" };
      await assertRefused(() => signed.upload("test content", 12, { conditions }), 403, "UnauthorizedBlobOverwrite");
      assert.strictEqual(await text(containerClient.getBlockBlobClient(name)), CONTENT);
    }),

  "blob-sas-delete": () =>
    withBlob(async ({ containerClient, blob }) => {
      await (await signedBlob(containerClient, blob.name, "d")).delete();
      assert.strictEqual((await refusal(() => blob.getProperties())).statusCode, 404);
    }),

  "blob-sas-container": () =>
    withBlob(async ({ containerClient, blob }) => {
      const signed = await signedContainer(containerClient, { permissions: "rl" });
      const { value } = await signed.listBlobsFlat().byPage().next();
      assert.deepStrictEqual(value.segment.blobItems.map((item) => item.name), [blob.name]);
      assert.strictEqual(await text(signed.getBlockBlobClient(blob.name)), CONTENT);
    }),

  "blob-sas-expired-refused": () =>
    withBlob(async ({ containerClient, blob }) => {
      const expiresOn = new Date(Date.now() - HOUR);
      for (const values of [{}, { startsOn: new Date(Date.now() - 2 * HOUR) }, { secret: "invalidkey" }]) {
        const signed = await signedBlob(containerClient, blob.name, "r", { expiresOn, ...values });
        await assertUnauthenticated(() => signed.download());
      }
    }),

  "blob-sas-not-started-refused": () =>
    withBlob(async ({ containerClient, blob }) => {
      const startsOn = new Date(Date.now() + HOUR);
      const expiresOn = new Date(Date.now() + 2 * HOUR);
      const signed = await signedBlob(containerClient, blob.name, "r", { startsOn, expiresOn });
      await assertUnauthenticated(() => signed.download());
    }),

  "blob-sas-wrong-key-refused": () =>
    withBlob(async ({ containerClient, blob }) => {
      const signed = await signedBlob(containerClient, blob.name, "r", { secret: "invalidkey" });
      await assertUnauthenticated(() => signed.download());
      await assertUnauthenticated(() => signed.getProperties());
    }),

  "blob-sas-other-blob-refused": () =>
    withBlob(async ({ containerClient, blob }) => {
      const signed = await signedContainer(containerClient, { blobName: uniqueName("other"), permissions: "r" });
      await assertUnauthenticated(() => signed.getBlockBlobClient(blob.name).download());
      await assertUnauthenticated(() => signed.listBlobsFlat().byPage().next());
    }),

  "blob-sas-permission-refused": () =>
    withBlob(async ({ containerClient, blob }) => {
      const read = await signedBlob(containerClient, blob.name, "r");
      await assertNotPermitted(() => read.upload("test content", 12));
      await assertNotPermitted(() => read.delete());
      const write = await signedBlob(containerClient, blob.name, "w");
      await assertNotPermitted(() => write.download());
      await assertNotPermitted(() => write.getProperties());
      const container = await signedContainer(containerClient, { permissions: "r" });
      await assertNotPermitted(() => container.listBlobsFlat().byPage().next());
      assert.strictEqual(await text(blob), CONTENT);
    }),

  // A signature for a container covers its blobs and their list, not the container itself.
  "blob-sas-container-operation-refused": () =>
    withBlob(async ({ containerClient, blob }) => {
      const signed = await signedContainer(containerClient, { permissions: "rcwdl" });
      await assertRefused(() => signed.create(), 403, "AuthorizationFailure");
      await assertRefused(() => signed.delete(), 403, "AuthorizationFailure");
      assert.strictEqual(await text(blob), CONTENT);
    }),
};
