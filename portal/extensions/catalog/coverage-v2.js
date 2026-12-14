// Reads a version 2 coverage record: one provider, its rows, and for each row what is known to be
// the target, what the packaged build implements and what a test verified, per explicit API release
// and SDK pair.
//
// The portal only reads and shows these records. It never works out an icon, a level or support: a
// cell that does not carry an icon from the format's vocabulary leaves its row out. Applicability is
// explicit: a row applies to the API/SDK pairs it lists (or to every release for a stated reason),
// never to a product of two lists, and an empty list is unknown, not a wildcard. Anything the reader
// finds wrong is diagnosed and the record's status becomes "rejected"; the rows that are valid stay
// visible as a preview, and nothing is silently accepted for cutover. Nothing here touches the page.

import { CONCERN_KEYS, RETIRED_KEYS } from "./concern-keys.js";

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

/** The six concepts rows are grouped by. The five surfaces are metadata about a row, not its group. */
export const CONCEPTS = ["Service surfaces", "Shared platform", "Geography and resilience", "Ambient conditions", "World outside Azure", "Harness"];
export const SURFACE_LABELS = new Map([
  ["control-plane", "Control plane"], ["data-plane", "Data plane"], ["side-effects", "Observable side effect"],
  ["external-triggers", "Simulated external trigger"], ["cross-cutting", "Cross-cutting"],
]);
const DISPOSITIONS = new Set(["emulate", "not-emulated", "provided-by-shared-service"]);
const SHARED = "provided-by-shared-service";
const ANCHOR = /^[A-Za-z][A-Za-z0-9_.:-]*$/;
const OWNER_ANCHOR = /^(?![./])(?!.*\.\.)[A-Za-z0-9_./-]+\.md#[A-Za-z][A-Za-z0-9_.:-]*$/;
/** True only for a repo-relative provider page path, then #, then the row anchor; the view checks it again before an href. */
export const isOwnerAnchor = (value) => typeof value === "string" && OWNER_ANCHOR.test(value);

const isText = (value) => typeof value === "string" && value.trim().length > 0;
const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
const list = (value) => (Array.isArray(value) ? value : []);

function safeLink(value) {
  if (!isText(value)) return false;
  try {
    const url = new URL(value);
    return url.protocol === "https:" || url.protocol === "http:";
  } catch {
    return false;
  }
}

/**
 * The one place the record's field names are read. The generated schema owns the canonical names;
 * if they differ from these, only this function changes. It returns the record in the shape the
 * rest of this file reads, and changes no value.
 */
export function adapt(raw) {
  return raw;
}

const sdkKey = (sdk) => `${sdk.ecosystem}|${sdk.package}|${sdk.release}`;
const sdkLabel = (sdk) => `${sdk.package} ${sdk.release} (${sdk.ecosystem})`;

function readSdk(raw) {
  if (raw === null || raw === undefined) return { sdk: null };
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
    return { key: `${raw.namespace}/${raw.key}`, ref: raw.key, domain: { key: `${raw.service}/capability`, title: "Capabilities" } };
  }
  if (raw.kind === "role") {
    if (!isText(raw.role_id) || !isText(raw.namespace)) return { problem: "A built-in role needs its namespace and published role definition ID to be identified." };
    return { key: `${raw.namespace}/${raw.role_id}`, ref: raw.role_id, domain: { key: `${raw.service}/roles`, title: "Built-in roles" } };
  }
  if (!isText(raw.plane)) return { problem: "The row names no plane, so it cannot be identified." };
  const domain = { key: `${raw.service}/${raw.plane}`, title: raw.plane === "data" ? "Data plane" : raw.plane === "control" ? "Control plane" : `${raw.plane} plane` };
  if (isText(raw.operation_id)) return { key: `${raw.service}/${raw.plane}/${raw.operation_id}`, ref: raw.operation_id, domain };
  if (isText(raw.method) && isText(raw.path)) {
    const request = `${raw.method.toUpperCase()} ${normalizedTemplate(raw.path)}`;
    return { key: `${raw.service}/${raw.plane}/${request}`, ref: request, domain };
  }
  return { problem: "The row has no published operation ID and no method with a path, so it cannot be identified." };
}

