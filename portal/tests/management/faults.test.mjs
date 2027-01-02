// Checks the Faults page against a real instance: a rule that makes Microsoft Graph answer the next
// requests with 429 Too Many Requests, rules made elsewhere or for other listeners, and refusals.

import assert from "node:assert/strict";
import test from "node:test";
import { PREFIX, cli as run, documentFiles, getJson, recordingProxy, requestShape, runShown, startInstance } from "./harness.mjs";
import { browserIn, openPage, press, readTable } from "./pages.mjs";

const RULE = "graph-users";
const CALLER = "95e7707b-531a-48ac-a141-60a70f92a794";
const executable = process.env.AZURE_DOUBLE;
assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");
const start = (t, options = []) => startInstance(t, options, executable);
const cli = (args, portal) => run(args, portal, executable);

test("throttle_rule_set_change_and_delete", async (t) => {
  const instance = await start(t);
  const { page, sent } = await openPage(t, instance.portal, "faults.html");
  assert.ok(await page.getByText("No fault rules", { exact: true }).isVisible());
  const form = page.locator('form[data-command="azure-double fault set"]');
  await form.getByLabel("Name", { exact: true }).fill(RULE);
  assert.equal(await form.getByLabel("Service", { exact: true }).inputValue(), "graph");
  await form.getByLabel("Path", { exact: true }).fill("/v1.0/users/*");
  await form.getByLabel("Requests to match", { exact: true }).fill("4");
  await form.getByLabel("Retry after (seconds)", { exact: true }).fill("2");
  assert.equal(await form.locator("[data-command-line]").innerText(),
    `azure-double fault set --name ${RULE} --host graph --path '/v1.0/users/*' --count 4 --retry-after 2`);
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await form.getByRole("status").innerText(), `Saved ${RULE}.`);
  assert.deepEqual((await sent()).find((request) => request.method === "PUT"), {
    method: "PUT", path: `${PREFIX}/faults/${RULE}`, accept: "application/json", contentType: "application/json",
    ifMatch: null, body: { host: "graph", path: "/v1.0/users/*", count: 4, retryAfter: 2 },
  });
  const table = page.getByRole("table", { name: "Fault rules" });
  assert.deepEqual(await readTable(table), [{
    Name: RULE, Service: "graph", Method: "Any", Path: "/v1.0/users/*", Caller: "Any", Answer: "429", "Requests left": "4 of 4", "Retry after": "2 s",
  }]);
  const shown = JSON.parse((await cli(["fault", "show", "--name", RULE, "--output", "json"], instance.portal)).stdout);
  assert.deepEqual(shown, (await getJson(instance.portal, `${PREFIX}/faults/${RULE}`)).body);

  // Microsoft Graph answers a matching request with 429, the count goes down, and Refresh shows it.
  const refused = await fetch(new URL("/v1.0/users/c0ffee", instance.graph));
  assert.equal(refused.status, 429);
  assert.equal(refused.headers.get("retry-after"), "2");
  await press(page, page.getByRole("button", { name: "Refresh" }));
  assert.equal((await readTable(table))[0]["Requests left"], "3 of 4");

  // Each refusal changes the rule's version, so Edit reads the rule again before filling the form.
  await fetch(new URL("/v1.0/users/c0ffee", instance.graph));
  await press(page, page.getByRole("button", { name: `Edit ${RULE}` }));
  assert.equal(await form.getByLabel("Requests to match", { exact: true }).inputValue(), "4");
  await form.getByLabel("Requests to match", { exact: true }).fill("2");
  await form.getByLabel("Caller object ID", { exact: true }).fill(CALLER);
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await form.getByRole("status").innerText(), `Saved ${RULE}.`);
  const changed = (await sent()).findLast((request) => request.method === "PUT");
  assert.match(changed.ifMatch, /^"\d+"$/);
  assert.deepEqual(changed.body, { host: "graph", path: "/v1.0/users/*", count: 2, retryAfter: 2, principal: CALLER });
  const after = (await getJson(instance.portal, `${PREFIX}/faults/${RULE}`)).body;
  assert.equal(after.remaining, 2);
  assert.equal(after.principal, CALLER);
  assert.equal((await readTable(table))[0].Caller, CALLER);

  const before = (await getJson(instance.portal, `${PREFIX}/faults/${RULE}`)).body.etag;
  await press(page, page.getByRole("button", { name: `Delete ${RULE}` }));
  const removal = (await sent()).find((request) => request.method === "DELETE");
  assert.equal(removal.path, `${PREFIX}/faults/${RULE}`);
  assert.equal(removal.ifMatch, before);
  assert.deepEqual(removal.body, {});
  assert.ok(await page.getByText("No fault rules", { exact: true }).isVisible());
  assert.deepEqual((await getJson(instance.portal, `${PREFIX}/faults`)).body, []);
});

