import assert from "node:assert/strict";
import test from "node:test";
import { randomUUID } from "node:crypto";
import { createRequire } from "node:module";
import { contrast, readRing } from "../focus.mjs";
import { change, documentOf, resetDirectory, seed, TENANT } from "./directory.mjs";
import { launch, PREFIX, startInstance, WAIT } from "./harness.mjs";
import { press, settled } from "./pages.mjs";

async function prepareSignIn(t, { guest, home } = {}) {
  const { portal, endpoints } = await startInstance(t, [], process.env.AZURE_DOUBLE);
  const document = await seed();
  const client = document.applications[0];
  document.servicePrincipals[2].servicePrincipalNames = ["https://graph.microsoft.com"];
  const callback = new URL("about.html", portal).href;
  client.publicClient = { redirectUris: [callback] };
  const password = randomUUID();
  document.users[0].passwordProfile = { password };
  if (guest) {
    document.users.push(guest);
    await resetDirectory(portal, home);
    await change(portal, "POST", `${PREFIX}/tenants`, { document });
  } else {
    await resetDirectory(portal, document);
  }
  const page = await (await launch(t)).newPage();
  page.setDefaultTimeout(WAIT);
  await page.setViewportSize({ width: 320, height: 600 });
  await page.emulateMedia({ forcedColors: "active", reducedMotion: "reduce" });
  const url = new URL(`${TENANT}/oauth2/v2.0/authorize`, endpoints.authority);
  url.search = new URLSearchParams({
    client_id: client.appId, redirect_uri: callback, response_type: "code", scope: "openid User.Read",
    code_challenge: "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM", code_challenge_method: "S256", state: "a+b",
  });
  const button = (name) => page.getByRole("button", { name });
  return { page, button, username: document.users[0].userPrincipalName, password, callback, portal, authorize: url.href };
}

async function signIn(t, options) {
  const setup = await prepareSignIn(t, options);
  await setup.page.goto(setup.authorize);
  return setup;
}

test("the operator can edit a directory user before and after application sign-in", async (t) => {
  const { page, button, portal, authorize, callback } = await prepareSignIn(t);
  let callbacks = 0;
  page.on("request", (request) => {
    if (request.isNavigationRequest() && request.url().startsWith(`${callback}?`)) callbacks++;
  });
  const editUser = async (before, after) => {
    await page.goto(new URL("directory.html", portal).href);
    await settled(page);
    await page.getByLabel("Collection", { exact: true }).selectOption({ label: "Users" });
    await settled(page);
    await press(page, button(`Edit ${before}`));
    const editor = page.getByRole("region", { name: `Edit ${before}`, exact: true });
    await editor.getByLabel("Display name", { exact: true }).fill(after);
    await press(page, editor.getByRole("button", { name: "Save" }));
    assert.equal(await editor.getByRole("status").innerText(), `Saved ${after}.`);
    const riley = (await documentOf({ portal })).users.find((user) => user.userPrincipalName === "riley.reader@contoso.example");
    assert.equal(riley?.displayName, after);
  };

  await editUser("Riley Reader", "Riley Before Sign-in");
  assert.equal(callbacks, 0);
  await page.goto(authorize);
  await button(/Sign in as Alex Admin/).click();
  await page.waitForURL(`${callback}?**`);
  const params = new URL(page.url()).searchParams;
  assert.ok(params.get("code"));
  assert.equal(params.get("state"), "a+b");
  await editUser("Riley Before Sign-in", "Riley After Sign-in");
  assert.equal(callbacks, 1);
});

