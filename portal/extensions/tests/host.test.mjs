// Behavior of the portal's extension host in a real browser: what a person sees and can do when
// providers are installed, when they are not, and when one fails. Each test opens the built portal
// pages from the fixture server, with the host's one script added, and drives them with the
// keyboard and pointer the way a person would.
//
// Run with PORTAL_BROWSER set to a Chromium-based browser's executable, from the portal folder:
//   node --test --test-concurrency=1 extensions/tests/host.test.mjs

import assert from "node:assert/strict";
import { after, before, describe, test } from "node:test";
import { SCHEMES, WAIT, accessibleNodes, axeViolations, contrastOf, focusRingOf, launch, openPortal } from "./harness.mjs";
import { OTHER, PROBE, SAMPLE, STALL, STORAGE, VAULT, installed } from "./samples.mjs";

let browser;
before(async () => { browser = await launch(); });
after(async () => { await browser?.close(); });

const log = (page) => page.evaluate(() => globalThis.__extensionLog ?? []);
const askedFor = (fixture, prefix) => fixture.requests.filter((request) => request.path.startsWith(prefix));
const tabNames = (page) => page.locator("fluent-tab").allInnerTexts();
const waitUntil = (page, expression, argument) => page.waitForFunction(expression, argument, { timeout: WAIT });

async function openResource(page, resource) {
  await page.evaluate((target) => window.portalExtensions.openResource(target), resource);
  await waitUntil(page, () => document.querySelector("fluent-drawer[data-surface=resource]")?.dialog?.open === true);
  await page.locator("fluent-tab").first().waitFor();
}

describe("with no provider installed", () => {
  test("the header carries no extension controls and nothing of a provider is requested", async (t) => {
    const { page, fixture, errors } = await openPortal(browser, t);
    assert.equal(await page.locator("header .ext-header-tools").count(), 0);
    assert.equal(await page.locator("header fluent-button").count(), 0);
    assert.equal(await page.locator("header [data-extension-slot]").count(), 0);
    assert.deepEqual(askedFor(fixture, "/extensions/sample"), []);
    assert.deepEqual(askedFor(fixture, "/extensions/other"), []);
    assert.deepEqual(errors, []);
  });

  test("the portal still renders when the server offers no descriptor route", async (t) => {
    const { page } = await openPortal(browser, t, { routes: { "GET /api/portal/extensions": () => [404, { error: "not found" }] } });
    await page.getByRole("navigation", { name: "Home" }).waitFor();
    assert.equal(await page.locator("header .ext-header-tools").count(), 0);
    assert.deepEqual(await page.evaluate(() => window.portalExtensions.registry.headerActions), []);
  });
});