// The header input takes one name and value per option on the command line, so the command the
// page shows names each header in its own --header option, and that command, run as shown, sets
// the same rule. The rule is the guide's Resource Manager example, with a second header whose
// value needs quoting.
test("headers_show_one_option_each_and_set_the_same_rule", async (t) => {
  const instance = await start(t);
  const viaCli = await start(t);
  const proxy = await recordingProxy(t, viaCli.portal);
  const files = await documentFiles(t);
  const { page, sent } = await openPage(t, instance.portal, "faults.html");
  const form = page.locator('form[data-command="azure-double fault set"]');
  const body = { error: { code: "ServiceUnavailable", message: "The service is unavailable." } };
  const headers = { "x-ms-ratelimit-remaining-subscription-reads": "0", "x-test-note": "it's busy" };
  const fill = async (header) => {
    await form.getByLabel("Name", { exact: true }).fill("arm-busy");
    await form.getByLabel("Service", { exact: true }).selectOption({ label: "Azure Resource Manager" });
    await form.getByLabel("Path", { exact: true }).fill("/subscriptions/*/resourceGroups");
    await form.getByLabel("Answer status", { exact: true }).fill("503");
    await form.getByLabel("Answer body (JSON)", { exact: true }).fill(JSON.stringify(body));
    await form.getByLabel("Answer headers (JSON)", { exact: true }).fill(header);
    await form.getByLabel("Requests to match", { exact: true }).fill("2");
    await form.getByLabel("Retry after (seconds)", { exact: true }).fill("5");
  };
  await fill(JSON.stringify(headers, null, 2));
  const line = await form.locator("[data-command-line]").innerText();
  assert.equal(line, "azure-double fault set --name arm-busy --host resourceManager --path '/subscriptions/*/resourceGroups' " +
    "--status 503 --body body.json --header x-ms-ratelimit-remaining-subscription-reads=0 " +
    `--header 'x-test-note=it'"'"'s busy' --count 2 --retry-after 5`);
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await form.getByRole("status").innerText(), "Saved arm-busy.");
  const ran = await runShown(line, proxy.url, executable, { "body.json": files("body", JSON.stringify(body)) });
  assert.equal(ran.code, 0, ran.stderr);

  const changes = (requests) => requests.filter((request) => request.method !== "GET");
  const byPortal = changes(await sent());
  assert.deepEqual(byPortal.map((request) => request.body.header), [headers]);
  assert.deepEqual(byPortal, changes(proxy.requests.map(requestShape)));
  const rule = async ({ portal }) => (await getJson(portal, `${PREFIX}/faults/arm-busy`)).body;
  assert.deepEqual(await rule(instance), await rule(viaCli));

  // Text that isn't a JSON object is refused before anything is sent, saying what the field takes.
  await fill("x-ms-ratelimit-remaining-subscription-reads=0");
  await press(page, form.getByRole("button", { name: "Save rule" }));
  const status = form.getByRole("status");
  assert.equal(await status.getAttribute("data-outcome"), "error");
  assert.match(await status.innerText(), /^--header needs a JSON object of header names and text values \(.+\)\.$/);
  assert.equal(changes(await sent()).length, 1);
});

// The Service list offers every listener a rule can answer, by the names azure-double start gives
// its endpoints, so a listener the server adds can't be left out of the page unnoticed.
// The list names every listener, running or not, so the test starts every opt-in listener.
test("service_offers_every_listener", async (t) => {
  const instance = await start(t, [
    "--managed-identity-origin", "http://127.0.0.1:0", "--devops-port", "0", "--blob-port", "0",
    "--queue-port", "0", "--table-port", "0", "--app-configuration-port", "0", "--communication-email-port", "0",
  ]);
  const { page } = await openPage(t, instance.portal, "faults.html");
  const service = page.locator('form[data-command="azure-double fault set"]').getByLabel("Service", { exact: true });
  const offered = await service.locator("option").evaluateAll((options) => options.map((option) => option.value));
  assert.deepEqual(offered.toSorted(), Object.keys(instance.endpoints).toSorted());
});

