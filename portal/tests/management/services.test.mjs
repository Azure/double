// Checks the Services page against a real azure-double started with and without --service: what a
// person sees for each running service and why it started, for the integrations, and for each
// service that isn't running with the option that starts it. Set AZURE_DOUBLE to the azure-double
// executable.

import assert from "node:assert/strict";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { axe, tabThrough } from "./a11y.mjs";
import { WAIT, getJson, startInstance } from "./harness.mjs";
import { browserIn, openPage, readTable, settled } from "./pages.mjs";

const executable = process.env.AZURE_DOUBLE;
assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");

// Starts azure-double with `options`, such as ["--service", "key-vault"], and returns its portal
// and the registry report its status gives.
async function started(t, options) {
  const instance = await startInstance(t, options, executable);
  const { status, body } = await getJson(instance.portal, "api/status");
  assert.equal(status, 200);
  const page = await fetch(new URL("services.html", instance.portal));
  assert.equal(page.status, 200, "The portal serves services.html.");
  return { ...instance, report: body.providers };
}

// The table in the section headed `heading`, read as rows keyed by column heading, or null when
// the section shows no table.
async function section(page, heading) {
  const region = page.getByRole("region", { name: heading, exact: true });
  await region.waitFor();
  const table = region.locator("table");
  return {
    region,
    rows: await table.count() === 0 ? null : await readTable(table),
    text: (await region.innerText()).replace(/\s+/g, " ").trim(),
  };
}

test("asked_for_service_shows_why_each_service_runs", async (t) => {
  const { portal, report } = await started(t, ["--service", "key-vault"]);
  const { page } = await openPage(t, portal, "services.html");

  const running = await section(page, "Running services");
  assert.deepEqual(running.rows.map((row) => row.Service), report.running.map((service) => service.name));
  const row = (name) => running.rows.find((entry) => entry.Service === name);
  assert.match(row("key-vault")["Why it started"], /^Asked for/);
  assert.match(row("key-vault")["Why it started"], /--service key-vault/);
  // A selection was made, so the reason doesn't also offer the no-selection reading.
  assert.doesNotMatch(row("key-vault")["Why it started"], /no service was selected/);
  // Key Vault serves its own host and more; the loop below compares every row with the report.
  assert.match(row("key-vault").Hosts, /(^|, )keyVault(, |$)/);
  assert.equal(row("key-vault")["What it does"], "Azure Key Vault secrets, keys and certificates.");
  assert.match(row("directory")["Why it started"], /^Needed by key-vault/);
  assert.match(row("directory")["Why it started"], /key-vault.*needs.*directory/);
  assert.match(row("clock")["Why it started"], /^Platform core/);
  assert.match(row("faults")["Why it started"], /^Platform core/);
  for (const service of report.running) {
    const shown = row(service.name).Hosts;
    assert.equal(shown, service.hosts.length ? service.hosts.join(", ") : "No listener of its own", service.name);
  }
  assert.equal(await page.locator("#page-status").innerText(),
    `${report.running.length} services running, ${report.notStarted.length} not running.`);
});

