import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { SCHEMES, axeViolations, launch, openPortal } from "./harness.mjs";
import { installed, pageAddress } from "./samples.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const base = "/api/management/storage/accounts";
const descriptor = installed({
  provider: "storage", title: "Storage", summary: "Local storage resources.",
  pages: [{
    id: "accounts", title: "Storage accounts", module: "./extensions/storage/accounts.js",
    summary: "Filter local accounts by tag and select accounts to manage together.",
  }],
});
const account = {
  id: "/subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/lake",
  name: "lake", location: "westus", kind: "StorageV2", sku: { name: "Standard_LRS" },
  properties: { provisioningState: "Succeeded", primaryEndpoints: {} }, tags: { team: "Blue" },
};
const version = { account, etag: '"2"' };
const address = (params) => `index.html${pageAddress("storage", "accounts", params)}`;
const item = (page, name) => page.getByRole("navigation", { name: "Account menu" }).getByRole("button", { name, exact: true });
const open = async (t, routes, options) => (await openPortal(browser, t, {
  path: address({ account: "lake" }), descriptor, routes: { [`GET ${base}`]: () => [200, [version]], ...routes },
  ...options,
})).page;

test("one local notice and breadcrumbs identify the resource without obscuring its menu", async (t) => {
  const page = await open(t, {});
  const crumbs = page.getByRole("navigation", { name: "Breadcrumb" });
  await page.getByRole("heading", { level: 1, name: "lake", exact: true }).waitFor();
  assert.equal(await page.getByText(/not real Azure/i).count(), 1);
  assert.match(await page.getByRole("note", { name: "Test double" }).innerText(), /not real Azure/i);
  assert.match(await crumbs.innerText(), /Home.*Storage accounts.*lake/s);
  const target = item(page, "File shares");
  const tip = page.getByText(/File shares is not available/);
  assert.equal(await tip.isVisible(), false);
  await target.focus();
  await tip.waitFor();
  const check = async () => {
    const box = await tip.boundingBox();
    const before = await item(page, "Containers").boundingBox();
    const after = await item(page, "Queues").boundingBox();
    assert.ok(box.y >= before.y + before.height && box.y + box.height <= after.y);
  };
  await check();
  await page.keyboard.press("Escape");
  await tip.waitFor({ state: "hidden" });
  await item(page, "Containers").focus();
  await target.hover();
  await tip.waitFor();
  await check();
  await page.mouse.move(5, 5);
  await tip.waitFor({ state: "hidden" });
  await crumbs.getByRole("link", { name: "Storage accounts" }).click();
  await page.getByRole("heading", { level: 1, name: "Storage accounts" }).waitFor();
  assert.equal(await page.getByText(/not real Azure/i).count(), 1);
  await crumbs.getByRole("link", { name: "Home" }).click();
  await page.getByRole("heading", { level: 1, name: "Overview" }).waitFor();
});

test("a queued hover tooltip cannot reopen after leaving the tags blade", async (t) => {
  const page = await open(t, {}, { path: address({ account: "lake", view: "tags" }) });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  const name = page.getByLabel("Tag name 1");
  await name.focus();
  const tip = page.locator("fluent-tooltip:popover-open");
  await tip.waitFor();
  assert.match(await tip.textContent(), /Use a unique name/);
  await page.keyboard.press("Escape");
  await tip.waitFor({ state: "detached" });
  await name.evaluate((input) => {
    input.dispatchEvent(new MouseEvent("mouseenter"));
    document.querySelector('nav[aria-label="Account menu"] [aria-label="Overview"]').click();
  });
  await page.getByRole("heading", { name: "Overview", exact: true }).waitFor();
  // Let the pending hover delay expire on the old blade.
  await page.waitForTimeout(350);
  assert.deepEqual(errors, []);
});

