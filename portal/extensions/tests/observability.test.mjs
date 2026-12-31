// The observability view in a real browser: the header action, the explanation, blue and gray
// boxes, dots that turn green or red, the trace blade, resources that float into an expanded
// service, the levels that show only where more than one exists, pan and zoom from the keyboard
// and the wheel, reduced motion, and a provider the page was never told about.
// The server is a fixture whose status, request and Activity Log answers the test controls.
//
//   node --test --test-concurrency=1 extensions/tests/observability.test.mjs

import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { SCHEMES, WAIT, accessibleNodes, axeViolations, contrastOf, launch, openPortal } from "./harness.mjs";
import { installed, pageAddress } from "./samples.mjs";

const OBSERVABILITY = {
  provider: "observability",
  title: "Monitoring",
  summary: "Shows every service and the requests between them.",
  headerAction: { id: "observe", label: "Observe services", module: "./extensions/observability/action.js" },
  blades: [],
  pages: [{ id: "view", title: "Observability", summary: "Every service, and the requests flowing between them.", module: "./extensions/observability/view.js" }],
  search: [],
};
const VIEW = pageAddress("observability", "view");

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const running = (name, hosts, summary = "") => ({ name, summary, reason: "asked for", hosts });
const entry = (sequence, over = {}) => ({
  sequence, time: "2030-01-02T03:04:05.0000000Z", host: "keyVault", method: "GET", path: `/secrets/s${sequence}`,
  status: 200, answeredBy: "route:get-secret", durationMs: 3, correlationId: `00000000-0000-4000-a000-${String(sequence).padStart(12, "0")}`, ...over,
});
const write = (sequence, subscription, group, name) => ({
  resourceId: `/subscriptions/${subscription}/resourceGroups/${group}/providers/Contoso.Widgets/gadgets/${name}`,
  status: { value: "Succeeded" }, operationName: { value: "Contoso.Widgets/gadgets/write" },
  properties: { requestSequence: String(sequence) },
});

/** A server the test steers: change `world` and the next poll sees it. It lists requests as the real log does: `after` and `limit` read forward from the oldest request after the cursor. */
function serverFor(world) {
  const after = (items, url, key) => items.filter((item) => key(item) > Number(url.searchParams.get("after") ?? 0));
  return {
    descriptor: installed(OBSERVABILITY),
    routes: {
      "GET /api/status": () => [200, { status: "ready", providers: { running: world.running, integrations: [], notStarted: world.notStarted } }],
      "GET /api/management": () => [200, { operations: world.operations }],
      "GET /api/management/requests": (_r, url) => {
        world.requestUrls.push(url.search);
        if (world.stuckPage) return [200, world.stuckPage];
        const limit = Number(url.searchParams.get("limit") ?? Infinity);
        return [200, after(world.entries.filter((item) => !world.dropped.has(item.sequence)), url, (item) => item.sequence).slice(0, limit)];
      },
      "GET /api/management/monitor/activity-log": (_r, url) => [200, after(world.events, url, (item) => Number(item.properties.requestSequence))],
      "GET /api/management/tenants": () => {
        world.tenantReads += 1;
        return world.tenantReads <= world.tenantFailures ? [500, { error: { code: "Busy" } }] : [200, world.tenants];
      },
    },
  };
}

const newWorld = () => ({
  running: [running("key-vault", ["keyVault"]), running("example", ["resourceManager"])],
  notStarted: [{ name: "mail", start: "--service mail" }],
  operations: [
    { method: "GET", path: "/api/management/requests", command: "azure-double request list" },
    { method: "GET", path: "/api/management/monitor/activity-log", command: "azure-double monitor activity-log list" },
    { method: "GET", path: "/api/management/tenants", command: "azure-double tenant list" },
  ],
  entries: [], events: [], tenants: [], dropped: new Set(), requestUrls: [], tenantReads: 0, tenantFailures: 0, stuckPage: null,
});

async function openView(t, world, options = {}) {
  const opened = await openPortal(browser, t, { ...serverFor(world), path: `index.html${VIEW}`, ...options });
  await opened.page.locator(".og-canvas [data-node='key-vault']").waitFor();
  return opened;
}

const node = (page, id) => page.locator(`.og-node[data-node='${id}']`);
const dot = (page, sequence, result) => page.locator(`.og-dot[data-dot='${sequence}']${result ? `[data-result='${result}']` : ""}`);

