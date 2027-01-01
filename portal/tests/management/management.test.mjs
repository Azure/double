// Checks that the portal manages Azure Double through the same declared operations as the
// command line. Run with `npm run test:management`; see harness.mjs for the settings it needs.

import assert from "node:assert/strict";
import test from "node:test";
import { accessibleNodes } from "../../extensions/tests/harness.mjs";
import {
  PREFIX, audit, browserRequest, cli, commandArgs, documentFiles, getJson, launch, listing,
  openManagement, portalRun, recordingProxy, requestShape, runShown, startInstance, WAIT,
} from "./harness.mjs";

const SET = "azure-double example item set";
const SHOW = "azure-double example item show";
const LIST = "azure-double example item list";
const DELETE = "azure-double example item delete";
const IMPORT = "azure-double example item import";
const RULE = { name: "graph-users", path: "/v1.0/users/*", count: "4", retryAfter: "2" };
const REQUESTS = "azure-double request list";

test("same_change_both_ways", async (t) => {
  const viaPortal = await startInstance(t);
  const viaCli = await startInstance(t);
  const proxy = await recordingProxy(t, viaCli.portal);
  const operations = await listing(viaPortal.portal);
  const { page, requests } = await openManagement(t, viaPortal.portal);
  const files = await documentFiles(t);
  const steps = [
    [SET, { name: "alpha", value: "blue" }],
    [SHOW, { name: "alpha" }],
    [LIST, {}],
    [SET, { name: "alpha", value: "green", "if-match": "1" }],
    [SET, { name: "beta", value: "red" }],
    [DELETE, { name: "beta", "if-match": "3" }],
    [IMPORT, { items: '{ "gamma": "teal" }' }],
    [LIST, {}],
    ["azure-double fault set", RULE],
    ["azure-double fault show", { name: RULE.name }],
    ["azure-double fault list", {}],
    ["azure-double fault delete", { name: RULE.name, "if-match": "1" }],
    [REQUESTS, { host: "portal", status: "404", limit: "2" }],
    // Each instance has answered requests by now, so each holds request 1.
    ["azure-double request show", { sequence: "1" }],
    ["azure-double service show", {}],
    ["azure-double service list", {}],
    ["azure-double resource list", {}],
    ["azure-double resource search", { query: "time" }],
    ["azure-double time show", {}],
    ["azure-double time stop", {}],
    ["azure-double time set", { instant: "2030-01-02T03:04:05Z" }],
    ["azure-double time run", {}],
    ["azure-double time synchronize", {}],
    ["azure-double monitor activity-log list", {}],
    ["azure-double flag list", {}],
    ["azure-double flag set", { name: "test", on: "true" }],
    ["azure-double flag show", { name: "test" }],
  ];
  for (const [command, inputs] of steps) {
    const flagPath = `${PREFIX}/flags/test`;
    const untouched = command === "azure-double flag set" ? await getJson(viaCli.portal, flagPath) : null;
    const retained = command === "azure-double request show"
      ? (await getJson(viaPortal.portal, `${PREFIX}/requests?after=0&limit=1`)).body[0]
      : null;
    const shown = await portalRun(page, command, inputs);
    assert.equal(shown.outcome, "ok", `${command}: ${shown.text}`);
    if (retained) {
      assert.equal(retained.sequence, 1, JSON.stringify(retained));
      assert.deepEqual(
        { sequence: shown.value?.sequence, path: shown.value?.path, time: shown.value?.time },
        { sequence: "1", path: retained.path, time: retained.time },
        "the portal shows the entry the log holds for request 1",
      );
    }
    if (untouched) {
      assert.equal(untouched.status, 200);
      assert.equal(untouched.body.on, false);
      assert.equal(typeof untouched.body.etag, "string");
      assert.deepEqual(await getJson(viaCli.portal, flagPath), untouched, "the portal write leaves the other instance unchanged");
      const session = await page.context().newCDPSession(page);
      try {
        const { root } = await session.send("DOM.getDocument");
        const { nodeId } = await session.send("DOM.querySelector", {
          nodeId: root.nodeId,
          selector: 'form[data-command="azure-double flag set"] [name="if-match"]',
        });
        const { nodes: [version] } = await session.send("Accessibility.getPartialAXTree", { nodeId, fetchRelatives: false });
        assert.equal(version.name.value, "Version (if-match)");
        assert.equal(version.description.value, "Use the ETag returned by List or Show to require a matching version. Leave it blank to send the request without a version.");
      } finally {
        await session.detach();
      }
    }
    const ran = await cli(commandArgs(operations, command, inputs, files), proxy.url);
    assert.equal(ran.code, 0, `${command}: ${ran.stderr}`);
  }
  assert.deepEqual(new Set(steps.map(([command]) => command)), new Set(operations.map((operation) => operation.command)));

  // The same requests.
  const sentByPortal = (await Promise.all(requests.map(browserRequest))).map(requestShape);
  const sentByCli = proxy.requests.map(requestShape);
  assert.equal(sentByPortal.length, steps.length);
  assert.deepEqual(sentByPortal, sentByCli);

  // The same final state.
  const expected = [
    { name: "alpha", value: "green", tags: ["green"], etag: '"2"' },
    { name: "gamma", value: "teal", tags: ["teal"], etag: '"4"' },
  ];
  for (const instance of [viaPortal, viaCli]) {
    assert.deepEqual(await getJson(instance.portal, `${PREFIX}/example/items`), { status: 200, body: expected });
    assert.deepEqual(await getJson(instance.portal, `${PREFIX}/faults`), { status: 200, body: [] });
    const clock = await getJson(instance.portal, `${PREFIX}/time`);
    assert.equal(clock.status, 200);
    assert.equal(clock.body.mode, "systemSynchronized", JSON.stringify(clock.body));
    const flag = await getJson(instance.portal, `${PREFIX}/flags/test`);
    assert.equal(flag.status, 200);
    assert.equal(flag.body.on, true, JSON.stringify(flag.body));
  }

  // The same read-back, through the command line and the portal, from each instance.
  for (const instance of [viaPortal, viaCli]) {
    const ran = await cli(["example", "item", "list", "--output", "json"], instance.portal);
    assert.deepEqual(JSON.parse(ran.stdout), expected);
    await page.goto(new URL("management.html", instance.portal).href);
    await page.waitForFunction(() => document.querySelector("#operations-summary")?.dataset.state === "ready");
    // The table shows a list as one line of JSON text, not as an array.
    const shown = expected.map((item) => ({ ...item, tags: JSON.stringify(item.tags) }));
    assert.deepEqual((await portalRun(page, LIST, {})).value, shown);
  }
});

