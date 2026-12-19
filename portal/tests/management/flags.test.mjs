// Checks the Feature flags page against a real instance: it shows what the management API lists,
// each switch and Refresh say what they do when they have focus, each switch sends the request
// azure-double flag set sends at the version the page read, a change made through the command line
// reads back on the page and the reverse, and a change made elsewhere since the page read is
// refused, not overwritten.

import assert from "node:assert/strict";
import test from "node:test";
import { PREFIX, cli, getJson, startInstance } from "./harness.mjs";
import { openPage, press, readTable, settled } from "./pages.mjs";

// What selecting a flag's switch does, as the hint beside the switch says.
const action = (flag) => `Turn ${flag.name} ${flag.on ? "off" : "on"} in this running instance.`;
// The row the page shows for a flag the API lists. The On cell holds the switch's state and hint.
const row = (flag) => ({
  Name: flag.name, Description: flag.description, Added: flag.added,
  "On by default": flag.onByDefault ? `Since ${flag.onByDefault}` : "No", "Remove by": flag.removeBy,
  On: `${flag.on ? "On" : "Off"}${action(flag)}`,
});
const flagSwitch = (page, name) => page.getByRole("switch", { name, exact: true });
const outcome = (page) => page.getByRole("region", { name: "Flags" }).getByRole("status");
const command = (page) => page.locator("[data-command-line]").innerText();
const setCommand = (flag, on) => `azure-double flag set --name ${flag.name} --on ${on} --if-match ${flag.etag.replaceAll('"', "")}`;
const focused = (control) => control.evaluate((element) => element === document.activeElement);

// Presses Tab until `control` has focus, then reads the description the browser's accessibility
// tree gives the control with `role` and `name`, which is what a screen reader reads.
async function describedOnFocus(page, control, role, name) {
  for (let step = 0; step < 60 && !await focused(control); step += 1) await page.keyboard.press("Tab");
  assert.ok(await focused(control), `Tab reaches ${name}`);
  const { nodes } = await (await page.context().newCDPSession(page)).send("Accessibility.getFullAXTree");
  const node = nodes.find((each) => !each.ignored && each.role?.value === role && each.name?.value === name);
  assert.ok(node, `the accessibility tree has the ${role} ${name}`);
  return node.description?.value ?? "";
}

test("each_flag_shows_its_versions_and_a_switch", async (t) => {
  const instance = await startInstance(t);
  const { page } = await openPage(t, instance.portal, "flags.html");
  assert.equal(await page.getByRole("heading", { level: 1 }).innerText(), "Feature flags");
  assert.ok(await page.getByRole("note", { name: "Test double" }).isVisible());
  assert.match(await page.locator("main > p").first().innerText(), /experimental/);
  const listed = (await getJson(instance.portal, `${PREFIX}/flags`)).body;
  assert.ok(listed.some((flag) => flag.name === "test"));
  assert.deepEqual(await readTable(page.getByRole("table", { name: "Feature flags" })), listed.map(row));
  for (const flag of listed) {
    const toggle = flagSwitch(page, flag.name);
    assert.equal(await toggle.isChecked(), flag.on, flag.name);
  }
  assert.equal(await page.locator("[data-command-line]").innerText(), "azure-double flag list");
});

test("each_switch_says_what_it_does_when_it_has_focus", async (t) => {
  const instance = await startInstance(t);
  const { page } = await openPage(t, instance.portal, "flags.html");
  for (const flag of (await getJson(instance.portal, `${PREFIX}/flags`)).body) {
    const description = await describedOnFocus(page, flagSwitch(page, flag.name), "switch", flag.name);
    assert.ok(description.startsWith(`${action(flag)} `), description);
    assert.match(description, /azure-double flag set/);
    assert.doesNotMatch(description, /runs functionality in preview/);
    assert.ok(await page.getByText(action(flag), { exact: true }).isVisible(), action(flag));
  }
});

test("refresh_says_what_it_does_when_it_has_focus", async (t) => {
  const instance = await startInstance(t);
  const { page } = await openPage(t, instance.portal, "flags.html");
  const again = "Read every flag again, with changes made through the command line or the API.";
  assert.equal(await describedOnFocus(page, page.getByRole("button", { name: "Refresh" }), "button", "Refresh"), again);
  assert.ok(await page.getByText(again, { exact: true }).isVisible());
});

