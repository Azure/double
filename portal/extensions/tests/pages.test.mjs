// Behavior of the pages that providers add to the portal, in a real browser: how a person finds a
// page in the navigation, what opening one does to the portal around it, how the controls a page
// draws read and behave, and what happens when a page cannot load or its provider is not installed.
// Each test opens the built portal from the fixture server with the host's one script added.
//
// Run with PORTAL_BROWSER set to a Chromium-based browser's executable, from the portal folder:
//   node --test --test-concurrency=1 extensions/tests/pages.test.mjs

import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { SCHEMES, WAIT, accessibleDetails, axeViolations, contrastOf, focusRingOf, launch, openPortal } from "./harness.mjs";
import { OTHER, PROBE, SAMPLE, TRAIL, VAULT, installed, pageAddress } from "./samples.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const BOARD = pageAddress("sample", "board");
const log = (page) => page.evaluate(() => globalThis.__extensionLog ?? []);
const askedFor = (fixture, prefix) => fixture.requests.filter((request) => request.path.startsWith(prefix));
const rail = (page) => page.getByRole("navigation", { name: "Portal" });
const railLink = (page, name) => rail(page).getByRole("link", { name });
const section = (page) => page.locator("main [data-extension-page]");
const boardTable = (page) => page.locator("[data-board='list'] table");
const hash = (page) => page.evaluate(() => location.hash);
const waitUntil = (page, expression, argument) => page.waitForFunction(expression, argument, { timeout: WAIT });
const control = (page, name) => page.locator(`[data-control='${name}']`);

async function openBoard(browserPage, t, options = {}) {
  const opened = await openPortal(browserPage, t, { descriptor: installed(SAMPLE), path: `index.html${BOARD}`, ...options });
  await boardTable(opened.page).waitFor();
  return opened;
}

describe("the navigation", () => {
  test("lists a page under its provider's name, and requests nothing of the page until it is opened", async (t) => {
    const { page, fixture } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    assert.deepEqual(await rail(page).getByRole("group").evaluateAll((groups) => groups.map((group) => group.getAttribute("aria-label"))), ["Sample"]);
    const link = rail(page).getByRole("group", { name: "Sample" }).getByRole("link", { name: "Board" });
    assert.equal(await link.getAttribute("href"), `./index.html${BOARD}`);
    assert.deepEqual(askedFor(fixture, "/extensions/sample/board.js"), []);
  });

  test("keeps the portal's own links, in order, whatever providers add", async (t) => {
    const { page: baseline } = await openPortal(browser, t, { hostScript: false });
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE) });
    const links = (view) => rail(view).locator("fluent-link").evaluateAll((items) =>
      items.map((link) => [link.getAttribute("aria-label"), link.getAttribute("href")]));
    const builtIn = await links(baseline);
    assert.ok(builtIn.length > 0);
    assert.deepEqual(await links(page), [...builtIn, ["Board", `./index.html${BOARD}`]]);
  });

  test("shows nothing for a provider that is not installed", async (t) => {
    const { page, fixture } = await openPortal(browser, t, { descriptor: installed(OTHER) });
    assert.equal(await rail(page).getByRole("group").count(), 0);
    assert.equal(await railLink(page, "Board").count(), 0);
    assert.deepEqual(askedFor(fixture, "/extensions/sample"), []);
  });
});