function readLevel(value) {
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
  const level = readLevel(raw.level);
  if (level.problem) return level;
  return { built: { icon: icon.icon, level: level.level, reason: isText(raw.reason) ? raw.reason : "", missing: false } };
}

const text = (value) => (isText(value) ? value : null);

const KINDS = new Set(["released-client", "product-interface"]);
const CONTROL_RESULTS = new Set(["rejected-as-expected", "accepted-unexpectedly", "not-run"]);

function readLine(raw, problems, name) {
  if (!isObject(raw)) return { problem: "A verified entry is not an object." };
  const sdk = readSdk(raw.sdk);
  if (sdk.problem) return sdk;
  const icon = readIcon(raw.icon);
  if (icon.problem) return icon;
  const level0 = readLevel(raw.level);
  if (level0.problem) return level0;
  let kind = KINDS.has(raw.kind) ? raw.kind : null;
  let level = level0.level;
  let iconValue = icon.icon;
  let reason = text(raw.reason);
  if (kind === null) {
    problems.push(`${name}: the evidence kind ${JSON.stringify(raw.kind)} is not released-client or product-interface, so the line is shown as undetermined.`);
    level = "undetermined";
    if (iconValue === "full") iconValue = "partial";
  }
  if (kind === "product-interface" && level === "released-client passed") {
    problems.push(`${name}: product-interface evidence is never shown as released-client passed, so it is shown as reference-compared and never full.`);
    level = "reference-compared";
    if (iconValue === "full") iconValue = "partial";
    reason = reason ?? "Product-interface evidence is labelled apart from a released client result.";
  }
  const control = isObject(raw.negative_control) ? { reference: text(raw.negative_control.reference), result: text(raw.negative_control.result) } : null;
  if (control && !CONTROL_RESULTS.has(control.result)) {
    problems.push(`${name}: the negative control result ${JSON.stringify(raw.negative_control.result)} is not rejected-as-expected, accepted-unexpectedly or not-run.`);
  }
  return {
    line: {
      sdk: sdk.sdk, kind, icon: iconValue, level, reason, assertion: text(raw.assertion), case: text(raw.case),
      result: text(raw.result), exception: text(raw.exception), test: text(raw.test), productDigest: text(raw.product_digest),
      negativeControl: control,
      source: readLink(raw.source, "source", problems, name), resultRef: readLink(raw.result_ref, "result", problems, name), missing: false,
    },
  };
}

/** The client pins and environment conditions that applied to a tuple; a malformed one is diagnosed and left out. */
function readEnvironment(item, problems, name) {
  let pins = [];
  let conditions = [];
  if (item.pins !== undefined) {
    const ok = Array.isArray(item.pins) && item.pins.every((pin) => isObject(pin) && isText(pin.name) && isText(pin.version))
      && item.pins.every((pin, index) => index === 0 || item.pins[index - 1].name <= pin.name);
    if (ok) pins = item.pins.map((pin) => ({ name: pin.name, version: pin.version }));
    else problems.push(`${name}: the pins are not a list of name and version objects sorted by name, so they were left out.`);
  }
  if (item.conditions !== undefined) {
    if (Array.isArray(item.conditions) && item.conditions.every(isText)) conditions = [...item.conditions];
    else problems.push(`${name}: the conditions are not a list of text, so they were left out.`);
  }
  return { pins, conditions };
}

function readTuples(rawTarget, apiVersions, independent, problems, name) {
  const tuples = [];
  for (const item of list(rawTarget.tuples)) {
    const sdk = readSdk(isObject(item) ? item.sdk : null);
    const version = isObject(item) ? item.api_version ?? null : null;
    if (!isObject(item) || sdk.problem || sdk.sdk === null) { problems.push(`${name}: a target pair needs an API version and an SDK, so it was left out.`); continue; }
    if (version === null ? independent === null : !apiVersions.includes(version)) {
      problems.push(`${name}: the pair ${sdk.sdk.label} with ${version ?? "no API version"} is not an applicable release of this row, so it was left out.`);
      continue;
    }
    tuples.push({ apiVersion: version, sdk: sdk.sdk, ...readEnvironment(item, problems, name) });
  }
  return tuples;
}

