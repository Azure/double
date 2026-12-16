// The graph canvas's rules that need no browser: how long a request's dot takes, where it is at
// each moment, how zooming keeps the point under the pointer, and where nodes sit.
//
//   node --test extensions/tests/observability-graph.test.mjs

import assert from "node:assert/strict";
import { describe, test } from "node:test";
import * as graph from "../observability/graph.js";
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

describe("a dot's route", () => {
  // The real shape: clients, then the Resource Manager and Entra hubs, then the services, one column each.
  const stack = (extra = {}) => [
    { id: "clients", column: 0 },
    { id: "arm", column: 1, resources: [{ id: "a1" }, { id: "a2", group: "g" }, { id: "a3" }] },
    { id: "entra", column: 2 },
    { id: "service:one", column: 3, resources: [{ id: "r1" }, { id: "r2" }] },
    { id: "service:two", column: 3 },
    ...(extra.more ?? []),
  ];
  const layouts = {
    collapsed: () => layout(stack()),
    "hub and service expanded": () => layout(stack(), new Set(["arm", "service:one"])),
  };
  // The paths the model really sends: through the Resource Manager, straight to Entra (skipping the
  // Resource Manager column), and on to a service either way.
  const paths = [
    ["clients", "arm"],
    ["clients", "arm", "entra"],
    ["clients", "arm", "entra", "service:two"],
    ["clients", "entra"],
    ["clients", "entra", "service:one"],
    ["clients", "entra", "service:two"],
  ];
  const inside = (box, p) => p.x > box.x + 0.5 && p.x < box.x + box.w - 0.5 && p.y > box.y + 0.5 && p.y < box.y + box.h - 0.5;
  const sample = (points, leg, step = 5) => {
    const frames = [];
    for (let t = 0; t <= 2 * leg + TIMING.pauseMs; t += step) frames.push(dotFrame(t, points, leg));
    return frames;
  };

  for (const [name, make] of Object.entries(layouts)) {
    for (const path of paths) {
      test(`${path.join(" > ")} never crosses a box, out or back (${name})`, () => {
        const boxes = make();
        const points = graph.routeOf(path, boxes);
        assert.ok(points && points.length >= 2);
        const frames = sample(points, 2000);
        assert.ok(frames.some((f) => f.phase === "out") && frames.some((f) => f.phase === "back"));
        for (const f of frames) for (const [id, box] of boxes) assert.ok(!inside(box, f), `${f.phase} at ${f.x},${f.y} is inside ${id}`);
      });
    }

    test(`a line between two boxes follows the same route a dot takes (${name})`, () => {
      const boxes = make();
      for (const [from, to] of [["clients", "entra"], ["clients", "arm"], ["arm", "entra"], ["entra", "service:two"]]) {
        const points = graph.routeOf([from, to], boxes);
        assert.deepEqual(graph.hopOf(from, to, boxes), points);
        for (const f of sample(points, 1000)) for (const [id, box] of boxes) assert.ok(!inside(box, f), `line ${from}>${to} crosses ${id}`);
      }
    });

    test(`leaves the sender's right edge and rests at the receiver's left edge, as before (${name})`, () => {
      const boxes = make();
      const path = ["clients", "arm", "entra", "service:one"];
      const points = graph.routeOf(path, boxes);
      const first = boxes.get("clients");
      const last = boxes.get("service:one");
      assert.deepEqual(points[0], { x: first.x + first.w, y: first.y + 32 });
      assert.deepEqual(points.at(-1), { x: last.x, y: last.y + 32 });
    });
  }

  test("a ten-service roster's detour keeps the dot's whole glow inside the fitted view", () => {
    const GLOW = 11; // the og-glow radius in graph.js
    const nodes = [
      { id: "clients", column: 0 },
      { id: "arm", column: 1 },
      { id: "entra", column: 2 },
      ...Array.from({ length: 10 }, (_, index) => ({ id: `service:s${index}`, column: 3 })),
    ];
    const boxes = layout(nodes);
    const bounds = graph.boundsOf(boxes);
    // A canvas wide and short enough that the graph is limited by its height: the view shows the bounds top to bottom and no more.
    const width = 1600;
    const height = 500;
    const view = graph.fitView(bounds, width, height);
    assert.ok(view.scale < 1 && height / bounds.h < width / bounds.w, "the graph is height-limited");
    const seen = { x1: view.x, y1: view.y, x2: view.x + width / view.scale, y2: view.y + height / view.scale };
    for (const path of [["clients", "entra"], ["clients", "entra", "service:s0"], ["clients", "entra", "service:s9"], ["clients", "arm", "entra", "service:s9"]]) {
      for (const p of graph.routeOf(path, boxes)) {
        assert.ok(p.y - GLOW >= seen.y1 && p.y + GLOW <= seen.y2, `${path.join(">")}: glow at y=${p.y} leaves the view ${seen.y1}..${seen.y2}`);
        assert.ok(p.x - GLOW >= seen.x1 && p.x + GLOW <= seen.x2, `${path.join(">")}: glow at x=${p.x} leaves the view`);
      }
    }
  });

  test("a neighbouring hop stays a straight two-point line", () => {
    const boxes = layout(stack());
    assert.equal(graph.routeOf(["arm", "entra"], boxes).length, 2);
    assert.equal(graph.routeOf(["entra", "service:one"], boxes).length, 2);
  });

  test("ignores a box that is not drawn and needs two to make a route", () => {
    const boxes = layout(stack());
    assert.equal(graph.routeOf(["clients", "hidden"], boxes), null);
    assert.equal(graph.routeOf(["clients", "hidden", "arm"], boxes).length, 2);
  });
});
