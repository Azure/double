// Checks how the management pages lay out their cards, in each operating system theme and at a
// wide and a narrow width: a card's content starts at the card's padding, as it does on every
// card, so no card opens with a band of empty space above its heading.

import assert from "node:assert/strict";
import test from "node:test";
import { themes } from "../../launch.mjs";
import { startWithContent } from "./directory.mjs";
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
