// Checks the Directory page: importing a tenant, its settings, users, and groups, each sent as the
// declared management operation in the published Graph resource shape, against a real azure-double.

import assert from "node:assert/strict";
import test from "node:test";
import { TENANT, GUID, at, documentOf, fixture, openDirectory, seed, startDirectory } from "./directory.mjs";
import { PREFIX, WAIT, cli, documentFiles, getJson, recordingProxy, requestShape, runShown, startInstance } from "./harness.mjs";
import { browserIn, openPage, press, readList, readTable, settled } from "./pages.mjs";

// The directory stores a group's members as relative references, whatever address the document
// gave them, so the page writes the same form and a saved list never mixes the two.
const BIND = "directoryObjects/";
const region = (page, name) => page.getByRole("region", { name, exact: true });

test("pages_without_their_service_say_so", async (t) => {
  const instance = await startInstance(t);
  for (const [file, message] of [["directory.html", "No directory service installed"]]) {
    const { page, requests } = await openPage(t, instance.portal, file);
    assert.equal(await page.locator("#page-status").getAttribute("data-state"), "unavailable", file);
    assert.ok(await page.getByText(message, { exact: true }).isVisible(), file);
    assert.equal(await page.locator("main button, main form").count(), 0, file);
    assert.deepEqual(requests, [], file);
  }
});

test("import_a_tenant_and_edit_its_settings", async (t) => {
  const directory = await startDirectory(t);
  const { page, sent } = await openPage(t, directory.portal, "directory.html");
  assert.ok(await page.getByText("No tenants yet", { exact: true }).isVisible());
  const importer = page.locator('form[data-command="azure-double tenant import"]');
  await importer.getByLabel("Tenant document file").setInputFiles(fixture);
  await press(page, importer.getByRole("button", { name: "Import" }));
  assert.equal(await importer.getByRole("status").innerText(), "Imported Contoso Harness.");
  assert.deepEqual((await sent()).find((request) => request.method === "POST"), {
    method: "POST", path: `${PREFIX}/tenants`, accept: "application/json", contentType: "application/json",
    ifMatch: null, body: { document: await seed() },
  });
  assert.equal(await page.getByLabel("Tenant", { exact: true }).locator("option:checked").innerText(),
    `Contoso Harness (${TENANT})`);
  assert.deepEqual(await readList(region(page, "Tenant").locator("dl")), {
    Users: "4", Groups: "4", Applications: "2", "Service principals": "3", "App role assignments": "2", "Permission grants": "1",
    Subscriptions: "0", "Role assignments": "0",
  });

  await page.getByLabel("Collection", { exact: true }).selectOption({ label: "Tenant settings" });
  await press(page, page.getByRole("button", { name: "Edit Contoso Harness" }));
  const editor = region(page, "Edit Contoso Harness");
  await editor.getByLabel("Display name", { exact: true }).fill("Contoso Harness Lab");
  const domains = editor.getByLabel("Verified domains", { exact: true });
  assert.equal(await domains.inputValue(), "contoso.example");
  await domains.fill("contoso.example\nlab.contoso.example");
  await press(page, editor.getByRole("button", { name: "Save" }));
  assert.equal(await editor.getByRole("status").innerText(), "Saved Contoso Harness Lab.");
  const saved = (await sent()).find((request) => request.method === "PUT");
  assert.equal(saved.path, at("organization", TENANT));
  assert.match(saved.ifMatch, /^"\d+"$/);
  assert.deepEqual(saved.body.resource.verifiedDomains, [
    { name: "contoso.example", isDefault: true, isInitial: true, type: "Managed", capabilities: "None" },
    { name: "lab.contoso.example", isDefault: false, isInitial: false, type: "Managed", capabilities: "None" },
  ]);
  assert.equal((await documentOf(directory)).organization.displayName, "Contoso Harness Lab");
  assert.equal(await page.getByLabel("Tenant", { exact: true }).locator("option:checked").innerText(),
    `Contoso Harness Lab (${TENANT})`);
});

