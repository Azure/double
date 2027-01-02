// Checks the All services page against a real azure-double: every service the build declares,
// grouped by its category as `azure-double service list` lists it, each linking to its own portal
// page where it has one. Set AZURE_DOUBLE to the azure-double executable.

import assert from "node:assert/strict";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { axe, tabThrough } from "./a11y.mjs";
import { PREFIX, WAIT, getJson, startInstance } from "./harness.mjs";
import { browserIn, openPage, readTable, settled } from "./pages.mjs";

const executable = process.env.AZURE_DOUBLE;
assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");

async function started(t, options) {
  const instance = await startInstance(t, options, executable);
  const page = await fetch(new URL("all-services.html", instance.portal));
  assert.equal(page.status, 200, "The portal serves all-services.html.");
  return instance;
}

// What `azure-double service list` answers, the list the page shows.
async function listed(portal) {
  const { status, body } = await getJson(portal, `${PREFIX.slice(1)}/services`);
  assert.equal(status, 200, JSON.stringify(body));
  return body;
}

// The page's category sections in order, each with its heading and its table's rows. The shell's
// Local runtime section has no table.
async function categories(page) {
  const sections = [];
  for (const region of await page.locator("main section:has(table)").all()) {
    const heading = (await region.getByRole("heading", { level: 2 }).innerText()).trim();
    sections.push({ heading, rows: await readTable(region.locator("table")) });
  }
  return sections;
}

test("every_service_appears_under_its_category_as_the_service_list_has_it", async (t) => {
  const { portal } = await started(t, ["--service", "key-vault"]);
  const services = await listed(portal);
  const { page } = await openPage(t, portal, "all-services.html");

  const expected = [];
  for (const service of services) {
    if (expected.at(-1)?.heading !== service.category) expected.push({ heading: service.category, services: [] });
    expected.at(-1).services.push(service);
  }
  const shown = await categories(page);
  assert.deepEqual(shown.map((section) => section.heading), expected.map((group) => group.heading));
  assert.ok(shown.some((section) => section.heading === "Security"));
  assert.ok(shown.some((section) => section.heading === "Identity"));
  for (const [index, group] of expected.entries()) {
    const rows = shown[index].rows;
    assert.deepEqual(rows.map((row) => row.Service), group.services.map((service) => service.title), group.heading);
    for (const [at, service] of group.services.entries()) {
      assert.equal(rows[at]["What it does"], service.summary, service.name);
      if (service.running) assert.equal(rows[at].Status, "Running", service.name);
      else assert.equal(rows[at].Status, `Not running Start with ${service.start}`, service.name);
    }
  }
  const identity = shown.find((section) => section.heading === "Identity").rows;
  assert.equal(identity.find((row) => row.Service === "Microsoft Graph").Status, "Not running Start with --service graph");
  assert.equal(await page.locator("#page-status").innerText(),
    `${services.length} services in ${expected.length} categories. ${services.filter((service) => service.running).length} running.`);
});

// Each link the page shows opens a page that loads: its heading names the page.
test("every_link_the_page_shows_opens_its_page", async (t) => {
  const { portal } = await started(t, []);
  const { page } = await openPage(t, portal, "all-services.html");
  const main = page.locator("main");
  // The Azure DevOps page has no page status to settle on, so each destination counts as loaded when
  // its heading shows.
  const follow = async (name, url, heading) => {
    await page.goto(new URL("all-services.html", portal).href);
    await settled(page);
    await Promise.all([page.waitForURL(url), main.getByRole("link", { name, exact: true }).click()]);
    await page.getByRole("heading", { level: 1, name: heading, exact: true }).waitFor();
  };

  await settled(page);
  const links = await main.locator("table a").evaluateAll((found) =>
    found.map((link) => `${link.textContent} ${link.getAttribute("href")}`));
  assert.deepEqual(links.sort(), ["Azure DevOps ./devops.html", "Fault rules ./faults.html", "Tenants ./directory.html"]);
  await follow("Tenants", /\/directory\.html$/, "Directory");
  await follow("Fault rules", /\/faults\.html$/, "Faults");
  await follow("Azure DevOps", /\/devops\.html$/, "Azure DevOps");
});

// The rail's All services link, clicked on every page, opens the All services page.
test("the_navigation_opens_all_services_from_every_page", async (t) => {
  const { portal } = await started(t, ["--service", "mail"]);
  const context = await browserIn(t);
  const page = await context.newPage();
  page.setDefaultTimeout(WAIT);
  const navigation = page.getByRole("navigation", { name: "Portal" });
  const link = navigation.getByRole("link", { name: "All services", exact: true });
  for (const file of ["index.html", "services.html", "management.html", "directory.html", "faults.html", "flags.html", "devops.html", "about.html"]) {
    await page.goto(new URL(file, portal).href);
    await Promise.all([page.waitForURL(/\/all-services\.html$/), link.click()]);
    await page.getByRole("heading", { level: 1, name: "All services", exact: true }).waitFor();
    await settled(page);
    assert.equal(await link.getAttribute("aria-current"), "page", file);
    assert.match(await page.locator("main > p").first().innerText(), /category/, file);
    assert.equal(await page.getByRole("note", { name: "Test double" }).count(), 1, file);
  }
});

test("keyboard_and_axe_pass_in_every_theme_and_width", async (t) => {
  const { portal } = await started(t, []);
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const context = await browserIn(t, theme);
      const problems = [];
      for (const file of ["all-services.html"]) {
        for (const width of [1280, 375]) {
          const { page } = await openPage(t, portal, file, context);
          await page.setViewportSize({ width, height: 900 });
          const where = `${width}px ${file}`;
          problems.push(...await tabThrough(page, theme, where));
          problems.push(...await axe(page, `${theme} ${where}`));
          const sideways = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
          if (sideways !== 0) problems.push(`${theme} ${where} scrolls sideways by ${sideways}px`);
          await page.close();
        }
      }
      assert.deepEqual(problems, []);
    });
  }
});