describe("the header action and the page", () => {
  test("is a button in the top navigation that opens the page", async (t) => {
    const world = newWorld();
    const { page, context } = await openPortal(browser, t, serverFor(world));
    const action = page.locator("header [data-extension-slot='observability/observe'] fluent-button");
    await action.waitFor();
    assert.equal(await action.getAttribute("appearance"), "subtle");
    assert.equal((await action.textContent()).trim(), "Observe services");
    assert.ok((await accessibleNodes(page, context)).includes("button: Observe services"), "the button's accessible name is its visible text");
    await action.click();
    await page.waitForFunction(() => location.hash.startsWith("#page?provider=observability"), null, { timeout: WAIT });
    await page.locator(".og-canvas").waitFor();
  });

  test("lists the page as Observability under a Monitoring heading, not under a heading of the same name", async (t) => {
    const { page } = await openPortal(browser, t, serverFor(newWorld()));
    const group = page.getByRole("group", { name: "Monitoring" });
    await group.waitFor();
    assert.equal(await group.getByRole("link", { name: "Observability" }).count(), 1);
    assert.equal(await page.getByRole("group", { name: "Observability" }).count(), 0);
  });

  test("explains what it shows, what blue and gray mean and what the dot colors mean, under the portal's test-double notice", async (t) => {
    const { page } = await openView(t, newWorld());
    const text = await page.locator("main [data-extension-page]").innerText();
    for (const words of ["blue box is a service that is loaded and running", "gray box with a dashed outline", "green when the answer is a success", "red when it is an error"]) {
      assert.ok(text.includes(words), words);
    }
    assert.match(await page.locator("body").innerText(), /Not real Azure · For development and testing only\. Do not use in production\./);
    assert.equal(await page.getByRole("group", { name: /Azure Double services and the requests/ }).count(), 1);
  });
});

describe("services", () => {
  test("shows a running service in blue and one that is not loaded in gray, and hides the gray ones on request", async (t) => {
    const { page } = await openView(t, newWorld());
    assert.equal(await node(page, "key-vault").getAttribute("data-state"), "on");
    assert.equal(await node(page, "mail").getAttribute("data-state"), "off");
    assert.match(await node(page, "mail").textContent(), /Not loaded/);
    await page.locator("[data-control='hide-disabled']").click();
    await node(page, "mail").waitFor({ state: "detached" });
    assert.equal(await node(page, "key-vault").count(), 1);
    await page.locator("[data-control='hide-disabled']").click();
    await node(page, "mail").waitFor();
  });

  test("draws a service the page was never told about, and a service installed after the page opened", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    assert.equal(await node(page, "brand-new-provider").count(), 0);
    world.running.push(running("brand-new-provider", ["graph"]));
    world.notStarted = world.notStarted.filter((item) => item.name !== "mail");
    await node(page, "brand-new-provider").waitFor();
    assert.equal(await node(page, "brand-new-provider").getAttribute("data-state"), "on");
    assert.equal(await node(page, "mail").count(), 0);
  });
});