const blockHas = (blocks, ...fields) => blocks.some((block) => fields.some((field) => list(block?.[field]).length > 0));
// Enforcement is per plane and per assignable scope: one never covers another.
const enforcedAt = (role, plane, scope) => role.enforcement.some((item) => item.plane === plane && item.scope === scope && item.state === "enforced");

function readRole(raw, problems, name) {
  const definition = raw.definition;
  if (!isObject(definition) || !Array.isArray(definition.permissions) || !safeLink(definition.source) || list(definition.assignable_scopes).length === 0) {
    return { problem: "A built-in role needs its pinned definition: a source link, its permission blocks and its assignable scopes." };
  }
  const blocks = definition.permissions;
  const planes = [];
  if (blockHas(blocks, "actions", "notActions")) planes.push("control");
  if (blockHas(blocks, "dataActions", "notDataActions")) planes.push("data");
  return {
    role: {
      id: raw.role_id, planes, scopes: definition.assignable_scopes.filter(isText), source: definition.source,
      permissions: blocks.map((block) => ({
        actions: list(block?.actions), notActions: list(block?.notActions), dataActions: list(block?.dataActions), notDataActions: list(block?.notDataActions),
      })),
      enforcement: list(raw.enforcement).flatMap((item) => {
        if (!isObject(item) || !isText(item.plane) || !isText(item.scope) || !["enforced", "not-enforced"].includes(item.state)) {
          problems.push(`${name}: an enforcement entry needs a plane, a scope and a state of enforced or not-enforced.`);
          return [];
        }
        if (item.state === "enforced" && !isText(item.evidence)) {
          problems.push(`${name}: an enforcement entry for the ${item.plane} plane says enforced but names no evidence, so it is not counted.`);
          return [];
        }
        return [{ plane: item.plane, scope: item.scope, state: item.state, evidence: item.state === "enforced" ? item.evidence : null }];
      }),
      description: text(raw.description),
    },
  };
}

function readGap(raw, problems, name) {
  if (!isObject(raw)) return null;
  return { reason: text(raw.reason), sources: list(raw.sources).filter(isText), issue: readLink(raw.issue, "issue", problems, name) };
}

/** The concern keys a row answers, checked against the adopted table: the key, its concept, its surfaces and its allowed dispositions. */
function readConcerns(raw, problems, name) {
  const keys = list(raw.concerns).filter(isText);
  if (keys.length === 0) { problems.push(`${name}: the row names no concern key, so it cannot be placed in the adopted list.`); return []; }
  for (const key of keys) {
    const known = CONCERN_KEYS.get(key);
    if (!known) {
      const current = RETIRED_KEYS.get(key);
      problems.push(current ? `${name}: ${key} is a retired concern key; its decision is context only. Use ${current.join(", ")}.` : `${name}: ${key} is not in the adopted list of concern keys.`);
      continue;
    }
    if (CONCEPTS.includes(raw.concept) && raw.concept !== known.concept) problems.push(`${name}: the concept ${raw.concept} does not match ${key}, which belongs to ${known.concept}.`);
    if (isObject(raw.scope) && DISPOSITIONS.has(raw.scope.disposition) && !known.dispositions.includes(raw.scope.disposition)) problems.push(`${name}: ${key} does not allow the disposition ${raw.scope.disposition}.`);
    if (SURFACE_LABELS.has(raw.surface) && !known.surfaces.includes(raw.surface)) problems.push(`${name}: ${key} does not name the surface ${raw.surface}.`);
  }
  return keys;
}