test("service_labels_come_from_discovery_and_optional_listeners_can_be_saved", async (t) => {
  const instance = await start(t);
  const context = await browserIn(t);
  await context.route(`**${PREFIX}`, async (route) => {
    const response = await route.fetch();
    const listing = await response.json();
    const operation = listing.operations.find(({ command }) => command === "azure-double fault set");
    const host = operation.input.find(({ name }) => name === "host");
    const devOps = host.choices?.find(({ value }) => value === "devOps");
    if (devOps) devOps.label = "DevOps from discovery";
    await route.fulfill({ response, json: listing });
  });
  const { page } = await openPage(t, instance.portal, "faults.html", context);
  const form = page.locator('form[data-command="azure-double fault set"]');
  for (const [host, label] of [["devOps", "DevOps from discovery"], ["managedIdentity", "Managed identity"]]) {
    await form.getByLabel("Service", { exact: true }).selectOption({ label }, { timeout: 3000 });
    await form.getByLabel("Name", { exact: true }).fill(`busy-${host.toLowerCase()}`);
    await form.getByLabel("Path", { exact: true }).fill("/busy");
    await form.getByLabel("Answer body (JSON)", { exact: true }).fill('{"error":"busy"}');
    await form.getByLabel("Requests to match", { exact: true }).fill("1");
    await press(page, form.getByRole("button", { name: "Save rule" }));
    const { body } = await getJson(instance.portal, `${PREFIX}/faults/busy-${host.toLowerCase()}`);
    assert.equal(body.host, host);
  }
});

test("a_rule_made_elsewhere_keeps_what_the_page_does_not_change", async (t) => {
  const instance = await start(t);
  const files = await documentFiles(t);
  const body = { error: { code: "ServiceUnavailable", message: "Try again later." } };
  const made = await cli(["fault", "set", "--name", "vault-busy", "--host", "keyVault", "--path", "/secrets/*", "--count", "3",
    "--status", "503", "--body", files("body", JSON.stringify(body)), "--header", "x-ms-ratelimit-remaining-subscription-reads=0"], instance.portal);
  assert.equal(made.code, 0, made.stderr);
  const { page, sent } = await openPage(t, instance.portal, "faults.html");
  const table = page.getByRole("table", { name: "Fault rules" });
  assert.deepEqual(await readTable(table), [{
    Name: "vault-busy", Service: "keyVault", Method: "Any", Path: "/secrets/*", Caller: "Any", Answer: "503",
    "Requests left": "3 of 3", "Retry after": "None",
  }]);

  await press(page, page.getByRole("button", { name: "Edit vault-busy" }));
  const form = page.locator('form[data-command="azure-double fault set"]');
  assert.equal(await form.getByLabel("Service", { exact: true }).inputValue(), "keyVault");
  assert.equal(await form.getByLabel("Answer status", { exact: true }).inputValue(), "503");
  assert.deepEqual(JSON.parse(await form.getByLabel("Answer body (JSON)", { exact: true }).inputValue()), body);
  assert.deepEqual(JSON.parse(await form.getByLabel("Answer headers (JSON)", { exact: true }).inputValue()),
    { "x-ms-ratelimit-remaining-subscription-reads": "0" });
  assert.equal(await form.getByLabel("Retry after (seconds)", { exact: true }).inputValue(), "");
  await form.getByLabel("Requests to match", { exact: true }).fill("5");
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await form.getByRole("status").innerText(), "Saved vault-busy.");
  const changed = (await sent()).findLast((request) => request.method === "PUT");
  assert.match(changed.ifMatch, /^"\d+"$/);
  assert.deepEqual(changed.body, {
    host: "keyVault", path: "/secrets/*", status: 503, body, header: { "x-ms-ratelimit-remaining-subscription-reads": "0" }, count: 5,
  });
  const after = (await getJson(instance.portal, `${PREFIX}/faults/vault-busy`)).body;
  assert.deepEqual({ ...after, etag: undefined }, {
    name: "vault-busy", host: "keyVault", path: "/secrets/*", status: 503, body,
    header: { "x-ms-ratelimit-remaining-subscription-reads": "0" }, count: 5, remaining: 5, etag: undefined,
  });
});

