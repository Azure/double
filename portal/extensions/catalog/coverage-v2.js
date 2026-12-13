// Reads a version 2 coverage record: one provider, its rows, and for each row what is known to be
// the target, what the packaged build implements and what a test verified, per API release and SDK.
//
// The portal only reads and shows these records. It never works out an icon or a level: a cell that
// does not carry one from the format's vocabulary leaves its row out, with the reason reported. An
// empty list of API versions or SDKs is unknown applicability, not a wildcard. Nothing in this file
// touches the page, so it is read in the browser and in tests alike.

export const ICONS = new Map([
  ["full", { mark: "✓", label: "Full", sentence: "full: every target concern in this cell has qualifying evidence" }],
  ["none", { mark: "✕", label: "None", sentence: "none: known and not implemented, with a reason" }],
  ["partial", { mark: "!", label: "Partial", sentence: "partial, caveated, unresolved or missing evidence; this is not a claim of absence or of success" }],
]);

export const LEVELS = new Map([
  ["inventoried", "Inventoried"],
  ["implemented", "Implemented"],
  ["reference-compared", "Reference-compared"],
  ["released-client passed", "Released-client passed"],
  ["undetermined", "Undetermined"],
  ["disputed", "Disputed"],
]);

const SURFACE_IDS = ["control-plane", "data-plane", "side-effect", "external-trigger", "cross-cutting"];
const DISPOSITIONS = new Set(["emulate", "not-emulated", "shared"]);
const ANCHOR = /^[A-Za-z][A-Za-z0-9_.:-]*$/;

const isText = (value) => typeof value === "string" && value.trim().length > 0;
const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);

function safeLink(value) {
  if (!isText(value)) return false;
  try {
    const url = new URL(value);
    return url.protocol === "https:" || url.protocol === "http:";
  } catch {
    return false;
  }
}

const sdkKey = (sdk) => `${sdk.ecosystem}|${sdk.package}|${sdk.release}`;
const sdkLabel = (sdk) => `${sdk.package} ${sdk.release} (${sdk.ecosystem})`;

function readSdk(raw) {
  if (raw === null) return { sdk: null };
  if (!isObject(raw) || ![raw.ecosystem, raw.package, raw.release].every(isText)) return { problem: "An SDK needs an ecosystem, a package and a release." };
  const sdk = { ecosystem: raw.ecosystem, package: raw.package, release: raw.release };
  return { sdk: { ...sdk, key: sdkKey(sdk), label: sdkLabel(sdk) } };
}

/** The template with placeholder names replaced by their position, literal text kept as it is. */
function normalizedTemplate(path) {
  let position = 0;
  return path.replace(/\{[^}]*\}/g, () => `{${++position}}`);
}

function readIdentity(raw) {
  if (!isText(raw.service)) return { problem: "The row names no service, so it cannot be identified." };
  if (raw.kind === "capability") {
    if (!isText(raw.namespace) || !isText(raw.key)) return { problem: "A capability needs a namespace and a registry key to be identified." };
    return { key: `${raw.namespace}/${raw.key}`, ref: raw.key };
  }
  if (!isText(raw.plane)) return { problem: "The row names no plane, so it cannot be identified." };
  if (isText(raw.operation_id)) return { key: `${raw.service}/${raw.plane}/${raw.operation_id}`, ref: raw.operation_id };
  if (isText(raw.method) && isText(raw.path)) {
    const request = `${raw.method.toUpperCase()} ${normalizedTemplate(raw.path)}`;
    return { key: `${raw.service}/${raw.plane}/${request}`, ref: request };
  }
  return { problem: "The row has no published operation ID and no method with a path, so it cannot be identified." };
}

function readLevel(value, required) {
  if (value === undefined && !required) return { level: null };
  if (!LEVELS.has(value)) return { problem: `The evidence level ${JSON.stringify(value)} is not one of the six the format defines.` };
  return { level: value };
}

function readIcon(value) {
  if (!ICONS.has(value)) return { problem: `The icon ${JSON.stringify(value)} is not full, none or partial, and the portal does not choose one.` };
  return { icon: value };
}

function readLink(value, label, problems, name) {
  if (value === undefined || value === null) return null;
  if (safeLink(value)) return value;
  problems.push(`${name}: the ${label} link is not an http or https address, so it was left out.`);
  return null;
}

function readBuilt(raw) {
  if (!isObject(raw)) return { problem: "A cell needs a built answer." };
  const icon = readIcon(raw.icon);
  if (icon.problem) return icon;
  const level = readLevel(raw.level, true);
  if (level.problem) return level;
  return { built: { icon: icon.icon, level: level.level, reason: isText(raw.reason) ? raw.reason : "", missing: false } };
}