// A fault rule's headers go on the command line one name and value per --header option, so the
// command this page shows for them, run as shown, sends the request the page sends.
test("headers_show_one_option_each", async (t) => {
  const executable = process.env.AZURE_DOUBLE;
  assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");
  const instance = await startInstance(t, [], executable);
  const viaCli = await startInstance(t, [], executable);
  const proxy = await recordingProxy(t, viaCli.portal);
  const { page, requests } = await openManagement(t, instance.portal);
  const command = "azure-double fault set";
  const inputs = {
    name: "graph-users", path: "/v1.0/users/*", count: "4",
    header: JSON.stringify({ "x-ms-ratelimit-remaining-subscription-reads": "0", "x-test-note": "it's busy" }),
  };
  const form = page.locator(`form[data-command="${command}"]`);
  for (const [name, value] of Object.entries(inputs)) await form.locator(`[name="${name}"]`).fill(value);
  const line = await form.locator("[data-command-line]").innerText();
  assert.equal(line, "azure-double fault set --name graph-users --path '/v1.0/users/*' " +
    `--header x-ms-ratelimit-remaining-subscription-reads=0 --header 'x-test-note=it'"'"'s busy' --count 4`);
  const shown = await portalRun(page, command, inputs);
  assert.equal(shown.outcome, "ok", shown.text);
  const ran = await runShown(line, proxy.url, executable);
  assert.equal(ran.code, 0, ran.stderr);
  const sentByPortal = (await Promise.all(requests.map(browserRequest))).map(requestShape);
  assert.equal(sentByPortal.length, 1);
  assert.deepEqual(sentByPortal, proxy.requests.map(requestShape));
});