test("a_rule_for_any_listener_keeps_its_listener", async (t) => {
  const instance = await start(t);
  const files = await documentFiles(t);
  // Only Microsoft Graph's 429 has a documented body, so a rule for another listener gives its own.
  const body = { error: "busy", error_description: "Try again later." };
  const { page, sent } = await openPage(t, instance.portal, "faults.html");
  const form = page.locator('form[data-command="azure-double fault set"]');
  const service = form.getByLabel("Service", { exact: true });

  // A person can make a rule for the managed identity listener.
  await form.getByLabel("Name", { exact: true }).fill("imds-busy");
  await service.selectOption({ label: "Managed identity" });
  await form.getByLabel("Path", { exact: true }).fill("/metadata/identity/oauth2/token");
  await form.getByLabel("Answer body (JSON)", { exact: true }).fill(JSON.stringify(body));
  await form.getByLabel("Requests to match", { exact: true }).fill("2");
  await form.getByLabel("Retry after (seconds)", { exact: true }).fill("1");
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await form.getByRole("status").innerText(), "Saved imds-busy.");
  assert.equal((await getJson(instance.portal, `${PREFIX}/faults/imds-busy`)).body.host, "managedIdentity");

  // Edit and Save keep the listener of a rule made with the command line.
  const made = await cli(["fault", "set", "--name", "imds-slow", "--host", "managedIdentity",
    "--path", "/metadata/identity/oauth2/token", "--body", files("body", JSON.stringify(body)),
    "--count", "3", "--retry-after", "5"], instance.portal);
  assert.equal(made.code, 0, made.stderr);
  await press(page, page.getByRole("button", { name: "Refresh" }));
  await press(page, page.getByRole("button", { name: "Edit imds-slow" }));
  assert.equal(await service.inputValue(), "managedIdentity");
  await form.getByLabel("Requests to match", { exact: true }).fill("4");
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await form.getByRole("status").innerText(), "Saved imds-slow.");
  assert.equal((await sent()).findLast((request) => request.method === "PUT").body.host, "managedIdentity");
  const kept = (await getJson(instance.portal, `${PREFIX}/faults/imds-slow`)).body;
  assert.deepEqual([kept.host, kept.count], ["managedIdentity", 4]);

  // A listener this page has no name for shows as itself, so Save can't move the rule to another.
  await page.route(`**${PREFIX}/faults/imds-slow`, async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...(await response.json()), host: "storage" } });
  });
  await press(page, page.getByRole("button", { name: "Edit imds-slow" }));
  assert.equal(await service.inputValue(), "storage");
  assert.equal(await service.locator("option:checked").innerText(), "storage");
});

test("a_refused_rule_says_why", async (t) => {
  const instance = await start(t);
  const { page } = await openPage(t, instance.portal, "faults.html");
  const form = page.locator('form[data-command="azure-double fault set"]');
  await form.getByLabel("Name", { exact: true }).fill(RULE);
  await form.getByLabel("Path", { exact: true }).fill("v1.0/users");
  await form.getByLabel("Requests to match", { exact: true }).fill("4");
  await form.getByLabel("Retry after (seconds)", { exact: true }).fill("2");
  await press(page, form.getByRole("button", { name: "Save rule" }));
  const status = form.getByRole("status");
  assert.equal(await status.getAttribute("data-outcome"), "error");
  assert.equal(await status.innerText(),
    "InvalidInput: The path 'v1.0/users' must start with '/', such as /v1.0/users or /v1.0/users/*/memberOf.");
  // What was typed stays, so the fix is one edit away.
  assert.equal(await form.getByLabel("Path", { exact: true }).inputValue(), "v1.0/users");
  assert.deepEqual((await getJson(instance.portal, `${PREFIX}/faults`)).body, []);
});

