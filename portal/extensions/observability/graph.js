// A small, reusable graph canvas drawn by hand as SVG. It knows nothing about Azure: a page gives
// it nodes, edges and dots, and it reports what a person selects.
//
//   const graph = createGraph(root, { label, onDot, onNode, onToggle, reducedMotion });
//   graph.setModel({ nodes, edges });   // draws the nodes and the lines between them
//   graph.send({ id, path, ok, label, data });   // one dot: out along `path`, a pause, and back
//   graph.setHideDisabled(true);        // hides the nodes whose state is "off"
//   graph.toggle(nodeId);               // expands or collapses a node's resources
//   graph.zoom(1.25); graph.reset();    // the buttons; the wheel, a pinch and the keys do the same
//   graph.destroy();
//
// node  { id, label, kind: "clients"|"hub"|"service"|"unrouted", state: "on"|"off"|"neutral", column,
//         summary?, resources?: [{ id, label, group? }] }
// edge  { from, to }                      node ids
// dot   { id, path: [node ids], ok, duration, label, data }
//         `duration` is the real time the request took in ms; `data` comes back with onDot(data)
//
// With reducedMotion, nothing moves: each dot rests at its receiver in its result color, and a
// new resource appears without floating in. How fast a dot travels comes from timing.js.

import { TIMING, legMs } from "./timing.js";

const NS = "http://www.w3.org/2000/svg";
const COLUMN = 270;
const NODE = { w: 220, h: 64, gap: 28, row: 22 };
const MARGIN = 28;
const ZOOM = { min: 0.25, max: 4 };
const KEEP = 12;

const STYLE = `
  .og-node rect { fill: var(--colorNeutralBackground1, #fff); stroke-width: 2; }
  .og-node[data-state="on"] rect { stroke: var(--colorBrandForeground1, #0f6cbd); fill: var(--colorBrandBackground2, #ebf3fc); }
  .og-node[data-state="off"] rect { stroke: var(--colorNeutralStrokeAccessible, #616161); stroke-dasharray: 5 3; }
  .og-node[data-state="neutral"] rect { stroke: var(--colorNeutralForeground2, #424242); }
  .og-node text { fill: var(--colorNeutralForeground1, #242424); font: 14px var(--fontFamilyBase, sans-serif); }
  .og-node[data-state="off"] text { fill: var(--colorNeutralForeground2, #424242); }
  .og-node .og-glyph { fill: none; stroke-width: 2; stroke: var(--colorBrandForeground1, #0f6cbd); }
  .og-node[data-state="off"] .og-glyph { stroke: var(--colorNeutralForeground2, #424242); }
  .og-sub { font-size: 12px; }
  .og-line { stroke: var(--colorNeutralStroke1, #8a8a8a); stroke-width: 1.5; fill: none; }
  .og-dot circle.og-core { stroke: var(--colorNeutralBackground1, #fff); stroke-width: 1.5; }
  .og-dot[data-result="pending"] .og-core { fill: var(--colorBrandForeground1, #0f6cbd); }
  .og-dot[data-result="ok"] .og-core { fill: var(--colorStatusSuccessForeground1, #0e700e); }
  .og-dot[data-result="bad"] .og-core { fill: var(--colorStatusDangerForeground1, #b10e1c); }
  .og-dot .og-glow { opacity: .35; }
  .og-dot[data-result="pending"] .og-glow { fill: var(--colorBrandForeground1, #0f6cbd); }
  .og-dot[data-result="ok"] .og-glow { fill: var(--colorStatusSuccessForeground1, #0e700e); }
  .og-dot[data-result="bad"] .og-glow { fill: var(--colorStatusDangerForeground1, #b10e1c); }
  .og-dot .og-hit { fill: transparent; cursor: pointer; }
  .og-dot:focus-visible .og-hit { stroke: var(--colorStrokeFocus2, #000); stroke-width: 2; }
  .og-float { animation: og-float var(--og-float-ms, 900ms) ease-out both; }
  @keyframes og-float { from { opacity: 0; transform: translateY(18px); } to { opacity: 1; transform: none; } }
`;

function el(tag, attributes = {}, ...children) {
  const node = document.createElementNS(NS, tag);
  for (const [name, value] of Object.entries(attributes)) if (value !== undefined) node.setAttribute(name, String(value));
  node.append(...children);
  return node;
}