test("a_read_sends_its_inputs_in_the_query", async (t) => {
  const instance = await startInstance(t);
  const proxy = await recordingProxy(t, instance.portal);
  const operations = await listing(instance.portal);
  const operation = operations.find((candidate) => candidate.command === REQUESTS);
  assert.ok(operation, `${REQUESTS} isn't declared`);
  assert.equal(operation.method, "GET");
  assert.ok(operation.input.length > 0 && operation.input.every((input) => input.in === "query"), JSON.stringify(operation.input));

  // One request the log can single out: a Graph path that nothing serves. The log records
  // whatever status the listener gives it. Read with after, each entry has its sequence.
  const status = (await fetch(new URL("v1.0/portal-query-check", instance.graph))).status;
  assert.ok(status >= 400, String(status));
  const logged = (await getJson(instance.portal, `${PREFIX}/requests?host=graph&after=0`)).body;
  const entry = logged.find((item) => item.path === "/v1.0/portal-query-check");
  assert.ok(entry, JSON.stringify(logged));
  assert.equal(entry.status, status);
  const inputs = { host: "graph", status: String(status), since: entry.time, limit: "1", after: "0" };

  const { page, requests } = await openManagement(t, instance.portal);
  const shown = await portalRun(page, REQUESTS, inputs);
  assert.equal(shown.outcome, "ok", shown.text);
  assert.deepEqual(shown.value, [Object.fromEntries(Object.entries(entry).map(([name, value]) => [name, String(value)]))]);
  const ran = await cli([...commandArgs(operations, REQUESTS, inputs), "--output", "json"], proxy.url);
  assert.equal(ran.code, 0, ran.stderr);
  assert.deepEqual(JSON.parse(ran.stdout), [entry]);

  // The same request, its inputs in the query string in the order the operation declares them,
  // and no body.
  const sent = (await Promise.all(requests.map(browserRequest))).map(requestShape);
  assert.deepEqual(sent, proxy.requests.map(requestShape));
  assert.equal(sent.length, 1);
  const target = new URL(sent[0].path, "http://127.0.0.1/");
  assert.equal(target.pathname, `${PREFIX}/requests`);
  assert.deepEqual([...target.searchParams], operation.input.map((input) => [input.name, inputs[input.name]]));
  assert.equal(sent[0].body, null);
  assert.equal(sent[0].contentType, null);

  // A filter that matches nothing shows nothing.
  const none = await portalRun(page, REQUESTS, { ...inputs, status: "500" });
  assert.equal(none.outcome, "ok", none.text);
  assert.equal(none.text, "No items.");
});

test("every_portal_action_has_a_command", async (t) => {
  const instance = await startInstance(t);
  const operations = await listing(instance.portal);
  const context = await launch(t);
  const home = await context.newPage();
  await home.goto(instance.portal);
  await home.evaluate(() => window.portalExtensions.ready);
  const pages = [...new Set(await home.getByRole("navigation", { name: "Portal" }).locator("[href]")
    .evaluateAll((links) => links.map((link) => new URL(link.getAttribute("href"), location.href).href)))];
  await home.close();
  assert.ok(pages.some((url) => url.endsWith("/management.html")), pages.join(", "));
  const view = pages.find((url) => new URL(url).hash === "#page?provider=observability&id=view");
  assert.ok(view, pages.join(", "));

  // Put a real non-portal request in the initial graph snapshot, before the first poll.
  const path = "/example/v1.0/origins";
  assert.equal((await getJson(instance.endpoints.resourceManager, path)).status, 200);
  const logged = await getJson(instance.portal, `${PREFIX}/requests?host=resourceManager&after=0`);
  const entry = logged.body.find((item) => item.path === path);
  assert.ok(entry, path);
  const ready = (page) => page.getByRole("button", { name: `Open trace for request ${entry.sequence}`, exact: true }).waitFor();

  const findings = [];
  let changes = 0;
  // The request log keeps the last 1,000 requests, and auditing a page sends many, so the view is
  // audited first, while the request it waits for is still in the log.
  for (const url of [view, ...pages.filter((page) => page !== view)]) {
    const result = await audit(context, url, operations, url === view ? { ready } : {});
    if (url === view) {
      const trace = result.requests.find(({ command, query }) =>
        command === REQUESTS && query.get("after") === String(entry.sequence - 1) && query.get("limit") === "1");
      assert.ok(trace, "opening a trace reads the selected request, not the background poll's page");
    }
    findings.push(...result.findings);
    changes += result.changes;
  }
  assert.deepEqual(findings, []);
  assert.ok(changes >= 2, `the portal sent ${changes} state-changing requests`);

  // The audit itself names a control whose request no operation declares.
  const rogue = new URL("audit-self-check.html", instance.portal).href;
  await context.route(rogue, (route) => route.fulfill({
    contentType: "text/html",
    body: `<!doctype html><title>Self-check</title><button onclick="fetch('./api/management/everything', {
      method: 'DELETE', headers: { 'Content-Type': 'application/json' }, body: '{}' })">Reset everything</button>`,
  }));
  const caught = await audit(context, rogue, operations);
  assert.deepEqual(caught.findings, [
    "audit-self-check.html: the control \"Reset everything\" sent DELETE /api/management/everything, which no operation declares, so no command makes the same change",
  ]);
});