function readRow(raw, problems) {
  if (!isObject(raw)) return { label: "(entry)", problem: "The entry is not an object." };
  const identity = readIdentity(raw);
  const label = isText(raw.name) ? raw.name : identity.ref ?? "(unnamed row)";
  if (identity.problem) return { label, problem: identity.problem };
  if (raw.id !== identity.key) return { label, problem: `The row id ${isText(raw.id) ? JSON.stringify(raw.id) : "is missing"}; it must be ${identity.key}, the row's identity.` };
  if (!isText(raw.name)) return { label, problem: "The row has no name to show." };
  const isRole = raw.kind === "role";
  if (!isObject(raw.target) && !isRole) return { label, problem: "The row has no target." };
  const rawTarget = isObject(raw.target) ? raw.target : {};
  let role = null;
  if (isRole) {
    const result = readRole(raw, problems, label);
    if (result.problem) return { label, problem: result.problem };
    role = result.role;
  }
  const apiVersions = list(rawTarget.api_versions).filter(isText);
  const independent = isRole ? "A built-in role is pinned by its definition, not by an API release."
    : isObject(rawTarget.version_independent) && isText(rawTarget.version_independent.reason) ? rawTarget.version_independent.reason : null;
  const tuples = readTuples(rawTarget, apiVersions, independent, problems, label);
  if (!isObject(raw.scope) || !DISPOSITIONS.has(raw.scope.disposition)) return { label, problem: "The scope disposition is not emulate, not-emulated or provided-by-shared-service." };
  const cells = [];
  for (const item of list(raw.cells)) {
    if (!isObject(item)) return { label, problem: "A cell is not an object." };
    if (item.api_version !== null && !isText(item.api_version)) return { label, problem: "A cell names no API version; use null only for a version-independent row." };
    const built = readBuilt(item.built);
    if (built.problem) return { label, problem: built.problem };
    const verified = [];
    for (const entry of list(item.verified)) {
      const line = readLine(entry, problems, label);
      if (line.problem) return { label, problem: line.problem };
      if (line.line.sdk !== null && !tuples.some((tuple) => tuple.apiVersion === item.api_version && tuple.sdk.key === line.line.sdk.key)) {
        problems.push(`${label}: evidence for ${line.line.sdk.label} on ${item.api_version ?? "no API version"} names a pair the target does not list, so it was left out.`);
        continue;
      }
      verified.push(line.line);
    }
    cells.push({ apiVersion: item.api_version, built: built.built, verified });
  }
  const concept = CONCEPTS.includes(raw.concept) ? raw.concept : "unplaced";
  if (concept === "unplaced") problems.push(`${label}: the concept ${JSON.stringify(raw.concept)} is not one of the six, so the row is shown apart from them.`);
  const concerns = readConcerns(raw, problems, label);
  const gap = readGap(raw.gap, problems, label);
  const scope = { disposition: raw.scope.disposition, reason: isText(raw.scope.reason) ? raw.scope.reason : "", owner: isObject(raw.scope.owner) ? raw.scope.owner : null };
  const icons = cells.flatMap((cell) => [cell.built.icon, ...cell.verified.map((line) => line.icon)]);

  // A known gap ships only when it names the exact gap and its sources and links its issue.
  if (scope.disposition === "not-emulated" || icons.includes("none")) {
    if (!gap || !gap.reason || gap.sources.length === 0) problems.push(`${label}: a known gap must name the exact gap and its pinned sources; this one does not.`);
    else if (!gap.issue && isText(raw.gap.issue) === false) problems.push(`${label}: the gap has no issue link yet, so it is not ready for publication.`);
  }
  // Full needs both proofs: the packaged product's named assertion and the independent negative control.
  for (const cell of cells) for (const line of cell.verified) {
    if (line.icon === "full" && !(line.assertion && line.negativeControl?.reference)) {
      problems.push(`${label}: a full icon needs the product assertion and the independent negative control, and one is missing.`);
    }
    // Only a control that rejected the product case lets a row cite that case; any other result leaves the assertion inert.
    if (line.icon === "full" && line.negativeControl?.reference && line.negativeControl.result !== "rejected-as-expected") {
      problems.push(`${label}: the negative control result is ${line.negativeControl.result ?? "missing"}, so the row cannot cite its product case and the assertion is inert.`);
    }
  }
  // A shared-service row names the owner's exact row, concern and version; the join is resolved once all rows are read.
  if (scope.disposition === SHARED) {
    const owner = scope.owner;
    if (!owner || ![owner.provider, owner.row, owner.concern, owner.api_version].every(isText)) problems.push(`${label}: a shared-service row must name the owner row: its provider, exact row, concern and version.`);
    if (owner && !OWNER_ANCHOR.test(owner.anchor ?? "")) problems.push(`${label}: the owner anchor must be a repo-relative provider page path, then #, then the row anchor.`);
  } else if (scope.owner && scope.owner.anchor !== undefined && scope.owner.anchor !== null && !OWNER_ANCHOR.test(scope.owner.anchor)) {
    problems.push(`${label}: the owner anchor must be a repo-relative provider page path, then #, then the row anchor, so it was not made a link.`);
  }
  // A refused anchor is never carried forward, so it cannot become a link.
  if (scope.owner && !isOwnerAnchor(scope.owner.anchor)) scope.owner = { ...scope.owner, anchor: null };
  // A role is listed from its inventory; full needs enforcement evidence on every plane it names.
  if (role && icons.includes("full") && !role.planes.every((plane) => role.scopes.every((scope) => enforcedAt(role, plane, scope)))) {
    problems.push(`${label}: a role inventory alone does not prove enforcement, so it cannot be full.`);
  }

  const request = isText(raw.method) && isText(raw.path) ? `${raw.method.toUpperCase()} ${raw.path}` : null;
  return {
    row: {
      key: identity.key, ref: identity.ref, kind: isRole ? "role" : raw.kind === "capability" ? "capability" : "operation", name: raw.name, request,
      surface: SURFACE_LABELS.get(raw.surface) ?? null, concerns, concept, domain: identity.domain, anchor: null, rawAnchor: raw.anchor,
      target: { apiVersions, independent, tuples, source: readLink(isRole ? raw.definition.source : rawTarget.source, "source", problems, label) },
      scope, gap, role, cells,
    },
  };
}

