// The service catalog: a header action that opens a panel listing, for each emulated service, what
// is fully emulated and what is known but not yet covered, grouped by the five surfaces a service
// has. It reads the catalog files the build generates under ./data and never holds a list of its
// own. A record that is malformed is skipped and reported; a file that cannot be read affects only
// its own service; the rest of the portal never depends on any of this.

import { STATES, SURFACES, acceptanceSummary, countRows, emptyGroupText, latestOption, selectRows, skippedSentence, validateCatalog, versionOptions } from "./model.js";
import { readCoverageV2 } from "./coverage-v2.js";
import { coveragePanel } from "./coverage-view.js";

const DATA = new URL("./data/", import.meta.url);
const STYLES = new URL("./catalog.css", import.meta.url);

const LEDE = "Each service Azure Double emulates is listed here with what it answers today and what it does not yet. "
  + "Fully emulated means a released client has been shown working against it. "
  + "Discovered, not yet covered means documentation or client code shows the capability exists, but Azure Double does not emulate it yet.";
const NOTE = "Azure Double is a testing tool and is not for production use.";
const VERSION_HINT = "Choose an API version to see the operations and behavior that version has, or an SDK version to see what that released client was accepted on. "
  + "Gaps that do not depend on the client stay in view. The newest API version is chosen at first.";
const SERVICES_HINT = "Each tab is one emulated service. A service with no catalog record yet has not published the records this page reads.";

function addStyles(h) {
  if ([...document.styleSheets].some((sheet) => sheet.href === STYLES.href)) return Promise.resolve();
  return new Promise((done) => {
    const link = h("link", { rel: "stylesheet", href: STYLES.href });
    // A missing stylesheet must not keep the panel from opening.
    link.addEventListener("load", done);
    link.addEventListener("error", done);
    document.head.append(link);
  });
}

async function readJson(name) {
  const response = await fetch(new URL(name, DATA), { headers: { Accept: "application/json" } });
  if (!response.ok) throw new Error(`The server answered ${response.status}.`);
  return response.json();
}