test("services_not_running_show_the_option_that_starts_each", async (t) => {
  const { portal, endpoints, report } = await started(t, ["--service", "arm"]);
  const context = await browserIn(t);
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(portal).origin });
  const { page } = await openPage(t, portal, "services.html", context);

  const absent = await section(page, "Services not running");
  assert.ok(report.notStarted.some((service) => service.name === "graph"));
  assert.deepEqual(absent.rows.map((row) => [row.Service, row["Option that starts it"].replace(/Copy$/, "").trim()]),
    report.notStarted.map((service) => [service.name, `--service ${service.name}`]));
  assert.ok(!absent.rows.some((row) => row.Service === "arm"));
  assert.match(absent.text, /a request to its management operations, or to its listener when no running service serves that listener, answers 503 ServiceNotStarted\./);
  assert.match(absent.text, /When a running service serves the same listener, a request that no running service handles answers 501 NotImplemented\./);

  // The page's sentence is what the server does. key-vault isn't running, and one of its
  // listeners, resourceManager, is one arm serves, so a vault request there answers 501; no
  // running service serves graph's listener, so a request there answers 503.
  assert.ok(absent.rows.some((row) => row.Service === "key-vault"));
  const answer = async (origin, path) => {
    const response = await fetch(new URL(path, origin));
    return [response.status, (await response.json()).error?.code];
  };
  const vault = "subscriptions/aaaaaaaa-0000-4000-8000-000000000001/resourceGroups/g/providers/Microsoft.KeyVault/vaults/v?api-version=2026-05-15";
  assert.deepEqual(await answer(endpoints.resourceManager, vault), [501, "NotImplemented"]);
  assert.deepEqual(await answer(endpoints.graph, "v1.0/users"), [503, "ServiceNotStarted"]);

  // Each Copy button says what it copies, as its name and as its tooltip.
  for (const service of report.notStarted) {
    const button = absent.region.getByRole("button", { name: `Copy --service ${service.name}`, exact: true });
    assert.match(await button.getAttribute("title"), new RegExp(`^Copy --service ${service.name} `));
  }
  await absent.region.getByRole("button", { name: "Copy --service graph", exact: true }).click();
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), "--service graph");
  assert.equal(await absent.region.getByRole("status").innerText(), "Copied --service graph.");

  // The keyboard reaches a Copy button and Enter copies its option.
  await page.evaluate(() => navigator.clipboard.writeText(""));
  await absent.region.getByRole("button", { name: "Copy --service mail", exact: true }).focus();
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.querySelector("[aria-labelledby=not-started-heading] [role=status]").textContent.includes("mail"));
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), "--service mail");
});

test("a_build_without_integrations_says_so", async (t) => {
  const { portal, report } = await started(t, ["--service", "key-vault"]);
  assert.deepEqual(report.integrations, []);
  const { page } = await openPage(t, portal, "services.html");

  const integrations = await section(page, "Integrations");
  assert.equal(integrations.rows, null);
  assert.match(integrations.text, /No integrations No running service declares an optional integration\./);
});

// No service in this build declares an optional integration, so this test answers the page's status
// request with the real instance's report plus two integrations, one present and one absent, in the
// shape the registry writes.
test("integrations_show_each_consumer_handle_and_provider", async (t) => {
  const { portal, report } = await started(t, ["--service", "mail"]);
  const context = await browserIn(t);
  await context.route("**/api/status", async (route) => {
    const response = await route.fetch();
    const body = await response.json();
    body.providers.integrations = [
      { consumer: "monitor", handle: "mailbox", present: true, provider: "mail" },
      { consumer: "monitor", handle: "secrets", present: false, provider: null },
    ];
    await route.fulfill({ response, json: body });
  });
  const { page } = await openPage(t, portal, "services.html", context);

  const integrations = await section(page, "Integrations");
  assert.deepEqual(integrations.rows, [
    { Service: "monitor", Handle: "mailbox", Status: "Present", "Offered by": "mail" },
    { Service: "monitor", Handle: "secrets", Status: "Absent", "Offered by": "No running service offers it" },
  ]);
  assert.deepEqual((await section(page, "Running services")).rows.map((row) => row.Service),
    report.running.map((service) => service.name));
});

test("with_no_selection_every_service_runs_and_none_is_listed_as_not_running", async (t) => {
  const { portal, report } = await started(t, []);
  const { page } = await openPage(t, portal, "services.html");

  const running = await section(page, "Running services");
  assert.deepEqual(running.rows.map((row) => row.Service), report.running.map((service) => service.name));
  assert.ok(running.rows.length >= 10, running.rows.length);
  for (const service of report.running.filter((entry) => entry.reason === "asked")) {
    assert.match(running.rows.find((row) => row.Service === service.name)["Why it started"], /no service was selected/, service.name);
  }
  const absent = await section(page, "Services not running");
  assert.equal(absent.rows, null);
  assert.match(absent.text, /Every service is running This instance runs every service this build includes\./);
});