test("users_with_passwords_and_a_guest", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "Users");
  const table = page.getByRole("table", { name: "Users" });
  assert.deepEqual((await readTable(table)).find((row) => row["Display name"] === "Gina Guest"), {
    "Display name": "Gina Guest", "User principal name": "gina.guest_fabrikam.example#EXT#@contoso.example",
    "User type": "Guest", Id: "1998e93e-4baa-4034-8942-e2fa1562aece",
  });

  await press(page, page.getByRole("button", { name: "New user" }));
  const created = region(page, "New user");
  const id = await created.getByLabel("Id", { exact: true }).inputValue();
  assert.match(id, GUID);
  await created.getByLabel("Display name", { exact: true }).fill("Pat Portal");
  await created.getByLabel("User principal name", { exact: true }).fill("pat.portal@contoso.example");
  await created.getByLabel("Mail nickname", { exact: true }).fill("pat.portal");
  await created.getByLabel("Password", { exact: true }).fill("Harness-Pass-2!");
  await press(page, created.getByRole("button", { name: "Save" }));
  const create = (await sent()).find((request) => request.method === "PUT");
  assert.deepEqual(create, {
    method: "PUT", path: at("users", id), accept: "application/json", contentType: "application/json", ifMatch: null,
    body: { resource: {
      id, displayName: "Pat Portal", userPrincipalName: "pat.portal@contoso.example", mailNickname: "pat.portal",
      userType: "Member", accountEnabled: true,
      passwordProfile: { password: "Harness-Pass-2!", forceChangePasswordNextSignIn: false },
    } },
  });
  assert.equal((await readTable(table)).length, 5);

  await press(page, page.getByRole("button", { name: "Edit Gina Guest" }));
  const guest = region(page, "Edit Gina Guest");
  assert.equal(await guest.getByLabel("User type", { exact: true }).inputValue(), "Guest");
  const home = guest.getByLabel("Home tenant ID", { exact: true });
  assert.equal(await home.inputValue(), "4fc8c90c-5fff-4a5f-bb43-44502e5c179a");
  assert.equal(await guest.getByLabel("Password", { exact: true }).inputValue(), "");
  await home.fill("0c2a6e8f-4b1d-4e3a-9f7c-5d8b2a1e6c40");
  await press(page, guest.getByRole("button", { name: "Save" }));
  const edit = (await sent()).findLast((request) => request.method === "PUT");
  assert.match(edit.ifMatch, /^"\d+"$/);
  const stored = (await documentOf(directory)).users.find((user) => user.id === "1998e93e-4baa-4034-8942-e2fa1562aece");
  assert.equal(stored["@azureDouble.homeTenantId"], "0c2a6e8f-4b1d-4e3a-9f7c-5d8b2a1e6c40");
  assert.equal(stored.passwordProfile.password, "Harness-Pass-1!");
  assert.equal(stored.mail, "gina.guest@fabrikam.example");
});