/** Where each visible node sits: columns left to right, nodes stacked in each column. */
export function layout(nodes, expanded = new Set()) {
  const boxes = new Map();
  const next = new Map();
  for (const node of nodes) {
    const rows = expanded.has(node.id) ? (node.resources ?? []).length + groupCount(node) : 0;
    const height = NODE.h + (rows ? rows * NODE.row + 12 : 0);
    const y = next.get(node.column) ?? 20;
    boxes.set(node.id, { x: 20 + node.column * COLUMN, y, w: NODE.w, h: height });
    next.set(node.column, y + height + NODE.gap);
  }
  return boxes;
}

function groupCount(node) {
  return new Set((node.resources ?? []).map((resource) => resource.group).filter(Boolean)).size;
}

// A line leaves a box at the middle of its right edge and enters the next at the middle of its left
// edge, so a resting dot never sits on a box's text.
const left = (box) => ({ x: box.x, y: box.y + NODE.h / 2 });
const right = (box) => ({ x: box.x + box.w, y: box.y + NODE.h / 2 });

// A line that would cross a box (a hub the request skips) is routed round it, and a dot that
// passes through a hub goes under its text; GUTTER is how far from a box's edge those turns are made.
const GUTTER = 14;

/** True when the straight segment a to b passes through the inside of `box`. */
function crossesBox(a, b, box) {
  let t0 = 0;
  let t1 = 1;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  for (const [p, q] of [[-dx, a.x - box.x], [dx, box.x + box.w - a.x], [-dy, a.y - box.y], [dy, box.y + box.h - a.y]]) {
    if (p === 0) { if (q <= 0) return false; continue; }
    const r = q / p;
    if (p < 0) { if (r > t1) return false; t0 = Math.max(t0, r); } else { if (r < t0) return false; t1 = Math.min(t1, r); }
  }
  return t1 - t0 > 1e-9;
}

/**
 * The points a line takes from the right edge of box `from` to the left edge of box `to`: straight
 * when nothing is in the way, otherwise out into the gutter, along a lane above every box, and down
 * into the gutter in front of `to`. `boxes` is every drawn box by node id.
 */
export function hopOf(from, to, boxes) {
  const a = boxes.get(from);
  const b = boxes.get(to);
  const start = right(a);
  const end = left(b);
  const blocked = [...boxes].some(([id, box]) => id !== from && id !== to && crossesBox(start, end, box));
  if (!blocked || end.x <= start.x + 2 * GUTTER) return [start, end];
  // One gutter above the top box, so the lane and a dot's glow stay inside boundsOf's margin.
  const lane = Math.min(...[...boxes.values()].map((box) => box.y)) - GUTTER;
  return [start, { x: start.x + GUTTER, y: start.y }, { x: start.x + GUTTER, y: lane }, { x: end.x - GUTTER, y: lane }, { x: end.x - GUTTER, y: end.y }, end];
}

/**
 * The points a dot follows along `path` (node ids; any not drawn are left out), or null when fewer
 * than two are drawn. A dot passing through a box goes under it, through the gap between that box
 * and the one below, so it never crosses the box's lettering.
 */
export function routeOf(path, boxes) {
  const known = path.filter((id) => boxes.has(id));
  if (known.length < 2) return null;
  const points = [right(boxes.get(known[0]))];
  for (let index = 1; index < known.length; index += 1) {
    points.push(...hopOf(known[index - 1], known[index], boxes).slice(1));
    if (index < known.length - 1) {
      const box = boxes.get(known[index]);
      const under = box.y + box.h + NODE.gap / 2;
      points.push({ x: box.x - GUTTER, y: left(box).y }, { x: box.x - GUTTER, y: under }, { x: box.x + box.w + GUTTER, y: under }, { x: box.x + box.w + GUTTER, y: right(box).y }, right(box));
    }
  }
  return points;
}