describe("requests", () => {
  test("turns a successful call green and a failed one red at the receiver, and lists both", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(1), entry(2, { status: 403, path: "/secrets/denied" }), entry(3, { status: 500 }));
    await dot(page, 1, "ok").waitFor();
    await dot(page, 2, "bad").waitFor();
    await dot(page, 3, "bad").waitFor();
    const rows = await page.locator("main [data-extension-page] table tbody tr").allInnerTexts();
    assert.equal(rows.length, 3);
    assert.match(rows[2], /GET \/secrets\/s1\s+200/);
    assert.match(rows[0], /500/);
  });

  test("lists a fourth, failing request first with the newest on top, apart from the first three", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(1), entry(2, { status: 403, path: "/secrets/denied" }), entry(3, { status: 500 }), entry(4, { status: 503, answeredBy: "fault:busy" }));
    await dot(page, 4, "bad").waitFor();
    const rows = await page.locator("main [data-extension-page] table tbody tr").allInnerTexts();
    assert.equal(rows.length, 4);
    assert.match(rows[0], /503/);
    assert.match(rows[1], /500/);
    assert.match(rows[2], /403/);
    assert.match(rows[3], /200/);
  });

  test("draws a request on a listener it has no name for, ending at its one declared owner", async (t) => {
    const world = newWorld();
    world.running.push(running("later-service", ["brandNewListener"]));
    const { page } = await openView(t, world);
    world.entries.push(entry(1, { host: "brandNewListener", path: "/later" }));
    await dot(page, 1, "ok").waitFor();
    assert.equal(await node(page, "later-service").getAttribute("data-state"), "on");
  });

  test("draws each request to the service that received it, and one with no single service to Unrouted", async (t) => {
    const world = newWorld();
    world.running.push(running("one", ["sharedListener"]), running("two", ["sharedListener"]));
    const { page } = await openView(t, world);
    world.entries.push(
      entry(1),
      entry(2, { host: "resourceManager", path: "/subscriptions" }),
      entry(3, { host: "sharedListener", path: "/shared" }),
    );
    for (const sequence of [1, 2, 3]) await dot(page, sequence, "ok").waitFor();
    const paths = await Promise.all([1, 2, 3].map((sequence) => dot(page, sequence).getAttribute("data-path")));
    assert.deepEqual(paths, ["clients,key-vault", "clients,arm,example", "clients,unrouted"]);
    assert.match(await node(page, "unrouted").textContent(), /Unrouted/);
    assert.equal(await node(page, "entra").count(), 0, "there is no Entra box unless an Entra service is reported");
  });

  test("keeps a service named arm or unrouted apart from the view's own boxes", async (t) => {
    const world = newWorld();
    world.running.push(running("arm", ["armListener"]), running("unrouted", ["otherListener"]));
    const { page } = await openView(t, world);
    for (const id of ["service:arm", "service:unrouted", "arm", "unrouted"]) await node(page, id).waitFor();
    assert.equal(await node(page, "service:arm").getAttribute("data-kind"), "service");
    assert.equal(await node(page, "arm").getAttribute("data-kind"), "hub");
  });

  test("slows a dot so it is still on screen well after the request ended, and removes it when it has flowed back", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(1));
    await dot(page, 1).waitFor();
    await page.waitForTimeout(800);
    assert.equal(await dot(page, 1).count(), 1);
    await dot(page, 1).waitFor({ state: "detached", timeout: WAIT });
  });

  test("opens the raw trace with its correlation id when a dot is chosen", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(7, { authorization: "Bearer x", body: "hello-body" }));
    await dot(page, 7).waitFor();
    await dot(page, 7).dispatchEvent("click");
    const blade = page.locator("[data-surface='trace']");
    await blade.locator("pre").waitFor();
    const trace = JSON.parse(await blade.locator("pre").innerText());
    assert.equal(trace.sequence, 7);
    assert.equal(trace.path, "/secrets/s7");
    assert.match(await blade.locator("[data-field='correlation']").innerText(), /00000000-0000-4000-a000-000000000007/);
    assert.equal(await blade.evaluate((pane) => /authorization|bearer|hello-body|"body"/i.test(pane.querySelector("pre").textContent)), false, "a field the monitor does not record is not shown");
  });

  test("says so when the request log has dropped the request, and still shows the copy the page read", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(9));
    await dot(page, 9).waitFor();
    world.dropped.add(9);
    await dot(page, 9).dispatchEvent("click");
    const blade = page.locator("[data-surface='trace']");
    await blade.locator("[data-field='expired']").waitFor();
    assert.equal(JSON.parse(await blade.locator("pre").innerText()).sequence, 9);
  });

  test("opens the trace of the request the address names by its sequence", async (t) => {
    const world = newWorld();
    world.entries.push(entry(1), entry(2), entry(3));
    const { page } = await openView(t, world, { path: `index.html${VIEW}&sequence=2`, reducedMotion: "reduce" });
    const blade = page.locator("[data-surface='trace']");
    await blade.locator("pre").waitFor();
    assert.equal(JSON.parse(await blade.locator("pre").innerText()).sequence, 2);
    assert.ok(world.requestUrls.includes("?after=1&limit=1"), world.requestUrls.join(" "));
    // Closing takes the parameter out of the address, so a reload does not open the pane again.
    await blade.getByRole("button", { name: "Close" }).click();
    await blade.waitFor({ state: "detached" });
    assert.equal(await page.evaluate(() => location.hash), VIEW);
    await page.evaluate((hash) => { location.hash = hash; }, `${VIEW}&sequence=3`);
    await page.locator("[data-surface='trace'][data-sequence='3'] pre").waitFor();
    await page.evaluate((hash) => { location.hash = hash; }, VIEW);
    await blade.waitFor({ state: "detached" });
  });

  test("says the request log no longer holds a request the address names once it is gone", async (t) => {
    const world = newWorld();
    world.entries.push(entry(1), entry(2));
    world.dropped.add(1);
    const { page } = await openView(t, world, { path: `index.html${VIEW}&sequence=1` });
    const blade = page.locator("[data-surface='trace']");
    await blade.locator("[data-field='expired']").waitFor();
    assert.match(await blade.locator("[data-field='expired']").innerText(), /The request log no longer holds this request/);
    assert.equal(await blade.locator("pre").count(), 0);
  });

  test("reads forward from the last sequence it saw and sends after and limit every time", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    // The response comes after the server has recorded the read, so the list below holds it.
    const nextRead = page.waitForResponse((response) => {
      const url = new URL(response.url());
      return url.pathname === "/api/management/requests" && url.searchParams.get("after") === "7" && url.searchParams.get("limit") === "500";
    });
    for (let i = 1; i <= 7; i += 1) world.entries.push(entry(i));
    await dot(page, 7).waitFor({ timeout: WAIT });
    await nextRead;
    const reads = world.requestUrls.map((search) => new URLSearchParams(search));
    assert.ok(reads.every((read) => read.has("after") && read.has("limit")));
    assert.equal(reads.at(-1).get("after"), "7");
  });

  test("stops reading at a full page that does not move the cursor", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.stuckPage = Array.from({ length: 500 }, () => entry(3));
    const before = world.requestUrls.length;
    await page.waitForTimeout(2600);
    const perPoll = (world.requestUrls.length - before) / 2;
    assert.ok(perPoll <= 3, `a poll read ${perPoll} pages of a repeated page`);
    await dot(page, 3).waitFor();
    assert.equal(await page.locator("[data-dot='3']").count(), 1, "a repeated page draws its dot once");
    assert.equal(await page.locator("main [data-extension-page] table tbody tr").count(), 1, "a repeated page adds its row once");
    world.stuckPage = null;
    world.entries.push(entry(4));
    await dot(page, 4).waitFor({ timeout: WAIT });
    assert.equal(await page.locator("main [data-extension-page] table tbody tr").count(), 2, "the next fresh request is rendered");
  });

  test("moves the cursor to the last item it accepted, so a page like 4, 5, 4 ends at 5", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.stuckPage = [entry(4), entry(5), entry(4), ...Array.from({ length: 497 }, () => entry(4))];
    await dot(page, 5).waitFor({ timeout: WAIT });
    assert.equal(await page.locator("main [data-extension-page] table tbody tr").count(), 2);
    world.stuckPage = null;
    world.entries.push(entry(6));
    await dot(page, 6).waitFor({ timeout: WAIT });
    assert.ok(world.requestUrls.some((search) => new URLSearchParams(search).get("after") === "5"));
    assert.equal(await page.locator("main [data-extension-page] table tbody tr").count(), 3);
  });

  test("keeps focus on a still-present target when the trace closes under steady traffic", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world, { reducedMotion: "reduce" });
    world.entries.push(entry(4));
    const open = page.getByRole("button", { name: "Open trace for request 4" });
    await open.waitFor();
    await open.focus();
    await page.keyboard.press("Enter");
    await page.locator("[data-surface='trace'] pre").waitFor();
    for (let i = 5; i < 25; i += 1) world.entries.push(entry(i));
    await dot(page, 24).waitFor();
    await page.getByRole("button", { name: "Close" }).click();
    await page.locator("[data-surface='trace']").waitFor({ state: "detached" });
    assert.notEqual(await page.evaluate(() => document.activeElement?.tagName), "BODY", "focus does not fall to the body");
    assert.equal(await page.evaluate(() => document.activeElement?.closest("[data-extension-page]") !== null), true, "focus stays on the page");
  });

  test("opens the same trace from the list with the keyboard", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(4));
    const open = page.getByRole("button", { name: "Open trace for request 4" });
    await open.waitFor();
    await open.focus();
    await page.keyboard.press("Enter");
    await page.locator("[data-surface='trace'] pre").waitFor();
  });

  test("does not draw the portal's own requests", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(5, { host: "portal", path: "/api/management/requests" }));
    await page.waitForTimeout(2500);
    assert.equal(await dot(page, 5).count(), 0);
  });
});

