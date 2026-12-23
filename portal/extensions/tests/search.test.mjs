// The portal's search box with search providers installed: after the groups the management API
// answers with, it shows one group for each scope a provider answers, ranked and limited the same
// way, and a provider that fails adds nothing and hides nothing.
//
// Run from the portal folder; portal/browser.mjs chooses the browser:
//   node --test --test-concurrency=1 extensions/tests/search.test.mjs

import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { launch, openPortal } from "./harness.mjs";
import { FINDER, installed } from "./samples.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

// What the management API answers for the query: one service.
const BUILT_IN = [{ kind: "service", name: "Azure Notes", id: "notes", detail: "Other", total: 1 }];
const routes = { "GET /api/management/search": () => [200, BUILT_IN] };

async function search(page, query) {
  await page.getByRole("combobox", { name: "Search this local cloud", exact: true }).fill(query);
  await page.waitForFunction((query) => {
    const shown = document.querySelector("#cloud-search-results");
    return shown && !shown.hidden && shown.dataset.query === query && shown.dataset.providers === "done";
  }, query);
}

// Each group the results show, with its name, and the text and address of each of its options.
function groups(page) {
  return page.getByRole("listbox").evaluate((list) => [...list.querySelectorAll("[role=group]")].map((group) => ({
    name: document.getElementById(group.getAttribute("aria-labelledby")).textContent.trim(),
    options: [...group.querySelectorAll("[role=option]")].map((option) => [option.innerText.replace(/\s+/g, " ").trim(), option.dataset.href]),
  })));
}

const note = (index) => {
  const name = `note-${String(index).padStart(2, "0")}`;
  return [`${name} Sample note`, `#resource?${new URLSearchParams({ id: `/notes/${name}`, type: "Sample.Notes/notes", name })}`];
};

test("a provider's scope shows as a group after the built-in ones, at most eight results, each opening its address", async (t) => {
  const { page, fixture, errors } = await openPortal(browser, t, { descriptor: installed(FINDER), routes });

  await search(page, "note");

  assert.deepEqual(await groups(page), [
    { name: "Services", options: [["Azure Notes Other", "./all-services.html#service-notes"]] },
    { name: "Notes (8 of 10)", options: [1, 2, 3, 4, 5, 6, 7, 8].map(note) },
  ]);
  assert.equal(await page.locator("#cloud-search-status").innerText(), "11 results.");
  assert.ok(fixture.requests.some((request) => request.path === "/api/management/search" && request.search === "?query=note&limit=8"));

  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => new URLSearchParams(location.hash.split("?")[1]).get("name") === "note-01");
  assert.deepEqual(errors, []);
});

test("a provider that fails adds no group and the built-in groups stay", async (t) => {
  const broken = { ...FINDER, search: FINDER.search.filter((scope) => scope.id === "broken") };
  const { page } = await openPortal(browser, t, { descriptor: installed(broken), routes });

  await search(page, "note");

  assert.deepEqual(await groups(page), [{ name: "Services", options: [["Azure Notes Other", "./all-services.html#service-notes"]] }]);
  assert.equal(await page.locator("#cloud-search-status").innerText(), "1 result.");
});
