// The version 2 coverage view: for one service and the chosen API release and SDK, each row's known
// target, what the packaged build implements, and what a test verified, as three separate columns.
//
// This file only draws what coverage-v2.js read. It never works out an icon or a level; a cell the
// record does not carry is shown as missing evidence, with the reason, never as support.

import { ICONS, LEVELS, apiChoices, defaultApi, rowView, sdkChoices, selectRows } from "./coverage-v2.js";
import { SURFACES, skippedSentence } from "./model.js";

const API_HINT = "Choose the API release to see what it contains. Rows that do not depend on a release stay in view, and rows whose release is not recorded are listed under their own choice, never mixed into a release.";
const SDK_HINT = "Choose a released client to see only the rows it names and the evidence recorded for that client. Evidence for one client or API version is never shown as evidence for another.";
const LEGEND = "Target is everything the real service exposes. Built is what this build implements. Verified is what a test showed for the chosen API release and SDK. "
  + "Full means every target concern in that cell has qualifying evidence. None means known and not implemented. Partial means caveated, unresolved or missing evidence, and is never a claim of success or of absence.";
const DISPOSITIONS = { emulate: "Emulate", "not-emulated": "Not emulated", shared: "Provided by a shared service" };
const COLUMN_HINTS = {
  target: "The capability exists in the real service, from the pinned source.",
  built: "What this build implements for the chosen API release.",
  verified: "What a named test showed for the chosen API release and SDK.",
};

const surfaceTitle = new Map([...SURFACES.map((surface) => [surface.id, surface.title]), ["unplaced", "Not yet placed in a surface"]]);