const fullAt = (row, apiVersion) => row.cells.some((cell) => cell.apiVersion === apiVersion && cell.verified.some((line) => line.icon === "full"));

/**
 * A shared-service decision must resolve to the owner's row, with the same concern, in a record shipped
 * in the same build (this one, or one passed in). An owner that does not resolve fails; the consumer should
 * then record not-emulated and disclose the missing dependency. A resolved join alone never earns full:
 * the owner's own row must be full at the named version.
 */
function resolveOwners(rows, provider, shipped, problems) {
  const others = shipped.map((item) => { try { return readCoverageV2(item); } catch { return null; } }).filter(Boolean);
  for (const row of rows) {
    const owner = row.scope.disposition === SHARED ? row.scope.owner : null;
    if (!owner || ![owner.provider, owner.row, owner.concern, owner.api_version].every(isText)) continue;
    const pool = owner.provider === provider ? rows : others.find((item) => item.provider === owner.provider)?.rows ?? [];
    const found = pool.find((item) => item.key === owner.row && item.concerns.includes(owner.concern));
    if (!found) { problems.push(`${row.name}: the owner row ${owner.row} for ${owner.concern} does not resolve in a shipped record of this build, so record not-emulated and disclose the dependency.`); continue; }
    const consumerFull = row.cells.some((cell) => cell.built.icon === "full" || cell.verified.some((line) => line.icon === "full"));
    if (consumerFull && !fullAt(found, owner.api_version)) problems.push(`${row.name}: a shared-service join alone cannot earn a full icon; the owner's row is not full at ${owner.api_version}.`);
  }
}