function readLine(raw, problems, name) {
  if (!isObject(raw)) return { problem: "A verified entry is not an object." };
  const sdk = readSdk(raw.sdk === undefined ? null : raw.sdk);
  if (sdk.problem) return sdk;
  const icon = readIcon(raw.icon);
  if (icon.problem) return icon;
  const level = readLevel(raw.level, true);
  if (level.problem) return level;
  const text = (value) => (isText(value) ? value : null);
  return {
    line: {
      sdk: sdk.sdk, icon: icon.icon, level: level.level, reason: text(raw.reason), assertion: text(raw.assertion), case: text(raw.case),
      result: text(raw.result), exception: text(raw.exception), test: text(raw.test), productDigest: text(raw.product_digest),
      source: readLink(raw.source, "source", problems, name), resultRef: readLink(raw.result_ref, "result", problems, name), missing: false,
    },
  };
}

function readCell(raw, problems, name) {
  if (!isObject(raw)) return { problem: "A cell is not an object." };
  if (raw.api_version !== null && !isText(raw.api_version)) return { problem: "A cell names no API version; use null only for a version-independent row." };
  const built = readBuilt(raw.built);
  if (built.problem) return built;
  const verified = [];
  for (const item of Array.isArray(raw.verified) ? raw.verified : []) {
    const line = readLine(item, problems, name);
    if (line.problem) return line;
    verified.push(line.line);
  }
  return { cell: { apiVersion: raw.api_version, built: built.built, verified } };
}

function readRow(raw, problems) {
  if (!isObject(raw)) return { label: "(entry)", problem: "The entry is not an object." };
  const identity = readIdentity(raw);
  const label = isText(raw.name) ? raw.name : identity.ref ?? "(unnamed row)";
  if (identity.problem) return { label, problem: identity.problem };
  if (!isText(raw.name)) return { label, problem: "The row has no name to show." };
  if (!isObject(raw.target)) return { label, problem: "The row has no target." };
  const apiVersions = Array.isArray(raw.target.api_versions) ? raw.target.api_versions.filter(isText) : [];
  const independent = isObject(raw.target.version_independent) && isText(raw.target.version_independent.reason) ? raw.target.version_independent.reason : null;
  const sdks = [];
  for (const item of Array.isArray(raw.target.sdks) ? raw.target.sdks : []) {
    const sdk = readSdk(item);
    if (sdk.problem || sdk.sdk === null) return { label, problem: sdk.problem ?? "A target SDK cannot be null." };
    sdks.push(sdk.sdk);
  }
  if (!isObject(raw.scope) || !DISPOSITIONS.has(raw.scope.disposition)) return { label, problem: "The scope disposition is not emulate, not-emulated or shared." };
  const cells = [];
  for (const item of Array.isArray(raw.cells) ? raw.cells : []) {
    const cell = readCell(item, problems, label);
    if (cell.problem) return { label, problem: cell.problem };
    cells.push(cell.cell);
  }
  let surface = raw.surface;
  if (!SURFACE_IDS.includes(surface)) {
    problems.push(`${label}: the surface ${JSON.stringify(surface)} is not one the portal groups by, so the row is shown apart from the groups.`);
    surface = "unplaced";
  }
  const request = isText(raw.method) && isText(raw.path) ? `${raw.method.toUpperCase()} ${raw.path}` : null;
  return {
    row: {
      key: identity.key, ref: identity.ref, kind: raw.kind === "capability" ? "capability" : "operation", name: raw.name, request, surface,
      concept: isText(raw.concept) ? raw.concept : null,
      anchor: null, rawAnchor: raw.anchor,
      target: { apiVersions, independent, sdks, source: readLink(raw.target.source, "source", problems, label) },
      scope: { disposition: raw.scope.disposition, reason: isText(raw.scope.reason) ? raw.scope.reason : "", owner: raw.scope.owner ?? null },
      cells,
    },
  };
}

