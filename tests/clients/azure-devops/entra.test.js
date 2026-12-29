import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { get } from "node:https";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import sdk from "azure-devops-node-api";
import { binary, client as markerClient, createProject, instant, setClock, start } from "./scenario-client.js";

const tenant = "5b0f6a4e-2c1d-4e8f-9a3b-7c6d5e4f3a2b";
const client = "0c1d2e3f-4a5b-4c6d-8e7f-9a0b1c2d3e4f";
// Azure DevOps' resource identifier and resource URI, as Microsoft Learn gives them in "Build
// Azure DevOps integrations with Microsoft Entra OAuth apps".
const devOpsApp = "499b84ac-1321-427f-aa17-267ca6975798";
const devOpsUri = "https://app.vssps.visualstudio.com";
const otherApp = "6e7f8a9b-0c1d-4e2f-8a3b-4c5d6e7f8a9b";

async function importTenant(portal, secret) {
  const document = {
    organization: { id: tenant, displayName: "Fabrikam", verifiedDomains: [{ name: "fabrikam.example" }] },
    applications: [{
      id: "1d2e3f4a-5b6c-4d7e-8f9a-0b1c2d3e4f5a", appId: client,
      passwordCredentials: [{
        keyId: "2e3f4a5b-6c7d-4e8f-9a0b-1c2d3e4f5a6b", secretText: secret,
        startDateTime: "2020-01-01T00:00:00Z", endDateTime: "2099-01-01T00:00:00Z",
      }],
    }],
    servicePrincipals: [
      { id: "3f4a5b6c-7d8e-4f9a-8b1c-2d3e4f5a6b7c", appId: client },
      { id: "4a5b6c7d-8e9f-4a0b-9c2d-3e4f5a6b7c8d", appId: devOpsApp, servicePrincipalNames: [devOpsApp, devOpsUri] },
      { id: "5b6c7d8e-9f0a-4b1c-8d3e-4f5a6b7c8d9e", appId: otherApp, servicePrincipalNames: [otherApp, "api://other"] },
    ],
  };
  const imported = await fetch(new URL("api/management/tenants", portal), {
    method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ document }),
  });
  assert.equal(imported.status, 200, await imported.text());
}

async function token(authority, secret, scope) {
  const issued = await fetch(new URL(`${tenant}/oauth2/v2.0/token`, authority), {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({ grant_type: "client_credentials", client_id: client, client_secret: secret, scope }),
  });
  const body = await issued.json();
  assert.equal(issued.status, 200, JSON.stringify(body));
  return body.access_token;
}

function api(devOps, accessToken) {
  return new sdk.WebApi(new URL("fabrikam/", devOps).href, sdk.getBearerHandler(accessToken), {
    allowRedirects: false, socketTimeout: 5000,
  });
}

async function refused(devOps, authorization) {
  const response = await fetch(new URL("fabrikam/_apis/projects?api-version=7.1", devOps), { headers: { authorization } });
  assert.equal(response.status, 401);
  const body = await response.json();
  assert.equal(body.typeKey, "LocalMarkerRequired");
  assert.match(body.message, /Microsoft Entra access token/);
}

test("the released client calls Azure DevOps with a Microsoft Entra token from the local authority", { timeout: 30000 }, async (t) => {
  const endpoints = await start(t, { clockInstant: instant });
  const secret = randomUUID();
  await importTenant(endpoints.portal, secret);
  for (const scope of [`${devOpsApp}/.default`, `${devOpsUri}/.default`]) {
    const core = await api(endpoints.devOps, await token(endpoints.authority, secret, scope)).getCoreApi();
    const id = await createProject(core, `Entra ${scope.length}`);
    assert.equal((await core.getProject(id)).id, id, scope);
  }
});

