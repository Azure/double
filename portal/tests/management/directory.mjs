// The seeded tenant the directory tests share, a real azure-double to hold it, and a way to open
// the Directory page on it. Set AZURE_DOUBLE to the azure-double executable.

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { startPortal } from "../../launch.mjs";
import { PREFIX, getJson, listing } from "./harness.mjs";
import { openPage, settled } from "./pages.mjs";

export const TENANT = "96105bea-7666-4165-8e4e-220407addb9b";
export const fixture = fileURLToPath(new URL("fixtures/contoso-tenant.json", import.meta.url));
export const certificate = fileURLToPath(new URL("fixtures/portal-client.pem", import.meta.url));
export const GUID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
export const seed = async () => JSON.parse(await readFile(fixture, "utf8"));
export const at = (collection, id = "") => `${PREFIX}/tenants/${TENANT}/${collection}${id && `/${id}`}`;
export const documentOf = async ({ portal }) => (await getJson(portal, `${PREFIX}/tenants/${TENANT}`)).body.document;

// Starts a real azure-double portal, which holds the directory. It stops when the test ends.
export async function startDirectory(t) {
  const started = await startPortal();
  t.after(() => started.stop());
  return { portal: new URL("./", started.url).href };
}

// Sends a change as a script does: JSON, with no Origin header.
export async function change(portal, method, path, body, etag) {
  const headers = { Accept: "application/json", "Content-Type": "application/json" };
  if (etag) headers["If-Match"] = etag;
  const response = await fetch(new URL(path, portal), { method, headers, body: JSON.stringify(body ?? {}) });
  const text = await response.text();
  assert.ok(response.ok, `${method} ${path}: ${response.status} ${text}`);
  return text ? JSON.parse(text) : null;
}

// Deletes every tenant, then imports `document` when it's given.
export async function resetDirectory(portal, document) {
  for (const tenant of (await getJson(portal, `${PREFIX}/tenants`)).body) {
    await change(portal, "DELETE", `${PREFIX}/tenants/${tenant.tenant}`, {}, tenant.etag);
  }
  if (document) await change(portal, "POST", `${PREFIX}/tenants`, { document });
}

// The fault rule each reset leaves, so the Faults page always has one row to act on.
export const RULE = { name: "graph-users", body: { host: "graph", path: "/v1.0/users/*", count: 4, retryAfter: 2 } };

// Deletes every fault rule, at the version just read, as `fault list` then `fault delete` do.
export async function clearFaults(portal) {
  for (const rule of (await getJson(portal, `${PREFIX}/faults`)).body) {
    await change(portal, "DELETE", `${PREFIX}/faults/${rule.name}`, {}, rule.etag);
  }
}

// Starts a real azure-double holding the seed tenant and one fault rule, so every management page
// has content. `reset` puts both back, so each load of a page shows the same controls.
export async function startWithContent(t) {
  const directory = await startDirectory(t);
  const document = await seed();
  const reset = async () => {
    await resetDirectory(directory.portal, document);
    await clearFaults(directory.portal);
    await change(directory.portal, "PUT", `${PREFIX}/faults/${RULE.name}`, RULE.body);
  };
  await reset();
  return { ...directory, operations: await listing(directory.portal), reset };
}

// Opens the Directory page on a real azure-double holding the seed tenant, showing the collection
// labelled `collection`.
export async function openDirectory(t, collection, context) {
  const directory = await startDirectory(t);
  await resetDirectory(directory.portal, await seed());
  const opened = await openPage(t, directory.portal, "directory.html", context);
  if (collection) {
    await opened.page.getByLabel("Collection", { exact: true }).selectOption({ label: collection });
    await settled(opened.page);
  }
  return { directory, ...opened };
}