describe("opening a page", () => {
  test("replaces the overview with the page's heading, summary and content, and keeps the test-double notice", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE) });
    const overview = await page.locator("main h1").first().innerText();
    await railLink(page, "Board").click();
    await boardTable(page).waitFor();
    assert.equal(await page.locator("main h1:visible").count(), 1, "one visible heading");
    assert.equal((await page.locator("main h1:visible").innerText()).trim(), "Board");
    assert.notEqual(overview.trim(), "Board");
    assert.match(await section(page).locator(".ext-page-summary").innerText(), /Every task on the board/);
    assert.equal(await page.evaluate(() => document.activeElement?.matches("main h1")), true, "focus moves to the heading");
    assert.equal(await page.title(), "Board · Azure Double");
    assert.equal(await page.getByRole("note", { name: "Test double" }).isVisible(), true);
    assert.equal(await railLink(page, "Board").getAttribute("aria-current"), "page");
    assert.equal(await railLink(page, "Overview").getAttribute("aria-current"), null);
    assert.equal((await log(page)).filter((line) => line === "mount page sample/board").length, 1);
  });

  test("restores the overview when the person goes back", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE) });
    const title = await page.title();
    const overview = (await page.locator("main h1").first().innerText()).trim();
    await railLink(page, "Board").click();
    await boardTable(page).waitFor();
    await page.goBack();
    await section(page).waitFor({ state: "detached" });
    assert.equal((await page.locator("main h1:visible").innerText()).trim(), overview);
    assert.equal(await railLink(page, "Overview").getAttribute("aria-current"), "page");
    assert.equal(await railLink(page, "Board").getAttribute("aria-current"), null);
    assert.equal(await page.title(), title);
    assert.ok((await log(page)).includes("dispose page sample/board"), "the page is told it is removed");
  });

  test("following an in-page link, such as Skip to content, leaves the open page where it is", async (t) => {
    const { page, errors } = await openBoard(browser, t);
    await page.locator("a.skip").focus();
    await page.keyboard.press("Enter");
    await waitUntil(page, () => location.hash === "#content");
    assert.equal((await page.locator("main h1:visible").innerText()).trim(), "Board", "the page is still the one on screen");
    assert.equal(await boardTable(page).isVisible(), true);
    assert.equal(await railLink(page, "Board").getAttribute("aria-current"), "page");
    await page.goBack();
    await waitUntil(page, () => location.hash.startsWith("#page"));
    assert.equal((await page.locator("main h1:visible").innerText()).trim(), "Board");
    assert.equal((await log(page)).filter((line) => line === "mount page sample/board").length, 1, "the page is not mounted again");
    assert.deepEqual(errors, []);
  });

  test("an address no listener heard waits for a listener a module adds later, and an in-page link does not end it", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(PROBE), path: "index.html#probe/one?x=1" });
    await page.evaluate(() => window.portalExtensions.ready);
    const heard = await page.evaluate(() => {
      const states = (globalThis.__heard = []);
      globalThis.__probe.routes.listen("probe", (state) => states.push(state ? `${state.route}:${state.parts.join("/")}` : null));
      return [...states];
    });
    assert.deepEqual(heard, ["probe:one"], "the listener hears the address that was already open");
    await page.evaluate(() => { location.hash = "#content"; });
    await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 100)));
    assert.deepEqual(await page.evaluate(() => globalThis.__heard), ["probe:one"], "the in-page link does not end the route");
  });

  test("opens from an address, and the address's other parameters reach the page", async (t) => {
    const { page } = await openBoard(browser, t, { path: `index.html${pageAddress("sample", "board", { q: "access" })}` });
    assert.equal(await control(page, "search").evaluate((input) => input.value), "access");
    assert.deepEqual(await page.locator("[data-board='list'] tbody th").allInnerTexts(), ["Review the access rules"]);
  });

  test("a page the address names that no installed service adds is explained, and nothing is requested", async (t) => {
    for (const address of [BOARD, pageAddress("sample", "nope"), "#page", `#page?${new URLSearchParams({ provider: "../other", id: "board" })}`]) {
      const { page, fixture } = await openPortal(browser, t, { descriptor: installed(OTHER), path: `index.html${address}` });
      await section(page).waitFor();
      assert.equal((await page.locator("main h1:visible").innerText()).trim(), "This page isn't available", address);
      assert.match(await section(page).innerText(), /service that adds this page isn't installed/, address);
      assert.equal(await page.getByRole("note", { name: "Test double" }).isVisible(), true);
      assert.deepEqual(askedFor(fixture, "/extensions/sample"), [], address);
    }
  });

  test("a page that cannot load shows its heading and an error while the rest of the portal keeps working", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(TRAIL) });
    for (const [name, summary] of [["Missing module", "A page whose module file does not exist."], ["No mount", "A page whose module exports nothing to mount."]]) {
      await railLink(page, name).click();
      await page.locator("main h1:visible", { hasText: name }).waitFor();
      assert.equal(await section(page).locator(".ext-page-summary").innerText(), summary);
      const alert = section(page).locator("fluent-message-bar[intent='error']");
      await alert.waitFor();
      assert.match(await alert.innerText(), new RegExp(`${name} could not load`));
    }
    await railLink(page, "First stop").click();
    await section(page).getByText("First stop: q=").waitFor();
  });
});

