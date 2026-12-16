// Checks the Directory page's subscriptions: a subscription the command line imported shows in
// the tenant and its collection, and the page changes and adds subscriptions with the same
// requests `azure-double tenant resource set` sends, so the command line reads back what it saved.

import assert from "node:assert/strict";
import { mkdtemp, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { GUID, TENANT, at, documentOf, openDirectory, seed, startDirectory } from "./directory.mjs";
import { WAIT, cli } from "./harness.mjs";
import { browserIn, press, readTable, settled } from "./pages.mjs";

const region = (page, name) => page.getByRole("region", { name, exact: true });
const SUBSCRIPTION = "f0c2d8a4-6c1e-4a52-9a43-2a4b0d1c7e01";

// The seed tenant with one subscription, the example docs/management.md gives.
async function seedWithSubscription() {
  const document = await seed();
  document.subscriptions = [{
    subscriptionId: SUBSCRIPTION, displayName: "Contoso Test",
    subscriptionPolicies: { quotaId: "PayAsYouGo_2014-09-01", spendingLimit: "Off" }, tags: { env: "test" },
  }];
  const file = join(await mkdtemp(join(tmpdir(), "azure-double-subscriptions-")), "tenant.json");
  await writeFile(file, JSON.stringify(document));
  return file;
}

test("a_seeded_subscription_shows_and_saves_what_the_command_line_reads", async (t) => {
  const directory = await startDirectory(t);
  const azureDouble = (args) => cli(args, directory.portal, process.env.AZURE_DOUBLE);
  const imported = await azureDouble(["tenant", "import", "--document", await seedWithSubscription()]);
  assert.equal(imported.code, 0, imported.stderr);

  const page = await (await browserIn(t)).newPage();
  page.setDefaultTimeout(WAIT);
  const failures = [];
  page.on("pageerror", (error) => failures.push(error.message));
  t.after(() => assert.deepEqual(failures, []));
  const sent = [];
  page.on("request", (request) => {
    if (request.method() !== "GET") sent.push({ method: request.method(), path: new URL(request.url()).pathname,
      ifMatch: request.headers()["if-match"] ?? null, body: request.postDataJSON() });
  });
  await page.goto(new URL("directory.html", directory.portal).href);
  await settled(page);

  // The tenant counts its subscription.
  const facts = await page.getByRole("region", { name: "Tenant", exact: true }).locator("dl").evaluate((list) =>
    Object.fromEntries([...list.querySelectorAll("dt")].map((term) => [term.textContent, term.nextElementSibling.textContent])));
  assert.equal(facts.Subscriptions, "1");

  // The collection lists it as ARM does: its name, its state, and its subscription ID.
  await page.getByLabel("Collection", { exact: true }).selectOption({ label: "Subscriptions" });
  await settled(page);
  assert.deepEqual(await readTable(page.getByRole("table", { name: "Subscriptions" })),
    [{ "Display name": "Contoso Test", State: "Enabled", "Subscription ID": SUBSCRIPTION }]);

  // A change saves at the version the editor opened, and keeps what the form doesn't show.
  await press(page, page.getByRole("button", { name: "Edit Contoso Test" }));
  const editor = region(page, "Edit Contoso Test");
  assert.equal(await editor.getByLabel("Subscription ID", { exact: true }).inputValue(), SUBSCRIPTION);
  const command = await editor.locator("[data-command-line]").innerText();
  const opened = new RegExp(`^azure-double tenant resource set --tenant ${TENANT} --collection subscriptions --id ${SUBSCRIPTION} --resource subscription\\.json --if-match (\\d+)$`).exec(command)?.[1];
  assert.ok(opened, command);
  await editor.getByLabel("Display name", { exact: true }).fill("Contoso Test (disabled in the portal)");
  await editor.getByLabel("State", { exact: true }).selectOption("Disabled");
  await press(page, editor.getByRole("button", { name: "Save" }));
  assert.equal(await editor.getByRole("status").innerText(), "Saved Contoso Test (disabled in the portal).");
  const [saved] = sent.filter((request) => request.method === "PUT");
  assert.equal(saved.path, at("subscriptions", SUBSCRIPTION));
  assert.equal(saved.ifMatch, `"${opened}"`);
  assert.deepEqual(saved.body.resource.tags, { env: "test" });

  const shown = await azureDouble(["tenant", "resource", "show", "--tenant", TENANT, "--collection", "subscriptions",
    "--id", SUBSCRIPTION, "--output", "json"]);
  assert.equal(shown.code, 0, shown.stderr);
  const { resource } = JSON.parse(shown.stdout);
  assert.deepEqual(resource, {
    id: `/subscriptions/${SUBSCRIPTION}`, subscriptionId: SUBSCRIPTION, displayName: "Contoso Test (disabled in the portal)",
    state: "Disabled", tenantId: TENANT,
    subscriptionPolicies: { quotaId: "PayAsYouGo_2014-09-01", spendingLimit: "Off" }, tags: { env: "test" },
  });
});

test("a_new_subscription_is_named_by_its_subscription_id", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "Subscriptions");
  assert.ok(await page.getByText("No subscriptions", { exact: true }).isVisible());
  await press(page, page.getByRole("button", { name: "New subscription" }));
  const editor = region(page, "New subscription");
  const id = await editor.getByLabel("Subscription ID", { exact: true }).inputValue();
  assert.match(id, GUID);
  assert.equal(await editor.getByLabel("State", { exact: true }).inputValue(), "Enabled");
  await editor.getByLabel("Display name", { exact: true }).fill("Fabrikam Dev");
  await press(page, editor.getByRole("button", { name: "Save" }));
  // Once saved, the editor edits the subscription it made.
  assert.equal(await region(page, "Edit Fabrikam Dev").getByRole("status").innerText(), "Saved Fabrikam Dev.");

  const created = (await sent()).find((request) => request.method === "PUT");
  assert.equal(created.path, at("subscriptions", id));
  assert.equal(created.ifMatch, null);
  assert.deepEqual(created.body, { resource: { subscriptionId: id, displayName: "Fabrikam Dev", state: "Enabled" } });
  // Azure Double fills the ARM resource id and the tenant, as it does for an import.
  assert.deepEqual((await documentOf(directory)).subscriptions,
    [{ id: `/subscriptions/${id}`, subscriptionId: id, displayName: "Fabrikam Dev", state: "Enabled", tenantId: TENANT }]);
  assert.deepEqual(await readTable(page.getByRole("table", { name: "Subscriptions" })),
    [{ "Display name": "Fabrikam Dev", State: "Enabled", "Subscription ID": id }]);
});