export function mount(root, context) {
  const { h, button, iconButton, uniqueId } = context.ui;
  let drawer = null;
  let loaded = null;
  let removeDrawer = null;

  function hint(label, text) {
    const textId = uniqueId("cat-hint-text");
    const note = h("p", { id: textId, class: "cat-hint-text", hidden: true }, text);
    const toggle = h("button", { type: "button", class: "cat-hint", "aria-label": label, "aria-expanded": "false", "aria-controls": textId, title: label }, "?");
    toggle.addEventListener("click", () => {
      const open = toggle.getAttribute("aria-expanded") !== "true";
      toggle.setAttribute("aria-expanded", String(open));
      note.hidden = !open;
    });
    return { toggle, note, textId };
  }

  function stateCell(row) {
    return h("td", { class: "cat-state", "data-state": row.state },
      h("span", { class: "cat-mark", "aria-hidden": "true" }, row.state === "emulated" ? "✓" : "○"), STATES[row.state]);
  }

  function detailsCell(row) {
    const parts = [];
    if (row.reason) parts.push(h("p", {}, row.reason));
    if (row.acceptance.result === "passed") parts.push(h("p", {}, `Accepted with ${row.acceptance.clients.join(", ")}.`));
    if (row.source) parts.push(h("p", {}, h("a", { href: row.source, target: "_blank", rel: "noopener noreferrer", "aria-label": `Source for ${row.name}` }, "Source")));
    return h("td", { class: "cat-details" }, parts);
  }

  function surfaceSection(service, surface, rows, notes = {}, allRows = rows, classifiedBy = "hand") {
    const headingId = uniqueId("cat-surface");
    const note = notes[surface.id];
    const text = emptyGroupText({ note, otherVersions: allRows.length > 0, classifiedBy });
    const empty = h("p", { class: "cat-none cat-surface-note", ...(note ? { "data-note": note.state } : {}) }, text);
    const body = rows.length === 0
      ? empty
      : h("table", { class: "cat-table" },
        h("caption", {}, `${surface.title} of ${service.title}`),
        h("thead", {}, h("tr", {},
          h("th", { scope: "col" }, "Operation or behavior"), h("th", { scope: "col" }, "State"), h("th", { scope: "col" }, "Details"))),
        h("tbody", {}, rows.map((row) => h("tr", { "data-id": row.id, "data-state": row.state },
          h("th", { scope: "row" }, row.name, row.request ? h("code", { class: "cat-request" }, row.request) : null),
          stateCell(row), detailsCell(row)))));
    return h("section", { class: "cat-surface", "data-surface": surface.id, "aria-labelledby": headingId },
      h("h4", { id: headingId }, surface.title), h("p", { class: "cat-surface-hint" }, surface.hint), body);
  }

  function skippedReport(skipped) {
    if (skipped.length === 0) return null;
    return h("div", { class: "cat-skipped", role: "status" },
      `${skippedSentence(skipped.length)} The rest of this service is shown.`,
      h("ul", {}, skipped.map((item) => h("li", {}, `${item.label}: ${item.reason}`))));
  }

  function servicePanel(entry, state, option, panelProps) {
    const props = { class: "cat-service", "data-title": entry.title, ...panelProps };
    if (entry.file === null) {
      return h("div", props, h("h3", {}, entry.title), h("div", { class: "cat-norecord" },
        h("strong", {}, "No catalog record yet"),
        "This service has not published the records the catalog reads, so nothing is listed for it. It is not a statement about what the service does."));
    }
    if (state.error) {
      return h("div", props, h("h3", {}, entry.title),
        h("fluent-message-bar", { intent: "error", role: "alert" }, `The records for ${entry.title} could not be read. ${state.error}`));
    }
    if (state.v2) return coveragePanel({ h, uniqueId, hint }, entry, state.v2, panelProps);
    const rows = selectRows(state.catalog, option);
    const otherRows = state.catalog.entries.filter((row) => !rows.includes(row));
    const counts = countRows(rows);
    const acceptance = acceptanceSummary(state.catalog, option);
    const clients = acceptance.clients.length > 0 ? ` with ${acceptance.clients.join(", ")}` : "";
    return h("div", props,
      h("h3", {}, entry.title),
      h("div", { class: "cat-counts" },
        h("span", { class: "cat-count", "data-state": "emulated" }, `${STATES.emulated}: ${counts.emulated}`),
        h("span", { class: "cat-count", "data-state": "discovered" }, `${STATES.discovered}: ${counts.discovered}`)),
      h("p", { class: "cat-acceptance" }, h("strong", {}, "Released-client acceptance: "),
        acceptance.required === 0
          ? "No required scenarios are recorded for this service. "
          : `${acceptance.passed} of ${acceptance.required} required scenarios have a recorded pass${clients}. `,
        acceptance.unattributed > 0
          ? `${acceptance.unattributed} ${acceptance.unattributed === 1 ? "row has" : "rows have"} a scenario pass with no recorded API version and client, so ${acceptance.unattributed === 1 ? "it is" : "they are"} not counted as a pass. `
          : "",
        "This is evidence about released clients and is not part of the counts above."),
      skippedReport(state.skipped),
      state.catalog.classifiedBy === "hand"
        ? h("p", { class: "cat-classified" }, h("strong", {}, "Surfaces classified by hand. "),
          "No factory record places this service's rows, so the catalog's own rules grouped them. Treat the grouping as a best guess.")
        : null,
      rows.length === 0 ? h("p", { class: "cat-none" }, "No rows match the selected version. Choose another version to see this service's rows.") : null,
      SURFACES.map((surface) => surfaceSection(entry, surface, rows.filter((row) => row.surface === surface.id), state.catalog.surfaceNotes,
        otherRows.filter((row) => row.surface === surface.id), state.catalog.classifiedBy)));
  }

  function render(body, data) {
    const index = data.index.services;
    if (index.length === 0) {
      body.replaceChildren(h("div", { class: "cat-empty" }, h("strong", {}, "No services are registered with the catalog"),
        "A service appears here when it is installed and registered. Install a service, then open the catalog again."));
      return;
    }
    const catalogs = Object.values(data.services).filter((state) => state.catalog).map((state) => state.catalog);
    const options = versionOptions(catalogs);
    let option = latestOption(options);

    const panel = h("div", { class: "cat-panel" });
    const showService = (entry, tabId, panelId) => {
      const state = data.services[entry.id] ?? {};
      panel.replaceChildren(servicePanel(entry, state, option, { id: panelId, role: "tabpanel", "aria-labelledby": tabId }));
    };

    const versionHint = hint("About the API or SDK version", VERSION_HINT);
    const servicesHint = hint("About the services", SERVICES_HINT);
    const tabIds = new Map(index.map((entry) => [entry, uniqueId("cat-tab")]));
    const panelId = uniqueId("cat-tabpanel");
    let current = index[0];

    const tabs = h("fluent-tablist", { "aria-label": "Services", activeid: tabIds.get(current) },
      index.map((entry) => h("fluent-tab", { id: tabIds.get(entry), "aria-controls": panelId, title: `Show ${entry.title}` }, entry.title)));
    tabs.addEventListener("change", () => {
      const next = index.find((entry) => tabIds.get(entry) === tabs.activeid);
      if (!next || next === current) return;
      current = next;
      showService(current, tabIds.get(current), panelId);
    });

    const controls = [];
    let selectInitial = () => {};
    if (options.length > 0) {
      const dropdown = h("select", { class: "cat-version", "aria-label": "API or SDK version", "aria-describedby": versionHint.textId },
        options.map((item) => h("option", { value: item.key, ...(item === option ? { selected: true } : {}) },
          item === option && item.kind === "api" ? `${item.label} (latest)` : item.label)));
      dropdown.addEventListener("change", () => {
        option = options.find((item) => item.key === dropdown.value) ?? option;
        showService(current, tabIds.get(current), panelId);
      });
      selectInitial = () => { dropdown.value = option.key; };
      controls.push(h("div", { class: "cat-controls" }, h("span", { class: "cat-label" }, "API or SDK version"), versionHint.toggle, dropdown, versionHint.note));
    } else if (!Object.values(data.services).some((state) => state.v2)) {
      controls.push(h("p", { class: "cat-scope" }, "No versions are recorded yet, so every record is shown."));
    }
    body.replaceChildren(
      ...controls,
      h("div", { class: "cat-controls" }, h("span", { class: "cat-label" }, "Services"), servicesHint.toggle, servicesHint.note),
      tabs, panel);
    showService(current, tabIds.get(current), panelId);
    // The drop-down takes its value only once it is in the page.
    selectInitial();
  }

  async function load() {
    const bundle = await readJson("all.json");
    const index = bundle?.index;
    if (!Array.isArray(index?.services)) throw new Error("The catalog bundle has no services list.");
    const records = bundle.records && typeof bundle.records === "object" ? bundle.records : {};
    const services = {};
    const entries = index.services.filter((entry) => entry && typeof entry.id === "string" && typeof entry.title === "string");
    for (const entry of entries.filter((item) => typeof item.file === "string")) {
      try {
        if (!(entry.id in records)) throw new Error("The bundle has no record for this service.");
        if (records[entry.id]?.data_version === 2) { const shipped = Object.entries(records).filter(([id, item]) => id !== entry.id && item?.data_version === 2).map(([, item]) => readCoverageV2(item));
          services[entry.id] = { v2: readCoverageV2(records[entry.id], { shipped }) }; continue; }
        const { catalog, skipped } = validateCatalog(records[entry.id]);
        services[entry.id] = { catalog, skipped };
      } catch (error) {
        console.warn(`The catalog records for ${entry.id} could not be read.`, error);
        services[entry.id] = { error: String(error?.message ?? error) };
      }
    }
    return { index: { services: entries.map((entry) => ({ ...entry, file: typeof entry.file === "string" ? entry.file : null })) }, services };
  }

  let body = null;

  function startLoading() {
    body.replaceChildren(h("p", { class: "cat-loading", role: "status" }, h("fluent-spinner", { size: "tiny" }), " Reading the catalog…"));
    loaded = load().then((data) => render(body, data), (error) => {
      console.warn("The service catalog could not be read.", error);
      loaded = null;
      body.replaceChildren(h("fluent-message-bar", { class: "cat-error", intent: "error", role: "alert" },
        "The catalog could not be read. Close this panel and open it again to retry."));
    });
  }

  async function open() {
    await addStyles(h);
    if (!drawer) {
      const heading = h("h2", { slot: "title", class: "ext-panel-title" }, "Service catalog");
      const close = iconButton("dismiss", "Close", () => drawer.hide(), { slot: "close" });
      body = h("div", { class: "cat-body" });
      drawer = h("fluent-drawer", { type: "modal", position: "end", "data-surface": "catalog", "aria-label": "Service catalog" },
        h("fluent-drawer-body", {}, heading, close,
          h("div", { class: "cat-root" },
            h("p", { class: "cat-lede" }, LEDE),
            h("p", { class: "cat-note" }, h("strong", {}, "Experimental."), ` ${NOTE}`),
            body)));
      removeDrawer = context.overlay(drawer);
      drawer.dialog?.setAttribute("aria-label", "Service catalog");
    }
    if (!loaded) startLoading();
    drawer.show();
    await loaded;
  }

  root.append(button("Service catalog", () => { void open(); }, { appearance: "subtle", title: "Open the service catalog" }));
  return () => { removeDrawer?.(); drawer = null; };
}
