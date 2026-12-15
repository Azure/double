// The catalog's rules, free of the page: which records are accepted, how a version choice selects
// rows, and how coverage counts are kept apart from released-client acceptance.
//
// A record is one thing a service does or does not do. Its state is `emulated` (Azure Double
// answers it) or `discovered` (known from documentation or client code, not answered yet). What the
// page says about an emulated row depends on the acceptance evidence: only a recorded pass by a
// released client is called "Fully emulated" (see claimOf). Acceptance is evidence about released
// clients, kept in its own field with its own counts; nothing here adds it to a coverage count.

export const SURFACES = Object.freeze([
  { id: "control-plane", title: "Control plane", hint: "Operations that create and configure the service's resources." },
  { id: "data-plane", title: "Data plane operations and behavior", hint: "What clients send to a resource once it exists, and how the service answers." },
  { id: "side-effect", title: "Observable side effects", hint: "What the service causes outside itself, such as a fake email or another fake system." },
  { id: "external-trigger", title: "Simulated external triggers", hint: "What causes behavior in the service from outside Azure, such as a timer or an injected fault." },
  { id: "cross-cutting", title: "Cross-cutting interactions", hint: "How the service works with shared infrastructure, such as sign-in, access control, metrics, traces, and logs." },
]);

export const STATES = Object.freeze({
  emulated: "Fully emulated",
  discovered: "Discovered, not yet covered",
});

const SURFACE_IDS = new Set(SURFACES.map((surface) => surface.id));
const RESULTS = new Set(["passed", "scenario-only", "not-recorded", "none"]);
const isText = (value) => typeof value === "string" && value.trim() !== "";

function safeLink(value) {
  try {
    const url = new URL(value);
    return url.protocol === "https:" || url.protocol === "http:";
  } catch {
    return false;
  }
}

/** Returns `{ record }` for an acceptable record, or `{ problem }` that says why not. */
function readRecord(raw) {
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) return { problem: "The record is not an object." };
  if (!isText(raw.name)) return { problem: "The record has no name." };
  if (!isText(raw.id)) return { problem: "The record has no id." };
  if (!(raw.state in STATES)) return { problem: `The state "${String(raw.state)}" is not emulated or discovered.` };
  if (!SURFACE_IDS.has(raw.surface)) return { problem: `The surface "${String(raw.surface)}" is not one the catalog groups by.` };
  if (raw.apiVersion !== undefined && raw.apiVersion !== null && !isText(raw.apiVersion)) return { problem: "The API version is not text." };
  if (raw.source !== undefined && raw.source !== null && !(isText(raw.source) && safeLink(raw.source))) return { problem: "The source is not an http or https link." };
  const acceptance = raw.acceptance ?? { result: "none", clients: [] };
  if (!RESULTS.has(acceptance.result) || !Array.isArray(acceptance.clients) || !acceptance.clients.every(isText)) {
    return { problem: "The acceptance evidence is malformed." };
  }
  return {
    record: {
      id: raw.id,
      name: raw.name,
      surface: raw.surface,
      state: raw.state,
      apiVersion: raw.apiVersion ?? null,
      request: isText(raw.request) ? raw.request : null,
      reason: isText(raw.reason) ? raw.reason : null,
      source: raw.source ?? null,
      acceptance: { result: acceptance.result, clients: [...acceptance.clients] },
    },
  };
}

/**
 * Reads one service's catalog file. Throws an Error that says what is wrong when the file as a
 * whole is not a catalog. Otherwise returns `{ catalog, skipped }`: the acceptable records, and a
 * `{ label, reason }` for each record that was left out.
 */
export function validateCatalog(raw) {
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) throw new Error("The file is not a catalog.");
  if (raw.schema !== 1) throw new Error(`The catalog's schema ${String(raw.schema)} is not one this portal reads.`);
  if (!Array.isArray(raw.entries)) throw new Error("The catalog has no entries list.");
  const entries = [];
  const skipped = [];
  raw.entries.forEach((item, index) => {
    const { record, problem } = readRecord(item);
    if (record) entries.push(record);
    else skipped.push({ label: isText(item?.id) ? item.id : `record ${index + 1}`, reason: problem });
  });
  const acceptance = raw.acceptance ?? {};
  const notes = {};
  for (const [surface, note] of Object.entries(raw.surfaceNotes ?? {})) {
    if (SURFACE_IDS.has(surface) && note && typeof note === "object" && isText(note.state)) {
      notes[surface] = { state: note.state, reason: typeof note.reason === "string" ? note.reason : "" };
    }
  }
  return {
    catalog: {
      service: raw.service,
      title: raw.title,
      // Surfaces come from the factory's record unless the file says the catalog's own rules placed them.
      classifiedBy: raw.classifiedBy === "factory" ? "factory" : "hand",
      surfaceNotes: notes,
      acceptance: {
        requiredScenarios: Number.isInteger(acceptance.requiredScenarios) ? acceptance.requiredScenarios : 0,
        passedRecorded: Number.isInteger(acceptance.passedRecorded) ? acceptance.passedRecorded : 0,
        clients: Array.isArray(acceptance.clients) ? acceptance.clients.filter(isText) : [],
      },
      entries,
    },
    skipped,
  };
}

