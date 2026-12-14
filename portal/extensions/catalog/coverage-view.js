// The version 2 coverage view. Rows are grouped by the six concepts. For each service and plane
// whose releases differ there is a pair of API and SDK filters, so releases of different planes are
// never compared. Each row shows its known target, what the packaged build implements and what a
// test verified, as three separate columns.
//
// This file only draws what coverage-v2.js read. It never works out an icon or a level; a cell the
// record does not carry is shown as missing evidence, with the reason, never as support.

import { CONCEPTS, ICONS, LEVELS, describeRole, domainsOf, isOwnerAnchor, rowView, sdkChoices, selectRows } from "./coverage-v2.js";
import { skippedSentence } from "./model.js";

const API_HINT = "Choose the API release to see what it contains for this part of the service. Rows that do not depend on a release stay in view, and rows whose release is not recorded are listed under their own choice, never mixed into a release.";
const SDK_HINT = "Choose a released client to see only the rows it names for the chosen API release and the evidence recorded for that exact pair. Evidence for one client or API version is never shown as evidence for another.";
const LEGEND = "Target is everything the real service exposes. Built is what this build implements. Verified is what a test showed for the chosen API release and SDK. "
  + "Full means every target concern in that cell has qualifying evidence. None means known and not implemented. Partial means caveated, unresolved or missing evidence, and is never a claim of success or of absence.";
const DISPOSITIONS = { emulate: "Emulate", "not-emulated": "Not emulated", shared: "Provided by a shared service" };
const COLUMN_HINTS = {
  target: "The capability exists in the real service, from the pinned source.",
  built: "What this build implements for the chosen API release.",
  verified: "What a named test showed for the chosen API release and SDK.",
};
const CONCEPT_HINTS = new Map([
  ["Service surfaces", "What the service itself exposes: its resources and operations on each plane, and how it behaves."],
  ["Shared platform", "What the service shares with the rest of Azure: identity and role assignments, policy, and metrics, traces and logs."],
  ["Geography and resilience", "Where resources live and what happens when a region fails."],
  ["Ambient conditions", "Conditions around a request, such as time, caller location and network address, and default faults."],
  ["World outside Azure", "Observable side effects such as fake email, and simulated external triggers."],
  ["Harness", "How this emulator itself is configured, inspected and controlled."],
  ["unplaced", "These rows name a concept the catalog does not group by."],
]);
const SDK_ANY = { key: "any", label: "Any SDK" };

