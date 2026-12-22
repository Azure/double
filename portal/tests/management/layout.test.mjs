// Checks how the management pages lay out their cards and tables, at a wide and a narrow width.
// In each operating system theme, a card's content starts at the card's padding, as it does on every
// card, so no card opens with a band of empty space above its heading. A table keeps its words whole,
// and a keyboard user can scroll one that is wider than the page has room for. A request list result
// shows its sequence, the cursor a reader passes back as after, first and inside its card, and a
// request show result keeps each of its values inside its card.

import assert from "node:assert/strict";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { startWithContent } from "./directory.mjs";
import { getJson, portalRun, PREFIX, startInstance } from "./harness.mjs";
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

// The command options in the page's hints, such as `--name`: how many there are, and those that
// start on one line and end on another.
function hintOptions(page) {
  return page.evaluate(() => {
    let count = 0;
    const broken = [];
    for (const hint of document.querySelectorAll(".hint")) {
      const nodes = [];
      const walker = document.createTreeWalker(hint, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) nodes.push(walker.currentNode);
      // The node and offset that hold the character at `index` of the hint's text.
      const at = (index) => {
        for (const node of nodes) {
          if (index < node.length) return [node, index];
          index -= node.length;
        }
        throw new RangeError("past the end of the hint");
      };
      for (const match of hint.textContent.matchAll(/(?<![\w-])--\w+(?:-\w+)*/g)) {
        count += 1;
        const range = document.createRange();
        range.setStart(...at(match.index));
        const [last, offset] = at(match.index + match[0].length - 1);
        range.setEnd(last, offset + 1);
        const boxes = [...range.getClientRects()];
        if (boxes.some((box) => box.top >= boxes[0].bottom)) broken.push(match[0]);
      }
    }
    return { count, broken };
  });
}

test("hints_keep_a_command_option_on_one_line", async (t) => {
  const instance = await startWithContent(t);
  const { page } = await openPage(t, instance.portal, "management.html", await browserIn(t));
  const problems = [];
  // Where a hint wraps depends on the room it has, so try each narrow width in small steps.
  for (let width = 320; width <= 720; width += 4) {
    await page.setViewportSize({ width, height: 900 });
    const { count, broken } = await hintOptions(page);
    assert.ok(count > 0, "no hint names a command option");
    problems.push(...broken.map((option) => `${width}px: ${option}`));
  }
  assert.deepEqual(problems, []);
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

// How a result sits in its card: its table's first column; the text of each cell in the table's
// `column`, or of each value of an item, that lies outside the part of the card a reader sees; the
// values that break inside a word (anywhere but after a space, `&`, `=`, or `/`); and whether the
// table is wider than its group without scrolling.
function resultLayout(region, column) {
  return region.evaluate((element, column) => {
    const card = element.closest(".operation").getBoundingClientRect();
    const group = element.querySelector("[role=group]");
    const table = group?.querySelector("table");
    const view = (group ?? element).getBoundingClientRect();
    const left = Math.max(card.left, view.left);
    const right = Math.min(card.right, view.right);
    const names = table ? [...table.tHead.rows[0].cells].map((cell) => cell.textContent) : [];
    const index = names.indexOf(column);
    const cells = table ? (index < 0 ? [] : [...table.rows].map((row) => row.cells[index])) : [...element.querySelectorAll("dd")];
    const hidden = cells.length === 0 ? [`no ${column ?? "values"}`] : cells.filter((cell) => {
      const box = cell.getBoundingClientRect();
      return box.left < left - 0.5 || box.right > right + 0.5;
    }).map((cell) => cell.textContent);
    const broken = [];
    for (const cell of element.querySelectorAll("tbody td, dd")) {
      let top = null;
      let previous = "";
      const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        for (let at = 0; at < node.data.length; at++) {
          const range = document.createRange();
          range.setStart(node, at);
          range.setEnd(node, at + 1);
          const box = range.getClientRects()[0];
          if (box) {
            if (top !== null && box.top > top + 1 && !/[\s&=/]/.test(previous)) broken.push(`"${cell.textContent}" breaks after "${previous}"`);
            top = box.top;
          }
          previous = node.data[at];
        }
      }
    }
    const clipped = Boolean(table) && group.scrollWidth > group.clientWidth && !["auto", "scroll"].includes(getComputedStyle(group).overflowX);
    return { first: names[0], hidden, broken, clipped };
  }, column);
}

// A resource group write whose query value has hyphens, as an Azure client sends it.
const QUERY = "api-version=2021-04-01";
async function writeGroup(instance) {
  const write = await fetch(new URL(`/subscriptions/00000000-0000-0000-0000-000000000001/resourceGroups/rg1?${QUERY}`,
    instance.endpoints.resourceManager), { method: "PUT" });
  await write.arrayBuffer();
}

test("a_request_list_result_keeps_its_sequence_inside_its_card", async (t) => {
  const instance = await startInstance(t);
  await writeGroup(instance);
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const { page } = await openPage(t, instance.portal, "management.html", await browserIn(t, theme));
      await page.setViewportSize({ width: 1280, height: 800 });
      const answer = await portalRun(page, "azure-double request list", { after: "0" });
      assert.ok(answer.value.some((entry) => entry.query === QUERY), answer.text);
      const result = page.locator('form[data-command="azure-double request list"] [role=status]');
      assert.deepEqual(await resultLayout(result, "sequence"), { first: "sequence", hidden: [], broken: [], clipped: false });
    });
  }
});

test("a_request_show_result_keeps_its_values_inside_its_card", async (t) => {
  const instance = await startInstance(t);
  await writeGroup(instance);
  const listed = await getJson(instance.portal, `${PREFIX}/requests?after=0`);
  const entry = listed.body.find((item) => item.query === QUERY);
  assert.ok(entry, JSON.stringify(listed.body));
  for (const theme of Object.keys(themes)) {
    await t.test(theme, async (t) => {
      const { page } = await openPage(t, instance.portal, "management.html", await browserIn(t, theme));
      await page.setViewportSize({ width: 1280, height: 800 });
      const answer = await portalRun(page, "azure-double request show", { sequence: String(entry.sequence) });
      assert.deepEqual({ path: answer.value?.path, query: answer.value?.query }, { path: entry.path, query: QUERY }, answer.text);
      const result = page.locator('form[data-command="azure-double request show"] [role=status]');
      assert.deepEqual(await resultLayout(result), { first: undefined, hidden: [], broken: [], clipped: false });
    });
  }
});
