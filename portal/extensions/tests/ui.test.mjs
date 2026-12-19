// Behavior of the helper that writes a time for a person. It needs no browser: the helper reads
// only the value it is given and the machine's locale.
//
// Run from the portal folder: node --test extensions/tests/ui.test.mjs

import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { formatTime } from "../ui.js";

describe("formatTime", () => {
  test("writes an absolute date and time for a valid instant", () => {
    const text = formatTime("2026-03-04T05:06:00Z");
    assert.match(text, /2026/);
    assert.notEqual(text, "2026-03-04T05:06:00Z", "the raw timestamp is not what a person reads");
  });

  test("accepts a number of milliseconds and a Date", () => {
    const instant = Date.UTC(2026, 2, 4, 5, 6);
    assert.equal(formatTime(instant), formatTime(new Date(instant)));
    assert.equal(formatTime(instant), formatTime("2026-03-04T05:06:00Z"));
  });

  test("writes nothing for a value that says there is no time", () => {
    for (const missing of [null, undefined, ""]) {
      assert.equal(formatTime(missing), "", `${String(missing)} reads as no time, not as 1970`);
    }
  });

  test("gives a value that is not a time back as text", () => {
    assert.equal(formatTime("not a time"), "not a time");
  });
});
