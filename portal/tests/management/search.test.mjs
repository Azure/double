// Checks the search box at the top of every portal page against a real azure-double: what it finds
// is what `azure-double resource search` answers, in the order it answers, grouped into services,
// resource types, resources, resource groups, subscriptions, users, groups and applications; the arrow keys move through the results, Enter opens one and Escape
// closes them. Set AZURE_DOUBLE to the azure-double executable.

import assert from "node:assert/strict";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { axe, tabThrough } from "./a11y.mjs";
import { PREFIX, WAIT, startInstance } from "./harness.mjs";
import { browserIn, openPage, settled } from "./pages.mjs";
import { CLIENT, SUBSCRIPTIONS, TENANT, USER, VAULTS, removeSubscription, seedVaults } from "./vaults.mjs";

const executable = process.env.AZURE_DOUBLE;
assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");

const LABEL = "Search this local cloud";
const FILES = ["index.html", "all-services.html", "services.html", "management.html", "directory.html", "faults.html", "flags.html", "devops.html", "about.html"];

const box = (page) => page.getByRole("banner").getByRole("combobox", { name: LABEL, exact: true });

// Types `query` into the search box and waits for what it shows: the results or the empty state.
async function search(page, query) {
  await box(page).fill(query);
  await page.waitForFunction((query) => {
    const shown = document.querySelector("#cloud-search-results");
    return shown && !shown.hidden && shown.dataset.query === query;
  }, query);
}

// Each group the results show, with its name and the text of each of its options.
function groups(page) {
  return page.getByRole("listbox").evaluate((list) => [...list.querySelectorAll("[role=group]")].map((group) => ({
    name: document.getElementById(group.getAttribute("aria-labelledby")).textContent.trim(),
    options: [...group.querySelectorAll("[role=option]")].map((option) => option.innerText.replace(/\s+/g, " ").trim()),
  })));
}

const active = (page) => page.evaluate(() => {
  const input = document.querySelector("header [role=combobox]");
  const option = document.getElementById(input.getAttribute("aria-activedescendant") ?? "");
  return option ? { text: option.innerText.replace(/\s+/g, " ").trim(), selected: option.getAttribute("aria-selected") } : null;
});

test("the_search_box_is_at_the_top_of_every_page", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const context = await browserIn(t);
  const page = await context.newPage();
  page.setDefaultTimeout(WAIT);
  for (const file of FILES) {
    await page.goto(new URL(file, portal).href);
    const input = box(page);
    assert.equal(await input.count(), 1, file);
    assert.equal(await input.getAttribute("aria-expanded"), "false", file);
    assert.match(await input.getAttribute("title") ?? "", /services, resource types, resources, resource groups, subscriptions, users, groups, and applications/, file);
    assert.equal(await page.getByRole("search").count(), 1, file);
  }
});

test("typing_shows_the_services_types_and_resources_it_finds_in_groups", async (t) => {
  const { portal, endpoints } = await startInstance(t, [], executable);
  await seedVaults(endpoints);
  const { page, sent } = await openPage(t, portal, "all-services.html");

  await search(page, "vault");

  assert.equal(await box(page).getAttribute("aria-expanded"), "true");
  assert.deepEqual(await groups(page), [
    { name: "Services", options: ["Azure Key Vault Security"] },
    { name: "Resource types", options: [`${VAULTS} Azure Key Vault`] },
    { name: "Resources", options: [`vault-1 ${VAULTS}`, `vault-2 ${VAULTS}`] },
  ]);
  assert.equal(await page.locator("#cloud-search-status").innerText(), "4 results.");
  // The box reads the same operation the command line runs.
  const requests = (await sent()).map((request) => `${request.method} ${request.path}`);
  assert.ok(requests.includes(`GET ${PREFIX}/search?query=vault&limit=8`), requests.join("\n"));
  // The box names the list of results it controls.
  const controls = await box(page).getAttribute("aria-controls");
  assert.equal(await page.locator(`[id="${controls}"]`).getAttribute("role"), "listbox");
});