describe("with a provider installed", () => {
  test("its header action appears in the header, mounted once, named for a screen reader", async (t) => {
    const { page, context } = await openPortal(browser, t, { descriptor: installed(SAMPLE) });
    assert.equal(await page.locator("header [data-extension-slot='sample/inbox'] fluent-button").count(), 1);
    assert.equal((await log(page)).filter((line) => line === "mount header sample").length, 1);
    assert.ok((await accessibleNodes(page, context)).includes("button: Inbox"));
  });

  test("the action is reached by keyboard after the portal's own links and works with Enter and Space", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE) });
    const focused = () => page.evaluate(() => document.activeElement?.closest("[data-extension-slot]")?.dataset.extensionSlot ?? document.activeElement?.textContent?.trim());
    await page.keyboard.press("Tab");
    assert.match(await focused(), /Skip to content/);
    await page.keyboard.press("Tab");
    assert.equal(await focused(), "Azure Double");
    await page.keyboard.press("Tab");
    assert.equal(await focused(), "sample/inbox");
    await page.keyboard.press("Enter");
    await waitUntil(page, () => document.querySelector("[data-extension-slot='sample/inbox']").dataset.clicks === "1");
    await page.keyboard.press("Space");
    await waitUntil(page, () => document.querySelector("[data-extension-slot='sample/inbox']").dataset.clicks === "2");
    await waitUntil(page, () => document.getElementById("ext-live").textContent === "Inbox clicked 2");
  });

  test("an action whose module cannot load is shown as unavailable and the page keeps working", async (t) => {
    const broken = { ...SAMPLE, headerAction: { id: "inbox", label: "Inbox", module: "./extensions/sample/missing.js" } };
    const { page } = await openPortal(browser, t, { descriptor: installed(broken) });
    const slot = page.locator("[data-extension-slot='sample/inbox']");
    assert.equal(await slot.getAttribute("role"), "status");
    assert.equal((await slot.innerText()).trim(), "Inbox is unavailable");
    await page.getByRole("navigation", { name: "Home" }).waitFor();
  });

  test("a declaration whose module lies outside the provider's folder is refused and loads nothing", async (t) => {
    const outside = { ...SAMPLE, headerAction: { id: "inbox", label: "Inbox", module: "./extensions/other/access.js" } };
    const { page, fixture } = await openPortal(browser, t, { descriptor: installed(outside) });
    assert.equal(await page.locator("header [data-extension-slot]").count(), 0);
    assert.deepEqual(askedFor(fixture, "/extensions/other"), []);
    const problems = await page.evaluate(() => window.portalExtensions.registry.problems);
    assert.equal(problems.length, 1);
    assert.match(problems[0], /sample/);
    assert.equal((await page.evaluate(() => window.portalExtensions.registry.blades)).length, 2, "the provider's other parts still apply");
  });

  test("a module reaches the portal's own /api/ paths and nothing else", async (t) => {
    const { page, fixture } = await openPortal(browser, t, {
      descriptor: installed(PROBE),
      routes: { "GET /api/ok": () => [200, { ok: true, from: "the portal's api" }] },
    });
    await page.locator("header [data-extension-slot='probe/probe']").waitFor();
    const refused = ["/api/../secret", "/api/%2e%2e/secret", "/api/..\\secret", "/secret", "//evil.example/api/x", "https://evil.example/api/x"];
    const outcomes = await page.evaluate(async (paths) => {
      const reached = await globalThis.__probe.api.fetch("/api/ok");
      const tried = { allowed: { status: reached.status, body: await reached.json() } };
      for (const path of [...paths, 42]) {
        try { await globalThis.__probe.api.fetch(path); tried[String(path)] = "reached"; } catch { tried[String(path)] = "refused"; }
      }
      return tried;
    }, refused);
    assert.deepEqual(outcomes, {
      allowed: { status: 200, body: { ok: true, from: "the portal's api" } },
      ...Object.fromEntries([...refused, "42"].map((path) => [path, "refused"])),
    });
    const asked = fixture.requests.map((request) => request.path);
    assert.deepEqual(asked.filter((path) => path === "/api/ok"), ["/api/ok"]);
    assert.ok(!asked.some((path) => path.includes("secret") || path.includes("evil")), `a refused path reached the server: ${asked}`);
  });
});

describe("a header action that never finishes mounting", () => {
  test("stops no other action, no resource panel and not the host's API", async (t) => {
    const { page, errors } = await openPortal(browser, t, { descriptor: installed(STALL, SAMPLE, OTHER), wait: "started" });
    assert.equal(await page.evaluate(() => typeof window.portalExtensions.openResource), "function", "the host publishes openResource");
    assert.equal(await page.evaluate(() => window.portalExtensions.registry.headerActions.length), 2, "the host publishes its registry");
    await page.locator("header [data-extension-slot='sample/inbox'] fluent-button").waitFor();
    await openResource(page, VAULT);
    assert.deepEqual(await tabNames(page), ["Tags", "Access", "Rules"]);
    await page.locator("[data-blade='tags']").waitFor();
    const settled = await page.evaluate(() => Promise.race([
      window.portalExtensions.ready.then(() => "settled"),
      new Promise((done) => setTimeout(done, 300, "pending")),
    ]));
    assert.equal(settled, "pending", "`ready` waits for the stalled action, and nothing else does");
    assert.deepEqual(errors, []);
  });

  test("opens a resource from the address while the action is still mounting", async (t) => {
    const hash = `#resource?${new URLSearchParams({ id: VAULT.id, type: VAULT.type, name: VAULT.name })}`;
    const { page } = await openPortal(browser, t, { descriptor: installed(STALL, SAMPLE), path: `index.html${hash}`, wait: "started" });
    await waitUntil(page, () => document.querySelector("fluent-drawer[data-surface=resource]")?.dialog?.open === true);
    await page.locator("[data-blade='tags']").waitFor();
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

  test("a module cannot listen to or clear the portal's own route", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(PROBE) });
    await page.evaluate(() => window.portalExtensions.ready);
    const tried = await page.evaluate(() => {
      const outcome = (act) => { try { act(); return "allowed"; } catch (error) { return error.message; } };
      const { routes } = globalThis.__probe;
      return {
        listenResource: outcome(() => routes.listen("resource", () => {})),
        clearResource: outcome(() => routes.clear("resource")),
        own: outcome(() => routes.listen("probe", () => {})),
      };
    });
    assert.deepEqual(tried, {
      listenResource: "The route resource is the portal's own.",
      clearResource: "The route resource is the portal's own.",
      own: "allowed",
    });
  });
});