export function readCoverageV2(raw, options = {}) {
  if (!isObject(raw)) throw new Error("This is not a coverage record: it is not an object.");
  if (raw.data_version === 1) throw new Error("This is a version 1 coverage record. The version 2 reader does not read it; the version 1 readers do.");
  if (raw.data_version !== 2) throw new Error(`This is not a version 2 coverage record (data version ${String(raw.data_version)}).`);
  const record = adapt(raw);
  if (!isText(record.provider)) throw new Error("This coverage record names no provider.");
  if (!Array.isArray(record.rows)) throw new Error("This coverage record has no list of rows.");
  const problems = [];
  const skipped = [];
  const read = [];
  for (const item of record.rows) {
    const result = readRow(item, problems);
    if (result.problem) skipped.push({ label: result.label, reason: result.problem });
    else read.push(result.row);
  }
  // A collision is resolved only by an explicit, source-backed mapping, which the format does not
  // define yet. Until it does, no colliding row is shown: neither the first nor the last wins.
  const counts = new Map();
  for (const row of read) counts.set(row.key, (counts.get(row.key) ?? 0) + 1);
  const rows = [];
  const anchors = new Set();
  for (const row of read) {
    if (counts.get(row.key) > 1) {
      skipped.push({ label: row.name, reason: "It is the same operation as another row and no source-backed resolution is recorded, so neither row is shown." });
      continue;
    }
    if (!isText(row.rawAnchor) || !ANCHOR.test(row.rawAnchor)) problems.push(`${row.name}: the record carries no usable details anchor, so its icons cannot link to details.`);
    else if (anchors.has(row.rawAnchor)) problems.push(`${row.name}: its details anchor repeats an earlier row's, so it has no link to details.`);
    else { anchors.add(row.rawAnchor); row.anchor = row.rawAnchor; }
    delete row.rawAnchor;
    rows.push(row);
  }
  resolveOwners(rows, record.provider, list(options.shipped), problems);
  return {
    provider: record.provider,
    title: isText(record.title) ? record.title : record.provider,
    inventoryDigest: isText(record.inventory?.digest) ? record.inventory.digest : null,
    product: isText(record.product?.identity) ? record.product.identity : null,
    rows, skipped, problems,
    // Valid rows stay visible as a preview, but a record with any diagnosis is not accepted for cutover.
    status: skipped.length === 0 && problems.length === 0 ? "valid" : "rejected",
  };
}

/** One role as a picker lists it: the pinned definition, enforcement per plane and scope, and a label. */
export function describeRole(row) {
  const { role } = row;
  // Each plane lists what was recorded, plus a not-enforced entry for every assignable scope nothing
  // was recorded for: enforcement on one plane or scope never covers another, and silence is not support.
  const enforcement = role.planes.flatMap((plane) => {
    const recorded = role.enforcement.filter((item) => item.plane === plane);
    if (recorded.length === 0) return [{ plane, scope: null, state: "not-enforced", evidence: null }];
    const missing = role.scopes.filter((scope) => !recorded.some((item) => item.scope === scope))
      .map((scope) => ({ plane, scope, state: "not-enforced", evidence: null }));
    return [...recorded, ...missing];
  });
  const cells = role.planes.flatMap((plane) => role.scopes.map((scope) => ({ plane, enforced: enforcedAt(role, plane, scope) })));
  const wholePlanes = role.planes.filter((plane) => cells.filter((cell) => cell.plane === plane).every((cell) => cell.enforced));
  const label = !cells.some((cell) => cell.enforced) ? "Listed, not enforced"
    : cells.every((cell) => cell.enforced) ? "Enforced"
    : role.planes.every((plane) => wholePlanes.includes(plane) || !cells.some((cell) => cell.plane === plane && cell.enforced))
      ? `Enforced on the ${wholePlanes.join(" and ")} plane only` : "Enforced on some scopes only";
  return {
    id: role.id, name: row.name, description: role.description, planes: role.planes, permissions: role.permissions,
    assignableScopes: role.scopes, source: role.source, enforcement, label,
  };
}