// A delay rule holds requests and lets the service answer them, so the table shows the delay in
// place of an answer status.
test("a_delay_rule_shows_its_delay", async (t) => {
  const instance = await start(t);
  const { page, sent } = await openPage(t, instance.portal, "faults.html");
  const form = page.locator('form[data-command="azure-double fault set"]');
  await form.getByLabel("Name", { exact: true }).fill("arm-slow");
  await form.getByLabel("Service", { exact: true }).selectOption({ label: "Azure Resource Manager" });
  await form.getByLabel("Method", { exact: true }).selectOption("PUT");
  await form.getByLabel("Path", { exact: true }).fill("/subscriptions/*/resourceGroups/*");
  await form.getByLabel("Delay (milliseconds)", { exact: true }).fill("1500");
  await form.getByLabel("Requests to match", { exact: true }).fill("3");
  assert.equal(await form.locator("[data-command-line]").innerText(),
    "azure-double fault set --name arm-slow --host resourceManager --method PUT --path '/subscriptions/*/resourceGroups/*' " +
    "--latency-ms 1500 --count 3");
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await form.getByRole("status").innerText(), "Saved arm-slow.");
  assert.deepEqual((await sent()).find((request) => request.method === "PUT").body,
    { host: "resourceManager", method: "PUT", path: "/subscriptions/*/resourceGroups/*", latencyMs: 1500, count: 3 });
  assert.deepEqual(await readTable(page.getByRole("table", { name: "Fault rules" })), [{
    Name: "arm-slow", Service: "resourceManager", Method: "PUT", Path: "/subscriptions/*/resourceGroups/*", Caller: "Any",
    Answer: "Delay 1500 ms", "Requests left": "3 of 3", "Retry after": "None",
  }]);
});

// A rule set through the API can hold an integer the browser can't represent exactly. The page still
// lists every rule and manages the others, refuses to edit that rule rather than round it, and
// deletes it without changing it first.
test("a_rule_with_an_unsafe_integer_leaves_the_page_usable", async (t) => {
  const instance = await start(t);
  const unsafe = new URL(`${PREFIX}/faults/unsafe-id`, instance.portal);
  const seeded = await fetch(unsafe, {
    method: "PUT", headers: { "Content-Type": "application/json" },
    body: '{"path":"/v1.0/groups","count":2,"body":{"error":{"code":"Busy","id":9007199254740993}}}',
  });
  assert.equal(seeded.status, 200, await seeded.text());
  const stored = async () => (await fetch(unsafe)).text();
  const before = await stored();
  assert.match(before, /"id":9007199254740993\b/);
  const files = await documentFiles(t);
  const made = await cli(["fault", "set", "--name", RULE, "--path", "/v1.0/users", "--count", "3",
    "--body", files("body", '{"error":{"code":"Busy"}}')], instance.portal);
  assert.equal(made.code, 0, made.stderr);

  const { page, sent } = await openPage(t, instance.portal, "faults.html");
  const table = page.getByRole("table", { name: "Fault rules" });
  assert.deepEqual((await readTable(table)).map((rule) => [rule.Name, rule.Path, rule["Requests left"]]).toSorted(),
    [[RULE, "/v1.0/users", "3 of 3"], ["unsafe-id", "/v1.0/groups", "2 of 2"]].toSorted());

  const form = page.locator('form[data-command="azure-double fault set"]');
  const status = form.getByRole("status");
  await press(page, page.getByRole("button", { name: "Edit unsafe-id" }));
  assert.equal(await status.getAttribute("data-outcome"), "error");
  assert.match(await status.innerText(), /safe integer range.*CLI/);
  assert.equal(await form.getByLabel("Answer body (JSON)", { exact: true }).inputValue(), "");
  assert.doesNotMatch(await page.locator("body").innerText(), /9007199254740992/);

  await press(page, page.getByRole("button", { name: `Edit ${RULE}` }));
  await form.getByLabel("Requests to match", { exact: true }).fill("5");
  await press(page, form.getByRole("button", { name: "Save rule" }));
  assert.equal(await status.innerText(), `Saved ${RULE}.`);
  assert.equal((await getJson(instance.portal, `${PREFIX}/faults/${RULE}`)).body.count, 5);
  assert.equal((await readTable(table)).find((rule) => rule.Name === RULE)["Requests left"], "5 of 5");
  assert.equal(await stored(), before);

  await press(page, page.getByRole("button", { name: "Delete unsafe-id" }));
  assert.equal(await page.getByRole("region", { name: "Rules" }).getByRole("status").innerText(), "Deleted unsafe-id.");
  assert.ok((await sent()).every((request) => request.method !== "PUT" || request.path.endsWith(`/${RULE}`)));
  assert.equal((await fetch(unsafe)).status, 404);
  assert.deepEqual((await readTable(table)).map((rule) => rule.Name), [RULE]);
});
