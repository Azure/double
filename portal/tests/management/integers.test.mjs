// Exercise document text and response rendering through a real fault rule, and check that one
// directory resource holding an unsafe integer leaves the Directory page usable.
import assert from "node:assert/strict";
import test from "node:test";
import { TENANT, at, resetDirectory, seed, startDirectory } from "./directory.mjs";
import { PREFIX, getJson, openManagement, portalRun, startInstance } from "./harness.mjs";
import { openPage, press, settled } from "./pages.mjs";

const set = "azure-double fault set";
const show = "azure-double fault show";
const fields = { name: "users", path: "/v1.0/users", count: "2" };
const unsafe = '{"items":[{"id":9007199254740993}]}';

async function setup(t) {
  const { portal } = await startInstance(t, ["--devops-port", "0"], process.env.AZURE_DOUBLE);
  const url = new URL(`${PREFIX}/faults/users`, portal);
  return { ...await openManagement(t, portal), url };
}

test("a quoted identifier and both safe integer boundaries survive a round trip", async (t) => {
  const { page, url } = await setup(t);
  const body = { items: [{ id: "9007199254740993", bounds: [-9007199254740991, 9007199254740991], fraction: 1.25 }] };
  const result = await portalRun(page, set, { ...fields, body: JSON.stringify(body) });
  assert.equal(result.outcome, "ok", result.text);
  assert.deepEqual((await (await fetch(url)).json()).body, body);
  const shown = await portalRun(page, show, { name: fields.name });
  assert.equal(shown.outcome, "ok", shown.text);
  assert.deepEqual(JSON.parse(shown.value.body), body);
});

test("unsafe nested integers leave the rule unchanged without sending a request", async (t) => {
  const { page, requests, url } = await setup(t);
  const created = await portalRun(page, set, { ...fields, body: '{"id":7}' });
  assert.equal(created.outcome, "ok", created.text);
  const before = await (await fetch(url)).text();
  const sent = requests.length;
  for (const body of [unsafe, '{"id":-9007199254740992}', '{"id":1e400}']) {
    const result = await portalRun(page, set, { ...fields, "if-match": JSON.parse(before).etag, body });
    assert.equal(requests.length, sent, `Unexpected request: ${requests.at(-1).postData()}`);
    assert.equal(result.outcome, "error");
    assert.match(result.text, /integer.*CLI/i);
    assert.equal(await (await fetch(url)).text(), before);
  }
});

test("readback refuses to show a rounded response integer", async (t) => {
  const { page, url } = await setup(t);
  const response = await fetch(url, {
    method: "PUT", headers: { "Content-Type": "application/json" },
    body: `{"path":"/v1.0/users","count":2,"body":${unsafe}}`,
  });
  assert.equal(response.status, 200);
  assert.match(await (await fetch(url)).text(), /9007199254740993/);
  const shown = await portalRun(page, show, { name: fields.name });
  assert.doesNotMatch(shown.text, /9007199254740992/);
  assert.equal(shown.outcome, "error");
  assert.match(shown.text, /integer.*CLI/i);
});

test("an unsafe numeric header is refused without sending or displaying a rounded value", async (t) => {
  const { page, requests } = await setup(t);
  const sent = requests.length;
  const result = await portalRun(page, set, { ...fields, header: '{"x-sample-id":9007199254740993}' });
  assert.equal(requests.length, sent);
  assert.equal(result.outcome, "error");
  assert.doesNotMatch(result.text, /9007199254740992/);
  assert.doesNotMatch(await page.locator(`form[data-command="${set}"]`).innerText(), /9007199254740992/);
  assert.match(result.text, /--header.*text values.*safe integer range/i);
});

