// The graph canvas's rules that need no browser: how long a request's dot takes, where it is at
// each moment, how zooming keeps the point under the pointer, and where nodes sit.
//
//   node --test extensions/tests/observability-graph.test.mjs

import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { dotFrame, layout, zoomAt } from "../observability/graph.js";
import { TIMING, legMs, lifeMs } from "../observability/timing.js";

describe("timing", () => {
  test("slows a request by the factor, within the minimum and maximum a leg may take", () => {
    assert.equal(legMs(0), TIMING.minLegMs);
    assert.equal(legMs(undefined), TIMING.minLegMs);
    assert.equal(legMs(50), Math.min(TIMING.maxLegMs, 50 * TIMING.slowFactor));
    assert.equal(legMs(1_000_000), TIMING.maxLegMs);
  });

  test("a dot's life is out, a pause and back", () => {
    assert.equal(lifeMs(0), 2 * TIMING.minLegMs + TIMING.pauseMs);
  });

  test("every number comes from one frozen object", () => {
    assert.ok(Object.isFrozen(TIMING));
    const quick = { ...TIMING, slowFactor: 1, minLegMs: 10, pauseMs: 5 };
    assert.equal(lifeMs(0, quick), 25);
  });
});

describe("a dot's frame", () => {
  const points = [{ x: 0, y: 0 }, { x: 100, y: 0 }, { x: 100, y: 100 }];
  const leg = 1000;

  test("travels out along the path, rests at the receiver, then flows back", () => {
    assert.deepEqual(dotFrame(0, points, leg), { x: 0, y: 0, phase: "out", done: false });
    assert.deepEqual(dotFrame(500, points, leg), { x: 100, y: 0, phase: "out", done: false });
    assert.deepEqual(dotFrame(750, points, leg), { x: 100, y: 50, phase: "out", done: false });
    assert.deepEqual(dotFrame(leg + TIMING.pauseMs / 2, points, leg), { x: 100, y: 100, phase: "rest", done: false });
    const back = dotFrame(leg + TIMING.pauseMs + 500, points, leg);
    assert.deepEqual([back.x, back.y, back.phase], [100, 0, "back"]);
  });

  test("is done once it has flowed back to the start", () => {
    assert.equal(dotFrame(2 * leg + TIMING.pauseMs, points, leg).done, true);
    assert.equal(dotFrame(2 * leg + TIMING.pauseMs - 1, points, leg).done, false);
  });
});

describe("zoom", () => {
  test("keeps the point under the pointer where it was", () => {
    const view = { scale: 1, x: 0, y: 0 };
    const zoomed = zoomAt(view, 2, 300, 200);
    assert.equal(zoomed.scale, 2);
    // The point (300, 200) is at the same screen offset before and after.
    assert.equal((300 - view.x) * view.scale, (300 - zoomed.x) * zoomed.scale);
    assert.equal((200 - view.y) * view.scale, (200 - zoomed.y) * zoomed.scale);
  });

  test("stops at the smallest and largest scale", () => {
    assert.equal(zoomAt({ scale: 1, x: 0, y: 0 }, 1000, 0, 0).scale, 4);
    assert.equal(zoomAt({ scale: 1, x: 0, y: 0 }, 0.0001, 0, 0).scale, 0.25);
  });
});

describe("layout", () => {
  const nodes = [
    { id: "clients", column: 0 },
    { id: "a", column: 3, resources: [{ id: "r1" }, { id: "r2", group: "g" }] },
    { id: "b", column: 3 },
  ];

  test("puts a column's nodes in a stack and a column to the right of the previous one", () => {
    const boxes = layout(nodes);
    assert.ok(boxes.get("clients").x < boxes.get("a").x);
    assert.equal(boxes.get("a").x, boxes.get("b").x);
    assert.ok(boxes.get("b").y > boxes.get("a").y + boxes.get("a").h);
  });

  test("makes an expanded node taller by a row per resource and per group heading, and moves the nodes under it", () => {
    const closed = layout(nodes);
    const open = layout(nodes, new Set(["a"]));
    assert.ok(open.get("a").h > closed.get("a").h);
    assert.equal(open.get("b").y - closed.get("b").y, open.get("a").h - closed.get("a").h);
    assert.equal(open.get("clients").h, closed.get("clients").h);
  });
});
