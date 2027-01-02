// Seeds vaults through the local Resource Manager of a running azure-double, as a script does, for
// the tests of the pages that list and find resources.

import assert from "node:assert/strict";
import { PREFIX, getJson } from "./harness.mjs";

export const TENANT = "11111111-1111-4111-8111-11111111111a";
export const SUBSCRIPTIONS = ["aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"];
export const CLIENT = "22222222-2222-4222-8222-222222222222";
const PRINCIPAL = "3333cccc-3333-4333-8333-33333333cccc";
const SECRET = "synthetic-client-secret";
const RESOURCE_MANAGER_APPLICATION = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const RESOURCE_MANAGER_AUDIENCE = "https://management.azure.com/";
export const VAULTS = "Microsoft.KeyVault/vaults";
// A user and a group of the tenant, which the Directory page shows and the search box finds.
export const USER = "88888888-8888-4888-8888-888888888888";
export const GROUP = "99999999-9999-4999-8999-999999999999";

// An instant inside the validity window of the fixture's client secret, 2020 to 2099.
const INSTANT = "2030-01-02T03:04:05Z";

// Stops the instance's service clock at INSTANT, so the client secret's validity doesn't depend on
// the host's clock.
async function fixClock(portal) {
  for (const [method, path, body] of [["POST", "time/stop", {}], ["PUT", "time", { instant: INSTANT }]]) {
    const response = await fetch(new URL(`${PREFIX.slice(1)}/${path}`, portal), {
      method,
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      body: JSON.stringify(body),
    });
    assert.equal(response.status, 200, `${method} ${path}: ${await response.text()}`);
  }
  const { body } = await getJson(portal, `${PREFIX.slice(1)}/time`);
  assert.deepEqual({ instant: Date.parse(body.instant), mode: body.mode }, { instant: Date.parse(INSTANT), mode: "overriddenStopped" });
}

// Stops the service clock at INSTANT, imports a tenant that owns two subscriptions, a user, a group
// and an application with a client secret, redeems the secret at the local authority for a Resource
// Manager token, and creates a resource group and a vault in each subscription through the local
// Resource Manager. Returns the vaults' IDs.
export async function seedVaults(endpoints) {
  await fixClock(endpoints.portal);
  const imported = await fetch(new URL(`${PREFIX.slice(1)}/tenants`, endpoints.portal), {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "application/json" },
    body: JSON.stringify({ document: {
      organization: { id: TENANT, displayName: "Synthetic Tenant", verifiedDomains: [{ name: "synthetic.example" }] },
      subscriptions: SUBSCRIPTIONS.map((subscriptionId, index) => ({ subscriptionId, displayName: `Synthetic Subscription ${index + 1}` })),
      users: [{ id: USER, displayName: "Synthetic User", mailNickname: "synthetic.user", userPrincipalName: "synthetic.user@synthetic.example",
        accountEnabled: true, passwordProfile: { password: "Synthetic-Pass-1", forceChangePasswordNextSignIn: false } }],
      groups: [{ id: GROUP, displayName: "Synthetic Group", mailNickname: "synthetic-group", securityEnabled: true, mailEnabled: false, groupTypes: [] }],
      applications: [{ id: "44444444-4444-4444-8444-444444444444", appId: CLIENT, displayName: "Synthetic Application", passwordCredentials: [{
        keyId: "66666666-6666-4666-8666-666666666666", secretText: SECRET,
        startDateTime: "2020-01-01T00:00:00Z", endDateTime: "2099-01-01T00:00:00Z" }] }],
      servicePrincipals: [{ id: PRINCIPAL, appId: CLIENT },
        { id: "77777777-7777-4777-8777-777777777777", appId: RESOURCE_MANAGER_APPLICATION,
          servicePrincipalNames: [RESOURCE_MANAGER_APPLICATION, RESOURCE_MANAGER_AUDIENCE, RESOURCE_MANAGER_AUDIENCE.slice(0, -1)] }],
    } }),
  });
  assert.equal(imported.status, 200, await imported.text());
  const issued = await fetch(new URL(`${TENANT}/oauth2/v2.0/token`, endpoints.authority), {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams({ grant_type: "client_credentials", client_id: CLIENT, client_secret: SECRET,
      scope: `${RESOURCE_MANAGER_AUDIENCE}.default` }),
  });
  assert.equal(issued.status, 200, await issued.clone().text());
  const token = (await issued.json()).access_token;
  const put = async (path, body) => {
    const response = await fetch(new URL(path, endpoints.resourceManager), {
      method: "PUT",
      headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` },
      body: JSON.stringify(body),
    });
    assert.equal(response.status, 201, `${path}: ${await response.text()}`);
  };
  const ids = [];
  for (const [index, subscription] of SUBSCRIPTIONS.entries()) {
    const group = `/subscriptions/${subscription}/resourcegroups/group-${index + 1}`;
    await put(`${group}?api-version=2024-11-01`, { location: "westus" });
    const vault = `/subscriptions/${subscription}/resourceGroups/group-${index + 1}/providers/${VAULTS}/vault-${index + 1}`;
    await put(`${vault}?api-version=2026-05-15`, {
      location: index === 0 ? "eastus" : "westus",
      properties: { tenantId: TENANT, sku: { family: "A", name: "standard" }, enableRbacAuthorization: false,
        accessPolicies: [{ tenantId: TENANT, objectId: PRINCIPAL, permissions: { secrets: ["all"] } }] },
    });
    ids.push(vault);
  }
  return ids;
}

// Removes the subscription `subscription` of the seeded tenant through Directory.
export async function removeSubscription(portal, subscription) {
  const path = new URL(`${PREFIX.slice(1)}/tenants/${TENANT}/subscriptions/${subscription}`, portal);
  const read = await fetch(path, { headers: { Accept: "application/json" } });
  assert.equal(read.status, 200, await read.clone().text());
  const removed = await fetch(path, { method: "DELETE", headers: { Accept: "application/json", "Content-Type": "application/json", "If-Match": read.headers.get("etag") } });
  assert.ok(removed.ok, `${removed.status}: ${await removed.text()}`);
}