test("observability_retries_discovery_and_shows_live_requests_with_only_the_example_selected", async (t) => {
  const instance = await startInstance(t, ["--service", "example"]);
  const context = await launch(t);
  const page = await context.newPage();
  page.setDefaultTimeout(WAIT);
  const paths = [];
  page.on("request", (request) => paths.push(new URL(request.url()).pathname));
  // About has no service list of its own. Interrupt only the graph's first discovery request.
  await page.goto(new URL("about.html", instance.portal).href);
  await page.evaluate(() => window.portalExtensions.ready);
  await page.route((url) => url.pathname === PREFIX, (route) => route.abort("connectionreset"), { times: 1 });
  const action = page.locator("header [data-extension-slot='observability/observe'] fluent-button");
  assert.equal((await action.textContent()).trim(), "Observe services");
  assert.ok((await accessibleNodes(page, context)).includes("button: Observe services"));
  await action.click();
  await page.locator(".og-node[data-node='monitor'][data-state='off']").waitFor();

  const path = "/example/v1.0/origins";
  assert.equal((await getJson(instance.endpoints.resourceManager, path)).status, 200);
  const row = page.locator(".obs-list tr[data-row]").filter({ hasText: `GET ${path}` });
  await row.getByRole("button", { name: /Open trace/ }).click();
  const pane = page.locator("[data-surface='trace'] pre");
  await pane.waitFor({ state: "visible" });
  const trace = JSON.parse(await pane.innerText());
  assert.equal(trace.sequence, Number(await row.getAttribute("data-row")));
  assert.equal(trace.path, path);
  assert.equal(trace.status, 200);
  assert.equal(paths.filter((value) => value === PREFIX).length, 2, "retry discovery once, not on every poll");
  assert.ok(!paths.includes(`${PREFIX}/monitor/activity-log`));
  assert.ok(!paths.includes(`${PREFIX}/tenants`));
});

test("actionable_errors", async (t) => {
  const instance = await startInstance(t);
  const operations = await listing(instance.portal);
  const { page } = await openManagement(t, instance.portal);
  const cases = [
    [SHOW, { name: "ghost" }, "NotFound"],
    [SET, { name: "bad name!", value: "x" }, "InvalidInput"],
    [SET, { name: "alpha" }, "InvalidInput"],
    [DELETE, { name: "ghost" }, "NotFound"],
  ];
  for (const [command, inputs, code] of cases) {
    const shown = await portalRun(page, command, inputs);
    const ran = await cli([...commandArgs(operations, command, inputs), "--output", "json"], instance.portal);
    assert.equal(ran.code, 1, command);
    const { error } = JSON.parse(ran.stderr);
    assert.equal(error.code, code, `${command}: ${ran.stderr}`);
    assert.equal(shown.outcome, "error", command);
    assert.equal(shown.text, `${error.code}: ${error.message}`);
  }
  assert.deepEqual(await getJson(instance.portal, `${PREFIX}/example/items`), { status: 200, body: [] });
});

