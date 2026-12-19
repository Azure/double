// Checks how the management pages lay out their cards and tables, at a wide and a narrow width.
// In each operating system theme, a card's content starts at the card's padding, as it does on every
// card, so no card opens with a band of empty space above its heading. A table keeps its words whole,
// and a keyboard user can scroll one that is wider than the page has room for.

import assert from "node:assert/strict";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { startWithContent } from "./directory.mjs";
import { portalRun } from "./harness.mjs";
import { browserIn, openPage, press, settled } from "./pages.mjs";

const WIDTHS = [1280, 375];

// For each visible card, where its first visible content starts below the card's top padding, in
// whole pixels, keyed by the card's heading.
function cardTops(page) {
  return page.evaluate(() => [...document.querySelectorAll(".panel, .operation")]
    .filter((card) => card.checkVisibility())
    .map((card) => {
      const style = getComputedStyle(card);
      const first = [...card.children].find((child) => child.checkVisibility());
      const inside = card.getBoundingClientRect().top + parseFloat(style.borderTopWidth) + parseFloat(style.paddingTop);
      const heading = card.querySelector("h2, h3")?.textContent.trim() ?? card.className;
      return [heading, Math.round(first.getBoundingClientRect().top - inside)];
    }));
}

test("cards_start_their_content_at_their_padding", async (t) => {
  const instance = await startWithContent(t);
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const context = await browserIn(t, theme);
      const offsets = [];
      for (const width of WIDTHS) {
        for (const file of ["management.html", "directory.html", "faults.html"]) {
          const { page } = await openPage(t, instance.portal, file, context);
          await page.setViewportSize({ width, height: 900 });
          if (file === "directory.html") {
            await press(page, page.getByRole("button", { name: /^Edit / }).first());
            await settled(page);
          }
          const tops = await cardTops(page);
          assert.ok(tops.length > 0, `${file} shows no card`);
          offsets.push(...tops.filter(([, top]) => top !== 0).map(([heading, top]) => `${width}px ${file} "${heading}": ${top}px`));
          await page.close();
        }
      }
      assert.deepEqual(offsets, []);
    });
  }
});

// Each visible table: its caption, where its headers and cells start a new line after a character
// that offers no line break (not a space, a hyphen, or a slash), and the name of the group that holds
// it when that group is in the Tab order.
function tables(page) {
  return page.evaluate(() => [...document.querySelectorAll("table")].filter((table) => table.checkVisibility()).map((table) => {
    const caption = table.caption?.textContent.trim() ?? "";
    const broken = [];
    for (const cell of table.querySelectorAll("th, td")) {
      const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        let top = null;
        for (let index = 0; index < node.data.length; index++) {
          const range = document.createRange();
          range.setStart(node, index);
          range.setEnd(node, index + 1);
          const box = range.getClientRects()[0];
          if (!box) continue;
          if (top !== null && box.top > top + 1 && !/[\s\-/]/.test(node.data[index - 1])) {
            broken.push(`"${node.data}" breaks before "${node.data.slice(index)}"`);
          }
          top = box.top;
        }
      }
    }
    const holder = table.parentElement;
    const label = holder.getAttribute("aria-labelledby");
    const group = holder.getAttribute("role") === "group" && holder.tabIndex === 0 && label
      ? document.getElementById(label)?.textContent.trim() ?? null
      : null;
    return { caption, broken, group };
  }));
}

test("tables_keep_words_whole_and_scroll_by_keyboard", async (t) => {
  const instance = await startWithContent(t);
  // A request for a page the portal doesn't have, so the request log holds a 404 to list.
  const missing = await fetch(new URL("missing.html", instance.portal));
  await missing.arrayBuffer();
  assert.equal(missing.status, 404);
  const context = await browserIn(t);
  const problems = [];
  for (const width of WIDTHS) {
    for (const file of ["management.html", "directory.html", "faults.html", "flags.html"]) {
      const where = `${width}px ${file}`;
      const { page } = await openPage(t, instance.portal, file, context);
      await page.setViewportSize({ width, height: 900 });
      if (file === "management.html") {
        const answer = await portalRun(page, "azure-double request list", { status: "404", limit: "5" });
        assert.ok(answer.value.some((entry) => entry.path === "/missing.html"), answer.text);
        // Run has focus after its click, so the next Tab stop is the result.
        await page.keyboard.press("Tab");
        const reached = await page.evaluate(() => document.activeElement.querySelector(":scope > table > caption")?.textContent ?? document.activeElement.outerHTML.slice(0, 60));
        if (reached !== "Result") problems.push(`${where} Tab after Run reaches ${reached}, not the result`);
      }
      if (file === "directory.html") {
        await press(page, page.getByRole("button", { name: /^Edit / }).first());
        await settled(page);
      }
      const found = await tables(page);
      if (found.length === 0) problems.push(`${where} shows no table`);
      for (const { caption, broken, group } of found) {
        problems.push(...broken.map((line) => `${where} ${caption}: ${line}`));
        if (group !== caption) problems.push(`${where} ${caption}: no group in the Tab order holds it`);
      }
      const sideways = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
      if (sideways !== 0) problems.push(`${where} scrolls sideways by ${sideways}px`);
      // The arrow keys scroll each table that is wider than the group that holds it.
      let wide = 0;
      for (const group of await page.locator("[role=group]:has(> table)").all()) {
        if (!await group.evaluate((element) => element.scrollWidth > element.clientWidth)) continue;
        wide += 1;
        await group.focus();
        for (let step = 0; step < 3; step++) await page.keyboard.press("ArrowRight");
        // A browser may animate a keyboard scroll, so wait up to 2 seconds for the table to move.
        const moved = await page.waitForFunction((element) => element.scrollLeft > 0, await group.elementHandle(), { timeout: 2000 })
          .then(() => true, (error) => {
            if (error.name !== "TimeoutError") throw error;
            return false;
          });
        if (!moved) {
          problems.push(`${where} ${await group.locator("caption").textContent()}: ArrowRight doesn't scroll it`);
        }
      }
      if (width === 375 && wide === 0) problems.push(`${where} has no table wider than its group, so nothing scrolls`);
      await page.close();
    }
  }
  assert.deepEqual(problems, []);
});