test("nested_groups_and_groups_that_share_a_name", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "Groups");
  const rows = await readTable(page.getByRole("table", { name: "Groups" }));
  assert.deepEqual(rows.filter((row) => row["Display name"] === "Portal Admins"), [
    { "Display name": "Portal Admins", Kind: "Distribution", "Direct members": "1", Id: "788c1b58-5d7e-41e2-bfbd-41d6d37d9cd1" },
    { "Display name": "Portal Admins", Kind: "Security, mail-enabled", "Direct members": "2", Id: "7c5f1bf7-8021-4327-b7fa-3e9bb7f71241" },
  ]);
  await press(page, page.getByRole("button", { name: "Edit Portal Readers" }));
  const editor = region(page, "Edit Portal Readers");
  // The admin center's New group offers the Microsoft 365 group type, which this page doesn't make:
  // https://learn.microsoft.com/en-us/entra/fundamentals/how-to-manage-groups#create-a-basic-group-and-add-members
  const kindHint = await editor.getByLabel("Kind", { exact: true })
    .evaluate((select) => document.getElementById(select.getAttribute("aria-describedby"))?.textContent);
  assert.equal(kindHint, "The Microsoft Entra admin center also offers the Microsoft 365 group type. This page doesn't make Microsoft 365 groups.");
  const members = editor.getByRole("group", { name: "Direct members" });
  const checked = await members.getByRole("checkbox", { checked: true }).evaluateAll((boxes) => boxes.map((box) => box.labels[0].textContent));
  assert.deepEqual(checked, ["Riley Reader · user · ded2defb-c2bf-4711-8e60-3473f73e3b6a", "Gina Guest · user · 1998e93e-4baa-4034-8942-e2fa1562aece"]);
  assert.equal(await members.getByRole("checkbox", { name: /^Portal Readers ·/ }).count(), 0);
  await members.getByRole("checkbox", { name: "Portal Operators · group · 9caa7b50-ff88-4143-8b22-fb01d9f08078" }).check();
  await press(page, editor.getByRole("button", { name: "Save" }));
  const saved = (await sent()).find((request) => request.method === "PUT");
  assert.equal(saved.path, at("groups", "26fc98ff-0d0a-4f30-9d4a-a3a0644f73d3"));
  const expected = [
    `${BIND}ded2defb-c2bf-4711-8e60-3473f73e3b6a`, `${BIND}1998e93e-4baa-4034-8942-e2fa1562aece`, `${BIND}9caa7b50-ff88-4143-8b22-fb01d9f08078`,
  ];
  assert.deepEqual(saved.body.resource["members@odata.bind"], expected);
  const group = (await documentOf(directory)).groups.find((entry) => entry.id === "26fc98ff-0d0a-4f30-9d4a-a3a0644f73d3");
  assert.deepEqual(group["members@odata.bind"], expected);
  assert.equal((await readTable(page.getByRole("table", { name: "Groups" })))
    .find((row) => row.Id === "26fc98ff-0d0a-4f30-9d4a-a3a0644f73d3")["Direct members"], "3");
});

test("a_stale_edit_names_the_version_to_read", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "Users");
  await press(page, page.getByRole("button", { name: "Edit Alex Admin" }));
  const editor = region(page, "Edit Alex Admin");
  const id = "4d743db0-1f43-4957-a6f2-97959524a0d9";
  const current = (await getJson(directory.portal, at("users", id))).body;
  const other = await fetch(new URL(at("users", id), directory.portal), {
    method: "PUT", headers: { "Content-Type": "application/json", "If-Match": current.etag, Origin: directory.portal.slice(0, -1) },
    body: JSON.stringify({ resource: { ...current.document, displayName: "Alex Elsewhere" } }),
  });
  assert.equal(other.status, 200);
  await editor.getByLabel("Display name", { exact: true }).fill("Alex Here");
  await press(page, editor.getByRole("button", { name: "Save" }));
  const status = editor.getByRole("status");
  assert.equal(await status.getAttribute("data-outcome"), "error");
  assert.match(await status.innerText(), /^PreconditionFailed: .* is at version (\d+), not version \d+.*--if-match \1\)\.$/);
  assert.equal((await documentOf(directory)).users.find((user) => user.id === id).displayName, "Alex Elsewhere");
  assert.equal((await sent()).filter((request) => request.method !== "GET").length, 1);
});

