// The observability page: every service as a box, the lines requests travel, and a dot for each
// request as it happens. It reads the server's own routes through context.api.fetch and draws with
// the reusable graph canvas next to it. It names no provider.

import { createGraph } from "./graph.js";
import { applyDeletes, applyEvents, buildModel, dotOf, remember, servicesOf, tenantNames, traceOf } from "./model.js";

const POLL_MS = 1000;
const RECENT = 12;
const PAGE = 500;
const MAX_PAGES = 10;
const ACTIVITY = "/api/management/monitor/activity-log";
const TENANTS = "/api/management/tenants";
const GONE = "The request log no longer holds this request";

const WHAT_IT_SHOWS = "Every Azure Double service is a box, and a line runs to it from where its requests arrive: Resource Manager for Resource Manager requests, and Clients for the rest. "
  + "A request that no single service can be named for ends at Unrouted. "
  + "A dot travels the line for each request, slowed so you can follow it, rests at the receiver, and flows back.";
const COLORS = "A blue box is a service that is loaded and running. A gray box with a dashed outline is a service that is installed but not loaded. "
  + "A dot turns green when the answer is a success (status 100 to 399) and red when it is an error (400 and above).";
const WHAT_YOU_CAN_DO = "Drag to pan, scroll or pinch to zoom, and use the buttons or the plus, minus and arrow keys with the canvas focused. "
  + "Choose a dot, or its row in the list below, to open the raw trace. Expand a service with its + button to see its resources.";

const STYLE = `
  .obs-page { display: grid; gap: var(--spacingVerticalM, 12px); }
  .obs-explain { display: grid; grid-template-columns: repeat(auto-fit, minmax(16rem, 1fr)); gap: var(--spacingHorizontalL, 16px); }
  .obs-lede { margin: 0; max-width: 72ch; color: var(--colorNeutralForeground2); font-size: var(--fontSizeBase300, 14px); line-height: 1.4; }
  .obs-controls { display: flex; flex-wrap: wrap; gap: var(--spacingHorizontalL, 16px); align-items: center; }
  .obs-zoom { display: flex; gap: var(--spacingHorizontalS, 8px); }
  .obs-stage { height: clamp(420px, calc(100vh - 330px), 760px); border: 1px solid var(--colorNeutralStroke1); border-radius: var(--borderRadiusMedium, 4px); background: var(--colorNeutralBackground2); overflow: hidden; }
  .obs-stage .og-canvas:focus-visible { outline: 2px solid var(--colorStrokeFocus2); outline-offset: -4px; }
  .obs-pane { position: fixed; right: 0; bottom: 0; z-index: 20; box-sizing: border-box; inline-size: min(32rem, 100vw); display: flex; flex-direction: column; gap: var(--spacingVerticalS, 8px); padding: var(--spacingHorizontalL, 16px); background: var(--colorNeutralBackground1); color: var(--colorNeutralForeground1); border-inline-start: 1px solid var(--colorNeutralStroke1); box-shadow: var(--shadow16, -4px 0 16px rgba(0,0,0,.2)); overflow: hidden; }
  .obs-pane:focus-visible { outline: 2px solid var(--colorStrokeFocus2); outline-offset: -4px; }
  .obs-pane-head { display: flex; align-items: center; justify-content: space-between; gap: var(--spacingHorizontalM, 12px); }
  .obs-pane h2 { margin: 0; font-size: var(--fontSizeBase500, 20px); }
  .obs-pane p { margin: 0; overflow-wrap: anywhere; }
  .obs-trace { flex: 1 1 auto; min-height: 0; overflow: auto; margin: 0; padding: var(--spacingHorizontalM, 12px); background: var(--colorNeutralBackground3); font-family: var(--fontFamilyMonospace, monospace); font-size: var(--fontSizeBase200, 12px); white-space: pre-wrap; overflow-wrap: anywhere; }
  .obs-list .ext-table td, .obs-list .ext-table th { overflow-wrap: anywhere; }
`;

async function json(api, path) {
  const response = await api.fetch(path, { headers: { Accept: "application/json" } });
  if (!response.ok) throw new Error(`${path} answered ${response.status}.`);
  return response.json();
}

/**
 * The items after `after`, page by page, as the server numbers them; `key` reads an item's sequence.
 * A poll reads at most `MAX_PAGES` pages and stops at a full page that does not move the cursor,
 * so a server that repeats a page cannot hold the page in a loop; the next poll goes on from the last item read.
 */
async function readAfter(api, path, after, key) {
  const items = [];
  for (let pages = 0; pages < MAX_PAGES; pages += 1) {
    const page = await json(api, `${path}?after=${after}&limit=${PAGE}`);
    // Keep only what moves the cursor forward: a repeated or backward page adds no row and no dot.
    // The cursor moves on each accepted item, so the last one accepted is the high-water mark.
    const start = after;
    for (const item of page) {
      if (key(item) > after) {
        items.push(item);
        after = key(item);
      }
    }
    if (after === start || page.length < PAGE) break;
  }
  return items;
}