describe("resources", () => {
  test("floats a new resource into its expanded service, and lists it for a type nobody planned for", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    const toggle = page.getByRole("button", { name: /example: show resources \+0/ });
    await toggle.click();
    world.entries.push(entry(1, { host: "resourceManager", method: "PUT", path: "/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/gizmo" }));
    world.events.push(write(1, "s1", "g1", "gizmo"));
    const resource = page.locator("[data-resource]").filter({ hasText: "gizmo" });
    await resource.waitFor();
    assert.equal(await resource.getAttribute("class"), "og-float");
    assert.equal(await resource.locator("title").textContent(), "Contoso.Widgets/gadgets");
    assert.equal(await page.getByRole("button", { name: /example: hide resources −1/ }).getAttribute("aria-expanded"), "true");
  });

  test("waits for the request an event names, then puts its resource on the service that took it, once", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    await page.getByRole("button", { name: /example: show resources/ }).click();
    world.entries.push(entry(1));
    await dot(page, 1).waitFor();
    // The Activity Log answers with a write whose request the list has not shown yet.
    // Wait for the poll that carries the event, then for the poll after it, and only then let the request in.
    const answered = page.waitForResponse(async (response) => new URL(response.url()).pathname === "/api/management/monitor/activity-log" && response.ok()
      && (await response.json()).some((item) => item.properties.requestSequence === "2"));
    world.events.push(write(2, "s1", "g1", "early"));
    await answered;
    await page.waitForRequest((request) => new URL(request.url()).pathname === "/api/management/requests");
    assert.equal(await page.locator("[data-resource]").filter({ hasText: "early" }).count(), 0, "it is not drawn on the Resource Manager box before its request is read");
    world.entries.push(entry(2, { host: "resourceManager", method: "PUT", path: "/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/early" }));
    await page.locator("[data-resource]").filter({ hasText: "early" }).waitFor();
    assert.equal(await page.locator("[data-resource]").filter({ hasText: "early" }).count(), 1);
    assert.equal(await page.getByRole("button", { name: /example: hide resources −1/ }).count(), 1, "the example service holds it, once");
  });

  test("keeps focus on an expand button through both toggles and a resource a poll adds", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    const toggle = page.locator("[data-toggle='example']");
    const state = () => toggle.evaluate((element) => [element === document.activeElement, element.getAttribute("aria-expanded")]);
    await toggle.focus();
    await page.keyboard.press("Enter");
    assert.deepEqual(await state(), [true, "true"]);
    await page.keyboard.press("Enter");
    assert.deepEqual(await state(), [true, "false"]);
    world.entries.push(entry(1, { host: "resourceManager", method: "PUT", path: "/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/later" }));
    world.events.push(write(1, "s1", "g1", "later"));
    await page.getByRole("button", { name: /example: show resources \+1/ }).waitFor();
    assert.deepEqual(await state(), [true, "false"]);
    await page.keyboard.press("Enter");
    assert.deepEqual(await state(), [true, "true"]);
  });

  test("removes a resource once a read after its accepted delete answers 404", async (t) => {
    const world = newWorld();
    const path = "/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/doomed";
    world.entries.push(entry(1, { host: "resourceManager", method: "PUT", path }));
    world.events.push(write(1, "s1", "g1", "doomed"));
    const { page } = await openView(t, world);
    await page.getByRole("button", { name: /example: show resources \+1/ }).click();
    world.entries.push(entry(2, { host: "resourceManager", method: "DELETE", path, status: 202 }));
    world.entries.push(entry(3, { host: "resourceManager", path, status: 404 }));
    await page.getByRole("button", { name: /example: hide resources −0/ }).waitFor();
    assert.equal(await page.locator("[data-resource]").count(), 0);
  });

  test("shows the subscription and resource group only when more than one exists", async (t) => {
    const world = newWorld();
    world.entries.push(entry(1, { host: "resourceManager", method: "PUT", path: "/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/first" }));
    world.events.push(write(1, "s1", "g1", "first"));
    const { page } = await openView(t, world);
    await page.getByRole("button", { name: /example: show resources \+1/ }).click();
    assert.equal(await page.locator(".og-node[data-node='example'] text.og-sub[font-weight]").count(), 0);
    world.entries.push(entry(2, { host: "resourceManager", method: "PUT", path: "/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/second" }));
    world.events.push(write(2, "s1", "g2", "second"));
    await page.locator("[data-resource]").filter({ hasText: "second" }).waitFor();
    const headings = await page.locator(".og-node[data-node='example'] text[font-weight='600'].og-sub").evaluateAll((all) => all.map((one) => one.textContent));
    assert.deepEqual(headings, ["g1", "g2"]);
  });

  test("shows live requests without calling an undeclared tenant list or Activity Log", async (t) => {
    const world = newWorld();
    world.operations = [
      { method: "GET", path: "/api/management/requests", command: "azure-double request list" },
      { method: "POST", path: "/api/management/tenants", command: "azure-double tenant import" },
    ];
    const { page, fixture } = await openView(t, world);
    world.entries.push(entry(1));
    await dot(page, 1).waitFor();
    await page.getByRole("button", { name: "Open trace for request 1" }).click();
    await page.locator("[data-surface='trace'] pre").waitFor();
    const paths = fixture.requests.map((request) => request.path);
    assert.ok(!paths.includes("/api/management/tenants"));
    assert.ok(!paths.includes("/api/management/monitor/activity-log"));
  });

  test("tries the tenants again after a failed read instead of staying empty", async (t) => {
    const world = { ...newWorld(), tenants: [{ tenant: "t-1", displayName: "a" }, { tenant: "t-2", displayName: "b" }], tenantFailures: 2 };
    const { page } = await openView(t, world);
    await page.locator(".og-node[data-kind='scope']").first().waitFor();
    assert.equal(await page.locator(".og-node[data-kind='scope']").count(), 2);
  });

  test("shows a tenant level only when there is more than one tenant", async (t) => {
    const one = await openView(t, { ...newWorld(), tenants: [{ tenant: "t-1", displayName: "contoso" }] });
    assert.equal(await one.page.locator(".og-node[data-kind='scope']").count(), 0);
    const two = await openView(t, { ...newWorld(), tenants: [{ tenant: "t-1", displayName: "contoso" }, { tenant: "t-2", displayName: "" }] });
    await two.page.locator(".og-node[data-kind='scope']").first().waitFor();
    assert.equal(await two.page.locator(".og-node[data-kind='scope']").count(), 2);
    assert.deepEqual(await two.page.locator(".og-node[data-kind='scope']").evaluateAll((nodes) => nodes.map((node) => node.dataset.node)), ["tenant:t-1", "tenant:t-2"]);
  });
});