/** The box around every box in `boxes` plus a margin, or null when there are none. */
export function boundsOf(boxes) {
  const all = [...boxes.values()];
  if (!all.length) return null;
  const x1 = Math.min(...all.map((b) => b.x)) - MARGIN;
  const y1 = Math.min(...all.map((b) => b.y)) - MARGIN;
  const x2 = Math.max(...all.map((b) => b.x + b.w)) + MARGIN;
  const y2 = Math.max(...all.map((b) => b.y + b.h)) + MARGIN;
  return { x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
}

/** The view that shows `bounds` whole in a canvas of `width` by `height`, centered, never larger than 1. */
export function fitView(bounds, width, height) {
  if (!bounds) return { scale: 1, x: 0, y: 0 };
  const scale = Math.min(1, Math.max(ZOOM.min, Math.min(width / bounds.w, height / bounds.h)));
  return { scale, x: bounds.x - (width / scale - bounds.w) / 2, y: bounds.y - (height / scale - bounds.h) / 2 };
}

/**
 * Where a dot is `elapsed` milliseconds after it was sent: its position, whether it is travelling
 * or resting, and its color's phase. `points` is the path's centers, at least two.
 */
export function dotFrame(elapsed, points, leg, timing = TIMING) {
  const lengths = points.slice(1).map((point, index) => Math.hypot(point.x - points[index].x, point.y - points[index].y));
  const total = lengths.reduce((sum, length) => sum + length, 0) || 1;
  const along = (fraction) => {
    let left = fraction * total;
    for (let index = 0; index < lengths.length; index += 1) {
      if (left <= lengths[index] || index === lengths.length - 1) {
        const t = lengths[index] ? Math.min(1, left / lengths[index]) : 1;
        const a = points[index];
        const b = points[index + 1];
        return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
      }
      left -= lengths[index];
    }
    return points[points.length - 1];
  };
  if (elapsed < leg) return { ...along(elapsed / leg), phase: "out", done: false };
  if (elapsed < leg + timing.pauseMs) return { ...along(1), phase: "rest", done: false };
  const back = (elapsed - leg - timing.pauseMs) / leg;
  return { ...along(Math.max(0, 1 - back)), phase: "back", done: back >= 1 };
}

/** The view box after zooming by `factor` around (cx, cy), kept between the zoom limits. */
export function zoomAt(view, factor, cx, cy) {
  const scale = Math.min(ZOOM.max, Math.max(ZOOM.min, view.scale * factor));
  const ratio = scale / view.scale;
  return { scale, x: cx - (cx - view.x) / ratio, y: cy - (cy - view.y) / ratio };
}

export function createGraph(root, options = {}) {
  const { label = "Graph", onDot, onNode, onToggle, timing = TIMING, now = () => performance.now() } = options;
  let reduced = Boolean(options.reducedMotion);
  let model = { nodes: [], edges: [] };
  let hideDisabled = false;
  let view = { scale: 1, x: 0, y: 0 };
  let fitted = true; // the view follows the graph until a person pans or zooms
  let frame = 0;
  let boxes = new Map();
  const expanded = new Set();
  const seen = new Set();
  let drawnOnce = false; // a resource is new only once the first drawing has happened
  const live = [];

  const svg = el("svg", { class: "og-canvas", role: "group", "aria-label": label, tabindex: 0, width: "100%", height: "100%", style: "touch-action:none;display:block;min-height:420px" });
  const lines = el("g");
  const nodesLayer = el("g");
  const dotsLayer = el("g");
  const world = el("g");
  world.append(lines, nodesLayer, dotsLayer);
  svg.append(el("style", {}, STYLE), world);
  root.append(svg);

  const visible = () => model.nodes.filter((node) => !(hideDisabled && node.state === "off"));
  const fit = () => {
    const rect = svg.getBoundingClientRect();
    view = fitView(boundsOf(boxes), rect.width || 1000, rect.height || 600);
  };
  const place = () => {
    const rect = svg.getBoundingClientRect();
    const w = (rect.width || 1000) / view.scale;
    const h = (rect.height || 600) / view.scale;
    svg.setAttribute("viewBox", `${view.x} ${view.y} ${w} ${h}`);
  };

  function glyph(node) {
    // A neutral shape per kind; a provider declares no logo, so every service gets the same box mark.
    const shape = node.kind === "clients"
      ? el("circle", { cx: 22, cy: 24, r: 8 })
      : node.kind === "hub" ? el("path", { d: "M14 24h16M22 16v16" }) : el("rect", { x: 14, y: 16, width: 16, height: 16, rx: 3 });
    shape.setAttribute("class", "og-glyph");
    return shape;
  }

  function drawNode(node) {
    const box = boxes.get(node.id);
    const open = expanded.has(node.id);
    const state = { on: "running", off: "not loaded", neutral: "" }[node.state] ?? "";
    const group = el("g", { class: "og-node", "data-node": node.id, "data-state": node.state, "data-kind": node.kind, transform: `translate(${box.x} ${box.y})` });
    const hasResources = Array.isArray(node.resources) && node.state === "on";
    group.append(el("rect", { width: box.w, height: box.h, rx: 8 }), glyph(node),
      el("text", { "data-part": "title", x: 42, y: 28, "font-weight": 600 }, node.label),
      el("text", { "data-part": "status", class: "og-sub", x: 42, y: 52 }, node.summary ?? state));
    if (hasResources) {
      const count = (node.resources ?? []).length;
      // The accessible name ends with the visible text.
      const badge = `${open ? "−" : "+"}${count}`;
      const toggle = el("g", { role: "button", tabindex: 0, "aria-expanded": open, "aria-label": `${node.label}: ${open ? "hide" : "show"} resources ${badge}`, "data-toggle": node.id, style: "cursor:pointer" },
        el("rect", { x: box.w - 56, y: 36, width: 44, height: 22, rx: 11, fill: "none", stroke: "currentColor" }),
        el("text", { x: box.w - 34, y: 52, "text-anchor": "middle", class: "og-sub" }, badge));
      const activate = () => { api.toggle(node.id); onToggle?.(node.id, expanded.has(node.id)); };
      toggle.addEventListener("click", activate);
      toggle.addEventListener("keydown", (event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); activate(); } });
      group.append(toggle);
    }
    if (open) drawResources(group, node);
    if (onNode) group.addEventListener("dblclick", () => onNode(node));
    return group;
  }

  function drawResources(group, node) {
    let y = NODE.h + 4;
    let last;
    for (const resource of [...(node.resources ?? [])].sort((a, b) => String(a.group ?? "").localeCompare(String(b.group ?? "")))) {
      if (resource.group && resource.group !== last) {
        group.append(el("text", { class: "og-sub", x: 14, y: y + 12, "font-weight": 600 }, resource.group));
        y += NODE.row;
        last = resource.group;
      }
      const fresh = !seen.has(`${node.id}/${resource.id}`) && drawnOnce && !reduced;
      seen.add(`${node.id}/${resource.id}`);
      const row = el("text", { x: 24, y: y + 12, "data-resource": resource.id, class: fresh ? "og-float" : undefined, style: `--og-float-ms:${timing.floatMs}ms` }, resource.label);
      row.append(el("title", {}, resource.type ?? resource.id));
      group.append(row);
      y += NODE.row;
    }
  }

  function redraw() {
    const shown = visible();
    const ids = new Set(shown.map((node) => node.id));
    boxes = layout(shown, expanded);
    // The boxes are rebuilt, so a focused button is found again by its node and keeps the focus.
    const active = svg.getRootNode().activeElement;
    const focused = nodesLayer.contains(active) ? active.getAttribute("data-toggle") : null;
    nodesLayer.replaceChildren(...shown.map(drawNode));
    if (focused) [...nodesLayer.querySelectorAll("[data-toggle]")].find((toggle) => toggle.getAttribute("data-toggle") === focused)?.focus({ preventScroll: true });
    lines.replaceChildren(...model.edges.filter((edge) => ids.has(edge.from) && ids.has(edge.to)).map((edge) => {
      const points = hopOf(edge.from, edge.to, boxes).map((p) => `${p.x},${p.y}`).join(" ");
      return el("polyline", { class: "og-line", points });
    }));
    for (const dot of dotsLayer.querySelectorAll("[data-at]")) park(dot);
    if (fitted) fit();
    place();
    for (const node of model.nodes) for (const resource of node.resources ?? []) seen.add(`${node.id}/${resource.id}`);
    drawnOnce = true;
  }

  function pointsOf(path) {
    return routeOf(path, boxes);
  }

  function makeDot(dot) {
    const hit = el("circle", { class: "og-hit", r: 14 });
    const group = el("g", { class: "og-dot", role: "button", tabindex: 0, "data-dot": dot.id, "data-path": dot.path.join(","), "data-result": "pending", "aria-label": `${dot.label ?? `Request ${dot.id}`}: open trace` },
      hit, el("circle", { class: "og-glow", r: 11 }), el("circle", { class: "og-core", r: 5.5 }));
    const open = () => onDot?.(dot.data);
    group.addEventListener("click", open);
    group.addEventListener("keydown", (event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); open(); } });
    return group;
  }

  function tick() {
    frame = 0;
    const time = now();
    for (const item of [...live]) {
      const points = pointsOf(item.dot.path);
      const state = points && dotFrame(time - item.start, points, item.leg, timing);
      if (!state || state.done) { item.element.remove(); live.splice(live.indexOf(item), 1); continue; }
      item.element.setAttribute("transform", `translate(${state.x} ${state.y})`);
      item.element.setAttribute("data-result", state.phase === "out" ? "pending" : item.dot.ok ? "ok" : "bad");
    }
    if (live.length) frame = requestAnimationFrame(tick);
  }

  // A resting dot sits above its box, so it goes where the box goes.
  function park(element) {
    const box = boxes.get(element.getAttribute("data-at"));
    if (box) element.setAttribute("transform", `translate(${box.x + 16 + element.getAttribute("data-slot") * 14} ${box.y - 12})`);
  }

  function rest(dot) {
    if (!pointsOf(dot.path)) return;
    const receiver = dot.path.filter((id) => boxes.has(id)).pop();
    const element = makeDot(dot);
    const index = [...dotsLayer.children].filter((child) => child.getAttribute("data-at") === receiver).length % KEEP;
    element.setAttribute("data-at", receiver);
    element.setAttribute("data-slot", index);
    park(element);
    element.setAttribute("data-result", dot.ok ? "ok" : "bad");
    dotsLayer.append(element);
    while (dotsLayer.children.length > KEEP) dotsLayer.firstChild.remove();
  }

  const api = {
    setModel(next) { model = next; redraw(); },
    send(dot) {
      if (!pointsOf(dot.path)) return;
      if (reduced) return rest(dot);
      const element = makeDot(dot);
      dotsLayer.append(element);
      live.push({ dot, element, start: now(), leg: legMs(dot.duration, timing) });
      if (!frame) frame = requestAnimationFrame(tick);
    },
    setHideDisabled(value) { hideDisabled = Boolean(value); redraw(); },
    toggle(id) { if (expanded.delete(id)) { /* collapsed */ } else expanded.add(id); redraw(); },
    isExpanded: (id) => expanded.has(id),
    setReducedMotion(value) { reduced = Boolean(value); if (reduced) { live.splice(0).forEach((item) => item.element.remove()); } },
    zoom(factor) { fitted = false; const rect = svg.getBoundingClientRect(); view = zoomAt(view, factor, view.x + (rect.width || 1000) / 2 / view.scale, view.y + (rect.height || 600) / 2 / view.scale); place(); },
    reset() { fitted = true; fit(); place(); },
    view: () => ({ ...view }),
    liveDots: () => live.length,
    destroy() { watcher?.disconnect(); if (frame) cancelAnimationFrame(frame); svg.remove(); },
  };

  const pointer = new Map();
  // While the view follows the graph, a resized canvas fits the graph again.
  const watcher = typeof ResizeObserver === "function" ? new ResizeObserver(() => { if (fitted && boxes.size) { fit(); place(); } }) : null;
  watcher?.observe(svg);
  let pinch = 0;
  svg.addEventListener("wheel", (event) => {
    event.preventDefault();
    fitted = false;
    const rect = svg.getBoundingClientRect();
    const cx = view.x + (event.clientX - rect.left) / view.scale;
    const cy = view.y + (event.clientY - rect.top) / view.scale;
    view = zoomAt(view, event.deltaY < 0 ? 1.15 : 1 / 1.15, cx, cy);
    place();
  }, { passive: false });
  svg.addEventListener("pointerdown", (event) => { if (event.target.closest?.(".og-dot,[data-toggle]")) return; pointer.set(event.pointerId, { x: event.clientX, y: event.clientY }); svg.setPointerCapture?.(event.pointerId); });
  svg.addEventListener("pointermove", (event) => {
    const last = pointer.get(event.pointerId);
    if (!last) return;
    fitted = false;
    pointer.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (pointer.size === 2) {
      const [a, b] = [...pointer.values()];
      const span = Math.hypot(a.x - b.x, a.y - b.y);
      if (pinch) { const rect = svg.getBoundingClientRect(); view = zoomAt(view, span / pinch, view.x + ((a.x + b.x) / 2 - rect.left) / view.scale, view.y + ((a.y + b.y) / 2 - rect.top) / view.scale); place(); }
      pinch = span;
    } else if (pointer.size === 1) {
      view = { ...view, x: view.x - (event.clientX - last.x) / view.scale, y: view.y - (event.clientY - last.y) / view.scale };
      place();
    }
  });
  const release = (event) => { pointer.delete(event.pointerId); pinch = 0; };
  svg.addEventListener("pointerup", release);
  svg.addEventListener("pointercancel", release);
  svg.addEventListener("keydown", (event) => {
    if (event.target !== svg) return;
    const step = 40 / view.scale;
    const moves = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] };
    if (moves[event.key]) { fitted = false; view = { ...view, x: view.x + moves[event.key][0], y: view.y + moves[event.key][1] }; place(); }
    else if (event.key === "+" || event.key === "=") api.zoom(1.25);
    else if (event.key === "-") api.zoom(0.8);
    else if (event.key === "0") api.reset();
    else return;
    event.preventDefault();
  });
  return api;
}