export function mount(root, context) {
  const { h, button, field } = context.ui;
  const { api } = context;
  const reducedQuery = matchMedia("(prefers-reduced-motion: reduce)");
  const entries = new Map();
  const known = new Map();
  const deletes = new Map();
  let services = [];
  let reads;
  let tenants = [];
  let tenantsRead = false;
  let signature = "";
  let lastRequest = 0;
  let lastEvent = 0;
  let baseline = true;
  let stopped = false;
  let timer = 0;
  let removeBlade = null;

  const status = h("div", { role: "status", class: "obs-status" });
  const stage = h("div", { class: "obs-stage" });
  const listHost = h("div", { class: "obs-list" });
  const graph = createGraph(stage, {
    label: "Azure Double services and the requests between them",
    reducedMotion: reducedQuery.matches,
    onDot: (entry) => openTrace(entry),
  });
  const onMotion = () => graph.setReducedMotion(reducedQuery.matches);
  reducedQuery.addEventListener("change", onMotion);

  const hide = h("fluent-switch", { "data-control": "hide-disabled" });
  hide.addEventListener("change", () => graph.setHideDisabled(hide.checked));
  const controls = h("div", { class: "obs-controls" },
    field({ label: "Hide services that are not loaded", description: "Removes the gray boxes and their lines, so only running services show.", control: hide }),
    h("div", { role: "group", "aria-label": "Zoom", class: "obs-zoom" },
      button("Zoom in", () => graph.zoom(1.25)), button("Zoom out", () => graph.zoom(0.8)), button("Reset view", () => graph.reset())));

  root.append(h("div", { class: "obs-page" },
    h("style", {}, STYLE),
    status, controls, stage,
    h("div", { class: "obs-explain" },
      h("p", { class: "obs-lede" }, WHAT_IT_SHOWS),
      h("p", { class: "obs-lede" }, COLORS),
      h("p", { class: "obs-lede" }, WHAT_YOU_CAN_DO)),
    listHost));

  function redraw() {
    const model = buildModel({ services, resources: [...known.values()], tenants });
    const next = JSON.stringify(model);
    if (next === signature) return;
    signature = next;
    graph.setModel(model);
  }

  function rowOf(entry) {
    return h("tr", { "data-row": entry.sequence },
      h("th", { scope: "row" }, String(entry.sequence)),
      h("td", {}, `${entry.method} ${entry.path}`),
      h("td", {}, String(entry.status)),
      h("td", {}, button("Open trace", (event) => openTrace(entry, event.currentTarget ?? document.activeElement), { "aria-label": `Open trace for request ${entry.sequence}`, appearance: "subtle" })));
  }

  // The list grows by new rows at the top and drops the oldest, so a row a person is on stays in place.
  const tbody = h("tbody", {});
  const emptyNote = h("div", { class: "ext-empty" }, h("p", { class: "ext-empty-title" }, "No requests yet"), h("p", {}, "Call any Azure Double endpoint and its dot appears here and on the graph."));
  listHost.append(emptyNote, h("div", { class: "ext-table-wrap", role: "region", "aria-label": "Recent requests", tabindex: 0, hidden: true },
    h("table", { class: "ext-table" }, h("caption", {}, "Recent requests"),
      h("thead", {}, h("tr", {}, ["Request", "Method and path", "Result", "Trace"].map((title) => h("th", { scope: "col" }, title)))), tbody)));

  function addRows(added) {
    for (const entry of added) tbody.prepend(rowOf(entry));
    while (tbody.children.length > RECENT) tbody.lastElementChild.remove();
    emptyNote.hidden = tbody.children.length > 0;
    listHost.lastElementChild.hidden = tbody.children.length === 0;
  }

  function closePane(opener) {
    if (!removeBlade) return;
    const sequence = pane?.dataset.sequence;
    removePane();
    dropSequence();
    const target = opener?.isConnected && opener !== document.body ? opener
      : tbody.querySelector(`[data-row="${sequence}"] button, [data-row="${sequence}"] fluent-button`) ?? stage.querySelector(".og-canvas");
    target?.focus?.();
  }

  function removePane() {
    removeBlade?.();
    removeBlade = null;
    pane = null;
  }

  // The pane no longer shows what the address names, so a reload must not open it.
  function dropSequence() {
    if (context.page.params.has("sequence")) context.page.set({ sequence: "" }, { replace: true });
  }

  let pane = null;
  // Only the latest choice of a trace is shown, whichever read answers first.
  let chosen = 0;

  async function readHeld(sequence) {
    const [held] = await json(api, `/api/management/requests?after=${sequence - 1}&limit=1`);
    return held?.sequence === sequence ? held : null;
  }

  async function openTrace(entry, opener = document.activeElement) {
    // The trace is the entry as the recorder listed it. One read after the one before it says whether the recorder still holds it.
    const turn = ++chosen;
    dropSequence();
    let note = "";
    try {
      if (!await readHeld(entry.sequence)) note = `${GONE}, so this is the copy the page read earlier.`;
    } catch { note = "The request log could not be read, so this is the copy the page read earlier."; }
    if (turn === chosen && !stopped) showPane(entry.sequence, entry, note, opener);
  }

  /** Opens the trace of the request the address names, or closes the pane when it names none. */
  async function followAddress(params) {
    const turn = ++chosen;
    const sequence = Number(params.get("sequence") ?? "");
    if (!Number.isSafeInteger(sequence) || sequence < 1) { removePane(); return; }
    let held = null;
    let note = "";
    try {
      held = await readHeld(sequence);
      if (!held) note = `${GONE}.`;
    } catch { note = "The request log could not be read."; }
    if (turn === chosen && !stopped) showPane(sequence, held, note, null);
  }

  function showPane(sequence, raw, note, opener) {
    removePane();
    const top = Math.max(0, Math.ceil(document.querySelector("header")?.getBoundingClientRect().bottom ?? 0));
    const title = h("h2", { id: `obs-trace-title-${sequence}` }, `Request ${sequence}`);
    pane = h("aside", { class: "obs-pane", role: "dialog", "aria-labelledby": title.id, "data-surface": "trace", "data-sequence": sequence, tabindex: -1, style: `top:${top}px` },
      h("div", { class: "obs-pane-head" }, title, context.ui.iconButton("dismiss", "Close", () => closePane(opener))),
      raw ? h("p", {}, "The raw trace from the request log: no headers, credentials or bodies.") : null,
      raw ? h("p", { "data-field": "correlation" }, `Correlation ID: ${raw.correlationId ?? "none"}`) : null,
      note ? h("p", { "data-field": "expired" }, note) : null,
      raw ? h("pre", { class: "obs-trace", tabindex: 0, "aria-label": "Raw trace" }, JSON.stringify(traceOf(raw), null, 2)) : null);
    const onKey = (event) => { if (event.key === "Escape") { event.preventDefault(); closePane(opener); } };
    document.addEventListener("keydown", onKey);
    const remove = context.overlay(pane);
    removeBlade = () => { document.removeEventListener("keydown", onKey); remove(); };
    pane.focus();
  }

  async function poll() {
    try {
      // A service selection can omit either operation. The listing is fixed for this instance.
      if (!reads) {
        const { operations } = await json(api, "/api/management");
        reads = new Set(operations.filter((op) => op.method === "GET").map((op) => op.path));
      }
      const [report, requests, events] = await Promise.all([
        json(api, "/api/status"),
        readAfter(api, "/api/management/requests", lastRequest, (item) => item.sequence),
        reads.has(ACTIVITY) ? readAfter(api, ACTIVITY, lastEvent, (item) => Number(item.properties?.requestSequence)) : [],
      ]);
      services = servicesOf(report);
      if (!tenantsRead && reads.has(TENANTS)) {
        // A failed read is tried again at the next poll, so a passing error does not leave the tenant level empty for good.
        try { tenants = tenantNames(await json(api, TENANTS)); tenantsRead = true; } catch (error) { console.warn("The observability view could not read the tenants.", error); }
      }
      // Keep every request of this poll until the events are applied, then cut to the bound below.
      remember(entries, requests, 0, Infinity);
      if (requests.length) lastRequest = requests[requests.length - 1].sequence;
      // An event names its request by sequence, so it waits until that request has been read: applying it sooner
      // would put its resource on the Resource Manager box, and the cursor would move past it. It is read again at the next poll.
      const ready = events.filter((event) => Number(event.properties?.requestSequence) <= lastRequest);
      applyDeletes(known, deletes, requests);
      const added = applyEvents(known, ready, entries, services, deletes);
      if (ready.length) lastEvent = Number(ready[ready.length - 1].properties?.requestSequence) || lastEvent;
      redraw();
      const fresh = [];
      for (const entry of requests) {
        const dot = dotOf(entry, services);
        if (!dot) continue;
        fresh.push(entry);
        if (!baseline) graph.send(dot);
      }
      addRows(fresh.slice(-RECENT));
      remember(entries, [], lastEvent);
      if (added.length && !baseline) context.announce(`${added.length} new resource${added.length === 1 ? "" : "s"}`);
      baseline = false;
      status.replaceChildren();
    } catch (error) {
      status.replaceChildren(h("fluent-message-bar", { intent: "error", role: "alert" }, "The services and requests could not be read. The page tries again in a moment."));
      console.warn("The observability view could not read the server.", error);
    }
    if (!stopped) timer = setTimeout(poll, POLL_MS);
  }

  const unlisten = context.page.listen(() => void followAddress(context.page.params));
  void followAddress(context.page.params);
  void poll();
  return () => { stopped = true; unlisten(); clearTimeout(timer); reducedQuery.removeEventListener("change", onMotion); graph.destroy(); removeBlade?.(); };
}