for (const scheme of SCHEMES) {
  test(`${scheme}: open an account, see scoped activity and edit tags`, async (t) => {
    let updated;
    const page = await open(t, {
      [`GET ${base}`]: () => [200, updated ? [{ etag: '"3"', account: { ...account, ...updated[1] } }] : [version]],
      "GET /api/management/monitor/activity-log": () => {
        const event = {
          resourceId: account.id.toLowerCase(), eventTimestamp: "2026-01-01T01:00:00Z",
          status: { localizedValue: "Succeeded" }, operationName: { localizedValue: "Create storage account" },
        };
        return [200, [{ ...event, resourceId: `${account.id}2`, operationName: { localizedValue: "Unrelated" } }, event]];
      },
      [`PUT ${base}/lake/tags`]: (request, _, body) => {
        updated = [request.headers["if-match"], body];
        return [200, { etag: '"3"', account: { ...account, ...body } }];
      },
    }, { scheme, path: address() });
    await page.getByRole("link", { name: "lake", exact: true }).click();
    await page.getByRole("heading", { name: "lake", exact: true }).waitFor();
    assert.ok(await item(page, "Access keys").isDisabled());
    await item(page, "Access keys").focus();
    await page.getByText("Access keys is not available in Azure Double yet.").waitFor();
    assert.deepEqual(await axeViolations(page), []);
    await item(page, "Activity log").click();
    await page.getByText("Create storage account").waitFor();
    assert.equal(await page.getByText("Unrelated").count(), 0);
    assert.deepEqual(await axeViolations(page), []);
    await item(page, "Tags").click();
    await page.getByLabel("Tag value 1").fill("Green");
    await page.getByRole("button", { name: "Add tag" }).click();
    await page.getByLabel("Tag name 2").fill("stage");
    await page.getByLabel("Tag value 2").fill("Test");
    assert.deepEqual(await axeViolations(page), []);
    await page.getByRole("button", { name: "Save tags" }).click();
    await page.getByText("Tags saved.").waitFor();
    assert.deepEqual(updated, ['"2"', { tags: { team: "Green", stage: "Test" } }]);
    await page.goBack();
    await page.getByText("Create storage account").waitFor();
    await item(page, "Overview").click();
    await page.getByText("team: Green").waitFor();
  });
}

for (const scheme of SCHEMES) {
  test(`${scheme}: filter the menu, collapse essentials and inspect access without treating unsupported roles as empty`, async (t) => {
    const page = await open(t, {}, { scheme, reducedMotion: "reduce" });
    const essentials = page.getByText("Essentials", { exact: true });
    await essentials.press("Space");
    assert.equal(await page.getByText("westus").isVisible(), false);
    await essentials.press("Enter");
    assert.ok(await page.getByText("westus").isVisible());
    const filter = page.getByRole("searchbox", { name: "Filter account menu" });
    await filter.fill("nonsense");
    await page.getByText("No matching menu items.").waitFor();
    await filter.fill("IAM");
    assert.equal(await item(page, "Tags").isVisible(), false);
    await filter.press("Tab");
    await page.keyboard.press("Enter");
    const panel = page.getByRole("tabpanel");
    const tab = (name) => page.getByRole("tab", { name, exact: true });
    await panel.getByText(/without a role assignment/).waitFor();
    await tab("Check access").focus();
    for (const name of ["Check access", "Role assignments", "Roles", "Deny assignments"]) {
      assert.equal(await tab(name).getAttribute("aria-selected"), "true");
      assert.match(await panel.innerText(), /Azure Double/);
      assert.deepEqual(await axeViolations(page), []);
      await page.keyboard.press("ArrowRight");
    }
    assert.ok(await tab("Check access").evaluate((node) => node.matches(":focus")));
    await page.keyboard.press("End");
    assert.equal(await tab("Deny assignments").getAttribute("aria-selected"), "true");
    await page.keyboard.press("Home");
    assert.equal(await tab("Check access").getAttribute("aria-selected"), "true");
  });
}

test("a tag conflict preserves unsaved values and allows a deliberate reload", async (t) => {
  const page = await open(t, {
    [`PUT ${base}/lake/tags`]: () => [412, { error: { code: "PreconditionFailed", message: "Account changed." } }],
  }, { path: address({ account: "lake", view: "tags" }) });
  await page.getByLabel("Tag value 1").fill("Green");
  await page.getByRole("button", { name: "Save tags" }).click();
  await page.getByText(/Account changed/).waitFor();
  assert.equal(await page.getByLabel("Tag value 1").inputValue(), "Green");
  await page.getByRole("button", { name: "Reload tags" }).click();
  await page.waitForFunction(() => document.querySelector('[aria-label="Tag value 1"]')?.value === "Blue");
});

