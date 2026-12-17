import assert from "node:assert/strict";
import test from "node:test";
import { randomUUID } from "node:crypto";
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
