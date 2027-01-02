// A stand-in for the GitHub service that gives the cache client its signed addresses. It keeps one
// cache entry and answers only the three calls that the client makes to save and restore it.
import assert from "node:assert";
import { startService } from "./actions.mjs";

export const ENTRY_ID = 1;

// Starts the service and points the client at it. `address(permissions)` makes the signed address of
// the entry's blob.
export async function startCacheService(address) {
  let entry;
  const answers = {
    CreateCacheEntry: async ({ key, version }) => {
      entry = { key, version };
      return { ok: true, signed_upload_url: await address("cw") };
    },
    FinalizeCacheEntryUpload: async ({ key, version, size_bytes }) => {
      assert.deepStrictEqual({ key, version }, entry);
      entry.size = Number(size_bytes);
      return { ok: true, entry_id: String(ENTRY_ID) };
    },
    GetCacheEntryDownloadURL: async ({ key, version }) => {
      assert.deepStrictEqual({ key, version }, { key: entry.key, version: entry.version });
      return { ok: true, signed_download_url: await address("r"), matched_key: key };
    },
  };
  // The client sends the token as it is, and only GitHub's service reads it.
  return { ...await startService("CacheService", answers, "synthetic"), entry: () => entry };
}
