import assert from "node:assert/strict";
import test from "node:test";
import { randomUUID } from "node:crypto";
import { createRequire } from "node:module";
import { contrast, readRing } from "../focus.mjs";
import { resetDirectory, seed, TENANT } from "./directory.mjs";
import { launch, startInstance, WAIT } from "./harness.mjs";

async function signIn(t) {
  const { portal, endpoints } = await startInstance(t, [], process.env.AZURE_DOUBLE);
  const document = await seed();
  const client = document.applications[0];
  document.servicePrincipals[2].servicePrincipalNames = ["https://graph.microsoft.com"];
  const callback = new URL("about.html", portal).href;
  client.publicClient = { redirectUris: [callback] };
  const password = randomUUID();
  document.users[0].passwordProfile = { password };
  await resetDirectory(portal, document);
  const page = await (await launch(t)).newPage();
  page.setDefaultTimeout(WAIT);
  await page.setViewportSize({ width: 320, height: 600 });
  await page.emulateMedia({ forcedColors: "active", reducedMotion: "reduce" });
  const url = new URL(`${TENANT}/oauth2/v2.0/authorize`, endpoints.authority);
  url.search = new URLSearchParams({
    client_id: client.appId, redirect_uri: callback, response_type: "code", scope: "openid User.Read",
    code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", code_challenge_method: "S256", state: "a+b",
  });
  await page.goto(url.href);
  const button = (name) => page.getByRole("button", { name });
  return { page, button, username: document.users[0].userPrincipalName, password, callback };
}

test("one keyboard activation selects a local account and returns to the app", async (t) => {
  const { page, callback } = await signIn(t);
  assert.equal(await page.evaluate(() => document.activeElement.textContent), "Pick an account");
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => document.activeElement.tagName), "BUTTON");
  await page.keyboard.press("Enter");
  await page.waitForURL(`${callback}?**`);
  const params = new URL(page.url()).searchParams;
  assert.ok(params.get("code"));
  assert.equal(params.get("state"), "a+b");
});

test("Use a password opens the test form and returns once to the registered callback", async (t) => {
  const { page, button, username, password, callback } = await signIn(t);
  const disclosure = page.locator("details").filter({ hasText: "Use a password" });
  assert.equal(await disclosure.evaluate((details) => details.open), false);
  await disclosure.getByText("Use a password", { exact: true }).click();
  await page.getByLabel("Test user name").fill(username);
  await page.getByLabel("Test password").fill(password);

  let callbacks = 0;
  page.on("request", (request) => {
    if (request.isNavigationRequest() && request.url().startsWith(`${callback}?`)) callbacks++;
  });
  await button(/^Sign in$/).click();
  await page.waitForURL(`${callback}?**`);
  assert.equal(callbacks, 1);
  const params = new URL(page.url()).searchParams;
  assert.ok(params.get("code"));
  assert.deepEqual(params.getAll("state"), ["a+b"]);
});

test("password mode selects an account without signing in and clears the entry on Back", async (t) => {
  const { page, button, username, password, callback } = await signIn(t);
  const heading = page.getByRole("heading");
  const toggle = page.getByText("Use a password", { exact: true });
  const selected = button(/Select Alex Admin/);
  const entry = page.getByLabel("Test password", { exact: true });
  let submissions = 0;
  page.on("request", (request) => {
    if (request.method() === "POST") submissions++;
  });
  await toggle.click();
  assert.equal(await heading.innerText(), "Choose an account for password");
  await selected.press("Enter");
  assert.equal(await heading.innerText(), "Enter password");
  assert.equal(await page.getByLabel("Test user name").inputValue(), username);
  assert.equal(await entry.getAttribute("type"), "password");
  await entry.fill(randomUUID());
  await button("Show").click();
  assert.equal(await entry.getAttribute("type"), "text");
  await button("Hide").click();
  assert.equal(await entry.getAttribute("type"), "password");
  await button("Back").click();
  assert.ok(await selected.evaluate((row) => row === document.activeElement));
  await selected.click();
  assert.equal(await entry.inputValue(), "");
  assert.equal(submissions, 0);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await entry.fill(password);
  await button(/^Sign in$/).click();
  await page.waitForURL(`${callback}?**`);
  assert.equal(submissions, 1);
  const params = new URL(page.url()).searchParams;
  assert.ok(params.get("code"));
  assert.deepEqual(params.getAll("state"), ["a+b"]);
});

test("password controls keep their contrast around Sign in", async (t) => {
  const { page, button } = await signIn(t);
  await page.getByText("Use a password", { exact: true }).click();
  await button(/Select Alex Admin/).click();
  await page.addScriptTag({ path: createRequire(import.meta.url).resolve("axe-core/axe.min.js") });
  const violations = await page.evaluate(async () => (await window.axe.run(document)).violations.map((v) => v.id));
  await page.emulateMedia({ forcedColors: "none", reducedMotion: "reduce" });
  await page.getByLabel("Test password", { exact: true }).focus();
  const ratios = [];
  for (const name of ["Show", "Sign in", "Back"]) {
    await page.keyboard.press("Tab");
    const ring = await page.evaluate(readRing);
    assert.equal(ring.label, name);
    assert.ok(ring.edges.length > 0);
    ratios.push(...ring.edges.map((edge) => contrast(ring.outline, edge.background)));
  }
  assert.ok(Math.min(...ratios) >= 3, `Minimum focus contrast: ${Math.min(...ratios)}`);
  assert.deepEqual(violations, []);
});