export function coveragePanel({ h, uniqueId, hint }, entry, record, panelProps) {
  const apis = apiChoices(record);
  const state = { api: defaultApi(apis), sdk: { key: "any", label: "Any SDK" } };
  const root = h("div", { class: "cat-service cat2", "data-title": entry.title, "data-format": "2", ...panelProps });
  const body = h("div", { class: "cat2-body" });

  const apiHint = hint("About the API version", API_HINT);
  const sdkHint = hint("About the SDK", SDK_HINT);
  const apiSelect = h("select", { class: "cat2-api", "aria-label": "API version", "aria-describedby": apiHint.textId },
    apis.map((choice) => h("option", { value: choice.key }, choice.label)));
  const sdkSelect = h("select", { class: "cat2-sdk", "aria-label": "SDK", "aria-describedby": sdkHint.textId });

  function fillSdks() {
    const choices = sdkChoices(record, state.api);
    sdkSelect.replaceChildren(...choices.map((choice) => h("option", { value: choice.key }, choice.label)));
    if (!choices.some((choice) => choice.key === state.sdk.key)) state.sdk = choices[0];
    sdkSelect.value = state.sdk.key;
    return choices;
  }

  const iconName = (column, view, row, line) => {
    const api = state.api?.kind === "api" ? ` on API version ${state.api.value}` : state.api?.kind === "api-unknown" ? " (API version not recorded)" : "";
    const sdk = line?.sdk ? ` with ${line.sdk.label}` : "";
    return `${ICONS.get(view.icon).label}. ${column} for ${row.name}${sdk}${api}. ${view.missing ? "Evidence is missing. " : ""}${view.anchor ? "Open the details." : ""}`.trim();
  };

  function icon(column, view, row, line) {
    const info = ICONS.get(view.icon);
    const children = [h("span", { class: "cat2-icon-mark", "aria-hidden": "true" }, info.mark), h("span", { class: "cat2-icon-label" }, info.label)];
    if (!row.anchor) return h("span", { class: "cat2-icon", "data-icon": view.icon, title: info.sentence }, ...children);
    return h("a", { class: "cat2-icon", "data-icon": view.icon, href: `#cov-${row.anchor}`, title: info.sentence, "aria-label": iconName(column, { ...view, anchor: true }, row, line) }, ...children);
  }

  const levelText = (level) => (level ? LEVELS.get(level) : null);

  function targetCell(row, view) {
    const parts = [h("p", { class: "cat2-known" }, h("strong", {}, "Known"))];
    if (view.target.independent) parts.push(h("p", {}, `Not tied to an API release: ${view.target.independent}`));
    if (view.target.source) parts.push(h("p", {}, h("a", { href: view.target.source, target: "_blank", rel: "noopener noreferrer", "aria-label": `Source for ${row.name}` }, "Source")));
    return h("td", { class: "cat2-target", "data-label": "Target" }, parts);
  }

  function builtCell(row, view) {
    const parts = [h("p", {}, icon("Built", view.built, row, null), levelText(view.built.level) ? h("span", { class: "cat2-level" }, levelText(view.built.level)) : null)];
    if (view.built.reason) parts.push(h("p", {}, view.built.reason));
    if (view.scope.disposition !== "emulate" || view.scope.reason) parts.push(h("p", { class: "cat2-scope" }, `${DISPOSITIONS[view.scope.disposition]}${view.scope.reason ? `: ${view.scope.reason}` : "."}`));
    return h("td", { class: "cat2-built", "data-label": "Built" }, parts);
  }

  function verifiedCell(row, view) {
    return h("td", { class: "cat2-verified", "data-label": "Verified" }, h("ul", { class: "cat2-lines" }, view.verified.map((line) => h("li", {},
      line.sdk ? h("span", { class: "cat2-sdk-name" }, line.sdk.label) : null,
      h("span", {}, icon("Verified evidence", line, row, line), levelText(line.level) ? h("span", { class: "cat2-level" }, levelText(line.level)) : null),
      line.exception ? h("span", { class: "cat2-note" }, line.exception) : null,
      line.reason ? h("span", { class: "cat2-note" }, line.reason) : null))));
  }

  const field = (label, value) => h("p", {}, h("strong", {}, `${label}: `), value ?? "Not recorded");
  const link = (url) => (url ? h("a", { href: url, target: "_blank", rel: "noopener noreferrer" }, url) : null);

  function detailsFor(row, view) {
    const lines = view.verified.map((line) => h("div", { class: "cat2-evidence" },
      h("h5", {}, line.sdk ? line.sdk.label : "No SDK named"),
      field("Level", levelText(line.level)), field("Assertion", line.assertion), field("Case", line.case), field("Result", line.result),
      line.exception ? field("Exception", line.exception) : null, line.missing ? field("Missing", line.reason) : null,
      field("Test", line.test), field("Product build", line.productDigest), field("Source", link(line.source)), field("Retained result", link(line.resultRef))));
    return h("details", { class: "cat2-detail", ...(row.anchor ? { id: `cov-${row.anchor}` } : {}) },
      h("summary", {}, row.name, row.request ? h("code", { class: "cat-request" }, row.request) : null),
      field("Target source", link(view.target.source)),
      field("Scope decision", `${DISPOSITIONS[view.scope.disposition]}${view.scope.reason ? `. ${view.scope.reason}` : ""}`),
      field("Built", `${levelText(view.built.level) ?? "No level recorded"}. ${view.built.reason}`.trim()),
      lines);
  }

  function surfaceSection(surfaceId, rows, others) {
    const headingId = uniqueId("cat-surface");
    const title = surfaceTitle.get(surfaceId);
    const hintText = SURFACES.find((surface) => surface.id === surfaceId)?.hint ?? "These rows carry a surface the catalog does not group by.";
    const content = rows.length === 0
      ? h("p", { class: "cat-none cat-surface-note" }, others > 0
        ? "Nothing in this group matches the chosen API version and SDK. Other choices list rows here."
        : "Nothing is recorded in this group for this service.")
      : h("table", { class: "cat-table cat2-table" },
        h("caption", {}, `${title} of ${entry.title}`),
        h("thead", {}, h("tr", {}, h("th", { scope: "col" }, "Operation or behavior"),
          ...["target", "built", "verified"].map((column) => h("th", { scope: "col", title: COLUMN_HINTS[column] }, column[0].toUpperCase() + column.slice(1))))),
        h("tbody", {}, rows.map(({ item, view }) => h("tr", { "data-id": item.key },
          h("th", { scope: "row" }, item.name, item.request ? h("code", { class: "cat-request" }, item.request) : null),
          targetCell(item, view), builtCell(item, view), verifiedCell(item, view)))));
    return h("section", { class: "cat-surface", "data-surface": surfaceId, "aria-labelledby": headingId },
      h("h4", { id: headingId }, title), h("p", { class: "cat-surface-hint" }, hintText), content);
  }

  function report() {
    if (record.skipped.length === 0 && record.problems.length === 0) return null;
    return h("div", { class: "cat-skipped", role: "status" },
      record.skipped.length > 0 ? `${skippedSentence(record.skipped.length)} The rest of this service is shown.` : "This record has notes. Everything it holds is shown.",
      h("ul", {}, [...record.skipped.map((item) => `${item.label}: ${item.reason}`), ...record.problems].map((text) => h("li", {}, text))));
  }

  function draw() {
    const picked = selectRows(record, state);
    const views = picked.map((item) => ({ item, view: rowView(item, state) }));
    const groups = [...SURFACES.map((surface) => surface.id), "unplaced"];
    const sections = groups
      .filter((id) => id !== "unplaced" || views.some(({ item }) => item.surface === "unplaced"))
      .map((id) => surfaceSection(id, views.filter(({ item }) => item.surface === id), record.rows.filter((item) => item.surface === id && !picked.includes(item)).length));
    const label = state.api?.kind === "api" ? `API version ${state.api.value}` : "rows with no recorded API version";
    body.replaceChildren(...[
      h("p", { class: "cat-scope cat2-summary" }, `${views.length} ${views.length === 1 ? "operation or behavior is" : "operations and behaviors are"} in the known target for ${label}${state.sdk.key === "any" ? "" : ` and ${state.sdk.label}`}.`),
      report(),
      ...sections,
      h("section", { class: "cat-surface cat2-details", "aria-labelledby": "cat2-details-heading" },
        h("h4", { id: "cat2-details-heading" }, "Evidence behind the icons"),
        h("p", { class: "cat-surface-hint" }, "Each icon above links to its row here. Anything the record does not carry is marked Not recorded."),
        views.length === 0 ? h("p", { class: "cat-none" }, "No rows are in view, so there is no evidence to show.") : views.map(({ item, view }) => detailsFor(item, view))),
    ].filter(Boolean));
  }

  apiSelect.addEventListener("change", () => {
    state.api = apis.find((choice) => choice.key === apiSelect.value) ?? state.api;
    fillSdks();
    draw();
  });
  sdkSelect.addEventListener("change", () => {
    state.sdk = sdkChoices(record, state.api).find((choice) => choice.key === sdkSelect.value) ?? state.sdk;
    draw();
  });
  // An icon is a link to its row's details. Following it opens the section and moves focus there.
  body.addEventListener("click", (event) => {
    const anchor = event.target.closest?.("a.cat2-icon");
    if (!anchor) return;
    event.preventDefault();
    const details = root.querySelector(`[id='${anchor.getAttribute("href").slice(1)}']`);
    if (!details) return;
    details.open = true;
    details.querySelector("summary")?.focus();
    details.scrollIntoView?.({ block: "nearest" });
  });

  fillSdks();
  if (apis.length > 0) apiSelect.value = state.api.key;
  draw();
  root.append(
    h("h3", {}, entry.title),
    h("div", { class: "cat-controls" },
      h("span", { class: "cat-label" }, "API version"), apiHint.toggle, apiSelect,
      h("span", { class: "cat-label cat2-gap" }, "SDK"), sdkHint.toggle, sdkSelect, apiHint.note, sdkHint.note),
    h("p", { class: "cat-acceptance cat2-legend" }, LEGEND),
    body);
  return root;
}