test("an unregistered redirect stays on the local authority until the app retries with its registered address", async (t) => {
  const { page, authorize, callback } = await prepareSignIn(t);
  const invalid = new URL(authorize);
  invalid.searchParams.set("redirect_uri", `${callback}?unregistered`);
  const protocol = await page.request.get(invalid.href, { maxRedirects: 0 });
  assert.equal(protocol.status(), 400);
  assert.equal((await protocol.json()).error, "invalid_request");

  const callbacks = [];
  page.on("request", (request) => {
    if (request.url().startsWith(callback)) callbacks.push(request.url());
  });
  const response = await page.goto(invalid.href);
  assert.equal(response.status(), 400);
  assert.equal(page.url(), invalid.href);
  assert.match(response.headers()["content-type"], /^text\/html/);
  assert.match(await page.locator("header").innerText(), /experimental and not for production use/);
  assert.match(await page.locator("main").innerText(), /LOCAL EMULATOR.*Contoso Portal Client.*Contoso Harness/s);
  assert.match(await page.getByRole("alert").innerText(), /redirect URI is not registered/);
  assert.ok(await page.getByRole("heading").evaluate((heading) => heading === document.activeElement));
  await page.addScriptTag({ path: createRequire(import.meta.url).resolve("axe-core/axe.min.js") });
  const violations = await page.evaluate(async () => (await window.axe.run(document)).violations.map((v) => v.id));
  assert.deepEqual(violations, []);
  assert.equal((await page.context().cookies(authorize)).length, 0);
  for (const zoom of [1, 2]) {
    await page.evaluate((scale) => { document.documentElement.style.zoom = scale; }, zoom);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }
  assert.deepEqual(callbacks, []);
  await page.goto(authorize);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await page.waitForURL(`${callback}?**`);
  assert.deepEqual(callbacks, [page.url()]);
  const params = new URL(page.url()).searchParams;
  assert.ok(params.get("code"));
  assert.deepEqual(params.getAll("state"), ["a+b"]);
});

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

test("a second Back restores one-click sign-in in the same page", async (t) => {
  const { page, button, callback } = await signIn(t);
  const heading = page.getByRole("heading");
  const back = button(/^Back$/);
  const authorize = page.url();
  let submissions = 0;
  let callbacks = 0;
  page.on("request", (request) => {
    if (request.method() === "POST") submissions++;
    if (request.isNavigationRequest() && request.url().startsWith(`${callback}?`)) callbacks++;
  });

  await page.getByText("Use a password", { exact: true }).click();
  await button(/Select Alex Admin/).click();
  assert.equal(await heading.innerText(), "Enter password");
  await back.click();
  assert.equal(await heading.innerText(), "Choose an account for password");
  await back.click();
  assert.equal(await heading.innerText(), "Pick an account");
  assert.ok(page.url() === authorize, "Back should stay on the original authorization page");
  assert.equal(submissions, 0);
  assert.equal(callbacks, 0);

  await button(/Sign in as Alex Admin/).click();
  await page.waitForURL(`${callback}?**`);
  assert.equal(submissions, 1);
  assert.equal(callbacks, 1);
  const params = new URL(page.url()).searchParams;
  assert.ok(params.get("code"));
  assert.deepEqual(params.getAll("state"), ["a+b"]);
});

for (const [source, login] of [
  ["inviting tenant", "guest_fabrikam.example#EXT#@contoso.example"],
  ["home tenant", "guest@fabrikam.example"],
]) {
  test(`guest password selection uses the ${source} login and returns once`, async (t) => {
    const mail = "guest@fabrikam.example";
    const homePassword = randomUUID();
    const home = {
      organization: { id: randomUUID(), displayName: "Fabrikam", verifiedDomains: [{ name: "fabrikam.example", isDefault: true }] },
      users: [{
        id: randomUUID(), accountEnabled: true, userType: "Member", displayName: "Home member",
        userPrincipalName: mail, mail, passwordProfile: { password: homePassword },
      }],
    };
    const guest = {
      id: randomUUID(), accountEnabled: true, userType: "Guest", displayName: "Invited guest",
      userPrincipalName: "guest_fabrikam.example#EXT#@contoso.example", mail, "@azureDouble.homeTenantId": home.organization.id,
    };
    const password = source === "inviting tenant" ? randomUUID() : homePassword;
    if (source === "inviting tenant") guest.passwordProfile = { password };
    const { page, button, callback } = await signIn(t, { guest, home });
    let submissions = 0;
    let callbacks = 0;
    page.on("request", (request) => {
      if (request.method() === "POST") submissions++;
      if (request.isNavigationRequest() && request.url().startsWith(`${callback}?`)) callbacks++;
    });
    await page.getByText("Use a password", { exact: true }).click();
    await button(/Invited guest/).click();
    assert.equal(submissions, 0);
    assert.equal(callbacks, 0);
    assert.equal(await page.getByLabel("Test user name").inputValue(), login);
    await page.getByLabel("Test password", { exact: true }).fill(password);
    await button(/^Sign in$/).click();
    await page.waitForURL(`${callback}?**`);
    assert.equal(submissions, 1);
    assert.equal(callbacks, 1);
    const params = new URL(page.url()).searchParams;
    assert.ok(params.get("code"));
    assert.deepEqual(params.getAll("state"), ["a+b"]);
  });
}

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