test("an_opt_in_listener_shows_its_host_with_or_without_its_option", async (t) => {
  // App Configuration's listener runs only with --app-configuration-port or --app-configuration-origin.
  // The page lists the service's host either way and says that such a host can have no endpoint.
  for (const [options, listening] of [
    [["--service", "app-configuration"], false],
    [["--service", "app-configuration", "--app-configuration-port", "0"], true],
  ]) {
    const { portal, endpoints, report } = await started(t, options);
    assert.equal(Boolean(endpoints.appConfiguration), listening, options.join(" "));
    const declared = report.running.find((service) => service.name === "app-configuration");
    assert.deepEqual(declared.hosts, ["appConfiguration"]);
    const { page } = await openPage(t, portal, "services.html");
    const running = await section(page, "Running services");
    const row = running.rows.find((entry) => entry.Service === "app-configuration");
    assert.match(row["Why it started"], /^Asked for/);
    assert.equal(row.Hosts, "appConfiguration");
    assert.match(running.text, /Some listeners run only when you give their port or origin option, and until then their host has no endpoint\./);
  }
});

test("the_navigation_opens_services_from_every_page", async (t) => {
  const { portal } = await started(t, ["--service", "mail"]);
  const context = await browserIn(t);
  const page = await context.newPage();
  page.setDefaultTimeout(WAIT);
  const navigation = page.getByRole("navigation", { name: "Portal" });
  for (const file of ["index.html", "management.html", "directory.html", "faults.html", "flags.html", "devops.html", "about.html"]) {
    await page.goto(new URL(file, portal).href);
    assert.equal(await navigation.getByRole("link", { name: "Services", exact: true }).getAttribute("href"), "./services.html", file);
  }

  await Promise.all([page.waitForURL(/\/services\.html$/), navigation.getByRole("link", { name: "Services", exact: true }).click()]);
  await settled(page);
  assert.equal(await page.getByRole("heading", { level: 1 }).innerText(), "Services");
  assert.equal(await page.getByRole("link", { name: "Services", exact: true }).getAttribute("aria-current"), "page");
  assert.match(await page.locator("main > p").first().innerText(), /--service/);
  assert.equal(await page.getByRole("note", { name: "Test double" }).count(), 1);
  for (const heading of ["Running services", "Integrations", "Services not running"]) {
    assert.match((await section(page, heading)).text, new RegExp(`^${heading} \\S+`), heading);
  }
});

test("keyboard_and_axe_pass_in_every_theme_and_width", async (t) => {
  const { portal } = await started(t, ["--service", "key-vault"]);
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const context = await browserIn(t, theme);
      await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(portal).origin });
      const problems = [];
      for (const width of [1280, 375]) {
        const { page } = await openPage(t, portal, "services.html", context);
        page.setDefaultTimeout(WAIT);
        await page.setViewportSize({ width, height: 900 });
        const where = `${width}px services.html`;
        problems.push(...await tabThrough(page, theme, where));
        problems.push(...await axe(page, `${theme} ${where}`));
        await page.getByRole("button", { name: "Copy --service graph", exact: true }).click();
        problems.push(...await axe(page, `${theme} ${where} after Copy`));
        const sideways = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
        if (sideways !== 0) problems.push(`${theme} ${where} scrolls sideways by ${sideways}px`);
        // Each table sits in a group named by its caption that the keyboard reaches.
        for (const table of await page.locator("table").all()) {
          const group = await table.evaluate((element) => {
            const holder = element.parentElement;
            return holder.getAttribute("role") === "group" && holder.tabIndex === 0
              ? document.getElementById(holder.getAttribute("aria-labelledby"))?.textContent : null;
          });
          const caption = await table.locator("caption").textContent();
          if (group !== caption) problems.push(`${theme} ${where} ${caption}: no group in the Tab order holds it`);
        }
        await page.close();
      }
      assert.deepEqual(problems, []);
    });
  }
});