describe("pan, zoom and motion", () => {
  const box = (page) => page.locator("svg.og-canvas").evaluate((svg) => svg.getAttribute("viewBox").split(" ").map(Number));

  test("zooms with the plus and minus keys and the wheel, pans with the arrow keys and a drag, and resets", async (t) => {
    const { page } = await openView(t, newWorld());
    const canvas = page.locator("svg.og-canvas");
    const start = await box(page);
    await canvas.focus();
    await page.keyboard.press("+");
    const zoomed = await box(page);
    assert.ok(zoomed[2] < start[2], "the visible width shrinks when zooming in");
    await page.keyboard.press("ArrowRight");
    assert.ok((await box(page))[0] > zoomed[0]);
    const rect = await canvas.boundingBox();
    await page.mouse.move(rect.x + 100, rect.y + 100);
    await page.mouse.wheel(0, -300);
    assert.ok((await box(page))[2] < zoomed[2], "the wheel zooms in");
    const before = await box(page);
    await page.mouse.move(rect.x + 400, rect.y + 300);
    await page.mouse.down();
    await page.mouse.move(rect.x + 300, rect.y + 300, { steps: 4 });
    await page.mouse.up();
    assert.ok((await box(page))[0] > before[0], "dragging left moves the view right");
    await page.getByRole("button", { name: "Reset view" }).click();
    assert.deepEqual(await box(page), start);
  });

  test("keeps every dot still under reduced motion: it rests at the receiver in its result color and stays", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world, { reducedMotion: "reduce" });
    world.entries.push(entry(1), entry(2, { status: 500 }));
    await dot(page, 1, "ok").waitFor();
    await dot(page, 2, "bad").waitFor();
    const where = await dot(page, 1).getAttribute("transform");
    await page.waitForTimeout(2500);
    assert.equal(await dot(page, 1).getAttribute("transform"), where);
    assert.equal(await dot(page, 1).count(), 1, "a resting dot is not removed");
    await dot(page, 1).dispatchEvent("click");
    await page.locator("[data-surface='trace'] pre").waitFor();
  });

  test("keeps a resting dot with its box when a box above it expands", async (t) => {
    const world = newWorld();
    for (const sequence of [1, 2, 3]) {
      world.entries.push(entry(sequence, { host: "resourceManager", method: "PUT", path: `/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/w${sequence}` }));
      world.events.push(write(sequence, "s1", "g1", `w${sequence}`));
    }
    const { page } = await openView(t, world, { reducedMotion: "reduce" });
    const toggle = page.getByRole("button", { name: /example: show resources \+3/ });
    await toggle.waitFor();
    world.entries.push(entry(4));
    await dot(page, 4).waitFor();
    const at = (locator) => locator.evaluate((element) => { const { e, f } = element.transform.baseVal.consolidate().matrix; return [e, f]; });
    const offset = async () => {
      const [[x, y], [left, top]] = [await at(dot(page, 4)), await at(node(page, "key-vault"))];
      return { top, offset: [x - left, y - top] };
    };
    const before = await offset();
    await toggle.click();
    const after = await offset();
    assert.ok(after.top > before.top, "the lower box moved");
    assert.deepEqual(after.offset, before.offset);
  });

  test("brings a resource in without floating under reduced motion", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world, { reducedMotion: "reduce" });
    await page.getByRole("button", { name: /example: show resources/ }).click();
    world.entries.push(entry(1, { host: "resourceManager", method: "PUT", path: "/subscriptions/s1/resourceGroups/g1/providers/Contoso.Widgets/gadgets/calm" }));
    world.events.push(write(1, "s1", "g1", "calm"));
    const resource = page.locator("[data-resource]").filter({ hasText: "calm" });
    await resource.waitFor();
    assert.equal(await resource.getAttribute("class"), null);
  });
});

