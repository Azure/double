// Signs two fictional Contoso employees in to the Contoso Expenses sample in Microsoft Edge, through
// Azure Double's sign-in page, and checks the account that the app shows from the ID token. The
// approver selects her account in the sign-in page's account picker and then signs out; the
// employee opens Use a password in the same browser session, selects the account, and enters the
// run's password. Before the approver signs out, the script checks that neither a GET of the sign-out
// address nor a POST without the form's antiforgery token signs her out, and that the sign-out
// control posts the form with its token. The script prints one line per check and exits with
// status 1 unless all 19 pass.
//
// Edge keeps certificate validation on. The script opts a fresh profile in to the sample's exported
// public root with azure-double certificate trust --browser-profile, checks that Edge rejects the
// root before opt-in, in a second profile, and after certificate untrust, and signs in only in the
// opted-in profile.
//
// It runs in the portal check image that portal/Containerfile.test builds, from the image's
// working directory, with the portal's locked playwright-core, the image's browser.mjs to choose
// the browser, and azure-double on the path.

import { execFileSync } from "node:child_process";
import { X509Certificate } from "node:crypto";
import { mkdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const { chromium } = createRequire(join(process.cwd(), "package.json"))("playwright-core");
const { launchBrowserProfile } = await import(pathToFileURL(join(process.cwd(), "browser.mjs")).href);

const app = "http://localhost:5000";
const authority = "https://localhost:7402";
const tenant = "7b758f5a-a47e-487e-96be-587265ab334c";
const password = setting("SIGN_IN_PASSWORD");

let passed = 0;
let failed = 0;
const certificate = "/run/contoso-root/root-ca.crt";
requirePublicCertificate(certificate);
requireProfileCertificateOption();
const profile = newProfile("contoso-test-profile");
await expectUntrusted(profile, "before opt-in");
changeProfileTrust("trust", profile, ["--certificate", certificate]);
try {
  await expectUntrusted(newProfile("contoso-control-profile"), "different profile");
  await checkSignIns(profile);
} finally {
  changeProfileTrust("untrust", profile);
  await expectUntrusted(profile, "after removal");
}
const checks = 19;
const ok = failed === 0 && passed === checks;
console.log(ok ? `All ${passed} checks passed.` : `${failed} checks failed and ${passed} of ${checks} passed.`);
process.exitCode = ok ? 0 : 1;

function newProfile(name) {
  const profile = join(homedir(), name);
  mkdirSync(profile, { mode: 0o700 });
  return profile;
}

function openProfile(profile) {
  return launchBrowserProfile(chromium, profile, {
    headless: true,
    chromiumSandbox: true,
    ignoreHTTPSErrors: false,
  });
}

function requirePublicCertificate(path) {
  let pem;
  try {
    pem = readFileSync(path, "utf8");
  } catch {
    throw new Error("Missing or unreadable sample public root certificate export.");
  }
  if (!pem) throw new Error("Empty sample public root certificate export.");
  const singlePem = /^-----BEGIN CERTIFICATE-----\r?\n(?:[A-Za-z0-9+/=]+\r?\n)+-----END CERTIFICATE-----\r?\n?$/;
  try {
    if (singlePem.test(pem)) {
      new X509Certificate(pem);
      return;
    }
  } catch {
    // Both bad PEM structure and invalid certificate bytes have the same diagnostic.
  }
  throw new Error("Unusable sample public root certificate export: expected one PEM certificate.");
}

function requireProfileCertificateOption() {
  const required = "Edge image requires azure-double certificate trust --browser-profile with --certificate.";
  let help;
  try {
    help = execFileSync("azure-double", ["certificate", "trust", "--help"], {
      encoding: "utf8",
      timeout: 15_000,
      stdio: ["ignore", "pipe", "ignore"],
    });
  } catch {
    throw new Error(required);
  }
  if (!/(?:^|\s)--browser-profile(?=[=\s]|$)/.test(help)
      || !/(?:^|\s)--certificate(?=[=\s]|$)/.test(help)) throw new Error(required);
}

function changeProfileTrust(action, profile, options = []) {
  execFileSync("azure-double", ["certificate", action, "--browser-profile", profile, ...options], {
    stdio: "inherit",
    timeout: 15_000,
  });
}

async function expectUntrusted(profile, phase) {
  const context = await openProfile(profile);
  try {
    await context.pages()[0].goto(authority, { timeout: 15_000 });
    throw new Error(`Expected Edge to reject the installation root (${phase})`);
  } catch (error) {
    if (!firstLine(error).includes("net::ERR_CERT_AUTHORITY_INVALID")) throw error;
    console.log(`trust: Edge rejected the installation root (${phase}).`);
  } finally {
    await context.close();
  }
}

async function checkSignIns(profile) {
  const browser = await openProfile(profile);
  try {
    const page = browser.pages()[0];
    try {
      await page.goto(authority);
      console.log("trust: Edge opened the HTTPS authority with certificate validation enabled.");
    } catch (error) {
      throw new Error(`Edge could not open the HTTPS authority with certificate validation enabled: ${firstLine(error)}`);
    }
    if (await approver(page)) await employee(page);
  } finally {
    await browser.close();
  }
}

async function approver(page) {
  const home = await page.goto(app);
  const title = await page.title();
  const banner = await text(page, "[data-testid=banner]");
  expect("home-page", home?.status() === 200, `GET ${app} returned ${home?.status() ?? "no response"}`);
  expect("home-title", title.includes("Contoso Expenses"), `the title is "${title}"`);
  expect("home-banner", banner.includes("experimental and not for production use"), `the banner reads "${banner}"`);
  expect("home-no-unofficial", !(await page.innerText("body")).toLowerCase().includes("unofficial"), 'the page says "unofficial"');

  await page.click("[data-testid=sign-in]");
  if (!await atSignInPage(page, "approver-sign-in-page")) return;
  const url = new URL(page.url());
  const query = url.searchParams;
  expect("authorize-redirect", url.pathname.endsWith("/oauth2/v2.0/authorize")
    && query.get("response_type") === "code"
    && query.get("redirect_uri") === `${app}/signin-oidc`
    && query.get("code_challenge_method") === "S256",
    `the browser is at ${url.origin}${url.pathname} with response_type=${query.get("response_type")}, redirect_uri=${query.get("redirect_uri")}, code_challenge_method=${query.get("code_challenge_method")}`);

  // Selecting an account in the picker posts that account with path=pick and no password.
  const user = "adele.vance@contoso.example";
  const pick = () => page.getByRole("button", { name: `Sign in as Adele Vance, ${user}`, exact: true }).click();
  if (!await signIn(page, user, "approver-sign-in", "pick", pick)) return;
  await expectAccount(page, "approver", "Adele Vance", user);

  // A top-level GET of the sign-out address, as a link or another page's redirect makes, and a
  // POST without the form's antiforgery token, as another site's form makes, leave her signed in.
  // The GET opens in its own tab, as a link on another page would. The browser shows its own
  // error page for the refused method, which page.goto reports as an error, so the check reads
  // the response itself.
  const tab = await page.context().newPage();
  const getResponse = tab.waitForResponse((response) =>
    response.url() === `${app}/signout` && response.request().method() === "GET");
  await tab.goto(`${app}/signout`).catch((error) => {
    if (!String(error).includes("ERR_HTTP_RESPONSE_CODE_FAILURE")) throw error;
  });
  const get = await getResponse;
  await tab.close();
  if (!await stillSignedIn(page, "get-sign-out-keeps-session", `GET ${app}/signout returned ${get?.status() ?? "no response"}`)) return false;
  const post = await page.request.post(`${app}/signout`, { form: {}, maxRedirects: 0 });
  if (!await stillSignedIn(page, "untokened-sign-out-keeps-session", `POST ${app}/signout without the antiforgery token returned ${post.status()}`)) return false;

  // Signing out ends the app's session and the sign-in page's, so the account page sends the user
  // back to the sign-in page rather than signing her straight back in.
  const signOuts = [];
  const recordSignOut = (request) => {
    if (request.url() === `${app}/signout`) signOuts.push(request);
  };
  page.on("request", recordSignOut);
  try {
    await page.click("[data-testid=sign-out]");
    await page.waitForURL((url) => url.href.startsWith(app), { timeout: 30_000 });
    await page.waitForSelector("[data-testid=sign-in]", { timeout: 15_000 });
  } finally {
    page.off("request", recordSignOut);
  }
  const [signOut] = signOuts;
  const token = new URLSearchParams(signOut?.postData() ?? "").get("__RequestVerificationToken");
  expect("sign-out-posts-token", signOuts.length === 1 && signOut.method() === "POST" && !!token,
    `the sign-out control sent ${signOuts.map((request) => `${request.method()} ${request.url()}`).join("; ") || "nothing"}${token ? "" : ", without an antiforgery token"}`);
  await page.goto(`${app}/account`);
  return atSignInPage(page, "sign-out-ends-session");
}

async function employee(page) {
  await page.goto(app);
  await page.click("[data-testid=sign-in]");
  if (!await atSignInPage(page, "employee-sign-in-page")) return;
  const user = "alex.wilber@contoso.example";
  // Like the walkthrough, opens Use a password, then selects the account row, which fills in the
  // user name, and returns the row's label for the check's line.
  const usePassword = async () => {
    await page.locator("details").filter({ hasText: "Use a password" }).getByText("Use a password", { exact: true }).click();
    const row = page.getByRole("button", { name: /^Select Alex Wilber/ });
    const label = (await row.getAttribute("aria-label")).replace(/\s+/g, " ");
    await row.click();
    await page.getByLabel("Test password").fill(password);
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    return label;
  };
  if (await signIn(page, user, "employee-sign-in", "password", usePassword)) {
    await expectAccount(page, "employee", "Alex Wilber", user);
  }
}

// Opens the account page and passes when it still shows Adele's account, without a new sign-in.
// Returns whether it passed.
async function stillSignedIn(page, id, request) {
  await page.goto(`${app}/account`);
  const name = page.url() === `${app}/account` ? await text(page, "[data-testid=account-name]") : "(not the account page)";
  if (name === "Adele Vance") {
    pass(id, `${request}, and the account page still shows Adele Vance`);
    return true;
  }
  fail(id, `${request}, and then the browser is at ${page.url()}, showing ${name}`);
  return false;
}

async function atSignInPage(page, id) {
  try {
    await page.waitForURL((url) => url.href.startsWith(authority), { timeout: 30_000 });
    await page.getByRole("heading", { name: "Pick an account", exact: true }).waitFor({ timeout: 15_000 });
    const url = new URL(page.url());
    pass(id, `the browser is at Azure Double's sign-in page, ${url.origin}${url.pathname}`);
    return true;
  } catch (error) {
    if (error?.name !== "TimeoutError") throw error;
    fail(id, `the browser didn't reach the sign-in page at ${authority}: it's at ${page.url()}: ${firstLine(error)}`);
    return false;
  }
}

async function signIn(page, user, id, path, submit) {
  const posts = [];
  const record = (request) => {
    if (request.method() === "POST" && request.url().startsWith(authority)) posts.push(new URLSearchParams(request.postData() ?? ""));
  };
  page.on("request", record);
  let label;
  try {
    label = await submit();
    await page.waitForURL((url) => url.href.startsWith(`${app}/account`), { timeout: 30_000 });
    await page.waitForSelector("[data-testid=account-name]", { timeout: 30_000 });
  } catch (error) {
    if (error?.name !== "TimeoutError") throw error;
    fail(id, `signing in as ${user} didn't reach the account page: the browser is at ${page.url()} ("${await page.title()}"): ${firstLine(error)}: ${await page.innerText("body")}`);
    return false;
  } finally {
    page.off("request", record);
  }
  const [form] = posts;
  const sent = posts.length === 1 && form.get("username") === user && (path === "pick"
    ? form.get("path") === "pick" && !form.has("password")
    : !form.has("path") && form.get("password") === password);
  if (!sent) {
    const fields = posts.map((fields) => [...fields.keys()].join("&") || "(empty)").join("; ") || "nothing";
    fail(id, `${user} reached the account page, but the sign-in page received ${fields}, not one ${path === "pick" ? "account selection" : "password sign-in"} for ${user}`);
    return false;
  }
  const how = path === "pick" ? "selected in the account picker (path=pick, no password)" : `signed in through Use a password after selecting the account row "${label}"`;
  pass(id, `${user} ${how} and the browser is back at ${page.url()}`);
  return true;
}

async function expectAccount(page, who, name, user) {
  equal(`${who}-account-name`, name, await text(page, "[data-testid=account-name]"));
  equal(`${who}-account-username`, user, await text(page, "[data-testid=account-username]"));
  equal(`${who}-account-tenant`, tenant, await text(page, "[data-testid=account-tenant]"));
}

async function text(page, selector) {
  const element = page.locator(selector).first();
  return await element.count() === 0 ? `(no ${selector})` : (await element.innerText()).trim();
}

function pass(id, detail) {
  passed++;
  console.log(`ok ${id}: ${detail}`);
}

function fail(id, detail) {
  failed++;
  console.log(`FAILED ${id}: ${detail}`);
}

function expect(id, condition, failure) {
  if (condition) pass(id, "as expected");
  else fail(id, failure);
}

function equal(id, expected, actual) {
  if (expected === actual) pass(id, `"${actual}"`);
  else fail(id, `expected "${expected}", the page shows "${actual}"`);
}

function setting(name) {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is empty: the run passes it to the browser`);
  return value;
}

function firstLine(error) {
  return String(error?.message ?? error).split("\n")[0];
}