const PRERELEASE = /\b(beta|preview|rc\d*)\b/i;
const newest = (a, b) => b.localeCompare(a, "en", { numeric: true });
const byRelease = (a, b) => Number(PRERELEASE.test(a)) - Number(PRERELEASE.test(b)) || newest(a, b);

/** The API and SDK versions found in `catalogs`: API versions newest first, then SDK versions. */
export function versionOptions(catalogs) {
  const api = new Set();
  const sdk = new Set();
  for (const catalog of catalogs) {
    for (const entry of catalog.entries) {
      if (entry.apiVersion) api.add(entry.apiVersion);
      for (const client of entry.acceptance?.clients ?? []) sdk.add(client);
    }
  }
  const unknown = catalogs.some((catalog) => catalog.entries.some((entry) => entry.apiVersion === null));
  return [
    ...[...api].sort(byRelease).map((value) => ({ key: `api:${value}`, kind: "api", value, label: `API version ${value}` })),
    ...(unknown ? [{ key: "api:unknown", kind: "api-unknown", value: null, label: "API version not recorded" }] : []),
    ...[...sdk].sort(newest).map((value) => ({ key: `sdk:${value}`, kind: "sdk", value, label: `SDK ${value}` })),
  ];
}

/** The option the drop-down starts on: the newest stable API version. */
export function latestOption(options) {
  return options.find((option) => option.kind === "api") ?? options[0] ?? null;
}

/**
 * The rows of `catalog` for a version option, in surface order and then record order. An API
 * version keeps the rows for that version and the rows that apply to every version. An SDK version
 * keeps the rows a released client of that version was accepted on, and every row that is not
 * emulated, because a gap does not depend on which client asks.
 */
export function selectRows(catalog, option) {
  const rows = catalog.entries.filter((entry) => {
    if (!option) return true;
    if (option.kind === "api") return entry.apiVersion === option.value;
    if (option.kind === "api-unknown") return entry.apiVersion === null;
    return entry.state === "discovered" || entry.acceptance.clients.includes(option.value);
  });
  const rank = (entry) => SURFACES.findIndex((surface) => surface.id === entry.surface);
  return rows
    .map((row, position) => ({ row, position }))
    .sort((a, b) => rank(a.row) - rank(b.row) || a.position - b.position)
    .map(({ row }) => row);
}

/**
 * What a row claims, in three kinds: `emulated` is a row Azure Double answers and a released
 * client has a recorded pass on; `served` is a row Azure Double answers with no recorded client
 * pass (a scenario passed without a recorded client, or nothing recorded); `discovered` is a row
 * known to exist and not answered yet. The stored state stays `emulated` or `discovered`; this
 * is derived from it and the acceptance evidence, so the page never says more than the record does.
 */
export function claimOf(row) {
  if (row.state === "discovered") return "discovered";
  return row.acceptance.result === "passed" ? "emulated" : "served";
}

export const CLAIMS = Object.freeze({
  emulated: STATES.emulated,
  served: "Served, no client result recorded",
  discovered: STATES.discovered,
});

/** Coverage counts: how many rows make each kind of claim. Acceptance totals are not counted here. */
export function countRows(rows) {
  const counts = { emulated: 0, served: 0, discovered: 0 };
  for (const row of rows) counts[claimOf(row)] += 1;
  return counts;
}

/**
 * The released-client acceptance summary for a version option: the service's required scenarios,
 * how many of the rows for this version have a recorded pass, and the clients that passed.
 */
export function acceptanceSummary(catalog, option) {
  const selected = selectRows(catalog, option);
  const rows = selected.filter((row) => row.acceptance.result === "passed");
  const unattributed = selected.filter((row) => row.acceptance.result === "scenario-only").length;
  const clients = [];
  for (const row of rows) {
    for (const client of row.acceptance.clients) if (!clients.includes(client)) clients.push(client);
  }
  return { required: catalog.acceptance.requiredScenarios, passed: rows.length, unattributed, clients };
}

/**
 * The sentence for a group with no rows, saying why. `note` is the record's statement about the
 * surface (`not_applicable`, `discovered_not_covered` or `covered`, with a reason), `otherVersions`
 * is true when the group has rows for a version other than the selected one.
 */
export function emptyGroupText({ note, otherVersions, classifiedBy }) {
  if (otherVersions) return "Nothing in this group applies to the selected version. Choose another version to see its rows.";
  if (note?.state === "not_applicable") return `Not applicable to this service${note.reason ? `: ${note.reason}` : "."}`;
  if (note?.state === "discovered_not_covered") return `${STATES.discovered}${note.reason ? `: ${note.reason}` : "."}`;
  if (note?.state === "covered") return "The record calls this group covered but lists no rows for it.";
  if (classifiedBy === "hand") return "No row was placed in this group, and no source says whether this group applies to this service.";
  return "The factory record does not say whether this group applies to this service.";
}

/** The report line for `count` records the page left out. */
export function skippedSentence(count) {
  return count === 1 ? "1 record was skipped because it could not be read." : `${count} records were skipped because they could not be read.`;
}