const overlaps = (a, b) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

/** The rectangles of every part of every node, and of every dot, as the person sees them. */
const measure = (page) => page.evaluate(() => {
  const rect = (element) => { const { x, y, width, height } = element.getBoundingClientRect(); return { x, y, width, height }; };
  return {
    canvas: rect(document.querySelector("svg.og-canvas")),
    nodes: [...document.querySelectorAll(".og-node")].map((group) => ({
      id: group.dataset.node,
      box: rect(group.querySelector("rect")),
      title: rect(group.querySelector("[data-part='title']")),
      status: rect(group.querySelector("[data-part='status']")),
      badge: group.querySelector("[data-toggle]") ? rect(group.querySelector("[data-toggle]")) : null,
    })),
    dots: [...document.querySelectorAll(".og-dot .og-glow")].map((glow) => rect(glow)),
  };
});

describe("layout", () => {
  for (const [width, height] of [[1280, 800], [1920, 1080]]) {
    test(`starts with every box inside the canvas and no text covered or cut off at ${width}x${height}`, async (t) => {
      const world = newWorld();
      world.running.push(running("monitor", ["resourceManager"]));
      world.events.push(write(1, "s1", "g1", "alpha"));
      const { page } = await openView(t, world, { width, height, reducedMotion: "reduce" });
      world.entries.push(entry(1), entry(2, { status: 500 }), entry(3, { host: "resourceManager", path: "/subscriptions/s1" }));
      await dot(page, 1, "ok").waitFor();
      await dot(page, 2, "bad").waitFor();
      const seen = await measure(page);
      assert.ok(seen.nodes.length >= 5, "the clients, Resource Manager, Unrouted and the services are drawn");
      const inside = (box) => box.x >= seen.canvas.x - 0.5 && box.y >= seen.canvas.y - 0.5
        && box.x + box.width <= seen.canvas.x + seen.canvas.width + 0.5 && box.y + box.height <= seen.canvas.y + seen.canvas.height + 0.5;
      for (const one of seen.nodes) {
        assert.ok(inside(one.box), `${one.id} lies inside the canvas at the first view`);
        assert.ok(one.box.y + one.box.height <= height, `${one.id} lies inside the ${height}px window without scrolling`);
        for (const part of ["title", "status"]) {
          assert.ok(one[part].x + one[part].width <= one.box.x + one.box.width && one[part].x >= one.box.x, `${one.id} ${part} stays inside its box`);
          if (one.badge) assert.ok(!overlaps(one.badge, one[part]), `${one.id} count badge does not cover its ${part}`);
          for (const glow of seen.dots) assert.ok(!overlaps(glow, one[part]), `a dot does not cover ${one.id} ${part}`);
        }
        if (one.badge) for (const glow of seen.dots) assert.ok(!overlaps(glow, one.badge), `a dot does not cover ${one.id} count badge`);
      }
    });
  }

  test("keeps a dot off every label while it rests at the receiver in motion", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(1));
    const resting = page.locator(".og-dot[data-dot='1'][data-result='ok']");
    await resting.waitFor();
    const seen = await measure(page);
    for (const one of seen.nodes) for (const glow of seen.dots) {
      assert.ok(!overlaps(glow, one.title) && !overlaps(glow, one.status), `the resting dot covers ${one.id}`);
    }
  });
});