export function coveragePanel({ h, uniqueId, hint }, entry, record, panelProps) {
  const domains = domainsOf(record);
  const state = new Map(domains.map((domain) => [domain.key, { api: domain.defaultApi, sdk: SDK_ANY }]));
  const root = h("div", { class: "cat-service cat2", "data-title": entry.title, "data-format": "2", ...panelProps });
  const body = h("div", { class: "cat2-body" });
  const sdkSelects = new Map();

  const apiLabel = (domain) => {
    const api = state.get(domain.key).api;
    return api?.kind === "api" ? ` on API version ${api.value}` : api?.kind === "api-unknown" ? " (API version not recorded)" : "";
  };

  function iconName(column, view, row, domain, line, linked) {
    const sdk = line?.sdk ? ` with ${line.sdk.label}` : "";
    return `${ICONS.get(view.icon).label}. ${column} for ${row.name}${sdk}${apiLabel(domain)}. ${view.missing ? "Evidence is missing. " : ""}${linked ? "Open the details." : ""}`.trim();
  }

  function icon(column, view, row, domain, line) {
    const info = ICONS.get(view.icon);
    const children = [h("span", { class: "cat2-icon-mark", "aria-hidden": "true" }, info.mark), h("span", { class: "cat2-icon-label" }, info.label)];
    if (!row.anchor) return h("span", { class: "cat2-icon", "data-icon": view.icon, title: info.sentence }, ...children);
    return h("a", { class: "cat2-icon", "data-icon": view.icon, href: `#cov-${row.anchor}`, title: info.sentence, "aria-label": iconName(column, view, row, domain, line, true) }, ...children);
  }

  const levelText = (level) => (level ? LEVELS.get(level) : null);
  const external = (url, label, extra = {}) => h("a", { href: url, target: "_blank", rel: "noopener noreferrer", ...extra }, label);

  function targetCell(row, view) {
    const parts = [h("p", { class: "cat2-known" }, h("strong", {}, view.applicability === "unknown" ? "Known, release not recorded" : "Known"))];
    if (view.target.independent) parts.push(h("p", {}, row.kind === "role" ? view.target.independent : `Not tied to an API release: ${view.target.independent}`));
    if (row.role) parts.push(h("p", {}, `Needs enforcement on: ${row.role.planes.length > 0 ? row.role.planes.map((plane) => `${plane} plane`).join(" and ") : "no plane the definition names"}. Assignable at ${row.role.scopes.join(", ")}.`));
    if (view.target.source) parts.push(h("p", {}, external(view.target.source, "Source", { "aria-label": `Source for ${row.name}` })));
    return h("td", { class: "cat2-target", "data-label": "Target" }, parts);
  }

  function builtCell(row, view, domain) {
    const parts = [h("p", {}, icon("Built", view.built, row, domain, null), levelText(view.built.level) ? h("span", { class: "cat2-level" }, levelText(view.built.level)) : null)];
    if (view.built.reason) parts.push(h("p", {}, view.built.reason));
    if (view.scope.disposition !== "emulate" || view.scope.reason) parts.push(h("p", { class: "cat2-scope" }, `${DISPOSITIONS[view.scope.disposition]}${view.scope.reason ? `: ${view.scope.reason}` : "."}`));
    if (view.scope.owner) {
      const owner = view.scope.owner;
      parts.push(h("p", { class: "cat2-scope" }, "Owner's row: ",
        isOwnerAnchor(owner.anchor) ? h("a", { href: owner.anchor, "aria-label": `Owner's row for ${row.name}: ${owner.row}` }, owner.row) : owner.row,
        `, version ${owner.api_version}. A shared service alone is never a full result.`));
    }
    if (view.gap) {
      parts.push(h("p", { class: "cat2-scope cat2-gap-note" }, `Known gap: ${view.gap.reason ?? "the exact gap is not named"}. `,
        view.gap.issue ? external(view.gap.issue, "Tracked issue", { "aria-label": `Tracked issue for the gap in ${row.name}` }) : "No issue link yet."));
    }
    return h("td", { class: "cat2-built", "data-label": "Built" }, parts);
  }

  function verifiedCell(row, view, domain) {
    return h("td", { class: "cat2-verified", "data-label": "Verified" }, h("ul", { class: "cat2-lines" }, view.verified.map((line) => h("li", {},
      line.sdk ? h("span", { class: "cat2-sdk-name" }, line.sdk.label) : null,
      line.kind === "product-interface" ? h("span", { class: "cat2-note" }, "Product interface evidence, not a released client") : null,
      line.kind === null ? h("span", { class: "cat2-note" }, "Evidence kind unknown") : null,
      h("span", {}, icon("Verified evidence", line, row, domain, line), levelText(line.level) ? h("span", { class: "cat2-level" }, levelText(line.level)) : null),
      line.pins && line.pins.length > 0 ? h("span", { class: "cat2-note" }, `Pinned: ${line.pins.map((pin) => `${pin.name} ${pin.version}`).join(", ")}`) : null,
      line.conditions && line.conditions.length > 0 ? h("span", { class: "cat2-note" }, `Conditions: ${line.conditions.join("; ")}`) : null,
      line.exception ? h("span", { class: "cat2-note" }, line.exception) : null,
      line.reason ? h("span", { class: "cat2-note" }, line.reason) : null))));
  }

  const field = (label, value) => h("p", {}, h("strong", {}, `${label}: `), value ?? "Not recorded");
  const link = (url) => (url ? external(url, url) : null);

  function detailsFor(row, view) {
    const lines = view.verified.map((line) => h("div", { class: "cat2-evidence" },
      h("h5", {}, line.sdk ? line.sdk.label : "No SDK named"),
      field("Kind", line.kind === "product-interface" ? "Product interface" : line.kind === "released-client" ? "Released client" : "Evidence kind unknown"),
      field("Level", levelText(line.level)),
      line.pins && line.pins.length > 0 ? field("Pins", line.pins.map((pin) => `${pin.name} ${pin.version}`).join(", ")) : null,
      line.conditions && line.conditions.length > 0 ? field("Conditions", line.conditions.join("; ")) : null,
      field("Assertion", line.assertion), field("Case", line.case), field("Result", line.result),
      line.exception ? field("Exception", line.exception) : null, line.missing ? field("Missing", line.reason) : null,
      field("Test", line.test), field("Product build", line.productDigest),
      field("Negative control", line.negativeControl?.reference ? `${line.negativeControl.reference}${line.negativeControl.result ? ` (${line.negativeControl.result})` : ""}` : null),
      field("Source", link(line.source)), field("Retained result", link(line.resultRef))));
    const described = row.role ? describeRole(row) : null;
    const evidenceOf = (evidence) => (/^https?:\/\//.test(evidence) ? link(evidence) : evidence);
    const blocks = described ? [h("div", { class: "cat2-evidence" }, h("h5", {}, "Pinned role definition"),
      field("Role definition ID", row.ref), field("Description", described.description),
      field("Definition source", link(row.role.source)), field("Assignable scopes", row.role.scopes.join(", ")),
      row.role.permissions.map((block, index) => field(`Permission block ${index + 1}`,
        `actions ${block.actions.length}, not actions ${block.notActions.length}, data actions ${block.dataActions.length}, not data actions ${block.notDataActions.length}`)),
      field("Enforcement", described.label),
      described.enforcement.map((item) => field(`${item.plane === "control" ? "Control" : "Data"} plane${item.scope ? ` at ${item.scope}` : ""}`,
        item.state === "enforced" ? ["enforced, evidence: ", evidenceOf(item.evidence)] : "not enforced")))] : [];
    return h("details", { class: "cat2-detail", ...(row.anchor ? { id: `cov-${row.anchor}` } : {}) },
      h("summary", {}, row.name, row.request ? h("code", { class: "cat-request" }, row.request) : null),
      field("Target source", link(view.target.source)),
      field("Scope decision", `${DISPOSITIONS[view.scope.disposition]}${view.scope.reason ? `. ${view.scope.reason}` : ""}`),
      view.gap ? field("Known gap", `${view.gap.reason ?? "not named"}. Pinned sources: ${view.gap.sources.join(", ") || "none"}.`) : null,
      view.gap ? field("Gap issue", link(view.gap.issue)) : null,
      field("Built", `${levelText(view.built.level) ?? "No level recorded"}. ${view.built.reason}`.trim()),
      blocks, lines);
  }

  function conceptSection(concept, items, hidden) {
    const headingId = uniqueId("cat-concept");
    const title = concept === "unplaced" ? "Not yet placed in a concept" : concept;
    const content = items.length === 0
      ? h("p", { class: "cat-none cat-surface-note" }, hidden > 0
        ? "Nothing in this group matches the chosen API versions and SDKs. Other choices list rows here."
        : "Nothing is recorded in this group for this service.")
      : h("table", { class: "cat-table cat2-table" },
        h("caption", {}, `${title} of ${entry.title}`),
        h("thead", {}, h("tr", {}, h("th", { scope: "col" }, "Operation or behavior"),
          ...["target", "built", "verified"].map((column) => h("th", { scope: "col", title: COLUMN_HINTS[column] }, column[0].toUpperCase() + column.slice(1))))),
        h("tbody", {}, items.map(({ item, view, domain }) => h("tr", { "data-id": item.key },
          h("th", { scope: "row" }, item.name,
            item.request ? h("code", { class: "cat-request" }, item.request) : null,
            h("span", { class: "cat2-tag" }, item.surface && item.surface !== domain.title ? `${domain.title} · ${item.surface}` : domain.title)),
          targetCell(item, view), builtCell(item, view, domain), verifiedCell(item, view, domain)))));
    return h("section", { class: "cat-surface", "data-concept": concept, "aria-labelledby": headingId },
      h("h4", { id: headingId }, title), h("p", { class: "cat-surface-hint" }, CONCEPT_HINTS.get(concept)), content);
  }

  function report() {
    const notes = [...record.skipped.map((item) => `${item.label}: ${item.reason}`), ...record.problems];
    if (notes.length === 0) return null;
    return h("div", { class: "cat-skipped", role: "status" },
      record.skipped.length > 0 ? `${skippedSentence(record.skipped.length)} The rest of this service is shown as a preview.` : "This record has notes. Everything it holds is shown as a preview.",
      " This record did not pass validation, so it is not accepted and the earlier catalog source stays in use.",
      h("ul", {}, notes.map((text) => h("li", {}, text))));
  }

  function draw() {
    const views = [];
    const hiddenBy = new Map();
    for (const domain of domains) {
      const choice = state.get(domain.key);
      const picked = selectRows(domain, choice);
      for (const item of domain.rows) {
        if (picked.includes(item)) views.push({ item, view: rowView(item, choice), domain });
        else hiddenBy.set(item.concept, (hiddenBy.get(item.concept) ?? 0) + 1);
      }
    }
    const order = new Map(record.rows.map((row, index) => [row.key, index]));
    views.sort((a, b) => order.get(a.item.key) - order.get(b.item.key));
    const groups = [...CONCEPTS, "unplaced"].filter((id) => id !== "unplaced" || record.rows.some((item) => item.concept === "unplaced"));
    const sections = groups.map((id) => conceptSection(id, views.filter(({ item }) => item.concept === id), hiddenBy.get(id) ?? 0));
    body.replaceChildren(...[
      h("p", { class: "cat-scope cat2-summary" }, `${views.length} known target ${views.length === 1 ? "row is" : "rows are"} in view for the chosen API versions and SDKs. This counts rows in the known target, not icons and not support.`),
      report(),
      ...sections,
      h("section", { class: "cat-surface cat2-details", "aria-labelledby": "cat2-details-heading" },
        h("h4", { id: "cat2-details-heading" }, "Evidence behind the icons"),
        h("p", { class: "cat-surface-hint" }, "Each icon above links to its row here. Anything the record does not carry is marked Not recorded."),
        views.length === 0 ? h("p", { class: "cat-none" }, "No rows are in view, so there is no evidence to show.") : views.map(({ item, view }) => detailsFor(item, view))),
    ].filter(Boolean));
  }

  function fillSdks(domain) {
    const select = sdkSelects.get(domain.key);
    if (!select) return;
    const choice = state.get(domain.key);
    const choices = sdkChoices(domain, choice.api);
    select.replaceChildren(...choices.map((item) => h("option", { value: item.key }, item.label)));
    if (!choices.some((item) => item.key === choice.sdk.key)) choice.sdk = choices[0];
    select.value = choice.sdk.key;
  }

  const filters = domains.filter((domain) => domain.apis.length > 0).map((domain) => {
    const apiHint = hint(`About the API version for ${domain.title}`, API_HINT);
    const sdkHint = hint(`About the SDK for ${domain.title}`, SDK_HINT);
    const apiOptions = domain.apis.map((choice) => h("option", { value: choice.key }, choice.label));
    if (domain.defaultApi === null) apiOptions.unshift(h("option", { value: "none" }, "Choose an API version"));
    const apiSelect = h("select", { class: "cat2-api", "data-domain": domain.key, "aria-label": `API version for ${domain.title}`, "aria-describedby": apiHint.textId }, apiOptions);
    const sdkSelect = h("select", { class: "cat2-sdk", "data-domain": domain.key, "aria-label": `SDK for ${domain.title}`, "aria-describedby": sdkHint.textId });
    sdkSelects.set(domain.key, sdkSelect);
    apiSelect.value = state.get(domain.key).api?.key ?? "none";
    fillSdks(domain);
    apiSelect.addEventListener("change", () => {
      state.get(domain.key).api = domain.apis.find((choice) => choice.key === apiSelect.value) ?? null;
      fillSdks(domain);
      draw();
    });
    sdkSelect.addEventListener("change", () => {
      const choice = state.get(domain.key);
      choice.sdk = sdkChoices(domain, choice.api).find((item) => item.key === sdkSelect.value) ?? choice.sdk;
      draw();
    });
    return h("div", { class: "cat-controls cat2-filter", role: "group", "aria-label": `Versions for ${domain.title}` },
      h("span", { class: "cat-label cat2-plane" }, domain.title),
      h("span", { class: "cat-label" }, "API version"), apiHint.toggle, apiSelect,
      h("span", { class: "cat-label cat2-gap" }, "SDK"), sdkHint.toggle, sdkSelect, apiHint.note, sdkHint.note,
      domain.mixedSchemes ? h("p", { class: "cat-none" }, "This part of the service uses more than one version scheme, so no release is chosen for you and nothing is compared across them.") : null);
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

  draw();
  root.append(
    h("h3", {}, entry.title),
    ...filters,
    h("p", { class: "cat-acceptance cat2-legend" }, LEGEND),
    body);
  return root;
}
