// Signs two fictional Contoso employees in to the Contoso Expenses sample in Microsoft Edge, through
// Azure Double's sign-in page, and checks the account that the app shows from the ID token. The
// approver selects her account in the sign-in page's account picker and then signs out; the
// employee opens Use a password, selects the account, and enters the run's password. The script
// prints one line per check and exits with status 1 unless all 16 checks pass.
//
// It runs in the portal check image that portal/Containerfile.test builds, from the image's
// working directory, with the portal's locked playwright-core and the browser at PORTAL_BROWSER.

import { createHash, X509Certificate } from "node:crypto";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { connect } from "node:tls";

const { chromium } = createRequire(join(process.cwd(), "package.json"))("playwright-core");

const app = "http://localhost:5000";
const authority = "https://localhost:7402";
const tenant = "7b758f5a-a47e-487e-96be-587265ab334c";
const password = setting("SIGN_IN_PASSWORD");

let passed = 0;
let failed = 0;
const key = await verifiedKey(authority, setting("TRUST_ROOT"));
const browser = await chromium.launch({
  executablePath: setting("PORTAL_BROWSER"),
  headless: true,
  args: [`--ignore-certificate-errors-spki-list=${key}`],
});
try {
  await approver();
  await employee();
} finally {
  await browser.close();
}
const ok = failed === 0 && passed === 16;
console.log(ok ? `All ${passed} checks passed.` : `${failed} checks failed and ${passed} of 16 passed.`);
process.exitCode = ok ? 0 : 1;

async function approver() {
  const page = await (await browser.newContext()).newPage();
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

  // Signing out ends the app's session and the sign-in page's, so the account page sends the user
  // back to the sign-in page rather than signing her straight back in.
  await page.click("[data-testid=sign-out]");
  await page.waitForURL((url) => url.href.startsWith(app), { timeout: 30_000 });
  await page.waitForSelector("[data-testid=sign-in]", { timeout: 15_000 });
  await page.goto(`${app}/account`);
  await atSignInPage(page, "sign-out-ends-session");
}

async function employee() {
  const page = await (await browser.newContext()).newPage();
  await page.goto(`${app}/account`);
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

// Connects to the authority from Node with Azure Double's installation root, the file that run.ps1
// saves, as the only trusted root, and stops unless the certificate verifies. Returns the base64
// SHA-256 hash of that certificate's public key, which the script lists in Edge's
// --ignore-certificate-errors-spki-list argument.
async function verifiedKey(origin, file) {
  const { hostname, port } = new URL(origin);
  const certificate = await new Promise((resolve, reject) => {
    const socket = connect({ host: hostname, port: Number(port), servername: hostname, ca: readFileSync(file, "utf8") }, () => {
      const peer = socket.getPeerCertificate();
      socket.end();
      resolve(peer);
    });
    socket.once("error", (error) => reject(new Error(`${origin}'s certificate doesn't verify against ${file}: ${error.message}`)));
  });
  const spki = new X509Certificate(certificate.raw).publicKey.export({ type: "spki", format: "der" });
  const key = createHash("sha256").update(spki).digest("base64");
  console.log(`trust: ${origin} presents a certificate for ${certificate.subject?.CN ?? hostname} that chains to the installation root; Edge starts with --ignore-certificate-errors-spki-list=${key}`);
  return key;
}
