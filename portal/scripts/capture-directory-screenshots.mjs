// Captures the Directory page screenshots that docs/portal.md references:
//   docs/images/portal-directory-light-1280.png
//   docs/images/portal-directory-group-kind-light.png
//   docs/images/portal-directory-subscriptions-light-1280.png
//
// Usage: AZURE_DOUBLE=path/to/azure-double(.exe) node portal/scripts/capture-directory-screenshots.mjs
// portal/browser.mjs chooses the browser. It needs portal/dist and an azure-double binary built
// from the same sources. The tenant is the fictional one the directory tests use.
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { launchBrowser } from "../browser.mjs";
import { resetDirectory, seed, startDirectory } from "../tests/management/directory.mjs";
import { drawCallouts } from "./callouts.mjs";

const image = (name) => fileURLToPath(new URL(`../../docs/images/${name}`, import.meta.url));
const SUBSCRIPTIONS = [
  { subscriptionId: "f0c2d8a4-6c1e-4a52-9a43-2a4b0d1c7e01", displayName: "Contoso Test", state: "Enabled" },
  { subscriptionId: "5b7e9c1d-3a2f-4e8b-9c6d-1f0a2b3c4d5e", displayName: "Contoso Staging", state: "Disabled" },
];

// The numbers match the list under each screenshot in docs/portal.md.
const marked = (mark) => `[data-docs="${mark}"]`;
const usersCallouts = ["tenant", "panel", "collection", "new", "table"].map((mark, index) => ({ number: index + 1, selector: marked(mark) }));
// The help text sits above the picker it describes, so badge 1 is drawn last to stay on top.
const groupCallouts = [{ number: 2, selector: marked("help") }, { number: 1, selector: marked("kind") }];

const cleanups = [];
const scope = { after: (fn) => cleanups.push(fn) };
const browser = await launchBrowser(chromium);

async function openCollection(portal, label) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 }, colorScheme: "light" });
  await page.goto(new URL("directory.html", portal).href);
  await page.getByLabel("Collection", { exact: true }).selectOption({ label });
  await page.getByRole("heading", { name: label, exact: true }).waitFor();
  await page.locator("main table").waitFor();
  await page.waitForLoadState("networkidle");
  return page;
}

// Marks an element for the selectors above without changing its ID, which its label refers to.
const mark = (locator, value) => locator.evaluate((element, name) => { element.dataset.docs = name; }, value);

try {
  const { portal } = await startDirectory(scope);
  await resetDirectory(portal, { ...(await seed()), subscriptions: SUBSCRIPTIONS });

  const users = await openCollection(portal, "Users");
  await mark(users.getByRole("combobox", { name: "Tenant", exact: true }), "tenant");
  await mark(users.getByRole("region", { name: "Tenant", exact: true }), "panel");
  await mark(users.getByRole("combobox", { name: "Collection", exact: true }), "collection");
  await mark(users.getByRole("button", { name: "New user" }), "new");
  await mark(users.locator("main table"), "table");
  await users.evaluate(drawCallouts, usersCallouts);
  await users.screenshot({ path: image("portal-directory-light-1280.png"), fullPage: true });

  const groups = await openCollection(portal, "Groups");
  await groups.getByRole("row", { name: "Portal Readers" }).getByRole("button", { name: "Edit" }).click();
  const kind = groups.getByLabel("Kind", { exact: true });
  await kind.waitFor();
  await mark(kind, "kind");
  await mark(groups.locator(`[id="${(await kind.getAttribute("aria-describedby")).split(" ")[0]}"]`), "help");
  await kind.evaluate((element) => { element.closest("section, .panel").dataset.docs = "editor"; document.activeElement?.blur(); });
  await groups.evaluate(drawCallouts, groupCallouts);
  const editor = await groups.locator(marked("editor")).boundingBox();
  const picker = await kind.boundingBox();
  const scroll = await groups.evaluate(() => scrollY);
  await groups.screenshot({
    path: image("portal-directory-group-kind-light.png"),
    fullPage: true,
    clip: { x: editor.x - 8, y: editor.y + scroll - 8, width: editor.width + 16, height: picker.y - editor.y + picker.height + 24 },
  });

  const subscriptions = await openCollection(portal, "Subscriptions");
  await subscriptions.getByRole("row", { name: "Contoso Test" }).getByRole("button", { name: "Edit" }).click();
  await subscriptions.getByLabel("Subscription ID", { exact: true }).waitFor();
  await subscriptions.evaluate(() => { document.activeElement?.blur(); scrollTo(0, 0); });
  await subscriptions.screenshot({ path: image("portal-directory-subscriptions-light-1280.png"), fullPage: true });
} finally {
  await browser.close();
  for (const cleanup of cleanups.reverse()) await cleanup();
}