test("tab_and_space_switch_the_flag_both_ways_and_keep_focus", async (t) => {
  const instance = await startInstance(t);
  const { page, sent } = await openPage(t, instance.portal, "flags.html");
  const toggle = flagSwitch(page, "test");
  let before = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  assert.equal(before.on, false);
  await describedOnFocus(page, toggle, "switch", "test");
  const writes = [];
  for (const on of [true, false]) {
    await page.keyboard.press("Space");
    await settled(page);
    assert.equal(await outcome(page).innerText(), `Turned test ${on ? "on" : "off"}.`);
    writes.push({
      method: "PUT", path: `${PREFIX}/flags/test`, accept: "application/json", contentType: "application/json",
      ifMatch: before.etag, body: { on },
    });
    assert.deepEqual((await sent()).filter((request) => request.method === "PUT"), writes);
    assert.equal(await command(page), setCommand(before, on));
    assert.equal(await toggle.isChecked(), on);
    assert.ok(await focused(toggle), "focus stays on the switch");
    const shown = JSON.parse((await cli(["flag", "show", "--name", "test", "--output", "json"], instance.portal)).stdout);
    assert.equal(shown.on, on);
    assert.deepEqual(shown, (await getJson(instance.portal, `${PREFIX}/flags/test`)).body);
    before = shown;
  }

  // A change through the command line reads back on the page after Refresh.
  const on = await cli(["flag", "set", "--name", "test", "--on", "true"], instance.portal);
  assert.equal(on.code, 0, on.stderr);
  await press(page, page.getByRole("button", { name: "Refresh" }));
  assert.equal(await toggle.isChecked(), true);
  const now = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  assert.deepEqual((await readTable(page.getByRole("table", { name: "Feature flags" }))).find((flag) => flag.Name === "test"), row(now));
});

test("refresh_and_writes_do_not_overlap", { timeout: 60_000 }, async (t) => {
  const instance = await startInstance(t);
  const { page, requests, sent } = await openPage(t, instance.portal, "flags.html");
  const toggle = flagSwitch(page, "test");
  const refresh = page.getByRole("button", { name: "Refresh" });
  const before = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  await describedOnFocus(page, toggle, "switch", "test");

  // Hold a real response after the server handles the request, without a timing race.
  async function whileDelayed(path, activate, check) {
    const received = Promise.withResolvers();
    const release = Promise.withResolvers();
    let handling;
    const intercept = async (route) => {
      handling = (async () => {
        const response = await route.fetch();
        received.resolve(true);
        await release.promise;
        await route.fulfill({ response });
      })().catch((error) => { received.resolve(false); return error; });
      await handling;
    };
    await page.route(path, intercept, { times: 1 });
    try {
      await activate();
      assert.ok(await received.promise, "the server sent the delayed response");
      await check();
    } finally {
      release.resolve();
      const error = await handling;
      await page.unroute(path, intercept);
      if (error) throw error;
    }
    await settled(page);
  }

  await whileDelayed(`**${PREFIX}/flags/test`, () => page.keyboard.press("Space"), async () => {
    const inFlight = requests.length;
    await refresh.evaluate((element) => element.click());
    await page.keyboard.press("Space");
    assert.equal(await command(page), setCommand(before, true));
    assert.equal(await toggle.isChecked(), false, "show the last confirmed state while the write is pending");
    assert.equal(requests.length, inFlight, "no competing write or refresh");
  });
  assert.equal(await outcome(page).innerText(), "Turned test on.");
  assert.equal(await toggle.isChecked(), true);

  // A change elsewhere must be picked up by Refresh, not overwritten with the old version.
  const changed = await cli(["flag", "set", "--name", "test", "--on", "false"], instance.portal);
  assert.equal(changed.code, 0, changed.stderr);
  const latest = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  await whileDelayed(`**${PREFIX}/flags`, () => refresh.click(), async () => {
    const inFlight = requests.length;
    await toggle.focus();
    await page.keyboard.press("Space");
    assert.equal(await command(page), "azure-double flag list");
    assert.equal(requests.length, inFlight, "no edit while Refresh is pending");
  });
  assert.match(await outcome(page).innerText(), /^Showing \d+ flags?\.$/);
  assert.equal(await toggle.isChecked(), false);
  await press(page, toggle);
  assert.equal(await command(page), setCommand(latest, true));
  assert.equal(await outcome(page).innerText(), "Turned test on.");
  assert.equal(await toggle.isChecked(), true);
  assert.deepEqual((await sent()).filter(({ method }) => method === "PUT").map(({ ifMatch }) => ifMatch),
    [before.etag, latest.etag]);
});