test("a_group_with_more_matches_than_it_shows_says_how_many_it_holds", async (t) => {
  const { portal, endpoints } = await startInstance(t, [], executable);
  await seedVaults(endpoints);
  const { page } = await openPage(t, portal, "all-services.html");

  // One letter matches more services than a group shows.
  await search(page, "a");

  const shown = await groups(page);
  assert.ok(shown.every((group) => group.options.length <= 8), JSON.stringify(shown));
  const services = shown.find((group) => group.name.startsWith("Services"));
  assert.match(services.name, /^Services \(8 of \d+\)$/);
});

test("the_arrow_keys_move_through_the_results_and_enter_opens_one", async (t) => {
  const { portal, endpoints } = await startInstance(t, [], executable);
  await seedVaults(endpoints);
  const { page } = await openPage(t, portal, "all-services.html");

  await search(page, "vault");
  assert.equal(await active(page), null);
  await page.keyboard.press("ArrowDown");
  assert.deepEqual(await active(page), { text: "Azure Key Vault Security", selected: "true" });
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  assert.deepEqual(await active(page), { text: `vault-2 ${VAULTS}`, selected: "true" });
  await page.keyboard.press("ArrowDown");
  assert.deepEqual(await active(page), { text: "Azure Key Vault Security", selected: "true" });
  await page.keyboard.press("ArrowUp");
  assert.deepEqual(await active(page), { text: `vault-2 ${VAULTS}`, selected: "true" });
  assert.equal(await page.getByRole("option", { selected: true }).count(), 1);

  await Promise.all([page.waitForURL(/all-services\.html\?type=Microsoft\.KeyVault%2Fvaults$/), page.keyboard.press("Enter")]);
  await settled(page);
  await page.getByRole("region", { name: `${VAULTS} resources`, exact: true }).waitFor();

  await search(page, "tenants");
  await page.keyboard.press("ArrowDown");
  await Promise.all([page.waitForURL(/\/directory\.html$/), page.keyboard.press("Enter")]);
  await page.getByRole("heading", { level: 1, name: "Directory", exact: true }).waitFor();
});

test("a_click_opens_a_service_on_the_all_services_page", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const { page } = await openPage(t, portal, "services.html");

  await search(page, "Key Vault");
  await Promise.all([page.waitForURL(/\/all-services\.html#service-key-vault$/),
    page.getByRole("option", { name: /Azure Key Vault/ }).click()]);
  await settled(page);
  assert.equal(await page.locator("#service-key-vault").innerText(), "Azure Key Vault");
});

test("escape_closes_the_results_then_clears_the_box", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const { page } = await openPage(t, portal, "all-services.html");

  await search(page, "mail");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Escape");
  assert.equal(await box(page).getAttribute("aria-expanded"), "false");
  assert.equal(await box(page).getAttribute("aria-activedescendant"), null);
  assert.equal(await page.locator("#cloud-search-results").isVisible(), false);
  assert.equal(await box(page).inputValue(), "mail");
  await page.keyboard.press("Escape");
  assert.equal(await box(page).inputValue(), "");
  assert.deepEqual(await page.evaluate(() => document.activeElement.getAttribute("role")), "combobox");
});

test("a_search_with_no_match_says_so", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const { page } = await openPage(t, portal, "all-services.html");

  await search(page, "no-such-thing");

  assert.equal(await page.getByRole("listbox").count(), 0);
  assert.match((await page.locator("#cloud-search-results").innerText()).replace(/\s+/g, " "),
    /No results for "no-such-thing"\. Search matches the names and IDs of services, resource types, resources, resource groups, subscriptions, users, groups, and applications\./);
  assert.equal(await page.locator("#cloud-search-status").innerText(), "No results.");
});

test("a_vault_in_a_removed_subscription_isnt_found", async (t) => {
  const { portal, endpoints } = await startInstance(t, [], executable);
  await seedVaults(endpoints);
  await removeSubscription(portal, SUBSCRIPTIONS[1]);
  const { page } = await openPage(t, portal, "all-services.html");

  await search(page, "vault-");

  assert.deepEqual(await groups(page), [{ name: "Resources", options: [`vault-1 ${VAULTS}`] }]);
});

