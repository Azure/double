// Checks the Directory page's Azure role assignments: the page adds and changes one with the same
// requests `azure-double tenant resource set` sends, and lists it with its principal and scope.

import assert from "node:assert/strict";
import test from "node:test";
import { GUID, at, documentOf, openDirectory } from "./directory.mjs";
import { press, readTable } from "./pages.mjs";

const region = (page, name) => page.getByRole("region", { name, exact: true });
const READER = "acdd72a7-3385-48ef-bd42-f606fba81ae7";
const ROLE = `/providers/Microsoft.Authorization/roleDefinitions/${READER}`;
const RILEY = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
const READERS = "26fc98ff-0d0a-4f30-9d4a-a3a0644f73d3";

test("a_new_role_assignment_can_move_to_another_principal", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "Role assignments");
  assert.ok(await page.getByText("No role assignments", { exact: true }).isVisible());
  await press(page, page.getByRole("button", { name: "New role assignment" }));
  let editor = region(page, "New role assignment");
  const name = await editor.getByLabel("Name", { exact: true }).inputValue();
  assert.match(name, GUID);
  await editor.getByLabel("Principal", { exact: true }).selectOption(RILEY);
  await editor.getByLabel("Role definition", { exact: true }).fill(READER);
  await editor.getByLabel("Scope", { exact: true }).fill("/");
  await press(page, editor.getByRole("button", { name: "Save" }));

  const created = (await sent()).find((request) => request.method === "PUT");
  assert.equal(created.path, at("roleAssignments", name));
  assert.equal(created.ifMatch, null);
  assert.deepEqual(created.body, { resource: { name, properties: { principalId: RILEY, roleDefinitionId: ROLE, scope: "/" } } });
  assert.deepEqual(await readTable(page.getByRole("table", { name: "Role assignments" })),
    [{ Principal: "Riley Reader", "Role definition": READER, Scope: "/", Name: name }]);

  // The group is another type of principal, which Azure Double fills in again.
  editor = region(page, "Edit Riley Reader · /");
  await editor.getByLabel("Principal", { exact: true }).selectOption(READERS);
  await editor.getByLabel("Description", { exact: true }).fill("Readers read everything.");
  await press(page, editor.getByRole("button", { name: "Save" }));
  const [assignment] = (await documentOf(directory)).roleAssignments;
  assert.equal(assignment.id, `/providers/Microsoft.Authorization/roleAssignments/${name}`);
  assert.deepEqual(assignment.properties, {
    principalId: READERS, principalType: "Group", roleDefinitionId: ROLE, scope: "/", description: "Readers read everything.",
    condition: null, conditionVersion: null, createdBy: null, createdOn: null, updatedBy: null, updatedOn: null,
    delegatedManagedIdentityResourceId: null,
  });
});

test("a_full_role_id_goes_as_typed", async (t) => {
  const { page, sent } = await openDirectory(t, "Role assignments");
  await press(page, page.getByRole("button", { name: "New role assignment" }));
  const editor = region(page, "New role assignment");
  await editor.getByLabel("Principal", { exact: true }).selectOption(RILEY);
  await editor.getByLabel("Scope", { exact: true }).fill("/");

  // Azure Double checks the subscription that the id names, and the tenant doesn't have this one.
  const unknown = "aaaaaaaa-0000-4000-8000-000000000009";
  const typed = `/subscriptions/${unknown}${ROLE}`;
  await editor.getByLabel("Role definition", { exact: true }).fill(` ${typed} `);
  await press(page, editor.getByRole("button", { name: "Save" }));
  const refused = (await sent()).find((request) => request.method === "PUT");
  assert.equal(refused.body.resource.properties.roleDefinitionId, typed);
  const status = editor.getByRole("status");
  assert.equal(await status.getAttribute("data-outcome"), "error");
  assert.match(await status.innerText(), new RegExp(`names subscription ${unknown}, which the tenant doesn't have`));

  await editor.getByLabel("Role definition", { exact: true }).fill(ROLE);
  await press(page, editor.getByRole("button", { name: "Save" }));
  const [row] = await readTable(page.getByRole("table", { name: "Role assignments" }));
  assert.equal(row["Role definition"], READER);
});