export function readCoverageV2(raw) {
  if (!isObject(raw)) throw new Error("This is not a coverage record: it is not an object.");
  if (raw.data_version === 1) throw new Error("This is a version 1 coverage record. The version 2 reader does not read it; the version 1 readers do.");
  if (raw.data_version !== 2) throw new Error(`This is not a version 2 coverage record (data version ${String(raw.data_version)}).`);
  if (!isText(raw.provider)) throw new Error("This coverage record names no provider.");
  if (!Array.isArray(raw.rows)) throw new Error("This coverage record has no list of rows.");
  const problems = [];
  const skipped = [];
  const rows = [];
  const keys = new Set();
  const anchors = new Set();
  for (const item of raw.rows) {
    const result = readRow(item, problems);
    if (result.problem) { skipped.push({ label: result.label, reason: result.problem }); continue; }
    const { row } = result;
    if (keys.has(row.key)) { skipped.push({ label: row.name, reason: "It is the same operation as an earlier row, so it was left out." }); continue; }
    keys.add(row.key);
    if (!isText(row.rawAnchor) || !ANCHOR.test(row.rawAnchor)) problems.push(`${row.name}: the record carries no usable details anchor, so its icons cannot link to details.`);
    else if (anchors.has(row.rawAnchor)) problems.push(`${row.name}: its details anchor repeats an earlier row's, so it has no link to details.`);
    else { anchors.add(row.rawAnchor); row.anchor = row.rawAnchor; }
    delete row.rawAnchor;
    rows.push(row);
  }
  return {
    provider: raw.provider,
    title: isText(raw.title) ? raw.title : raw.provider,
    inventoryDigest: isText(raw.inventory?.digest) ? raw.inventory.digest : null,
    product: isText(raw.product?.identity) ? raw.product.identity : null,
    rows, skipped, problems,
  };
}

const parts = (version) => version.split(/[^0-9]+/).filter(Boolean).map(Number);
function newestFirst(a, b) {
  const [left, right] = [parts(a), parts(b)];
  for (let index = 0; index < Math.max(left.length, right.length); index += 1) {
    const difference = (right[index] ?? 0) - (left[index] ?? 0);
    if (difference !== 0) return difference;
  }
  return b.localeCompare(a);
}

const unrecorded = (row) => row.target.apiVersions.length === 0 && row.target.independent === null;

const isDated = (version) => /^\d{4}-\d{2}-\d{2}/.test(version);

/**
 * Versions come in two schemes (dates, and dotted numbers), and one provider can use both: a data
 * plane on 7.6 beside a control plane on a date. They are not comparable, so each scheme is ordered
 * newest first and the scheme more rows use comes first, so the default shows the larger part.
 */
export function apiChoices(record) {
  const counts = new Map();
  for (const row of record.rows) for (const version of row.target.apiVersions) counts.set(version, (counts.get(version) ?? 0) + 1);
  const weight = (dated) => [...counts].filter(([version]) => isDated(version) === dated).reduce((sum, [, count]) => sum + count, 0);
  const datedFirst = weight(true) >= weight(false);
  const versions = [...counts.keys()].sort((a, b) => (isDated(a) === isDated(b) ? newestFirst(a, b) : isDated(a) === datedFirst ? -1 : 1));
  const choices = versions.map((version) => ({ key: `api:${version}`, kind: "api", value: version, label: version }));
  if (record.rows.some(unrecorded)) choices.push({ key: "api-unknown", kind: "api-unknown", value: null, label: "API version not recorded" });
  return choices;
}

export const defaultApi = (choices) => choices.find((choice) => choice.kind === "api") ?? choices[0] ?? null;

const appliesAt = (row, api) => {
  if (api === null) return true;
  if (api.kind === "api-unknown") return unrecorded(row);
  return row.target.apiVersions.includes(api.value) || row.target.independent !== null;
};

export function sdkChoices(record, api) {
  const seen = new Map();
  for (const row of record.rows.filter((item) => appliesAt(item, api))) for (const sdk of row.target.sdks) if (!seen.has(sdk.key)) seen.set(sdk.key, sdk);
  return [{ key: "any", label: "Any SDK" }, ...[...seen.values()].map((sdk) => ({ key: sdk.key, label: sdk.label }))];
}

export function selectRows(record, { api, sdk }) {
  return record.rows.filter((row) => appliesAt(row, api) && (!sdk || sdk.key === "any" || row.target.sdks.some((item) => item.key === sdk.key)));
}

export function rowView(row, { api, sdk }) {
  const specific = sdk && sdk.key !== "any" ? sdk : null;
  const cell = row.cells.find((item) => item.apiVersion === (api?.kind === "api" ? api.value : null))
    ?? (row.target.independent !== null ? row.cells.find((item) => item.apiVersion === null) : undefined);
  const built = cell ? cell.built : { icon: "partial", level: null, missing: true, reason: "Nothing is recorded for this API version, so the build is not claimed to do it." };
  let verified = cell ? cell.verified.filter((line) => !specific || line.sdk?.key === specific.key) : [];
  if (verified.length === 0) {
    verified = [{
      sdk: specific ? { key: specific.key, label: specific.label } : null, icon: "partial", level: null, missing: true,
      reason: specific ? "No evidence is recorded for this SDK on this API version." : "No evidence is recorded for this API version.",
      assertion: null, case: null, result: null, exception: null, test: null, productDigest: null, source: null, resultRef: null,
    }];
  }
  return {
    target: { known: true, source: row.target.source, independent: row.target.independent, sdks: row.target.sdks.map((item) => item.label), apiVersions: row.target.apiVersions },
    scope: row.scope, built, verified,
  };
}
