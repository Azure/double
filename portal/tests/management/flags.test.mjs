// Checks the Feature flags page against a real instance: it shows what the management API lists,
// each switch and Refresh say what they do when they have focus, each switch sends the request
// azure-double flag set sends at the version the page read, a change made through the command line
// reads back on the page and the reverse, and a change made elsewhere since the page read is
// refused, not overwritten.

import assert from "node:assert/strict";
import test from "node:test";
import { PREFIX, cli, getJson, startInstance } from "./harness.mjs";
import { openPage, press, readTable } from "./pages.mjs";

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

// Presses Tab until `control` has focus, then reads the description the browser's accessibility
// tree gives the control with `role` and `name`, which is what a screen reader reads.
async function describedOnFocus(page, control, role, name) {
  const focused = () => control.evaluate((element) => element === document.activeElement);
  for (let step = 0; step < 60 && !await focused(); step += 1) await page.keyboard.press("Tab");
  assert.ok(await focused(), `Tab reaches ${name}`);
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

test("a_switch_sends_flag_set_and_reads_back_through_the_command_line", async (t) => {
  const instance = await startInstance(t);
  const { page, sent } = await openPage(t, instance.portal, "flags.html");
  const before = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  assert.equal(before.on, false);

  await press(page, flagSwitch(page, "test"));
  assert.equal(await outcome(page).innerText(), "Turned test on.");
  assert.deepEqual((await sent()).find((request) => request.method === "PUT"), {
    method: "PUT", path: `${PREFIX}/flags/test`, accept: "application/json", contentType: "application/json",
    ifMatch: before.etag, body: { on: true },
  });
  assert.equal(await page.locator("[data-command-line]").innerText(),
    `azure-double flag set --name test --on true --if-match ${before.etag.replaceAll('"', "")}`);
  assert.equal(await flagSwitch(page, "test").isChecked(), true);
  const shown = JSON.parse((await cli(["flag", "show", "--name", "test", "--output", "json"], instance.portal)).stdout);
  assert.equal(shown.on, true);
  assert.deepEqual(shown, (await getJson(instance.portal, `${PREFIX}/flags/test`)).body);

  // A change through the command line reads back on the page after Refresh.
  const off = await cli(["flag", "set", "--name", "test", "--on", "false"], instance.portal);
  assert.equal(off.code, 0, off.stderr);
  await press(page, page.getByRole("button", { name: "Refresh" }));
  assert.equal(await flagSwitch(page, "test").isChecked(), false);
  const now = (await getJson(instance.portal, `${PREFIX}/flags/test`)).body;
  assert.deepEqual((await readTable(page.getByRole("table", { name: "Feature flags" }))).find((flag) => flag.Name === "test"), row(now));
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
