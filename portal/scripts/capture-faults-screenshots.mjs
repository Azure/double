// Captures the Faults page screenshots that docs/portal.md references:
//   docs/images/portal-faults-light-1280.png
//   docs/images/portal-fault-integer-refusal.png
//
// Usage: AZURE_DOUBLE=path/to/azure-double(.exe) node portal/scripts/capture-faults-screenshots.mjs
// portal/browser.mjs chooses the browser. It needs portal/dist and an azure-double binary built
// from the same sources. Each picture starts its own instance, so it holds only its own rules.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { launchBrowser } from "../browser.mjs";
import { startPortal } from "../launch.mjs";
import { cli } from "../tests/management/harness.mjs";
import { drawCallouts } from "./callouts.mjs";
import { image } from "./output.mjs";

const executable = process.env.AZURE_DOUBLE;
assert.ok(executable, "Set AZURE_DOUBLE to the azure-double executable.");

// The numbers match the list under each screenshot in docs/portal.md.
const marked = (mark) => `[data-docs="${mark}"]`;
const callouts = (...marks) => marks.map((mark, index) => ({ number: index + 1, selector: marked(mark) }));

const cleanups = [];
const start = async () => {
  const { url, stop } = await startPortal(executable);
  cleanups.push(stop);
  return url;
};
const browser = await launchBrowser(chromium);

async function openFaults(portal) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 }, colorScheme: "light" });
  await page.goto(new URL("faults.html", portal).href);
  await page.getByRole("button", { name: "Save rule" }).waitFor();
  await page.waitForLoadState("networkidle");
  return page;
}

// Marks an element for the selectors above without changing its ID, which its label refers to.
const mark = (locator, value) => locator.evaluate((element, name) => { element.dataset.docs = name; }, value);

try {
  const rules = await start();
  const made = await cli(["fault", "set", "--name", "graph-users", "--host", "graph", "--path", "/v1.0/users/*",
    "--count", "4", "--retry-after", "2"], rules, executable);
  assert.equal(made.code, 0, made.stderr);
  const delayed = await cli(["fault", "set", "--name", "slow-writes", "--host", "resourceManager", "--method", "PUT",
    "--path", "/subscriptions/*/resourceGroups/*/providers/*/*/*", "--latency-ms", "1500", "--count", "3"],
    rules, executable);
  assert.equal(delayed.code, 0, delayed.stderr);
  const page = await openFaults(rules);
  const form = page.locator('form[data-command="azure-double fault set"]');
  // The form holds the saved rule's values, so Command shows the command that saves the same rule.
  await form.getByLabel("Name", { exact: true }).fill("graph-users");
  await form.getByLabel("Path", { exact: true }).fill("/v1.0/users/*");
  await form.getByLabel("Requests to match", { exact: true }).fill("4");
  await form.getByLabel("Retry after (seconds)", { exact: true }).fill("2");
  await form.locator("[data-command-line]", { hasText: "--retry-after 2" }).waitFor();
  await page.evaluate(() => document.activeElement?.blur());
  await mark(form, "form");
  await mark(form.locator("[data-command-line]"), "command");
  await mark(form.getByRole("button", { name: "Save rule" }), "save");
  await mark(page.getByRole("cell", { name: "4 of 4" }), "remaining");
  await page.evaluate(drawCallouts, callouts("form", "command", "save", "remaining"));
  await page.screenshot({ path: image("portal-faults-light-1280.png"), fullPage: true });

  const refused = await openFaults(await start());
  const rule = refused.locator('form[data-command="azure-double fault set"]');
  await rule.getByLabel("Name", { exact: true }).fill("sample-users");
  await rule.getByLabel("Path", { exact: true }).fill("/v1.0/users");
  await rule.getByLabel("Requests to match", { exact: true }).fill("2");
  const body = rule.getByLabel("Answer body (JSON)", { exact: true });
  await body.fill('{"error":{"id":9007199254740993}}');
  await rule.getByRole("button", { name: "Save rule" }).click();
  const error = rule.getByRole("status").filter({ hasText: "safe integer range" });
  await error.waitFor();
  await refused.evaluate(() => document.activeElement?.blur());
  await mark(body.locator(".."), "body");
  await mark(rule.getByRole("button", { name: "Save rule" }), "save");
  await mark(error, "error");
  await refused.evaluate(drawCallouts, callouts("body", "save", "error"));
  const position = async (locator) => {
    const box = await locator.boundingBox();
    return { ...box, y: box.y + await refused.evaluate(() => scrollY) };
  };
  const top = await position(body.locator(".."));
  const card = await position(rule);
  const end = await position(refused.getByText("No fault rules", { exact: true }).locator(".."));
  await refused.screenshot({
    path: image("portal-fault-integer-refusal.png"),
    fullPage: true,
    clip: { x: card.x - 8, y: top.y - 32, width: card.width + 32, height: end.y + end.height - top.y + 44 },
  });
} finally {
  await browser.close();
  for (const cleanup of cleanups.reverse()) await cleanup();
}
