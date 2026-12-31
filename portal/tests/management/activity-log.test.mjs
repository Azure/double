// Exercise the portal against writes to the same instance's Resource Manager listener.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { axe } from "./a11y.mjs";
import { change } from "./directory.mjs";
import { cli, PREFIX, runShown, startInstance } from "./harness.mjs";
import { browserIn, openPage, readTable, settled } from "./pages.mjs";

const tenant = "11111111-1111-4111-8111-111111111111";
const client = "33333333-3333-4333-8333-333333333333";
const arm = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const subscription = "aaaaaaaa-0000-4000-8000-000000000001";
const path = `${PREFIX}/monitor/activity-log`;

// Only the test driver authenticates. The portal reads the existing management operation.
async function startWriter(t) {
  const executable = process.env.AZURE_DOUBLE;
  assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");
  const { portal, endpoints } = await startInstance(t, [], executable);
  for (const args of [["time", "stop"], ["time", "set", "--instant", "2030-01-02T03:04:05Z"]]) {
    const answer = await cli(args, portal, executable);
    assert.equal(answer.code, 0, answer.stderr);
  }
  const secret = randomUUID();
  const document = {
    organization: { id: tenant, displayName: "Contoso", verifiedDomains: [{ name: "contoso.example" }] },
    applications: [{ id: client, appId: client, passwordCredentials: [{
      keyId: randomUUID(), secretText: secret, startDateTime: "2020-01-01T00:00:00Z", endDateTime: "2099-01-01T00:00:00Z",
    }] }],
    servicePrincipals: [
      { id: randomUUID(), appId: client },
      { id: randomUUID(), appId: arm, servicePrincipalNames: [arm, "https://management.azure.com/", "https://management.azure.com"] },
    ],
    subscriptions: [{ subscriptionId: subscription, displayName: "First", state: "Enabled" }],
  };
  await change(portal, "POST", `${PREFIX}/tenants`, { document });
  const issued = await fetch(new URL(`/${tenant}/oauth2/v2.0/token`, endpoints.authority), {
    method: "POST",
    body: new URLSearchParams({
      grant_type: "client_credentials", client_id: client, client_secret: secret, scope: "https://management.azure.com/.default",
    }),
  });
  assert.equal(issued.status, 200);
  const token = (await issued.json()).access_token;
  async function write(method, group, version = "?api-version=2024-11-01") {
    const resource = `/subscriptions/${subscription}/resourceGroups/${group}`;
    const result = await fetch(new URL(resource + version, endpoints.resourceManager), {
      method, redirect: "manual", headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: method === "PUT" ? JSON.stringify({ location: "westus" }) : undefined,
    });
    await result.arrayBuffer();
    return result.status;
  }
  return { portal, write };
}

for (const theme of Object.keys(themes)) {
  test(`activity_log_filters_completed_writes_and_omits_accepted_deletes (${theme})`, async (t) => {
    const { portal, write } = await startWriter(t);
    const { page, requests } = await openPage(t, portal, "activity-log.html", await browserIn(t, theme));
    const input = page.getByRole("textbox", { name: "Resource group" });
    const button = page.getByRole("button", { name: "Refresh", exact: true });
    const table = page.getByRole("table", { name: "Activity log events" });
    assert.match(await page.locator("body").innerText(), /No events/);
    assert.match(await page.locator("main").innerText(), /202 Accepted/);
    assert.equal(requests.length, 1);

    async function refresh(group = "") {
      await input.fill(group);
      if (!group) {
        await page.keyboard.press("Tab");
        assert.ok(await button.evaluate((element) => element === document.activeElement));
      }
      const response = page.waitForResponse((r) => new URL(r.url()).pathname === path);
      await page.keyboard.press("Enter");
      const result = await response;
      assert.equal(result.status(), 200);
      await settled(page);
      assert.equal(new URL(result.url()).searchParams.get("resourceGroupName"), group || null);
      const events = await result.json();
      const line = await page.locator("[data-command-line]").innerText();
      const listed = await runShown(line + " --output json", portal, process.env.AZURE_DOUBLE);
      assert.equal(listed.code, 0, listed.stderr);
      assert.deepEqual(JSON.parse(listed.stdout), events);
      if (!events.length) {
        assert.equal(await table.count(), 0);
        assert.ok(await page.getByText("No events", { exact: true }).isVisible());
        return [];
      }
      const shown = await readTable(table);
      assert.deepEqual(shown, events.map((event) => ({
        Time: event.eventTimestamp, Operation: event.operationName.value, Resource: event.resourceId, Status: event.status.value,
      })));
      return shown;
    }

    assert.equal(await write("PUT", "alpha"), 201);
    // A missing API version produces a failed write on a different group.
    assert.equal(await write("PUT", "beta", ""), 400);
    const before = await refresh();
    assert.deepEqual(before.map((row) => row.Status), ["Succeeded", "Failed"]);
    assert.match(before[1].Resource, /\/beta$/);
    assert.deepEqual(await refresh("BETA"), [before[1]]);
    assert.deepEqual(await refresh("absent"), []);
    assert.equal(await write("DELETE", "alpha"), 202);
    assert.deepEqual(await refresh(), before);
    assert.equal(requests.length, 5);
    assert.ok(requests.every((r) => r.method() === "GET" && new URL(r.url()).pathname === path && !r.headers().authorization));
    assert.deepEqual(await axe(page, `${theme} activity log with results`), []);
  });
}