/** The built-in roles a role-assignment picker can list, with enforcement shown separately. */
export function roleDefinitions(record) {
  return record.rows.filter((row) => row.kind === "role").map(describeRole);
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

const isDated = (version) => /^\d{4}-\d{2}-\d{2}/.test(version);
const unrecorded = (row) => row.target.apiVersions.length === 0 && row.target.independent === null;

/**
 * A domain is one service and plane (or its capabilities, or its roles): the unit whose releases are
 * compared with each other. Releases of different domains are never compared. A domain that mixes
 * version schemes has no default release, because newest between schemes would be a guess.
 */
export function domainsOf(record) {
  const byKey = new Map();
  for (const row of record.rows) {
    if (!byKey.has(row.domain.key)) byKey.set(row.domain.key, { key: row.domain.key, title: row.domain.title, rows: [] });
    byKey.get(row.domain.key).rows.push(row);
  }
  return [...byKey.values()].map((domain) => {
    const versions = [...new Set(domain.rows.flatMap((row) => row.target.apiVersions))];
    const mixedSchemes = new Set(versions.map(isDated)).size > 1;
    versions.sort((a, b) => (isDated(a) === isDated(b) ? newestFirst(a, b) : isDated(a) ? -1 : 1));
    const apis = versions.map((version) => ({ key: `api:${version}`, kind: "api", value: version, label: version }));
    if (domain.rows.some(unrecorded)) apis.push({ key: "api-unknown", kind: "api-unknown", value: null, label: "API version not recorded" });
    const defaultApi = mixedSchemes ? null : apis.find((choice) => choice.kind === "api") ?? apis[0] ?? null;
    return { ...domain, apis, mixedSchemes, defaultApi };
  });
}

const tupleSdks = (row, apiValue) => row.target.tuples.filter((tuple) => tuple.apiVersion === apiValue || (row.target.independent !== null && tuple.apiVersion === null));

function appliesAt(domain, row, api) {
  if (domain.apis.length === 0) return true;
  if (api === null || api === undefined) return false;
  if (api.kind === "api-unknown") return unrecorded(row) || row.target.independent !== null;
  return row.target.apiVersions.includes(api.value) || row.target.independent !== null;
}

export function sdkChoices(domain, api) {
  const seen = new Map();
  const apiValue = api?.kind === "api" ? api.value : null;
  for (const row of domain.rows.filter((item) => appliesAt(domain, item, api))) {
    for (const tuple of tupleSdks(row, apiValue)) if (!seen.has(tuple.sdk.key)) seen.set(tuple.sdk.key, tuple.sdk);
  }
  return [{ key: "any", label: "Any SDK" }, ...[...seen.values()].map((sdk) => ({ key: sdk.key, label: sdk.label }))];
}

export function selectRows(domain, { api, sdk }) {
  const apiValue = api?.kind === "api" ? api.value : null;
  return domain.rows.filter((row) => appliesAt(domain, row, api)
    && (!sdk || sdk.key === "any" || tupleSdks(row, apiValue).some((tuple) => tuple.sdk.key === sdk.key)));
}

/** The pins and conditions of the target tuple a verified line belongs to. */
function environmentOf(row, apiValue, line) {
  const tuple = row.target.tuples.find((item) => item.apiVersion === apiValue && item.sdk.key === line.sdk?.key);
  return { pins: tuple?.pins ?? [], conditions: tuple?.conditions ?? [] };
}

export function rowView(row, { api, sdk }) {
  const specific = sdk && sdk.key !== "any" ? sdk : null;
  const apiValue = api?.kind === "api" ? api.value : null;
  const cell = row.cells.find((item) => item.apiVersion === apiValue)
    ?? (row.target.independent !== null ? row.cells.find((item) => item.apiVersion === null) : undefined);
  const built = cell ? cell.built : { icon: "partial", level: null, missing: true, reason: "Nothing is recorded for this API version, so the build is not claimed to do it." };
  const missing = (pair, reason) => ({
    sdk: pair ? { key: pair.key, label: pair.label } : null, icon: "partial", level: null, missing: true, reason,
    assertion: null, case: null, result: null, exception: null, test: null, productDigest: null, negativeControl: null, source: null, resultRef: null,
  });
  const pairs = tupleSdks(row, apiValue).map((tuple) => tuple.sdk);
  const lines = (cell ? cell.verified.filter((line) => !specific || line.sdk?.key === specific.key) : [])
    .map((line) => ({ ...line, ...environmentOf(row, apiValue, line) }));
  let verified = [...lines];
  if (specific) {
    if (verified.length === 0) verified = [missing(specific, "No evidence is recorded for this SDK on this API version.")];
  } else {
    for (const pair of pairs) if (!lines.some((line) => line.sdk?.key === pair.key)) verified.push(missing(pair, "No evidence is recorded for this SDK on this API version."));
    if (verified.length === 0) verified = [missing(null, "No evidence is recorded for this API version.")];
  }
  // Four states: not applicable (the row is not in view), unknown applicability, applicable with no evidence, applicable with evidence.
  const applicability = unrecorded(row) ? "unknown" : verified.every((line) => line.missing) ? "applicable-no-evidence" : "applicable-evidence";
  return {
    applicability,
    target: { known: true, source: row.target.source, independent: row.target.independent, pairs: pairs.map((pair) => pair.label), apiVersions: row.target.apiVersions },
    scope: row.scope, gap: row.gap, role: row.role, built, verified,
  };
}