describe("the trace pane", () => {
  const pane = (page) => page.locator("[data-surface='trace']");

  test("opens below the header inside the window, leaves the header action reachable, and wraps its text", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world, { width: 1280, height: 800, reducedMotion: "reduce" });
    world.entries.push(entry(7));
    await dot(page, 7).waitFor();
    await dot(page, 7).dispatchEvent("click");
    await pane(page).locator("pre").waitFor();
    const where = await pane(page).boundingBox();
    const header = await page.locator("header").boundingBox();
    assert.ok(where.y >= header.y + header.height - 0.5, "the pane starts below the header");
    assert.ok(where.x >= 0 && where.x + where.width <= 1280 && where.y + where.height <= 800 + 0.5, "the pane lies inside the window");
    const action = page.locator("header [data-extension-slot='observability/observe'] fluent-button");
    const center = await action.boundingBox();
    assert.equal(await page.evaluate(({ x, y }) => document.elementFromPoint(x, y)?.closest("[data-extension-slot]")?.dataset.extensionSlot, { x: center.x + center.width / 2, y: center.y + center.height / 2 }), "observability/observe");
    assert.ok(await pane(page).getByRole("heading", { name: "Request 7" }).isVisible(), "the pane has a title");
    assert.ok(await pane(page).getByRole("button", { name: "Close" }).isVisible(), "the pane has a close button");
    const overflow = await pane(page).evaluate((element) => [...element.querySelectorAll("p, h2")].filter((text) => text.scrollWidth > text.clientWidth + 1).map((text) => text.textContent));
    assert.deepEqual(overflow, [], "no sentence runs past the pane's edge");
    assert.equal(await pane(page).locator("pre").evaluate((pre) => getComputedStyle(pre).overflowY !== "visible" || getComputedStyle(pre).overflowX !== "visible"), true, "the JSON scrolls inside the pane");
  });

  test("closes with its X button and gives focus back to the dot that opened it", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world, { reducedMotion: "reduce" });
    world.entries.push(entry(7));
    await dot(page, 7).waitFor();
    await dot(page, 7).focus();
    await page.keyboard.press("Enter");
    await pane(page).locator("pre").waitFor();
    await pane(page).getByRole("button", { name: "Close" }).click();
    await pane(page).waitFor({ state: "detached" });
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-dot")), "7");
  });

  test("closes with Escape and gives focus back to the row button that opened it", async (t) => {
    const world = newWorld();
    const { page } = await openView(t, world);
    world.entries.push(entry(4));
    const open = page.getByRole("button", { name: "Open trace for request 4" });
    await open.waitFor();
    await open.focus();
    await page.keyboard.press("Enter");
    await pane(page).locator("pre").waitFor();
    await page.keyboard.press("Escape");
    await pane(page).waitFor({ state: "detached" });
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "Open trace for request 4");
  });
});

