// Opens portal pages in a headless browser and reads what they show, for the tests of the pages that
// manage directory and fault state. portal/browser.mjs chooses the browser.

import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { launchBrowser } from "../../browser.mjs";
import { themes } from "../../launch.mjs";
import { PREFIX, WAIT, browserRequest, requestShape } from "./harness.mjs";

// A browser context in the named operating system theme. It closes when the test ends.
export async function browserIn(t, theme = "light") {
  const browser = await launchBrowser(chromium, { args: themes[theme] });
  t.after(() => browser.close());
  return browser.newContext({
    serviceWorkers: "block", colorScheme: "no-override", forcedColors: "no-override", contrast: "no-override",
  });
}

// Waits until the page has loaded what it shows and no action is in flight.
export function settled(page) {
  return page.waitForFunction(() => {
    const status = document.querySelector("#page-status, #operations-summary");
    return status && status.dataset.state !== "loading" && !document.querySelector("[aria-busy=true]");
  });
}

// Opens `file` from the portal at `portal`. `sent()` returns the management requests the page has
// sent since it opened, other than the read of the operation listing.
export async function openPage(t, portal, file, context) {
  const page = await (context ?? await browserIn(t)).newPage();
  page.setDefaultTimeout(WAIT);
  const failures = [];
  page.on("pageerror", (error) => failures.push(error.message));
  t.after(() => assert.deepEqual(failures, []));
  const requests = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.startsWith(`${PREFIX}/`)) requests.push(request);
  });
  await page.goto(new URL(file, portal).href);
  await settled(page);
  return {
    page,
    requests,
    async sent() {
      return (await Promise.all(requests.map(browserRequest))).map(requestShape);
    },
  };
}

// Clicks `control` and waits for what it started to finish.
export async function press(page, control) {
  await control.click();
  await settled(page);
}

// The rows of a table, each keyed by its column heading. Cells of action buttons are left out.
export function readTable(table) {
  return table.evaluate((element) => {
    const names = [...element.tHead.rows[0].cells].map((cell) => cell.textContent.trim());
    return [...element.tBodies[0].rows].map((row) => Object.fromEntries([...row.cells]
      .map((cell, index) => [names[index], cell.textContent.trim()])
      .filter(([name]) => name !== "Actions")));
  });
}

// A description list as an object of term to description.
export function readList(list) {
  return list.evaluate((element) => Object.fromEntries([...element.querySelectorAll("dt")]
    .map((term) => [term.textContent.trim(), term.nextElementSibling.textContent.trim()])));
}

// The value of each labelled control in `scope`, keyed by its label.
export async function fieldValue(scope, label) {
  return scope.getByLabel(label, { exact: true }).inputValue();
}
