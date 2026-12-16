// Checks the Directory page's applications, certificates, service principal role assignments, and
// consent, and that every control on the Directory and Faults pages sends only declared operations
// to a real azure-double.

import assert from "node:assert/strict";
import test from "node:test";
import { GUID, at, certificate, documentOf, openDirectory, seed, startWithContent } from "./directory.mjs";
import { audit, launch } from "./harness.mjs";
import { press, readTable, settled } from "./pages.mjs";

const region = (page, name) => page.getByRole("region", { name, exact: true });
const CLIENT = "db8dae13-5d1c-455d-846d-986e2aa0fc81";

test("application_redirect_uris_and_a_certificate", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "Applications");
  assert.deepEqual((await readTable(page.getByRole("table", { name: "Applications" }))).find((row) => row.Id === CLIENT), {
    "Display name": "Contoso Portal Client", "Application (client) ID": "b3c8a1a1-2c5b-48a4-9964-acb43a12405f",
    "Redirect URIs": "4", Certificates: "0", Id: CLIENT,
  });
  await press(page, page.getByRole("button", { name: "Edit Contoso Portal Client" }));
  const editor = region(page, "Edit Contoso Portal Client");
  const web = editor.getByLabel("Web redirect URIs", { exact: true });
  await web.fill(`${await web.inputValue()}\nhttp://localhost:5383/signin-oidc`);

  // A private key is refused before anything is sent.
  const upload = editor.getByLabel("Add a certificate", { exact: true });
  await upload.setInputFiles({ name: "key.pem", mimeType: "application/x-pem-file",
    buffer: Buffer.from("-----BEGIN PRIVATE KEY-----\nMIIBVAIBADANBgkqhkiG9w0BAQEFAASCAT4wggE6AgEAAkEA\n-----END PRIVATE KEY-----\n") });
  await settled(page);
  const certificates = editor.getByRole("group", { name: "Certificates" });
  assert.equal(await certificates.getByRole("status").innerText(),
    "key.pem holds a private key. Add only the public certificate; Azure Double never needs the private key.");

  await upload.setInputFiles(certificate);
  await settled(page);
  const added = await certificates.getByRole("status").innerText();
  const keyId = /^Added portal-client\.pem with key ID ([0-9a-f-]{36})\. Save to upload it\.$/.exec(added)?.[1];
  assert.match(keyId ?? added, GUID);
  await press(page, editor.getByRole("button", { name: "Save" }));
  assert.equal(await editor.getByRole("status").last().innerText(), "Saved Contoso Portal Client.");
  const saved = (await sent()).find((request) => request.method === "PUT");
  assert.equal(saved.path, at("applications", CLIENT));
  assert.equal(saved.body.resource.web.redirectUris.length, 5);
  assert.deepEqual(saved.body.resource.requiredResourceAccess, (await seed()).applications.find((app) => app.id === CLIENT).requiredResourceAccess);
  const [credential] = saved.body.resource.keyCredentials;
  assert.deepEqual({ ...credential, key: credential.key.slice(0, 27) }, {
    keyId, type: "AsymmetricX509Cert", usage: "Verify", displayName: "portal-client.pem", key: "-----BEGIN CERTIFICATE-----",
  });

  // The thumbprint Azure Double fills in shows once the certificate is saved.
  const [stored] = (await documentOf(directory)).applications.find((app) => app.id === CLIENT).keyCredentials;
  assert.equal(stored.customKeyIdentifier, "Ek1PmZs8viddQhWEZ8QPa/ptHag=");
  await press(page, page.getByRole("button", { name: "Edit Contoso Portal Client" }));
  const list = await readTable(region(page, "Edit Contoso Portal Client").getByRole("table", { name: "Certificates" }));
  assert.deepEqual(list, [{ Name: "portal-client.pem", "Key ID": keyId, Thumbprint: "124D4F999B3CBE275D42158467C40F6BFA6D1DA8", Usage: "Verify" }]);
});

test("service_principal_role_assignment_and_consent", async (t) => {
  const { directory, page, sent } = await openDirectory(t, "App role assignments");
  const table = page.getByRole("table", { name: "App role assignments" });
  assert.deepEqual((await readTable(table)).find((row) => row.Id === "e0a1b2c3-d4e5-4f60-8a71-b2c3d4e5f601"), {
    Principal: "Contoso Portal Client", Resource: "Microsoft Graph", "App role": "User.Read.All", Id: "e0a1b2c3-d4e5-4f60-8a71-b2c3d4e5f601",
  });
  await press(page, page.getByRole("button", { name: "New app role assignment" }));
  const editor = region(page, "New app role assignment");
  const id = await editor.getByLabel("Id", { exact: true }).inputValue();
  await editor.getByLabel("Principal", { exact: true }).selectOption({ label: "Azure Monitor · service principal · 7d497daa-d4a9-4760-a872-e15d04c01698" });
  await editor.getByLabel("App role", { exact: true }).selectOption({ label: "GroupMember.Read.All · Read all group memberships" });
  await press(page, editor.getByRole("button", { name: "Save" }));
  const assignment = (await sent()).find((request) => request.method === "PUT");
  assert.deepEqual(assignment.body, { resource: {
    id, principalId: "7d497daa-d4a9-4760-a872-e15d04c01698",
    resourceId: "3f1e9a52-6c7d-4b8e-9f0a-1b2c3d4e5f60", appRoleId: "98830695-27a2-44f7-8c18-0c3ebc9698f6",
  } });
  assert.equal(assignment.ifMatch, null);
  assert.deepEqual((await readTable(table)).find((row) => row.Id === id),
    { Principal: "Azure Monitor", Resource: "Microsoft Graph", "App role": "GroupMember.Read.All", Id: id });

  await page.getByLabel("Collection", { exact: true }).selectOption({ label: "Permission grants" });
  await press(page, page.getByRole("button", { name: "Edit Contoso Portal Client to Microsoft Graph" }));
  const grant = region(page, "Edit Contoso Portal Client to Microsoft Graph");
  const scope = grant.getByLabel("Scopes", { exact: true });
  assert.equal(await scope.inputValue(), "openid profile offline_access User.Read");
  assert.equal(await grant.getByLabel("Consent type", { exact: true }).inputValue(), "AllPrincipals");
  await scope.fill("openid profile offline_access User.Read Mail.Read");
  await press(page, grant.getByRole("button", { name: "Save" }));
  const consent = (await sent()).findLast((request) => request.method === "PUT");
  assert.match(consent.ifMatch, /^"\d+"$/);
  assert.deepEqual(consent.body.resource, { ...(await seed()).oauth2PermissionGrants[0], scope: "openid profile offline_access User.Read Mail.Read" });
  assert.equal((await documentOf(directory)).oauth2PermissionGrants[0].scope, "openid profile offline_access User.Read Mail.Read");
});

test("every_directory_action_has_a_command", async (t) => {
  const instance = await startWithContent(t);
  const context = await launch(t);
  const findings = [];
  let changes = 0;
  for (const file of ["directory.html", "faults.html", "flags.html"]) {
    const result = await audit(context, new URL(file, instance.portal).href, instance.operations, { prepare: instance.reset });
    findings.push(...result.findings);
    changes += result.changes;
  }
  assert.deepEqual(findings, []);
  assert.ok(changes >= 3, `the pages sent ${changes} state-changing requests`);
});