test("a_seeded_user_has_an_address_that_opens_its_editor", async (t) => {
  // A tenant the command line imported, found the way a person arrives: the home page, the
  // Directory link, then the user's sign-in name.
  const directory = await startDirectory(t);
  const azureDouble = (args) => cli(args, directory.portal, process.env.AZURE_DOUBLE);
  const imported = await azureDouble(["tenant", "import", "--document", fixture]);
  assert.equal(imported.code, 0, imported.stderr);
  const riley = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
  const upn = "riley.reader@contoso.example";
  const page = await (await browserIn(t)).newPage();
  page.setDefaultTimeout(WAIT);
  const failures = [];
  page.on("pageerror", (error) => failures.push(error.message));
  t.after(() => assert.deepEqual(failures, []));
  await page.goto(directory.portal);
  await page.getByRole("navigation", { name: "Portal" }).getByRole("link", { name: "Directory", exact: true }).click();
  await page.waitForURL(/\/directory\.html$/);
  await settled(page);

  // The user principal name links to the user's address, which names the tenant, the collection,
  // and the user.
  const link = page.getByRole("row").filter({ hasText: riley }).getByRole("link", { name: upn, exact: true });
  const address = new URL(await link.getAttribute("href"), page.url());
  assert.equal(address.pathname, new URL("directory.html", directory.portal).pathname);
  assert.deepEqual([...address.searchParams], [["tenant", TENANT], ["collection", "users"], ["id", riley]]);

  // Following it opens the user's editor, and a save there is what the command line reads back,
  // with the password the page never showed kept.
  await link.click();
  await page.waitForURL(address.href);
  await settled(page);
  assert.equal(await page.getByLabel("Collection", { exact: true }).locator("option:checked").innerText(), "Users");
  const editor = region(page, "Edit Riley Reader");
  assert.ok(await editor.evaluate((element) => element.contains(document.activeElement)));
  const name = editor.getByLabel("Display name", { exact: true });
  assert.equal(await name.inputValue(), "Riley Reader");
  await name.fill("Riley Reader (renamed in the portal)");
  await press(page, editor.getByRole("button", { name: "Save" }));
  assert.equal(await editor.getByRole("status").innerText(), "Saved Riley Reader (renamed in the portal).");
  const shown = await azureDouble(["tenant", "resource", "show", "--tenant", TENANT, "--collection", "users", "--id", riley, "--output", "json"]);
  assert.equal(shown.code, 0, shown.stderr);
  const user = JSON.parse(shown.stdout);
  assert.equal(user.displayName, "Riley Reader (renamed in the portal)");
  assert.equal(user.document.passwordProfile.password, "Harness-Pass-1!");

  // An address whose resource is gone says so, and opens no editor.
  const gone = new URL(address);
  gone.searchParams.set("id", "00000000-0000-4000-8000-000000000000");
  await page.goto(gone.href);
  await settled(page);
  assert.equal(await page.locator("#directory-notice").getByRole("status").innerText(),
    `There's no user with ID 00000000-0000-4000-8000-000000000000 in tenant ${TENANT}. It may have been deleted.`);
  assert.equal(await page.getByRole("region", { name: /^Edit / }).count(), 0);
});