test("one group with an unsafe integer leaves the directory usable and the group unchanged", async (t) => {
  const { portal } = await startDirectory(t);
  await resetDirectory(portal, await seed());
  const id = "0c9f7b52-3f4e-4d36-9a51-6f0f2d1d9b3e";
  const url = new URL(at("groups", id), portal);
  const response = await fetch(url, {
    method: "PUT", headers: { "Content-Type": "application/json" },
    body: `{"resource":{"id":"${id}","displayName":"Large numbers","securityEnabled":true,"mailEnabled":false,`
      + `"groupTypes":[],"extension_sample_count":9007199254740993}}`,
  });
  assert.ok(response.ok, `${response.status} ${await response.text()}`);
  const stored = await (await fetch(url)).text();
  assert.match(stored, /9007199254740993/);

  const { page, sent } = await openPage(t, portal, "directory.html");
  const status = page.locator("#page-status");
  assert.equal(await status.getAttribute("data-state"), "ready", await status.innerText());

  // Users loads the groups list for its pickers, and still lists and saves.
  await press(page, page.getByRole("button", { name: "Edit Gina Guest" }));
  const editor = page.getByRole("region", { name: "Edit Gina Guest", exact: true });
  await editor.getByLabel("Display name", { exact: true }).fill("Gina Guest (edited)");
  await press(page, editor.getByRole("button", { name: "Save" }));
  assert.equal(await editor.getByRole("status").innerText(), "Saved Gina Guest (edited).");

  // Groups lists every group. The one it can't show exactly has no Edit or link, says why, and
  // gives the command that reads it.
  await page.getByLabel("Collection", { exact: true }).selectOption({ label: "Groups" });
  await settled(page);
  const groups = page.getByRole("table", { name: "Groups" });
  const rows = await groups.locator("tbody tr").evaluateAll((all) => all.map((row) => [...row.cells].map((cell) => cell.textContent.trim())));
  assert.ok(rows.length > 1, JSON.stringify(rows));
  const row = rows.find(([name]) => name === "Large numbers");
  assert.equal(row?.length, 2, JSON.stringify(rows));
  assert.match(row[1], /safe integer range.*unchanged/);
  assert.ok(row[1].includes(`azure-double tenant resource show --tenant ${TENANT} --collection groups --id ${id} --output json`), row[1]);
  assert.equal(await page.getByRole("button", { name: "Edit Large numbers" }).count(), 0);
  assert.equal(await groups.getByRole("link", { name: "Large numbers" }).count(), 0);
  assert.ok(rows.filter((cells) => cells !== row).every((cells) => cells.length === 5), JSON.stringify(rows));
  assert.doesNotMatch(await page.locator("main").innerText(), /9007199254740992/);

  // An address that names the group says why it can't open, rather than opening an editor.
  const linked = await openPage(t, portal, `directory.html?tenant=${TENANT}&collection=groups&id=${id}`);
  assert.equal(await linked.page.getByRole("region", { name: "Edit Large numbers" }).count(), 0);
  assert.match(await linked.page.locator("#directory-notice").getByRole("status").innerText(), /^Large numbers can't be opened here.*safe integer range/);

  // Delete tenant can't keep the whole document for Undo, so it leaves the tenant as it is.
  await press(page, page.getByRole("button", { name: "Delete tenant" }));
  assert.match(await page.locator("#directory-notice").getByRole("status").innerText(),
    /safe integer range.*unchanged.*azure-double tenant delete --tenant /);
  assert.equal(await page.getByRole("button", { name: "Undo" }).count(), 0);
  assert.ok((await getJson(portal, `${PREFIX}/tenants`)).body.some((tenant) => tenant.tenant === TENANT));

  // The page changed only the user it saved, and never sent anything to the group.
  const changes = (await sent()).filter((request) => request.method !== "GET");
  assert.deepEqual(changes.map(({ method, path }) => [method, path.startsWith(at("users"))]), [["PUT", true]]);
  assert.deepEqual((await sent()).filter((request) => request.path.startsWith(at("groups", id))), []);
  assert.equal(await (await fetch(url)).text(), stored);
});