describe("moving between pages", () => {
  test("a page that sets its address after it was removed changes neither the address nor the page on screen", async (t) => {
    const { page, errors } = await openPortal(browser, t, { descriptor: installed(TRAIL), path: `index.html${pageAddress("trail", "first", { q: "a" })}` });
    await section(page).getByText("First stop: q=a").waitFor();
    await railLink(page, "Second stop").click();
    await section(page).getByText("Second stop: q=").waitFor();
    const before = await page.evaluate(() => ({ hash: location.hash, entries: history.length }));
    await page.evaluate(() => {
      globalThis.__pages.first.set({ q: "late" }, { replace: true });
      globalThis.__pages.first.set({ q: "later" });
      return new Promise((resolve) => setTimeout(resolve, 150));
    });
    assert.deepEqual(await page.evaluate(() => ({ hash: location.hash, entries: history.length })), before, "the address and history are as they were");
    assert.equal((await page.locator("main h1:visible").innerText()).trim(), "Second stop");
    assert.equal((await log(page)).filter((line) => line === "mount page trail/first").length, 1, "the removed page is not opened again");
    assert.deepEqual(errors, []);
  });

  test("removes the page that was open, mounts the next, and moves the current marker", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(TRAIL), path: `index.html${pageAddress("trail", "first", { q: "a" })}` });
    await section(page).getByText("First stop: q=a").waitFor();
    await railLink(page, "Second stop").click();
    await section(page).getByText("Second stop: q=").waitFor();
    assert.deepEqual((await log(page)).filter((line) => line.includes("page")), ["mount page trail/first", "dispose page trail/first", "mount page trail/second"]);
    assert.equal(await railLink(page, "Second stop").getAttribute("aria-current"), "page");
    assert.equal(await railLink(page, "First stop").getAttribute("aria-current"), null);
    assert.equal((await page.locator("main h1:visible").innerText()).trim(), "Second stop");
    assert.equal(await page.title(), "Second stop · Azure Double");
  });

  test("an address change inside one page reaches that page and does not mount it again", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(TRAIL), path: `index.html${pageAddress("trail", "first", { q: "a" })}` });
    await section(page).getByText("First stop: q=a").waitFor();
    await page.evaluate((address) => { location.hash = address; }, pageAddress("trail", "first", { q: "b" }));
    await section(page).getByText("First stop: q=b").waitFor();
    assert.deepEqual((await log(page)).filter((line) => line.includes("page") || line.startsWith("address")), ["mount page trail/first", "address first q=b"]);
  });
});