for (const scheme of SCHEMES) {
  test(`${scheme}: create and confirm deletion of a container`, async (t) => {
    const path = `${base}/lake/containers`;
    let containers = [];
    const calls = [];
    const page = await open(t, {
      [`GET ${path}`]: (_, url) => {
        calls.push(["list", url.searchParams.get("accountVersion")]);
        return [200, containers];
      },
      [`PUT ${path}/reports`]: (_, url, body) => {
        calls.push(["create", body]);
        containers = [{ container: "reports", modified: "2026-06-02T09:20:12Z", etag: '"5"' }];
        return [200, containers[0]];
      },
      [`DELETE ${path}/reports`]: (request, url, body) => {
        calls.push(["delete", body, request.headers["if-match"]]);
        containers = [];
        return [204];
      },
    }, { scheme });
    await item(page, "Containers").click();
    await page.getByText("No containers").waitFor();
    await page.getByRole("button", { name: "New container" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel("Container name").fill("Reports");
    const create = dialog.getByRole("button", { name: "Create" });
    assert.ok(await create.isDisabled());
    await dialog.getByLabel("Container name").fill("reports");
    assert.deepEqual(await axeViolations(page), []);
    await create.click();
    await page.getByText("reports", { exact: true }).waitFor();
    assert.deepEqual(await axeViolations(page), []);
    await page.getByRole("button", { name: "Delete reports" }).click();
    await dialog.getByRole("button", { name: "Cancel" }).click();
    assert.equal(containers.length, 1);
    await page.getByRole("button", { name: "Delete reports" }).click();
    assert.deepEqual(await axeViolations(page), []);
    await dialog.getByRole("button", { name: "Delete" }).click();
    await page.getByText("No containers").waitFor();
    assert.deepEqual(calls, [["list", "2"], ["create", { accountVersion: "2" }], ["list", "2"],
      ["delete", { accountVersion: "2" }, '"5"'], ["list", "2"]]);
  });
}

test("upload, download and delete a nested block blob without rounding or decoding its bytes", async (t) => {
  const path = `${base}/lake/containers`;
  const blob = `${path}/reports/blob`;
  const scope = { accountVersion: "2", containerVersion: "5" };
  const bytes = Buffer.from([0, 255, 13, 10]);
  const row = { blob: "2026/report.bin", size: 4, modified: "2026-06-02T09:20:12Z", etag: '"8"' };
  let stored;
  let deleted;
  const page = await open(t, {
    [`GET ${path}`]: () => [200, [{ container: "reports", modified: row.modified, etag: '"5"' }]],
    [`GET ${blob}s`]: (_, url) => {
      assert.deepEqual(Object.fromEntries(url.searchParams), scope);
      return [200, stored ? [row] : []];
    },
    [`PUT ${blob}`]: (_, url, body) => {
      stored = body;
      return [200, row];
    },
    [`GET ${blob}`]: (_, url) => url.searchParams.get("blob") === row.blob
      ? [200, { ...row, content: stored.content }] : [404],
    [`DELETE ${blob}`]: (request, url, body) => {
      deleted = [request.headers["if-match"], body];
      stored = undefined;
      return [204];
    },
  }, { path: address({ account: "lake", view: "containers" }) });
  await page.getByRole("link", { name: "reports" }).click();
  await page.getByText("No blobs").waitFor();
  await page.getByRole("button", { name: "Upload" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("File").setInputFiles({ name: "report.bin", mimeType: "application/octet-stream", buffer: bytes });
  await dialog.getByLabel("Blob name").fill(row.blob);
  assert.deepEqual(await axeViolations(page), []);
  await dialog.getByRole("button", { name: "Upload" }).click();
  await page.getByText(row.blob, { exact: true }).waitFor();
  assert.deepEqual(stored, { ...scope, blob: row.blob, content: bytes.toString("base64") });
  const ready = page.waitForEvent("download");
  await page.getByRole("button", { name: `Download ${row.blob}` }).click();
  const download = await ready;
  const parts = [];
  for await (const part of await download.createReadStream()) parts.push(part);
  assert.deepEqual(Buffer.concat(parts), bytes);
  assert.equal(download.suggestedFilename(), "report.bin");
  await page.getByRole("button", { name: `Delete ${row.blob}` }).click();
  await dialog.getByRole("button", { name: "Delete" }).click();
  await page.getByText("No blobs").waitFor();
  assert.deepEqual(deleted, ['"8"', { ...scope, blob: row.blob }]);
  await page.getByRole("button", { name: "All containers" }).click();
  await page.getByRole("link", { name: "reports" }).waitFor();
  assert.equal(new URL(page.url()).hash.includes("containerVersion"), false);
});

test("create a queue and refresh after a message prevents stale deletion", async (t) => {
  const path = `${base}/lake/queues`;
  let rows = [];
  const page = await open(t, {
    [`GET ${path}`]: (_, url) => url.searchParams.get("accountVersion") === "2" ? [200, rows] : [412],
    [`PUT ${path}/work-ready`]: (_, url, body) => {
      assert.deepEqual(body, { accountVersion: "2" });
      rows = [{ queue: "work-ready", messages: 0, etag: '"7"' }];
      return [200, rows[0]];
    },
    [`DELETE ${path}/work-ready`]: (request) => {
      if (request.headers["if-match"] !== rows[0].etag) return [412, { error: { code: "PreconditionFailed", message: "Queue changed." } }];
      rows = [];
      return [204];
    },
  });
  await item(page, "Queues").click();
  await page.getByText("No queues").waitFor();
  await page.getByRole("button", { name: "New queue" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel("Queue name").fill("work-ready");
  await dialog.getByRole("button", { name: "Create" }).click();
  await page.getByText("work-ready", { exact: true }).waitFor();
  rows = [{ queue: "work-ready", messages: 1, etag: '"8"' }];
  const remove = async () => {
    await page.getByRole("button", { name: "Delete work-ready" }).click();
    await dialog.getByRole("button", { name: "Delete" }).click();
  };
  await remove();
  await dialog.getByText(/Queue changed/).waitFor();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await page.getByRole("cell", { name: "1", exact: true }).waitFor();
  assert.deepEqual(await axeViolations(page), []);
  await remove();
  await page.getByText("No queues").waitFor();
});

test("peek, add, dequeue and clear queue messages with confirmation and queue versions", async (t) => {
  const queues = `${base}/lake/queues`;
  const path = `${queues}/work/messages`;
  const messages = [];
  let count = 1;
  let version = 5;
  const tag = () => `"${version}"`;
  const record = () => ({ messages, count, etag: tag() });
  const page = await open(t, {
    [`GET ${queues}`]: () => [200, [{ queue: "work", messages: count, etag: tag() }]],
    [`GET ${path}`]: (_, url) => url.searchParams.get("accountVersion") === "2" ? [200, record()] : [412],
    [`PUT ${path}`]: (request, url, body) => {
      assert.equal(request.headers["if-match"], tag());
      assert.deepEqual(body, { accountVersion: "2", text: "Review & approve" });
      messages.push({ id: "123", text: body.text, inserted: "2026-06-02T09:30:12Z", dequeues: 0 });
      count++;
      version++;
      return [200, record()];
    },
    [`DELETE ${path}/front`]: (request, url, body) => {
      assert.equal(request.headers["if-match"], tag());
      assert.deepEqual(body, { accountVersion: "2", id: "123" });
      messages.shift();
      count--;
      version++;
      return [204];
    },
    [`DELETE ${path}`]: (request, url, body) => {
      assert.equal(request.headers["if-match"], tag());
      assert.deepEqual(body, { accountVersion: "2" });
      count = 0;
      version++;
      return [204];
    },
  }, { path: address({ account: "lake", view: "queues" }) });
  await page.getByRole("link", { name: "work", exact: true }).click();
  await page.getByText("No visible messages").waitFor();
  const button = (name) => page.getByRole("button", { name, exact: true });
  const dialog = page.getByRole("dialog");
  await button("Add message").click();
  await dialog.getByLabel("Message text").fill("Review & approve");
  assert.deepEqual(await axeViolations(page), []);
  await dialog.getByRole("button", { name: "Send" }).click();
  await page.getByText("Review & approve", { exact: true }).waitFor();
  await button("Dequeue message").click();
  await dialog.getByRole("button", { name: "Dequeue" }).click();
  await page.getByText("No visible messages").waitFor();
  assert.equal(count, 1);
  await button("Clear queue").click();
  await dialog.getByRole("button", { name: "Clear" }).click();
  await page.getByText("No visible messages").waitFor();
  assert.equal(count, 0);
  assert.equal(await button("Clear queue").isDisabled(), true);
});

test("create a table and find, add and delete an entity without losing Boolean types", async (t) => {
  const tables = `${base}/lake/tables`;
  const rows = [];
  const table = `${tables}/Orchard`;
  const item = `${table}/entity`;
  const scope = { accountVersion: "2", tableVersion: "5", partition: "west", row: "apple & pear" };
  let stored;
  const page = await open(t, {
    [`GET ${tables}`]: () => [200, rows],
    [`PUT ${table}`]: (_, url, body) => {
      assert.deepEqual(body, { accountVersion: "2" });
      rows.push({ table: "Orchard", etag: '"5"' });
      return [200, rows[0]];
    },
    [`GET ${item}`]: (_, url) => {
      assert.deepEqual(Object.fromEntries(url.searchParams), scope);
      return stored ? [200, stored] : [404, { error: { code: "NotFound", message: "Entity not found." } }];
    },
    [`PUT ${item}`]: (_, url, body) => {
      assert.deepEqual(body, { ...scope, properties: { Active: false, Label: "true" } });
      stored = { entity: { PartitionKey: scope.partition, RowKey: scope.row, ...body.properties }, etag: '"6"' };
      return [200, stored];
    },
    [`DELETE ${item}`]: (request, url, body) => {
      assert.deepEqual(body, scope);
      assert.equal(request.headers["if-match"], stored.etag);
      stored = null;
      return [204];
    },
    [`DELETE ${table}`]: (request) => {
      assert.equal(request.headers["if-match"], rows[0].etag);
      rows.pop();
      return [204];
    },
  });
  const button = (name) => page.getByRole("button", { name, exact: true });
  const dialog = page.getByRole("dialog");
  await button("Tables").click();
  await button("New table").click();
  await dialog.getByLabel("Table name").fill("Tables");
  assert.equal(await button("Create").isDisabled(), true);
  await dialog.getByLabel("Table name").fill("Orchard");
  await button("Create").click();
  await page.getByRole("link", { name: "Orchard" }).click();
  await page.getByLabel("Partition key", { exact: true }).fill(scope.partition);
  await page.getByLabel("Row key", { exact: true }).fill(scope.row);
  await button("Find entity").click();
  await page.getByText(/Entity not found/).waitFor();
  await button("Add entity").click();
  await button("Add property").click();
  await dialog.getByLabel("Property name 1").fill("Active");
  await dialog.getByLabel("Property type 1").selectOption("Boolean");
  await dialog.getByLabel("Property value 1").selectOption("false");
  await button("Add property").click();
  await dialog.getByLabel("Property name 2").fill("Label");
  await dialog.getByLabel("Property value 2").fill("true");
  assert.deepEqual(await axeViolations(page), []);
  await button("Insert").click();
  await page.getByRole("cell", { name: "false", exact: true }).waitFor();
  await button("Find entity").click();
  await page.getByRole("cell", { name: "true", exact: true }).waitFor();
  await button("Delete entity").click();
  await dialog.getByRole("button", { name: "Delete" }).click();
  await page.getByText("Entity deleted.").waitFor();
  assert.equal(stored, null);
  await button("All tables").click();
  await button("Delete Orchard").click();
  await dialog.getByRole("button", { name: "Delete" }).click();
  await page.getByText("No tables").waitFor();
});

test("change supported redundancy and see only the endpoints the account publishes", async (t) => {
  const local = structuredClone(account);
  local.properties.primaryEndpoints = { queue: "http://localhost:10001/lake/" };
  let etag = '"2"';
  const page = await open(t, {
    [`GET ${base}`]: () => [200, [{ account: local, etag }]],
    [`PUT ${base}/lake/replication`]: (request, _, body) => {
      assert.equal(request.headers["if-match"], etag);
      assert.deepEqual(body, { sku: "Standard_GRS" });
      local.sku.name = body.sku;
      etag = '"3"';
      return [200, { account: local, etag }];
    },
  });
  await item(page, "Redundancy").click();
  const replication = page.getByLabel("Replication", { exact: true });
  assert.equal(await replication.inputValue(), "Standard_LRS");
  await replication.selectOption("Standard_GRS");
  await page.getByRole("button", { name: "Save replication" }).click();
  await page.getByText("Replication saved.").waitFor();
  await item(page, "Overview").click();
  await page.getByText("Standard_GRS", { exact: true }).waitFor();
  await item(page, "Endpoints").click();
  await page.getByText(local.properties.primaryEndpoints.queue).waitFor();
  assert.deepEqual(await axeViolations(page), []);
  local.sku.name = "Standard_ZRS";
  await item(page, "Redundancy").click();
  await page.getByText(/cannot change Standard_ZRS/).waitFor();
  assert.equal(await replication.count(), 0);
});