test("delete_and_undo", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "Users");
  const riley = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
  // A user who is still a group member isn't deleted, and the page says what to do instead.
  await press(page, page.getByRole("button", { name: "Edit Riley Reader" }));
  const editor = region(page, "Edit Riley Reader");
  await press(page, editor.getByRole("button", { name: "Delete" }));
  const refused = editor.getByRole("status");
  assert.equal(await refused.getAttribute("data-outcome"), "error");
  assert.match(await refused.innerText(), /^InUse: The user 'Riley Reader' .* Remove those references first, then delete it again\.$/);
  assert.ok((await documentOf(directory)).users.some((user) => user.id === riley));

  // A group nothing refers to is deleted, and Undo puts it back with its members. Two groups share
  // its name, so the row with its id picks it.
  await page.getByLabel("Collection", { exact: true }).selectOption({ label: "Groups" });
  await settled(page);
  const admins = "788c1b58-5d7e-41e2-bfbd-41d6d37d9cd1";
  await press(page, page.getByRole("row").filter({ hasText: admins }).getByRole("button", { name: "Edit Portal Admins" }));
  await press(page, region(page, "Edit Portal Admins").getByRole("button", { name: "Delete" }));
  const notice = page.locator("#directory-notice");
  assert.equal(await notice.getByRole("status").innerText(), "Deleted Portal Admins.");
  assert.equal((await documentOf(directory)).groups.some((group) => group.id === admins), false);
  const removal = (await sent()).find((request) => request.method === "DELETE" && request.path === at("groups", admins));
  assert.match(removal.ifMatch, /^"\d+"$/);
  await press(page, notice.getByRole("button", { name: "Undo" }));
  assert.equal(await notice.getByRole("status").innerText(), "Restored Portal Admins.");
  const restored = (await documentOf(directory)).groups.find((group) => group.id === admins);
  assert.deepEqual(restored["members@odata.bind"], [`${BIND}${riley}`]);
  assert.equal((await sent()).findLast((request) => request.method === "PUT").ifMatch, null);

  await press(page, page.getByRole("button", { name: "Delete tenant" }));
  assert.equal(await notice.getByRole("status").innerText(), "Deleted Contoso Harness.");
  assert.deepEqual((await getJson(directory.portal, `${PREFIX}/tenants`)).body, []);
  assert.ok(await page.getByText("No tenants yet", { exact: true }).isVisible());
  await press(page, notice.getByRole("button", { name: "Undo" }));
  const back = await documentOf(directory);
  assert.equal(back.users.length, 4);
  assert.equal(back.users.find((user) => user.id === riley).passwordProfile.password, "Harness-Pass-1!");
  assert.equal(back.groups.find((group) => group.id === "7c5f1bf7-8021-4327-b7fa-3e9bb7f71241")["members@odata.bind"].length, 2);
  assert.equal((await sent()).findLast((request) => request.method === "POST").path, `${PREFIX}/tenants`);
});