describe("code a provider supplies that throws", () => {
  test("a route listener that throws does not stop the portal's own routes", async (t) => {
    const { page, errors } = await openPortal(browser, t, { descriptor: installed(PROBE, SAMPLE) });
    await page.evaluate(() => window.portalExtensions.ready);
    await page.evaluate(() => {
      globalThis.__probe.routes.listen("probe", () => { throw new Error("provider bug"); });
      location.hash = "#probe/one";
    });
    await page.evaluate((resource) => { location.hash = `#resource?${new URLSearchParams(resource)}`; }, VAULT);
    await waitUntil(page, () => document.querySelector("fluent-drawer[data-surface=resource]")?.dialog?.open === true);
    await page.locator("fluent-tab").first().waitFor();
    assert.deepEqual(errors, []);
  });

  test("a module cannot listen to or clear the portal's own routes", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(PROBE) });
    await page.evaluate(() => window.portalExtensions.ready);
    const tried = await page.evaluate(() => {
      const outcome = (act) => { try { act(); return "allowed"; } catch (error) { return error.message; } };
      const { routes } = globalThis.__probe;
      return {
        listenResource: outcome(() => routes.listen("resource", () => {})),
        listenPage: outcome(() => routes.listen("page", () => {})),
        clearResource: outcome(() => routes.clear("resource")),
        clearPage: outcome(() => routes.clear("page")),
        own: outcome(() => routes.listen("probe", () => {})),
      };
    });
    assert.deepEqual(tried, {
      listenResource: "The route resource is the portal's own.",
      listenPage: "The route page is the portal's own.",
      clearResource: "The route resource is the portal's own.",
      clearPage: "The route page is the portal's own.",
      own: "allowed",
    });
  });

  test("a page listener that throws does not stop the page's other listeners", async (t) => {
    const { page, errors } = await openPortal(browser, t, { descriptor: installed(TRAIL), path: `index.html${pageAddress("trail", "throws")}` });
    await section(page).getByText("A page that listens to its address.").waitFor();
    await page.evaluate((address) => { location.hash = address; }, pageAddress("trail", "throws", { q: "1" }));
    await waitUntil(page, () => (globalThis.__extensionLog ?? []).includes("second listener q=1"));
    assert.equal((await page.locator("main h1:visible").innerText()).trim(), "Throwing page");
    assert.deepEqual(errors, []);
  });
});

describe("the controls a page draws", () => {
  test("are grouped under headings, each group says what it configures, and every control has a name and a description", async (t) => {
    const { page, context } = await openBoard(browser, t);
    const groups = await page.locator("[data-extension-page] fieldset").evaluateAll((sets) => sets.map((set) => ({
      legend: set.querySelector("legend")?.textContent.trim(),
      text: set.querySelector(".ext-group-text")?.textContent.trim(),
    })));
    assert.deepEqual(groups, [
      { legend: "Filter the board", text: "These controls choose which tasks the table lists. They change the list only, never a task." },
      { legend: "Add a task", text: "A new task joins the board as open and appears in the table below." },
    ]);
    // The browser lists accessibility nodes in its own order, so the details are compared by name.
    const details = await accessibleDetails(page, context, ["textbox", "checkbox", "switch", "button"]);
    const controls = details.filter((node) => node.name && !/^(Overview|Management|Directory|Faults|About|Board|Inbox|Azure Double|Skip to content)$/.test(node.name));
    const byName = (a, b) => a.name.localeCompare(b.name);
    assert.deepEqual(controls.sort(byName), [
      { role: "textbox", name: "Search tasks", description: "Lists the tasks whose title contains these words." },
      { role: "switch", name: "Hide finished tasks", description: "Turn on to leave finished tasks out of the table." },
      { role: "checkbox", name: "Only tasks that are mine", description: "Turn on to list only the tasks assigned to you." },
      { role: "textbox", name: "Task title", description: "A short name that says what has to be done." },
      { role: "textbox", name: "Notes", description: "Anything the person who picks the task up should know." },
      { role: "checkbox", name: "Mark as urgent", description: "Turn on to put the task at the top of the list." },
      { role: "button", name: "Add task", description: "Adds the task to the board and clears the title and notes." },
    ].sort(byName));
  });

  test("are reached in reading order with the keyboard, and a checkbox and a switch toggle with Space", async (t) => {
    const { page } = await openBoard(browser, t);
    await control(page, "search").focus();
    const order = [];
    for (let step = 0; step < 6; step += 1) {
      await page.keyboard.press("Tab");
      order.push(await page.evaluate(() => document.activeElement?.dataset.control ?? document.activeElement?.id ?? document.activeElement?.tagName));
    }
    assert.deepEqual(order, ["hide-done", "mine", "title", "notes", "urgent", "add-task"]);
    await control(page, "mine").focus();
    await page.keyboard.press("Space");
    assert.equal(await control(page, "mine").evaluate((box) => box.checked), true);
    await control(page, "hide-done").focus();
    await page.keyboard.press("Space");
    assert.equal(await control(page, "hide-done").evaluate((box) => box.checked), true);
    assert.deepEqual(await page.locator("[data-board='list'] tbody th").allInnerTexts(), ["Write the release notes", "Review the access rules"]);
    assert.match(await hash(page), /hideDone=1/);
  });

  test("show their description in a tooltip when the keyboard reaches them, and Escape dismisses it", async (t) => {
    const { page } = await openBoard(browser, t);
    await control(page, "search").focus();
    const tip = page.locator("fluent-tooltip:popover-open");
    await tip.waitFor();
    assert.equal((await tip.innerText()).trim(), "Lists the tasks whose title contains these words.");
    await page.keyboard.press("Escape");
    await page.locator("fluent-tooltip:popover-open").waitFor({ state: "detached" });
  });

  test("filtering changes the table, remembers the words in the address without a history entry, and an empty result explains itself", async (t) => {
    const { page } = await openBoard(browser, t);
    const entries = await page.evaluate(() => history.length);
    await control(page, "search").focus();
    await page.keyboard.type("tags");
    assert.deepEqual(await page.locator("[data-board='list'] tbody th").allInnerTexts(), ["Archive the old tags"]);
    assert.match(await hash(page), /q=tags/);
    assert.equal(await page.evaluate(() => history.length), entries);
    await page.keyboard.type("zzz");
    assert.equal(await page.locator("[data-board='list'] table").count(), 0);
    const empty = page.locator("[data-board='list'] .ext-empty");
    assert.equal((await empty.locator(".ext-empty-title").innerText()).trim(), "No task matches");
    assert.match(await empty.innerText(), /Clear the search words/);
  });

  test("a table is a table: named, with column headers and row headers", async (t) => {
    const { page } = await openBoard(browser, t);
    const table = page.getByRole("table", { name: "Tasks on the board" });
    assert.deepEqual(await table.getByRole("columnheader").allInnerTexts(), ["Title", "Owner", "Status"]);
    assert.deepEqual(await table.getByRole("rowheader").allInnerTexts(), ["Write the release notes", "Review the access rules", "Archive the old tags", "Rotate the sample secrets"]);
    assert.equal(await table.getByRole("row").count(), 5);
  });
});