test("a token for another resource, with a changed signature, as a Basic password or expired is refused", { timeout: 30000 }, async (t) => {
  const endpoints = await start(t, { clockInstant: instant });
  const secret = randomUUID();
  await importTenant(endpoints.portal, secret);
  const other = await token(endpoints.authority, secret, "api://other/.default");
  await assert.rejects(api(endpoints.devOps, other).getCoreApi().then((core) => core.getProjects()), { statusCode: 401 });
  await refused(endpoints.devOps, `Bearer ${other}`);

  const valid = await token(endpoints.authority, secret, `${devOpsApp}/.default`);
  const [header, payload, signature] = valid.split(".");
  const changed = `${signature.slice(0, 10)}${signature[10] === "A" ? "B" : "A"}${signature.slice(11)}`;
  await refused(endpoints.devOps, `Bearer ${header}.${payload}.${changed}`);
  await refused(endpoints.devOps, `Basic ${Buffer.from(`:${valid}`).toString("base64")}`);

  const core = await api(endpoints.devOps, valid).getCoreApi();
  assert.deepEqual(await core.getProjects(), []);
  await setClock(endpoints.portal, new Date(Date.parse(instant) + 2 * 3600 * 1000).toISOString());
  await assert.rejects(core.getProjects(), { statusCode: 401 });
  await refused(endpoints.devOps, `Bearer ${valid}`);
});

function discover(url, ca, authorization) {
  return new Promise((resolve, reject) => {
    get(url, { ca, headers: { authorization, "git-protocol": "version=2" }, timeout: 5000 }, (response) => {
      response.resume().on("end", () => resolve(response));
    }).on("error", reject);
  });
}

// Microsoft Learn clones with `http.extraheader="AUTHORIZATION: bearer $accessToken"` in
// "Authenticate with your Git repos".
test("smart Git over HTTPS takes the Entra token that the REST routes take", { timeout: 30000 }, async (t) => {
  const state = await mkdtemp(join(tmpdir(), "azure-double-entra-"));
  const env = { XDG_STATE_HOME: state };
  const endpoints = await start(t, { args: ["--devops-origin", "https://localhost:0"], env });
  t.after(() => rm(state, { recursive: true, force: true }));
  const ca = execFileSync(binary, ["certificate", "export"], { env: { ...process.env, ...env } });
  const caFile = join(state, "root.pem");
  await writeFile(caFile, ca);
  const secret = randomUUID();
  await importTenant(endpoints.portal, secret);

  const valid = await token(endpoints.authority, secret, `${devOpsApp}/.default`);
  const organization = new URL("fabrikam/", endpoints.devOps);
  const connection = new sdk.WebApi(organization.href, sdk.getBearerHandler(valid), {
    allowRedirects: false, socketTimeout: 5000, cert: { caFile },
  });
  const project = await createProject(await connection.getCoreApi(), "Workshop");
  await (await connection.getGitApi()).createRepository({ name: "Library" }, project);
  const url = new URL("Workshop/_git/Library/info/refs?service=git-upload-pack", organization);

  const discovery = await discover(url, ca, `bearer ${valid}`);
  assert.equal(discovery.statusCode, 200);
  assert.equal(discovery.headers["content-type"], "application/x-git-upload-pack-advertisement");

  const other = await token(endpoints.authority, secret, "api://other/.default");
  const refusal = await discover(url, ca, `bearer ${other}`);
  assert.equal(refusal.statusCode, 401);
  assert.equal(refusal.headers["www-authenticate"], 'Basic realm="Azure Double"');
});

// The tenant store runs without the authority when another selected service needs it.
for (const services of [["devops"], ["devops", "arm"]]) {
  test(`without the authority (--service ${services.join(" --service ")}), only the marker is offered and works`, { timeout: 30000 }, async (t) => {
    const endpoints = await start(t, { services });
    const core = await markerClient(endpoints.devOps).getCoreApi();
    const id = await createProject(core);
    assert.equal((await core.getProject(id)).id, id);

    const response = await fetch(new URL("fabrikam/_apis/projects?api-version=7.1", endpoints.devOps));
    assert.equal(response.status, 401);
    assert.deepEqual(await response.json(), {
      message: "Send the fictional marker 'azure-double-local' as a bearer token or as the Basic password, never real credentials.",
      typeKey: "LocalMarkerRequired",
    });
  });
}