// Each change made on the Directory page, then made with the command the page shows, or with the
// command the portal guide pairs with a control that shows none, sends the same request and leaves
// the same tenant at the same version.
test("same_change_both_ways", async (t) => {
  const viaPortal = await startDirectory(t);
  const viaCli = await startDirectory(t);
  const proxy = await recordingProxy(t, viaCli.portal);
  const files = await documentFiles(t);
  const executable = process.env.AZURE_DOUBLE;
  const succeeded = (what, ran) => assert.equal(ran.code, 0, `${what}: ${ran.stderr}`);
  const run = async (args) => succeeded(args.join(" "), await cli(args, proxy.url, executable));
  const runLine = async (line, replacements) => succeeded(line, await runShown(line, proxy.url, executable, replacements));
  // Reads what a script reads before a delete, straight from the instance, so only changes pass the proxy.
  const read = async (args) => JSON.parse((await cli([...args, "--output", "json"], viaCli.portal, executable)).stdout);
  const bareVersion = (etag) => etag.replaceAll('"', "");
  const { page, sent } = await openPage(t, viaPortal.portal, "directory.html");
  const notice = page.locator("#directory-notice");

  const importer = page.locator('form[data-command="azure-double tenant import"]');
  await importer.getByLabel("Tenant document file").setInputFiles(fixture);
  const importLine = await importer.locator("[data-command-line]").innerText();
  assert.equal(importLine, "azure-double tenant import --document contoso-tenant.json");
  await press(page, importer.getByRole("button", { name: "Import" }));
  await runLine(importLine, { "contoso-tenant.json": fixture });

  await page.getByLabel("Collection", { exact: true }).selectOption({ label: "Users" });
  await settled(page);
  await press(page, page.getByRole("button", { name: "New user" }));
  const created = region(page, "New user");
  const id = await created.getByLabel("Id", { exact: true }).inputValue();
  await created.getByLabel("Display name", { exact: true }).fill("Pat Portal");
  await created.getByLabel("User principal name", { exact: true }).fill("pat.portal@contoso.example");
  await created.getByLabel("Mail nickname", { exact: true }).fill("pat.portal");
  await created.getByLabel("Password", { exact: true }).fill("Harness-Pass-2!");
  const user = {
    id, displayName: "Pat Portal", userPrincipalName: "pat.portal@contoso.example", mailNickname: "pat.portal",
    userType: "Member", accountEnabled: true, passwordProfile: { password: "Harness-Pass-2!", forceChangePasswordNextSignIn: false },
  };
  const resourceFile = (scope) => scope.locator("details pre").textContent();
  assert.deepEqual(JSON.parse(await resourceFile(created)), user);
  const createLine = await created.locator("[data-command-line]").innerText();
  assert.equal(createLine, `azure-double tenant resource set --tenant ${TENANT} --collection users --id ${id} --resource user.json`);
  await press(page, created.getByRole("button", { name: "Save" }));
  await runLine(createLine, { "user.json": files("user", JSON.stringify(user)) });

  const editor = region(page, "Edit Pat Portal");
  await editor.getByLabel("Display name", { exact: true }).fill("Pat Portal Lab");
  const renamed = { ...user, displayName: "Pat Portal Lab" };
  assert.deepEqual(JSON.parse(await resourceFile(editor)), renamed);
  const editLine = await editor.locator("[data-command-line]").innerText();
  assert.match(editLine, new RegExp(`^azure-double tenant resource set --tenant ${TENANT} --collection users --id ${id} --resource user\\.json --if-match \\d+$`));
  await press(page, editor.getByRole("button", { name: "Save" }));
  await runLine(editLine, { "user.json": files("renamed", JSON.stringify(renamed)) });

  const stored = await read(["tenant", "resource", "show", "--tenant", TENANT, "--collection", "users", "--id", id]);
  await press(page, editor.getByRole("button", { name: "Delete" }));
  assert.equal(await notice.getByRole("status").innerText(), "Deleted Pat Portal Lab.");
  await run(["tenant", "resource", "delete", "--tenant", TENANT, "--collection", "users", "--id", id, "--if-match", bareVersion(stored.etag)]);
  await press(page, notice.getByRole("button", { name: "Undo" }));
  assert.equal(await notice.getByRole("status").innerText(), "Restored Pat Portal Lab.");
  await run(["tenant", "resource", "set", "--tenant", TENANT, "--collection", "users", "--id", id,
    "--resource", files("restored", JSON.stringify(stored.document))]);

  const tenant = await read(["tenant", "show", "--tenant", TENANT]);
  await press(page, page.getByRole("button", { name: "Delete tenant" }));
  assert.equal(await notice.getByRole("status").innerText(), "Deleted Contoso Harness.");
  await run(["tenant", "delete", "--tenant", TENANT, "--if-match", bareVersion(tenant.etag)]);
  await press(page, notice.getByRole("button", { name: "Undo" }));
  assert.equal(await notice.getByRole("status").innerText(), "Restored Contoso Harness.");
  await run(["tenant", "import", "--document", files("tenant", JSON.stringify(tenant.document))]);

  // The same changes: import, create, edit, delete, undo, delete the tenant, and undo.
  const changes = (requests) => requests.filter((request) => request.method !== "GET");
  const byPortal = changes(await sent());
  assert.deepEqual(byPortal.map((request) => request.method), ["POST", "PUT", "PUT", "DELETE", "PUT", "DELETE", "POST"]);
  assert.deepEqual(byPortal, changes(proxy.requests.map(requestShape)));
  // The same tenant, at the same version.
  const shown = async ({ portal }) => (await getJson(portal, `${PREFIX}/tenants/${TENANT}`)).body;
  const [left, right] = [await shown(viaPortal), await shown(viaCli)];
  assert.equal(left.document.users.find((candidate) => candidate.id === id).displayName, "Pat Portal Lab");
  assert.deepEqual(left, right);
});