for (const scheme of SCHEMES) {
  describe(`accessibility in the ${scheme} theme`, () => {
    test("has no automated violations, and its colors measure at least 3:1 for shapes and 4.5:1 for text", async (t) => {
      const world = newWorld();
      // Reduced motion keeps both dots at rest, so the slow checks below see them; the animated lifecycle has its own tests.
      const { page } = await openView(t, world, { scheme, reducedMotion: "reduce" });
      world.entries.push(entry(1), entry(2, { status: 500 }));
      await dot(page, 1, "ok").waitFor();
      await dot(page, 2, "bad").waitFor();
      assert.deepEqual(await axeViolations(page), []);
      const stage = page.locator(".obs-stage");
      assert.ok(await contrastOf(dot(page, 1).locator(".og-core"), { use: "fill", outside: true }) >= 3, `${scheme} green dot`);
      assert.ok(await contrastOf(dot(page, 2).locator(".og-core"), { use: "fill", outside: true }) >= 3, `${scheme} red dot`);
      assert.ok(await contrastOf(node(page, "key-vault").locator("rect").first(), { use: "stroke", outside: true }) >= 3, `${scheme} blue outline`);
      assert.ok(await contrastOf(node(page, "mail").locator("rect").first(), { use: "stroke", outside: true }) >= 3, `${scheme} gray outline`);
      for (const id of ["key-vault", "mail"]) {
        const ratio = await node(page, id).evaluate((group) => {
          const parse = (value) => value.match(/\d+(\.\d+)?/g).slice(0, 3).map(Number);
          const light = (rgb) => { const [r, g, b] = rgb.map((v) => { const s = v / 255; return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
          const fill = parse(getComputedStyle(group.querySelector("rect")).fill);
          const ink = parse(getComputedStyle(group.querySelector("text")).fill);
          const [hi, lo] = [light(fill), light(ink)].sort((a, b) => b - a);
          return (hi + 0.05) / (lo + 0.05);
        });
        assert.ok(ratio >= 4.5, `${scheme} ${id} label contrast ${ratio.toFixed(2)}`);
      }
      assert.equal(await stage.count(), 1);
    });
  });
}