test("conditional_write", async (t) => {
  const instance = await startInstance(t);
  const { page } = await openManagement(t, instance.portal);
  const created = await cli(["example", "item", "set", "--name", "alpha", "--value", "blue"], instance.portal);
  assert.equal(created.code, 0, created.stderr);

  const first = await portalRun(page, SET, { name: "alpha", value: "green", "if-match": '"1"' });
  assert.equal(first.outcome, "ok", first.text);
  // The item view shows a list as indented JSON text, not as an array.
  assert.deepEqual(first.value, { name: "alpha", value: "green", tags: '[\n  "green"\n]', etag: '"2"' });
  const second = await cli(["example", "item", "set", "--name", "alpha", "--value", "red", "--if-match", "1"], instance.portal);
  assert.equal(second.code, 1);
  assert.match(second.stderr, /^PreconditionFailed: .*version 2.*--if-match 2/);

  const third = await cli(["example", "item", "set", "--name", "alpha", "--value", "red", "--if-match", "2"], instance.portal);
  assert.equal(third.code, 0, third.stderr);
  const stale = await portalRun(page, SET, { name: "alpha", value: "purple", "if-match": "2" });
  assert.equal(stale.outcome, "error");
  assert.match(stale.text, /^PreconditionFailed: .*version 3.*--if-match 3/);
  const required = await portalRun(page, SET, { name: "alpha", value: "purple" });
  assert.match(required.text, /^VersionRequired: .*--if-match 3/);
  assert.deepEqual(await getJson(instance.portal, `${PREFIX}/example/items/alpha`),
    { status: 200, body: { name: "alpha", value: "red", tags: ["red"], etag: '"3"' } });
});

test("reference_page", async (t) => {
  const instance = await startInstance(t);
  const operations = await listing(instance.portal);
  assert.ok(operations.length > 0);
  const { page } = await openManagement(t, instance.portal);
  assert.equal(operations.find((op) => op.command === IMPORT).versioned, false);
  assert.equal(operations.find((op) => op.command === SET).versioned, true);
  const navigation = page.getByRole("navigation", { name: "Portal" });
  assert.equal(await navigation.getByRole("link", { name: "Management", exact: true }).getAttribute("aria-current"), "page");
  assert.equal(await page.locator("#operations-summary").innerText(), `${operations.length} operations`);
  const rows = await page.getByRole("table", { name: "Management operations" }).locator("tbody tr")
    .evaluateAll((all) => all.map((row) => [...row.cells].map((cell) => cell.textContent.trim())));
  assert.deepEqual(rows, operations.map((operation) =>
    [operation.command, `${operation.method} ${operation.path}`, operation.changesState ? "Yes" : "No", operation.summary]));
  const forms = await page.locator("form[data-command]").evaluateAll((all) => all.map((form) => form.dataset.command));
  assert.deepEqual(forms, operations.map((operation) => operation.command));
  for (const operation of operations) {
    const form = page.locator(`form[data-command="${operation.command}"]`);
    for (const input of operation.input) {
      assert.equal(await form.getByLabel(input.name, { exact: false }).count() >= 1, true, `${operation.command} ${input.name}`);
    }
    assert.equal(await form.locator('input[name="if-match"]').count(), operation.versioned ? 1 : 0, operation.command);
  }
});

test("create-only DevOps forms omit the version check", async (t) => {
  const { portal } = await startInstance(t, ["--devops-port", "0"], process.env.AZURE_DOUBLE);
  const { page } = await openManagement(t, portal);
  const versions = (command) => page.locator(`form[data-command="${command}"] input[name="if-match"]`);
  for (const command of ["azure-double devops scenario import", "azure-double devops extension install"]) {
    assert.equal(await page.locator(`form[data-command="${command}"]`).count(), 1, command);
    assert.equal(await versions(command).count(), 0, command);
  }
  assert.equal(await versions("azure-double fault set").count(), 1);
});