describe("a provider the server refused", () => {
  const problem = "mail: the module \"inbox.css\" must be a script that ends in `.js` or `.mjs`";
  const refused = [{ provider: "mail", problem }];
  const mainOrder = (page) => page.evaluate(() => [...document.querySelector("main").children].slice(0, 2)
    .map((element) => element.getAttribute("aria-label") ?? element.dataset.extensionNotice));

  test("is explained in a notice under the test-double notice, and the other providers keep working", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: { extensions: [SAMPLE, OTHER], refused } });
    const notice = page.locator("[data-extension-notice='refused']");
    await notice.waitFor();
    const words = await notice.innerText();
    assert.match(words, /1 service could not add to the portal/);
    assert.ok(words.includes("mail"), "the notice names the provider");
    assert.ok(words.includes(problem), "the notice gives the problem");
    assert.ok(!words.includes("mail: mail"), "the provider's name is not repeated");
    assert.match(words, /The other services and the portal are not affected/);
    assert.deepEqual(await mainOrder(page), ["Test double", "refused"]);
    assert.equal(await page.getByRole("note", { name: "Test double" }).isVisible(), true, "the test-double notice stays visible");
    assert.equal(await page.locator("header [data-extension-slot='sample/inbox'] fluent-button").count(), 1);
    assert.equal(await page.evaluate(() => window.portalExtensions.registry.refused.length), 1);
  });

  test("counts and names each refused provider", async (t) => {
    const two = [...refused, { provider: "tasks", problem: "tasks: the id \"Bad Id\" must be a lowercase word" }];
    const { page } = await openPortal(browser, t, { descriptor: { extensions: [], refused: two } });
    const notice = page.locator("[data-extension-notice='refused']");
    await notice.waitFor();
    assert.match(await notice.innerText(), /2 services could not add to the portal/);
    assert.equal(await notice.locator("li").count(), 2);
  });

  test("shows the provider's words as text, never as markup", async (t) => {
    const hostile = [{ provider: "<img src=x onerror=\"globalThis.__ran = true\">", problem: "<b>bold</b> & <script>globalThis.__ran = true</script>" }];
    const { page } = await openPortal(browser, t, { descriptor: { extensions: [], refused: hostile } });
    const notice = page.locator("[data-extension-notice='refused']");
    await notice.waitFor();
    assert.equal(await notice.locator("img, b, script").count(), 0);
    assert.ok((await notice.innerText()).includes("<b>bold</b> & <script>"));
    assert.equal(await page.evaluate(() => globalThis.__ran), undefined);
  });

  test("is not shown when the server refused nothing, or does not say", async (t) => {
    for (const descriptor of [{ extensions: [SAMPLE], refused: [] }, { extensions: [SAMPLE] }]) {
      const { page } = await openPortal(browser, t, { descriptor });
      assert.equal(await page.locator("[data-extension-notice]").count(), 0);
    }
  });
});

describe("a provider that is not installed", () => {
  test("contributes no tab, no header action and no request", async (t) => {
    const { page, fixture } = await openPortal(browser, t, { descriptor: installed(OTHER) });
    assert.equal(await page.locator("header [data-extension-slot]").count(), 0);
    await openResource(page, VAULT);
    assert.deepEqual(await tabNames(page), ["Access"]);
    assert.deepEqual(askedFor(fixture, "/extensions/sample"), []);
    assert.ok(!(await log(page)).some((line) => line.includes("sample")));
  });

  test("appears once it is installed, with the same portal and the same resource", async (t) => {
    const without = await openPortal(browser, t, { descriptor: installed(OTHER) });
    await openResource(without.page, VAULT);
    const tabsWithout = await tabNames(without.page);
    const withSample = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    await openResource(withSample.page, VAULT);
    const tabsWith = await tabNames(withSample.page);
    assert.deepEqual(tabsWithout, ["Access"]);
    assert.deepEqual(tabsWith, ["Tags", "Access", "Rules"]);
    assert.equal(await withSample.page.locator("header [data-extension-slot='sample/inbox']").count(), 1);
  });
});