test("a_change_made_elsewhere_is_refused_not_overwritten", async (t) => {
  const instance = await startInstance(t);
  const { page } = await openPage(t, instance.portal, "flags.html");
  // The command line turns the flag on and off again, so the flag is off, as the page shows it, but
  // at a newer version than the one the page read.
  for (const on of ["true", "false"]) {
    const set = await cli(["flag", "set", "--name", "test", "--on", on], instance.portal);
    assert.equal(set.code, 0, set.stderr);
  }
  const current = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  assert.equal(current.on, false);

  // Selecting the switch turns it on and asks to turn the flag on at the version the page read.
  await press(page, flagSwitch(page, "test"));
  assert.match(await outcome(page).innerText(), /^PreconditionFailed: /);
  assert.deepEqual((await getJson(instance.portal, `${PREFIX}/flags/test`)).body, current);
  // The page reads the flag again, so the switch shows it off and offers to turn it on.
  assert.equal(await flagSwitch(page, "test").isChecked(), false);
  assert.ok(await page.getByText(action(current), { exact: true }).isVisible());
});

test("a_refusal_survives_failed_readback_until_a_successful_refresh", async (t) => {
  const instance = await startInstance(t);
  const { page, sent } = await openPage(t, instance.portal, "flags.html");
  const toggle = flagSwitch(page, "test");
  const refresh = page.getByRole("button", { name: "Refresh" });
  const notice = outcome(page);
  const before = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  const changed = await cli(["flag", "set", "--name", "test", "--on", "true"], instance.portal);
  assert.equal(changed.code, 0, changed.stderr);
  const current = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;

  const path = `**${PREFIX}/flags`;
  await page.route(path, (route) => route.abort());
  const refusal = page.waitForResponse((response) =>
    response.request().method() === "PUT" && response.url().endsWith(`${PREFIX}/flags/test`));
  await press(page, toggle);
  const rejected = await refusal;
  assert.equal(rejected.status(), 412);
  const { error } = await rejected.json();
  const refusedCommand = setCommand(before, true);
  const refusedMessage = `PreconditionFailed: ${error.message}`;
  assert.equal(await command(page), refusedCommand);
  assert.ok(await notice.isVisible());
  assert.ok((await notice.innerText()).startsWith(refusedMessage));
  assert.match(await notice.innerText(), /unconfirmed.*Refresh/i);
  assert.doesNotMatch(await notice.innerText(), /Refresh \(azure-double flag list\) failed/);
  assert.equal(await toggle.isChecked(), false, "last confirmed value, not the refused input");
  assert.ok(await toggle.isDisabled(), "editing needs a confirmed version");
  assert.ok(await focused(refresh), "focus moves to the recovery action");

  const failedList = page.waitForEvent("requestfailed", (request) => request.url().endsWith(`${PREFIX}/flags`));
  await page.keyboard.press("Enter");
  assert.equal((await failedList).method(), "GET");
  await settled(page);
  assert.equal(await command(page), refusedCommand, "failed Refresh keeps the rejected write command");
  const failedRefresh = await notice.innerText();
  assert.ok(failedRefresh.startsWith(refusedMessage), failedRefresh);
  assert.match(failedRefresh, /unconfirmed.*Refresh/i);
  assert.match(failedRefresh, /Refresh \(azure-double flag list\) failed: .+/);
  assert.ok(await toggle.isDisabled());
  assert.ok(await focused(refresh), "focus stays on Refresh so it can be retried");
  await page.unroute(path);
  const successfulList = page.waitForResponse((response) => response.url().endsWith(`${PREFIX}/flags`));
  await page.keyboard.press("Enter");
  assert.equal((await successfulList).status(), 200);
  await settled(page);
  assert.equal(await command(page), "azure-double flag list");
  assert.match(await notice.innerText(), /^Showing \d+ flags?\.$/);
  assert.ok(await toggle.isEnabled());
  assert.equal(await toggle.isChecked(), true);
  await press(page, toggle);
  assert.equal(await command(page), setCommand(current, false));
  assert.equal(await outcome(page).innerText(), "Turned test off.");
  assert.equal(await toggle.isChecked(), false);
  assert.deepEqual((await sent()).filter(({ method }) => method === "PUT").map(({ ifMatch }) => ifMatch),
    [before.etag, current.etag]);
});