describe("a page in both themes", () => {
  for (const scheme of SCHEMES) {
    test(`${scheme}: passes the automated accessibility checks, and its text and control edges are legible`, async (t) => {
      const { page, errors } = await openBoard(browser, t, { scheme });
      assert.deepEqual(await axeViolations(page), []);
      const text = {
        legend: page.locator("legend").first(),
        group: page.locator(".ext-group-text").first(),
        label: page.locator("[data-extension-page] label").first(),
        header: page.locator("thead th").first(),
        cell: page.locator("tbody td").first(),
        rowHeader: page.locator("tbody th").first(),
        summary: page.locator(".ext-page-summary"),
      };
      for (const [name, locator] of Object.entries(text)) {
        assert.ok(await contrastOf(locator) >= 4.5, `${scheme} ${name} text contrast`);
      }
      assert.ok(await contrastOf(control(page, "search").locator(".root"), { use: "border", outside: true }) >= 3, `${scheme} text field edge contrast`);
      await control(page, "search").focus();
      await page.keyboard.press("Tab");
      await page.keyboard.press("Tab");
      assert.equal(await page.evaluate(() => document.activeElement?.dataset.control), "mine");
      assert.ok((await focusRingOf(page)).lowest >= 3, `${scheme} checkbox focus ring contrast`);
      await control(page, "search").focus();
      const tip = page.locator("fluent-tooltip:popover-open");
      await tip.waitFor();
      assert.ok(await contrastOf(tip) >= 4.5, `${scheme} tooltip text contrast`);
      assert.deepEqual(errors, []);
    });
  }

  test("on a narrow window the page does not scroll sideways and the table scrolls inside its own region", async (t) => {
    const { page } = await openBoard(browser, t, { width: 390, height: 800, scheme: "dark" });
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), "no sideways scroll of the page");
    const region = page.getByRole("region", { name: "Tasks on the board" });
    assert.equal(await region.getAttribute("tabindex"), "0", "a scrolling region can be reached with the keyboard");
  });
});