test("the_box_finds_resource_groups_subscriptions_users_groups_and_applications", async (t) => {
  const { portal, endpoints } = await startInstance(t, [], executable);
  await seedVaults(endpoints);
  const { page } = await openPage(t, portal, "all-services.html");

  await search(page, "synthetic");

  assert.deepEqual(await groups(page), [
    { name: "Subscriptions", options: ["Synthetic Subscription 1 Synthetic Tenant", "Synthetic Subscription 2 Synthetic Tenant"] },
    { name: "Users", options: ["Synthetic User synthetic.user@synthetic.example"] },
    { name: "Groups", options: ["Synthetic Group Synthetic Tenant"] },
    { name: "Applications", options: [`Synthetic Application ${CLIENT}`] },
  ]);
  assert.equal(await page.locator("#cloud-search-status").innerText(), "5 results.");

  // A resource group's name is in the IDs of the resources in it, which rank after it would by name.
  await search(page, "group-");
  assert.deepEqual(await groups(page), [
    { name: "Resources", options: [`vault-1 ${VAULTS}`, `vault-2 ${VAULTS}`] },
    { name: "Resource groups", options: ["group-1 Synthetic Subscription 1", "group-2 Synthetic Subscription 2"] },
  ]);
  // No result shows the user's password or the application's client secret.
  assert.doesNotMatch(await page.locator("#cloud-search-results").innerText(), /Synthetic-Pass-1|synthetic-client-secret/);
});

test("enter_opens_a_directory_object_or_a_resource_groups_subscription_on_the_directory_page", async (t) => {
  const { portal, endpoints } = await startInstance(t, [], executable);
  await seedVaults(endpoints);
  const { page } = await openPage(t, portal, "all-services.html");

  await search(page, "Synthetic User");
  await page.keyboard.press("ArrowDown");
  assert.deepEqual(await active(page), { text: "Synthetic User synthetic.user@synthetic.example", selected: "true" });
  await Promise.all([page.waitForURL(new RegExp(`/directory\\.html\\?tenant=${TENANT}&collection=users&id=${USER}$`)), page.keyboard.press("Enter")]);
  await page.getByRole("region", { name: "Edit Synthetic User", exact: true }).waitFor();

  // A resource group opens the subscription that holds it, where the Directory page shows it.
  await search(page, "group-1");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  assert.deepEqual(await active(page), { text: "group-1 Synthetic Subscription 1", selected: "true" });
  await Promise.all([page.waitForURL(new RegExp(`/directory\\.html\\?tenant=${TENANT}&collection=subscriptions&id=${SUBSCRIPTIONS[0]}$`)),
    page.keyboard.press("Enter")]);
  await page.getByRole("region", { name: "Edit Synthetic Subscription 1", exact: true }).waitFor();

  // A subscription opens its own entry.
  await search(page, "Synthetic Subscription 2");
  await page.keyboard.press("ArrowDown");
  await Promise.all([page.waitForURL(new RegExp(`/directory\\.html\\?tenant=${TENANT}&collection=subscriptions&id=${SUBSCRIPTIONS[1]}$`)),
    page.keyboard.press("Enter")]);
  await page.getByRole("region", { name: "Edit Synthetic Subscription 2", exact: true }).waitFor();
});

test("keyboard_and_axe_pass_with_the_results_open_in_every_theme_and_width", async (t) => {  const { portal, endpoints } = await startInstance(t, [], executable);
  await seedVaults(endpoints);
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const context = await browserIn(t, theme);
      const problems = [];
      for (const width of [1280, 375]) {
        const { page } = await openPage(t, portal, "all-services.html", context);
        await page.setViewportSize({ width, height: 900 });
        const where = `${theme} ${width}px`;
        problems.push(...await tabThrough(page, theme, `${width}px all-services.html`));
        await search(page, "vault");
        await page.keyboard.press("ArrowDown");
        problems.push(...await axe(page, `${where} results`));
        const sideways = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
        if (sideways !== 0) problems.push(`${where} scrolls sideways by ${sideways}px`);
        const option = page.getByRole("option", { selected: true });
        const marked = await option.evaluate((element) => {
          const style = getComputedStyle(element);
          const plain = getComputedStyle(element.parentElement.querySelector("[role=option][aria-selected=false]") ?? element.parentElement);
          return style.backgroundColor !== plain.backgroundColor || style.outlineStyle !== "none";
        });
        if (!marked) problems.push(`${where}: the active result looks like the others`);
        await search(page, "no-such-thing");
        problems.push(...await axe(page, `${where} no results`));
        await page.close();
      }
      assert.deepEqual(problems, []);
    });
  }
});