describe("the resource panel", () => {
  test("lists tabs that apply to every resource first, then the tabs for the resource's own type", async (t) => {
    const { page, context } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    await openResource(page, VAULT);
    assert.deepEqual(await tabNames(page), ["Tags", "Access", "Rules"]);
    const nodes = await accessibleNodes(page, context);
    assert.ok(nodes.includes("dialog: contoso-vault"));
    assert.ok(nodes.includes("tablist: Views of contoso-vault"));
    assert.ok(nodes.includes("tabpanel: Tags"));
    const storage = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    await openResource(storage.page, STORAGE);
    assert.deepEqual(await tabNames(storage.page), ["Tags", "Access"]);
  });

  test("names the panel for the resource it shows, each time it opens or changes resource", async (t) => {
    const { page, context } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    const dialogNames = async () => (await accessibleNodes(page, context)).filter((node) => node.startsWith("dialog:"));
    await openResource(page, VAULT);
    assert.deepEqual(await dialogNames(), ["dialog: contoso-vault"]);
    await page.evaluate((target) => window.portalExtensions.openResource(target), STORAGE);
    await page.getByRole("heading", { name: "storage1" }).waitFor();
    assert.deepEqual(await dialogNames(), ["dialog: storage1"], "the panel shown for another resource carries that resource's name");
    await page.keyboard.press("Escape");
    await waitUntil(page, () => document.querySelector("fluent-drawer[data-surface=resource]")?.dialog?.open === false);
    await page.evaluate((target) => window.portalExtensions.openResource(target), VAULT);
    await page.getByRole("heading", { name: "contoso-vault" }).waitFor();
    assert.deepEqual(await dialogNames(), ["dialog: contoso-vault"], "the panel reopened for the first resource carries its name again");
  });

  test("mounts the selected tab's blade and removes the previous one when the tab changes", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    await openResource(page, VAULT);
    await page.locator("[data-blade='tags']").waitFor();
    assert.equal((await page.locator("[data-blade='tags']").innerText()).trim(), "Tags of contoso-vault (Microsoft.KeyVault/vaults)");
    await page.locator("fluent-tab", { hasText: "Rules" }).click();
    await page.locator("[data-blade='rules']").waitFor();
    assert.equal(await page.locator("[data-blade='tags']").count(), 0);
    const entries = await log(page);
    assert.ok(entries.includes("dispose blade sample/tags"));
    assert.ok(entries.includes("mount blade sample/rules for contoso-vault"));
    assert.equal((await page.locator(".ext-blade-summary").innerText()).trim(), "Access rules for key vaults.");
  });

  test("moves between tabs with the arrow keys and opens one with Enter", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    await openResource(page, VAULT);
    const focusedTab = () => page.evaluate(() => document.activeElement?.textContent?.trim());
    await page.locator("fluent-tab", { hasText: "Tags" }).focus();
    await page.keyboard.press("ArrowRight");
    assert.equal(await focusedTab(), "Access");
    await page.keyboard.press("ArrowRight");
    assert.equal(await focusedTab(), "Rules");
    await page.keyboard.press("Enter");
    await page.locator("[data-blade='rules']").waitFor();
    await page.keyboard.press("ArrowLeft");
    assert.equal(await focusedTab(), "Access");
  });

  test("explains itself when no installed service adds a view for the resource's type", async (t) => {
    const typedOnly = { ...SAMPLE, blades: [SAMPLE.blades[1]] };
    const { page } = await openPortal(browser, t, { descriptor: installed(typedOnly) });
    await page.evaluate((target) => window.portalExtensions.openResource(target), STORAGE);
    await page.getByText("No installed service adds a view for this resource type").waitFor();
    assert.equal(await page.locator("fluent-tab").count(), 0);
    await page.getByText("Install a service that manages this type of resource, and its tabs appear here.").waitFor();
  });

  test("opens from code and from the address, and the address names the selected tab", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    await openResource(page, VAULT);
    assert.match(await page.evaluate(() => location.hash), /^#resource\?/);
    await page.locator("fluent-tab", { hasText: "Rules" }).click();
    await waitUntil(page, () => new URLSearchParams(location.hash.split("?")[1]).get("blade") === "sample/rules");
    const hash = await page.evaluate(() => location.hash);
    const again = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER), path: `index.html${hash}` });
    await waitUntil(again.page, () => document.querySelector("fluent-drawer[data-surface=resource]")?.dialog?.open === true);
    await again.page.locator("[data-blade='rules']").waitFor();
    assert.equal(await again.page.locator("fluent-tab[aria-selected='true']").innerText(), "Rules");
  });

  test("a resource address with no id closes the panel and leaves the previous resource out of sight", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    for (const hash of ["#resource?type=Microsoft.Storage%2FstorageAccounts&name=storage1", "#resource?id=", "#resource"]) {
      await openResource(page, VAULT);
      await page.locator("[data-blade='tags']").waitFor();
      await page.evaluate((next) => { location.hash = next; }, hash);
      await waitUntil(page, () => document.querySelector("fluent-drawer[data-surface=resource]").dialog.open === false);
      // The panel slides away, so "out of sight" is awaited rather than read at once.
      await page.getByRole("heading", { name: "contoso-vault" }).waitFor({ state: "hidden", timeout: 3000 });
      await page.locator("[data-blade='tags']").waitFor({ state: "hidden", timeout: 3000 });
      assert.equal(await page.evaluate(() => location.hash), "", `${hash} stayed in the address`);
    }
    assert.equal((await log(page)).filter((line) => line === "dispose blade sample/tags").length, 3, "each closing removed the tab");
    await openResource(page, STORAGE);
    assert.equal(await page.getByRole("heading", { name: "storage1" }).isVisible(), true, "the panel opens again for a resource that has an id");
  });

  test("an address that names no resource opens nothing and is cleared", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER), path: "index.html#resource?name=orphan" });
    assert.equal(await page.locator("fluent-drawer[data-surface=resource]").count(), 0);
    assert.equal(await page.evaluate(() => location.hash), "");
  });

  test("moves focus into the panel, and Escape closes it, clears the address and returns focus", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER) });
    await page.getByRole("link", { name: "Azure Double" }).focus();
    await openResource(page, VAULT);
    assert.equal(await page.evaluate(() => Boolean(document.activeElement?.closest("fluent-drawer"))), true, "focus is inside the panel");
    await page.keyboard.press("Escape");
    await waitUntil(page, () => document.querySelector("fluent-drawer[data-surface=resource]").dialog.open === false);
    assert.equal(await page.evaluate(() => location.hash), "");
    assert.equal(await page.evaluate(() => document.activeElement?.textContent?.trim()), "Azure Double");
    assert.equal((await log(page)).filter((line) => line === "dispose blade sample/tags").length, 1);
  });

  test("slides only when motion is allowed", async (t) => {
    const durationOf = (page) => page.evaluate(() => getComputedStyle(document.querySelector("fluent-drawer[data-surface=resource]").dialog).transitionDuration);
    const reduced = await openPortal(browser, t, { descriptor: installed(SAMPLE), reducedMotion: "reduce" });
    await openResource(reduced.page, VAULT);
    assert.match(await durationOf(reduced.page), /^0s(, 0s)*$/);
    const allowed = await openPortal(browser, t, { descriptor: installed(SAMPLE), reducedMotion: "no-preference" });
    await openResource(allowed.page, VAULT);
    assert.doesNotMatch(await durationOf(allowed.page), /^0s(, 0s)*$/);
  });

  test("fits a phone-width window without sideways scrolling", async (t) => {
    const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER), width: 320, height: 640 });
    await openResource(page, VAULT);
    const measures = await page.evaluate(() => ({
      page: document.documentElement.scrollWidth - document.documentElement.clientWidth,
      dialog: document.querySelector("fluent-drawer[data-surface=resource]").dialog.getBoundingClientRect().width,
      view: document.documentElement.clientWidth,
    }));
    assert.ok(measures.page <= 0, `the page scrolls sideways by ${measures.page}px`);
    assert.ok(measures.dialog <= measures.view, `the panel is ${measures.dialog}px wide in a ${measures.view}px window`);
  });
});

