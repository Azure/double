// An earlier release of the Blob library, which sends service version 2026-02-06. `@actions/cache`
// 6.3.0 uses it. Each case in pack.json links Microsoft's page for what it expects.
import assert from "node:assert";
import * as consumers from "node:stream/consumers";
import * as earlier from "storage-blob-2026-02-06";
import { commit, refusals, stage, text } from "./blocks.mjs";
import { blobService, get, sasUrl, signedContainer, uniqueName, withContainer } from "./fixture.mjs";

const VERSION = "2026-02-06";

export const tests = {
  "blob-version-2026-02-06": () =>
    withContainer(async ({ containerName }) => {
      const service = await blobService({ library: earlier });
      const container = service.getContainerClient(containerName);
      const blob = container.getBlockBlobClient(uniqueName("blob"));
      const answers = [await blob.upload("Hello World", 11)];
      const read = async () => {
        const answer = await blob.download();
        answers.push(answer);
        return consumers.text(answer.readableStreamBody);
      };
      assert.strictEqual(await read(), "Hello World");
      answers.push(await stage(blob, "2", "test content"), await commit(blob, ["2"]));
      assert.strictEqual(await read(), "test content");
      const { value } = await container.listBlobsFlat().byPage().next();
      assert.deepStrictEqual(value.segment.blobItems.map(({ name }) => name), [blob.name]);
      answers.push(value, await blob.delete());
      assert.deepStrictEqual(answers.map(({ version }) => version), answers.map(() => VERSION));
    }),

  // Permission c writes blocks only from version 2026-04-06.
  "blob-sas-version-2026-02-06": () =>
    withContainer(async (containerClient) => {
      const blobName = uniqueName("blob");
      const signed = async (permissions) => {
        const container = await signedContainer(containerClient, { blobName, permissions, library: earlier });
        return container.getBlockBlobClient(blobName);
      };
      const create = await signed("c");
      const answers = await refusals(() => stage(create, "1", "Hello World"), () => commit(create, ["1"]));
      const mismatch = [403, "AuthorizationPermissionMismatch"];
      assert.deepStrictEqual(answers, [mismatch, mismatch]);
      await create.upload("Hello World", 11);
      const url = await sasUrl(containerClient, { blobName, permissions: "r", library: earlier });
      const { status, headers, body } = await get(url);
      assert.strictEqual(status, 200);
      assert.strictEqual(headers["x-ms-version"], VERSION);
      assert.strictEqual(body, "Hello World");
      const write = await signed("w");
      await stage(write, "2", "test content");
      await commit(write, ["2"]);
      assert.strictEqual(await text(await signed("r")), "test content");
    }),
};