// Answers the box's searches in the browser with `reply(route, query)`, so a test decides what the
// management API says and when it says it. Returns the queries asked, in order.
async function answer(page, reply) {
  const asked = [];
  await page.route((url) => url.pathname.endsWith(`${PREFIX}/search`), async (route) => {
    const query = new URL(route.request().url()).searchParams.get("query");
    asked.push(query);
    await reply(route, query);
  });
  return asked;
}

const vault = (name, total) => ({
  kind: "resource", name, total, detail: VAULTS,
  id: `/subscriptions/${SUBSCRIPTIONS[0]}/resourceGroups/sample-group/providers/${VAULTS}/${name}`,
});

test("the_box_asks_once_150_ms_after_the_last_keystroke", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const { page } = await openPage(t, portal, "all-services.html");
  const asked = await answer(page, (route) => route.fulfill({ json: [] }));
  await page.evaluate(() => {
    window.searchesSent = [];
    const real = window.fetch;
    window.fetch = (input, init) => {
      if (String(input).includes("/search?")) window.searchesSent.push(performance.now());
      return real(input, init);
    };
  });

  // Each keystroke comes 40 ms after the one before, sooner than the box waits.
  const typed = await page.evaluate(async () => {
    const input = document.querySelector("#cloud-search");
    let last = 0;
    for (const value of ["v", "va", "vau", "vaul", "vault"]) {
      input.value = value;
      input.dispatchEvent(new Event("input"));
      last = performance.now();
      await new Promise((done) => setTimeout(done, 40));
    }
    return last;
  });
  await page.waitForFunction(() => document.querySelector("#cloud-search-results").dataset.query === "vault");

  assert.deepEqual(asked, ["vault"]);
  const sentAt = await page.evaluate(() => window.searchesSent);
  assert.equal(sentAt.length, 1);
  assert.ok(sentAt[0] - typed >= 150, `asked ${sentAt[0] - typed} ms after the last keystroke`);
});

test("a_reply_to_a_query_a_newer_one_replaced_is_ignored", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const { page } = await openPage(t, portal, "all-services.html");
  let release;
  const held = new Promise((done) => { release = done; });
  await answer(page, async (route, query) => {
    if (query === "first") await held;
    await route.fulfill({ json: [vault(`${query}-vault`, 1)] });
  });

  const first = page.waitForRequest((request) => request.url().includes("query=first"));
  await box(page).fill("first");
  await first;
  await search(page, "second");
  const late = page.waitForEvent("requestfinished", (request) => request.url().includes("query=first"));
  release();
  await late;
  // Lets the page handle the late reply before the check.
  await page.evaluate(() => new Promise((done) => setTimeout(done, 100)));

  assert.equal(await page.locator("#cloud-search-results").getAttribute("data-query"), "second");
  assert.deepEqual(await groups(page), [{ name: "Resources", options: [`second-vault ${VAULTS}`] }]);
});

test("a_search_the_api_refuses_says_it_couldnt_search", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const { page } = await openPage(t, portal, "all-services.html");
  await answer(page, (route) => route.fulfill({ status: 500, json: { error: { code: "InternalError", message: "The search failed." } } }));

  await search(page, "vault");

  assert.equal(await page.getByRole("listbox").count(), 0);
  assert.equal((await page.locator("#cloud-search-results").innerText()).trim(), "Couldn't search. InternalError: The search failed.");
  assert.equal(await page.locator("#cloud-search-status").innerText(), "Couldn't search.");
  assert.equal(await box(page).getAttribute("aria-expanded"), "false");
});

test("the_box_shows_the_results_in_the_order_the_api_ranks_them", async (t) => {
  const { portal } = await startInstance(t, ["--service", "mail"], executable);
  const { page } = await openPage(t, portal, "all-services.html");
  await answer(page, (route) => route.fulfill({ json: [vault("vault", 3), vault("vault-z", 3), vault("a-vault", 3)] }));

  await search(page, "vault");

  assert.deepEqual(await groups(page), [{ name: "Resources", options: [`vault ${VAULTS}`, `vault-z ${VAULTS}`, `a-vault ${VAULTS}`] }]);
});