for (const scheme of SCHEMES) {
  describe(`in the ${scheme} theme`, () => {
    test("the header action meets contrast and the page has no accessibility violations", async (t) => {
      const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER), scheme });
      const icon = await contrastOf(page.locator("header .ext-icon svg"), { use: "stroke" });
      assert.ok(icon >= 3, `the icon measures ${icon.toFixed(2)}:1 and needs 3:1 (WCAG 1.4.11)`);
      assert.deepEqual(await axeViolations(page), []);
    });

    test("keyboard focus on the header action and on the panel's Close button shows a ring of at least 3:1", async (t) => {
      const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER), scheme, reducedMotion: "reduce" });
      for (let step = 0; step < 3; step += 1) await page.keyboard.press("Tab");
      const action = await focusRingOf(page);
      assert.equal(action.label, "", "the third Tab stop is the header action, which shows an icon and no text");
      assert.ok(action.lowest >= 3, `the header action's focus ring measures ${action.lowest.toFixed(2)}:1 and needs 3:1 (WCAG 1.4.11)`);

      await openResource(page, VAULT);
      for (let step = 0; step < 8; step += 1) {
        if (await page.evaluate(() => document.activeElement?.getAttribute("aria-label")) === "Close") break;
        await page.keyboard.press("Tab");
      }
      assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("aria-label")), "Close", "Tab reaches the Close button inside the panel");
      const close = await focusRingOf(page);
      assert.ok(close.lowest >= 3, `the Close button's focus ring measures ${close.lowest.toFixed(2)}:1 and needs 3:1 (WCAG 1.4.11)`);
    });

    test("the open panel meets contrast and has no accessibility violations", async (t) => {
      const { page } = await openPortal(browser, t, { descriptor: installed(SAMPLE, OTHER), scheme });
      await openResource(page, VAULT);
      await page.locator("[data-blade='tags']").waitFor();
      for (const selector of [".ext-panel-title", ".ext-type", ".ext-lede", ".ext-blade-summary", "[data-blade='tags']", "fluent-tab[aria-selected='true']"]) {
        const ratio = await contrastOf(page.locator(selector).first());
        assert.ok(ratio >= 4.5, `${selector} measures ${ratio.toFixed(2)}:1 and needs 4.5:1 (WCAG 1.4.3)`);
      }
      assert.deepEqual(await axeViolations(page), []);
    });

    test("the refusal notice is readable and has no accessibility violations", async (t) => {
      const refused = [{ provider: "mail", problem: "mail: the module \"inbox.css\" must be a script that ends in `.js` or `.mjs`" }];
      const { page } = await openPortal(browser, t, { descriptor: { extensions: [SAMPLE], refused }, scheme });
      await page.locator("[data-extension-notice='refused']").waitFor();
      for (const selector of ["[data-extension-notice='refused'] .ext-refused-title", "[data-extension-notice='refused'] .ext-refused-explain", "[data-extension-notice='refused'] li"]) {
        const ratio = await contrastOf(page.locator(selector).first());
        assert.ok(ratio >= 4.5, `${selector} measures ${ratio.toFixed(2)}:1 and needs 4.5:1 (WCAG 1.4.3)`);
      }
      const symbol = await contrastOf(page.locator("[data-extension-notice='refused'] [slot='icon']"));
      assert.ok(symbol >= 3, `the warning icon measures ${symbol.toFixed(2)}:1 and needs 3:1 (WCAG 1.4.11)`);
      assert.deepEqual(await axeViolations(page), []);
    });

    test("the empty panel is readable and has no accessibility violations", async (t) => {
      const typedOnly = { ...SAMPLE, blades: [SAMPLE.blades[1]] };
      const { page } = await openPortal(browser, t, { descriptor: installed(typedOnly), scheme });
      await page.evaluate((target) => window.portalExtensions.openResource(target), STORAGE);
      await page.getByText("No installed service adds a view for this resource type").waitFor();
      const ratio = await contrastOf(page.locator(".ext-empty-title"));
      assert.ok(ratio >= 4.5, `the empty state title measures ${ratio.toFixed(2)}:1 and needs 4.5:1`);
      assert.deepEqual(await axeViolations(page), []);
    });
  });
}
