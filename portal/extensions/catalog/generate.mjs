// Generates the service catalog's data files at build time.
//
// The catalog never holds a hand-typed list of services or of what a service does. The services
// are the ones the repository publishes (see discoverServices). Each service's generated
// documentation carries an operations table and a coverage matrix between markers, the matrix on
// the service folder's tested-clients page, and its
// acceptance suite names the required scenarios and the released client versions. This script
// reads those and writes one file, `all.json`: the services list, and a record for each service
// that has a matrix. A service with no record is listed and has no entry under `records`.
//
// Run from the portal folder (`npm run build` does): node extensions/catalog/generate.mjs

import { mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const REPO = join(here, "../../..");

const cells = (line) => line.trim().replace(/^\|/, "").replace(/(?<!\\)\|$/, "").split(/(?<!\\)\|/).map((cell) => cell.replaceAll("\\|", "|").trim());
const plain = (text) => text.replace(/`/g, "").replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").trim();
const firstUrl = (text) => text.match(/https?:\/\/[^\s)\]|]+/)?.[0].replace(/[.,;]+$/, "") ?? null;
const allUrls = (text) => [...text.matchAll(/https?:\/\/[^\s)\]|]+/g)].map((match) => match[0].replace(/[.,;]+$/, ""));
// A source for one API version: a specification under `stable/<version>/` or generated client code under `v<version>/`.
const versionUrl = (text, version) =>
  allUrls(text).find((url) => url.includes(`/stable/${version}/`) || url.includes(`/v${version.replace(/[.-]/g, "_")}/`)) ?? null;
const humanize = (id) => (/^[a-z0-9]+(-[a-z0-9]+)+$/.test(id) ? `${id[0].toUpperCase()}${id.slice(1).replaceAll("-", " ")}` : id);
const slug = (text) => text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 60) || "row";

// A page's coverage matrix: one of these two headers with its delimiter row, a status on each row,
// and an optional link to the page's detailed evidence table at the end of the evidence cell. Under
// the first header, which the factory's generator writes (factory/checks/prompts/src/docs.rs), the
// status is in words. Under the second it is an icon, or `open`, with the reason in a Note column.
const COVERAGE_HEADER = "| Behavior | Status | Evidence or reason |";
const NOTED_HEADER = "| Behavior | Status | Note | Evidence or reason |";
const DELIMITERS = new Map([[COVERAGE_HEADER, "|---|---|---|"], [NOTED_HEADER, "|---|---|---|---|"]]);
const DETAILS_LINK = "[Details](#coverage-details)";
// The status in words of each status and note. The note tells a scenario of the pack ("Supported" or
// "Not implemented") from an item that no scenario covers ("Unsupported").
const STATUS_WORDS = new Map([
  ["✅ | ", "Supported"],
  ["❌ | not implemented", "Not implemented"],
  ["open | not compared", "Not implemented"],
  ["❌ | unsupported", "Unsupported"],
  ["🟡 | partial", "Unsupported"],
  ["🟡 | not tested", "Unsupported"],
  ["open | no scenario", "Unsupported"],
]);

/** The behavior, status in words, and evidence cells of a coverage matrix row under `header`. */
function coverageCells(header, row) {
  if (header !== NOTED_HEADER) return row;
  const [behavior, status = "", note = "", evidence = ""] = row;
  const provided = status.startsWith("Provided by ") && note === "";
  const pair = `${status} | ${note}`;
  // A pair that isn't listed stays as its two cells, which the reader then reports.
  return [behavior, STATUS_WORDS.get(pair) ?? (provided ? status : pair), evidence];
}

function tableAfter(lines, from) {
  const rows = [];
  let index = from + 2;
  while (index < lines.length && lines[index].trim().startsWith("|")) rows.push(cells(lines[index++]));
  return rows;
}

/** The identity of an operation that publishes no ID: upper-case method, template with placeholders numbered by position. */
function templateKey(method, path) {
  let position = 0;
  return `${method.toUpperCase()} ${path.replace(/\{[^}]*\}/g, () => `{${position++}}`)}`;
}

/** What an operations-matrix evidence cell says about an operation the build does not serve. */
function notBuiltReason(evidence) {
  const code = evidence.match(/^`?(\d{3})`?/)?.[1];
  const text = plain(evidence).split(/,\s*test\b/)[0].trim();
  return code ? `The emulator does not serve this operation and answers ${code}.` : text;
}

function surfaceFor(rules, text) {
  for (const rule of rules?.rules ?? []) if (new RegExp(rule.pattern, "i").test(text)) return rule.surface;
  return "data-plane";
}

/**
 * Parses the acceptance clients out of an evidence cell. A generated cell names the one client that
 * ran on its runner, as in "Acceptance: passed with A 1.0 on runner r; suite dependencies: B 2.0.",
 * and only that client gets the credit. The runner's name runs to the suite dependencies or to the
 * end of the cell, so it may contain spaces. Any other cell records no passing client.
 */
function acceptanceOf(evidence) {
  const runner = evidence.match(/Acceptance:\s*passed with (.+?) on runner .+?(?:; suite dependencies: .*)?\.\s*$/);
  if (runner) return { result: "passed", clients: [runner[1].trim()] };
  return { result: "not-recorded", clients: [] };
}

// The scenario each scenario row of the coverage matrix reads, which its ID differs from when an
// operation row already uses the scenario's name. A row for an operation another service provides
// isn't a scenario, so it has none, and no case's versions apply to it.
const scenarioOf = new WeakMap();

/**
 * Reads the operations table and the coverage matrix of one service page. The API versions the
 * service serves come from `prose`, which is the page itself unless the caller gives other text.
 */
export function parseDocument(markdown, rules, prose = markdown) {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const apiVersion = prose.match(/API version `([^`]+)`/)?.[1] ?? null;
  // A page that serves several versions names them in its first "API versions `a`, `b` and `c`".
  const listed = prose.match(/API versions ((?:`[^`]+`(?:,\s*and\s+|,\s*|\s+and\s+)?)+)/)?.[1];
  const servedVersions = listed ? [...listed.matchAll(/`([^`]+)`/g)].map((match) => match[1]) : apiVersion ? [apiVersion] : [];
  const entries = [];
  const problems = [];
  const used = new Set();
  const unique = (id) => {
    let candidate = id;
    for (let n = 2; used.has(candidate); n += 1) candidate = `${id}-${n}`;
    used.add(candidate);
    return candidate;
  };

  const operations = lines.findIndex((line) => /^\|\s*Operation\s*\|\s*Request\s*\|/.test(line));
  if (operations >= 0) {
    for (const [operation, request, status, link] of tableAfter(lines, operations)) {
      if (!operation) continue;
      const served = /^Served/i.test(status);
      const refused = /^Not served/i.test(status);
      if (!served && !refused) continue;
      const requestText = plain(request);
      const id = plain(operation);
      entries.push({
        id: unique(id),
        name: id,
        request: requestText,
        apiVersion: requestText.match(/^\S+\s+\/(v\d+(?:\.\d+)?|beta)\//)?.[1] ?? apiVersion,
        surface: surfaceFor(rules, `${id} ${status}`),
        state: served ? "emulated" : "discovered",
        ...(refused ? { reason: plain(status) } : {}),
        source: firstUrl(link ?? ""),
        acceptance: { result: "not-recorded", clients: [] },
      });
    }
  }

  // The operations matrix's rows by operation ID, the key a coverage row's name joins on.
  const byId = new Map();
  const matrixStart = lines.findIndex((line) => line.includes("<!-- operations-matrix:start -->"));
  const matrixEnd = lines.findIndex((line) => line.includes("<!-- operations-matrix:end -->"));
  if (matrixStart >= 0 && matrixEnd > matrixStart) {
    const header = lines.findIndex((line, index) => index > matrixStart && index < matrixEnd && /^\|\s*Operation\s*\|\s*Plane\s*\|/.test(line));
    const seen = new Set();
    if (header >= 0) {
      for (const [operation, plane, source = "", status = "", evidence = ""] of tableAfter(lines.slice(0, matrixEnd), header)) {
        const parts = operation?.match(/^`([A-Za-z]+) ([^`]+)`(?:\s*\(`([^`]+)`\))?/);
        const built = /^Implemented$/i.test(status);
        if (!parts || (!built && !/^Not implemented$/i.test(status))) continue;
        const request = `${parts[1].toUpperCase()} ${parts[2]}`;
        const id = parts[3] ?? templateKey(parts[1], parts[2]);
        if (seen.has(id)) { problems.push(`${id}: more than one operation row has this identity; the later row was left out.`); continue; }
        seen.add(id);
        const row = {
          id,
          name: parts[3] ?? request,
          request,
          apiVersion: null,
          surface: /^Control$/i.test(plane) ? "control-plane" : /^Data$/i.test(plane) ? "data-plane" : surfaceFor(rules, `${id} ${plane}`),
          state: built ? "emulated" : "discovered",
          ...(built ? {} : { reason: notBuiltReason(evidence) }),
          source: firstUrl(source),
          acceptance: { result: "not-recorded", clients: [] },
        };
        // A served operation is served at every version the page names, so it gets a row for
        // each, with no client result: the matrix records no run against an operation. A version
        // row links the source for its own version, or none when the matrix names no such source,
        // so it never shows another version's source as its own.
        // On a page that names its versions, an operation whose specifications name only versions
        // the page doesn't list, such as a Resource Manager operation on a data-plane page, is
        // served at the newest of them. A page that names no version claims none for any row.
        const at = (version) => ({ ...row, apiVersion: version, source: versionUrl(source, version) });
        const specified = allUrls(source).map((url) => url.match(/\/stable\/(\d{4}-\d{2}-\d{2})\//)?.[1]).filter(Boolean).sort();
        const versions = servedVersions.length > 0 && specified.length > 0 && !specified.some((version) => servedVersions.includes(version)) ? specified.slice(-1) : servedVersions;
        // Each emitted ID is reserved, so no coverage row below can take it.
        const own = unique(id);
        const rows = !built || versions.length === 0 ? [{ ...row, id: own }] : versions.length === 1 ? [{ ...at(versions[0]), id: own }] : versions.map((version) => ({ ...at(version), id: unique(`${own}@${version}`) }));
        entries.push(...rows);
        const key = id.toLowerCase().replace(/_/g, "-");
        byId.set(key, [...(byId.get(key) ?? []), ...rows]);
      }
    }
  }

  const start = lines.findIndex((line) => line.includes("<!-- coverage-matrix:start -->"));
  const end = lines.findIndex((line) => line.includes("<!-- coverage-matrix:end -->"));
  // Empty markers hold no matrix yet, as on a page the factory hasn't filled.
  if (start >= 0 && end > start && lines.slice(start + 1, end).some((line) => line.trim() !== "")) {
    // The generator writes one table, or one per protocol, each after a line that names it.
    const headers = [];
    let shape = true;
    for (let index = start + 1; index < end && shape; index++) {
      const line = lines[index];
      if (DELIMITERS.has(line) && lines[index + 1] === DELIMITERS.get(line)) {
        headers.push(index);
        index += 1;
        while (index + 1 < end && lines[index + 1].trim().startsWith("|")) index++;
      } else if (line.trim() !== "" && !/^Over `[^`]+`:$/.test(line) && line !== "Not tied to one protocol:") {
        shape = false;
      }
    }
    // A scenario over two protocols appears as the same row in each protocol's table; read it once,
    // remembering whether any copy is in the HTTP table, in the table of rows not tied to one
    // protocol, or in a matrix of one table, the only rows that can name one of the HTTP operations
    // above. A row no scope operation ties to a protocol sits in a matrix of one table when every
    // operation speaks HTTP, and under "Not tied to one protocol" otherwise, so it reads the same
    // in both. Rows within one table are distinct, even
    // when they share a label. A row for an operation another service provides is an operation of
    // its table's protocol, so the same name and provider in two protocols' tables are two
    // operations, and each keeps its own row.
    const rows = [];
    const earlier = new Map();
    for (const header of headers) {
      const named = lines.slice(start + 1, header).reverse().find((line) => /^Over `[^`]+`:$/.test(line) || line === "Not tied to one protocol:");
      const protocol = named?.match(/^Over `([^`]+)`:$/)?.[1];
      const http = named === undefined || protocol === "http" || named === "Not tied to one protocol:";
      const table = tableAfter(lines.slice(0, end), header).map((row) => coverageCells(lines[header], row)).map((row) => ({ cells: row, protocol: protocol && /^Provided by /.test(row[1] ?? "") ? protocol : undefined, http }));
      const key = (row) => JSON.stringify(row.protocol ? [row.protocol, ...row.cells] : row.cells);
      const added = new Map();
      for (const row of table) {
        const before = earlier.get(key(row));
        if (before) before.http ||= http;
        else {
          rows.push(row);
          if (!added.has(key(row))) added.set(key(row), row);
        }
      }
      for (const [text, row] of added) earlier.set(text, row);
    }
    if (!shape || headers.length === 0) {
      problems.push(`The coverage matrix doesn't start with a header the catalog reads, ${COVERAGE_HEADER} or ${NOTED_HEADER}; its rows were left out.`);
    } else {
      // A coverage row for an operation that the operations matrix lists is that operation, so it adds
      // no row of its own: the matrix row already carries the operation's plane, versions and
      // source. A recorded client pass moves to the matrix rows. Only a row in the HTTP table, in
      // the table of rows not tied to one protocol, or in a matrix of one table, can be one of
      // those operations. A row only under another
      // protocol, and a row for an operation another service provides, keeps its own row even
      // when it shares a name with one, and its ID is one no operation row uses. An unsupported row
      // is the operation only when the page doesn't serve it; beside a served operation it names a
      // behavior the operation lacks, and keeps its own row and reason.
      for (const read of rows) {
        const [behavior, status = "", cell = ""] = read.cells;
        const evidence = cell.endsWith(DETAILS_LINK) ? cell.slice(0, -DETAILS_LINK.length).trim() : cell;
        const provider = status.match(/^Provided by \[([^\]]+)\]\([^)]*\)$/)?.[1];
        const emulated = status === "Supported";
        if (!emulated && !provider && status !== "Not implemented" && status !== "Unsupported") {
          problems.push(`${plain(behavior)}: status "${status}" isn't one the catalog reads; the row was left out.`);
          continue;
        }
        const name = plain(behavior);
        const id = /^[a-z0-9]+(-[a-z0-9]+)*$/.test(name) ? name : slug(name);
        const reason = provider ? `Provided by ${provider}. ${plain(evidence)}` : plain(evidence).split(/\s+Sources?:/)[0].trim();
        const named = provider || !read.http ? undefined : byId.get(id);
        const same = status === "Unsupported" && named?.some((row) => row.state === "emulated") ? undefined : named;
        if (same) {
          const acceptance = emulated ? acceptanceOf(evidence) : null;
          if (acceptance?.result === "passed") for (const entry of same) entry.acceptance = acceptance;
          continue;
        }
        const entry = {
          id: unique(id),
          name: read.protocol ? `${humanize(name)} over ${read.protocol}` : humanize(name),
          apiVersion,
          surface: surfaceFor(rules, `${id} ${name}`),
          state: emulated ? "emulated" : "discovered",
          ...(emulated ? {} : { reason }),
          source: firstUrl(evidence),
          acceptance: emulated ? acceptanceOf(evidence) : { result: "none", clients: [] },
        };
        // Only a scenario row names a case of the pack: an unsupported behavior and a delegated
        // operation run no case, so a case's versions never split them.
        if (emulated || status === "Not implemented") scenarioOf.set(entry, id);
        entries.push(entry);
      }
    }
  }
  return { apiVersion, entries, problems };
}

/**
 * Labels each coverage-matrix scenario row that names a case of the suite's pack with the API versions the
 * case declares, because a page can mention an API version for one case only. A case with one
 * version labels its row; a case with several becomes one row per version, `<id>@<version>`. A
 * case without a version, such as one that omits it, applies to no recorded version. The matrix
 * records a pass per scenario and names its clients, not the API version they ran, so a recorded
 * pass becomes scenario-only on a version row, even for one version: a changed declaration would
 * otherwise move a pass to a version no run used. A row without a recorded pass keeps its result.
 */
export function applyCaseVersions(entries, pack) {
  const declared = new Map();
  for (const { case: item } of pack?.scenarios ?? []) {
    if (typeof item?.id !== "string" || typeof item.api_version !== "string") continue;
    declared.set(item.id, item.api_version.split(",").map((version) => version.trim()).filter((version) => version && version !== "omitted"));
  }
  return entries.flatMap((entry) => {
    const scenario = scenarioOf.get(entry);
    const versions = scenario === undefined ? undefined : declared.get(scenario);
    if (!versions) return [entry];
    if (versions.length === 0) return [{ ...entry, apiVersion: null }];
    const acceptance = entry.acceptance?.result === "passed" ? { result: "scenario-only", clients: [] } : entry.acceptance;
    if (versions.length === 1) return [{ ...entry, apiVersion: versions[0], acceptance }];
    return versions.map((apiVersion) => ({ ...entry, id: `${entry.id}@${apiVersion}`, apiVersion, acceptance }));
  });
}

/** Reads the required scenarios, the excluded scenarios, and the released client versions of a suite. */
export function parseSuite(toml) {
  const text = toml.replace(/\r\n/g, "\n");
  const required = [...(text.match(/^required\s*=\s*\[([\s\S]*?)\]/m)?.[1].matchAll(/"([^"]+)"/g) ?? [])].map((match) => match[1]);
  const excluded = {};
  const clients = new Set();
  const versionPair = /"([^"]+)"\s*=\s*"((?:[^"\\]|\\.)*)"/;
  const sectionPair = new RegExp(`^\\s*${versionPair.source}`);
  const inlinePairs = new RegExp(`(?:^|,)\\s*${versionPair.source}\\s*(?=,|$)`, "g");
  let section = "";
  for (const line of text.split("\n")) {
    const heading = line.match(/^\s*\[{1,2}([^\]]+)\]{1,2}\s*$/);
    if (heading) { section = heading[1]; continue; }
    if (section === "client") {
      const inline = line.match(/^\s*versions\s*=\s*\{(.*)\}\s*(?:#.*)?$/);
      if (inline) {
        for (const [, name, version] of inline[1].matchAll(inlinePairs)) clients.add(`${name} ${version}`);
      }
    }
    const pair = line.match(sectionPair);
    if (!pair) continue;
    if (section === "excluded") excluded[pair[1]] = pair[2];
    else if (section === "client.versions") clients.add(`${pair[1]} ${pair[2]}`);
  }
  return { required, excluded, clients: [...clients] };
}

/** The services a factory registry (`docs/services/services.yaml`) lists: `{ short, name }` for each. */
export function parseRegistry(yaml) {
  const services = [];
  let current = null;
  for (const line of yaml.replace(/\r\n/g, "\n").split("\n")) {
    const short = line.match(/^\s+-\s+short:\s*(\S+)\s*$/);
    if (short) { current = { short: short[1], name: short[1] }; services.push(current); continue; }
    const name = line.match(/^\s{4}name:\s*(.+?)\s*$/);
    if (name && current) current.name = name[1].replace(/^["']|["']$/g, "");
  }
  return services;
}

const FACTORY_SURFACES = { "control-plane": "control-plane", "data-plane": "data-plane", "side-effects": "side-effect", "external-triggers": "external-trigger", "cross-cutting": "cross-cutting" };
const FACTORY_STATES = { emulated: "emulated", "discovered-not-covered": "discovered" };
const clientOf = (sdk) => `${sdk.name} ${sdk.version}`;

/**
 * Reads a provider's coverage data, the generated record the factory's docs step writes beside its
 * page. Returns `{ entries, surfaceNotes, acceptance }`, or throws an Error that says what is wrong.
 */
export function parseCoverage(raw) {
  if (raw === null || typeof raw !== "object" || raw.data_version !== 1) {
    throw new Error(`coverage data version ${String(raw?.data_version)} is not one this generator reads`);
  }
  const scenarios = new Set();
  const entries = [];
  const problems = [];
  const seen = new Set();
  let position = 0;
  for (const item of raw.entries ?? []) {
    position += 1;
    const versions = Array.isArray(item.api_versions) && item.api_versions.length > 0 ? item.api_versions : [null];
    const results = item.evidence?.acceptance ?? [];
    for (const id of item.evidence?.scenarios ?? []) scenarios.add(id);
    const key = item.id ?? item.operation_id ?? (item.method && item.path ? templateKey(item.method, item.path) : null);
    if (key === null) problems.push(`${item.name ?? `entry ${position}`}: no stable identity (no operation ID, method or path); it is shown with a position-based anchor.`);
    for (const apiVersion of versions) {
      const id = key === null ? `unkeyed:${position}` : `${key}@${apiVersion ?? "unknown"}`;
      if (seen.has(id)) { problems.push(`${key}: more than one entry has this identity at ${apiVersion ?? "an unknown API version"}; the later entry was left out.`); continue; }
      seen.add(id);
      // Only a result that names its own API version and client is a pass for that tuple. The
      // client list on an entry says which clients its scenarios cover, not which ones passed.
      const tuples = results.filter((result) => result.api_version !== undefined && result.sdk);
      const passing = tuples.filter((result) => result.outcome === "passed" && result.api_version === apiVersion);
      const scenarioPassed = results.some((result) => result.outcome === "passed");
      let acceptance;
      if (item.state !== "emulated") acceptance = { result: "none", clients: [] };
      else if (passing.length > 0) acceptance = { result: "passed", clients: [...new Set(passing.map((result) => clientOf(result.sdk)))] };
      else if (tuples.length === 0 && scenarioPassed) acceptance = { result: "scenario-only", clients: [] };
      else acceptance = { result: "not-recorded", clients: [] };
      entries.push({
        id,
        name: item.name,
        ...(item.method && item.path ? { request: `${item.method.toUpperCase()} ${item.path}` } : {}),
        apiVersion,
        surface: FACTORY_SURFACES[item.surface] ?? item.surface,
        state: FACTORY_STATES[item.state] ?? item.state,
        ...(item.reason ? { reason: item.reason } : {}),
        source: item.source || null,
        acceptance,
      });
    }
  }
  const surfaceNotes = {};
  for (const item of raw.surfaces ?? []) {
    const id = FACTORY_SURFACES[item.surface];
    if (id) surfaceNotes[id] = { state: item.state, reason: item.reason ?? "", sources: item.sources ?? [] };
  }
  return { entries, problems, surfaceNotes, scenarios: scenarios.size, clients: (raw.versions?.sdk ?? []).map(clientOf) };
}

async function readIfPresent(path) {
  try {
    return await readFile(path, "utf8");
  } catch (error) {
    if (error.code === "ENOENT") return null;
    throw error;
  }
}

async function namesIn(folder, { directories = false } = {}) {
  try {
    const entries = await readdir(folder, { withFileTypes: true });
    return entries.filter((entry) => (directories ? entry.isDirectory() : entry.isFile())).map((entry) => entry.name).sort();
  } catch (error) {
    if (error.code === "ENOENT") return [];
    throw error;
  }
}

const sameName = (a, b) => a.replaceAll("-", "").toLowerCase() === b.replaceAll("-", "").toLowerCase();
const titleOf = (markdown, id) => markdown?.match(/^#\s+(.+?)\s*$/m)?.[1] ?? `${id[0].toUpperCase()}${id.slice(1).replaceAll("-", " ")}`;

/**
 * Finds the services the repository publishes, so a new provider appears with no edit to the
 * catalog. A service is one of these, found by name:
 *   - a folder under tests/acceptance that holds a suite.toml, or a folder of its own that does;
 *     the service's suites are all of them
 *   - a folder under docs/providers (its page is README.md, its coverage data coverage.json)
 *   - a service folder with a README.md, or a standalone page, under docs/services; the folder's
 *     clients.md holds its coverage matrix
 *   - a provider crate, crates/azure-double-<name>, that has a page docs/<name>.md; the two names
 *     match when hyphens and case are ignored, so the crate keyvault finds docs/key-vault.md
 * The service's candidate pages, in order, are its provider README, service README, standalone
 * service page, topic page, and the first matching topic with a suffix. The first that exists
 * gives the service's title. A service folder's coverage comes only from its tested-clients page,
 * which holds the coverage matrix, and its Operations page, which holds the operations table; any
 * other service's comes from the first candidate page that holds a matrix.
 */
export async function discoverServices(root) {
  const found = new Map();
  const add = (name) => {
    const key = name.replaceAll("-", "").toLowerCase();
    if (!found.has(key)) found.set(key, { id: name, short: name });
    return found.get(key);
  };
  for (const name of await namesIn(join(root, "tests/acceptance"), { directories: true })) {
    const nested = await namesIn(join(root, "tests/acceptance", name), { directories: true });
    for (const folder of [name, ...nested.map((child) => `${name}/${child}`)]) {
      const path = `tests/acceptance/${folder}/suite.toml`;
      if ((await readIfPresent(join(root, path))) !== null) (add(name).suites ??= []).push(path);
    }
  }
  for (const name of await namesIn(join(root, "docs/providers"), { directories: true })) add(name);
  for (const name of await namesIn(join(root, "docs/services"), { directories: true })) {
    const guide = `docs/services/${name}/README.md`;
    if ((await readIfPresent(join(root, guide))) !== null) {
      const service = add(name);
      service.guide = guide;
      service.evidence = `docs/services/${name}/clients.md`;
      service.operations = `docs/services/${name}/operations.md`;
      service.prose = ["README.md", "connect.md"].map((page) => `docs/services/${name}/${page}`);
    }
  }
  for (const name of await namesIn(join(root, "docs/services"))) if (name.endsWith(".md")) add(name.slice(0, -3));
  const pages = (await namesIn(join(root, "docs"))).filter((name) => name.endsWith(".md")).map((name) => name.slice(0, -3));
  for (const crate of await namesIn(join(root, "crates"), { directories: true })) {
    const page = pages.find((name) => crate.startsWith("azure-double-") && sameName(name, crate.slice("azure-double-".length)));
    if (page) add(page);
  }
  for (const service of found.values()) {
    service.docs = [
      `docs/providers/${service.id}/README.md`,
      ...(service.guide ? [service.guide] : []),
      `docs/services/${service.id}.md`,
      `docs/${service.id}.md`,
      ...pages.filter((name) => name.startsWith(`${service.id}-`)).slice(0, 1).map((name) => `docs/${name}.md`),
    ];
  }
  return [...found.values()].sort((a, b) => a.id.localeCompare(b.id));
}

/** Reads a service's suites as one: every required scenario, released client, and pack case. */
async function readSuites(root, paths = []) {
  const required = new Set();
  const clients = new Set();
  const scenarios = [];
  for (const path of paths) {
    const text = await readIfPresent(join(root, path));
    const suite = parseSuite(text);
    for (const id of suite.required) required.add(id);
    for (const client of suite.clients) clients.add(client);
    const packName = text.match(/^pack\s*=\s*"([^"]+)"/m)?.[1];
    const packText = packName ? await readIfPresent(join(root, dirname(path), packName)) : null;
    if (packText) scenarios.push(...(JSON.parse(packText).scenarios ?? []));
  }
  return { suite: { required: [...required], clients: [...clients] }, pack: { scenarios } };
}

/**
 * Writes the catalog's data file into `out`: `all.json`, which holds the services list and every
 * record the page reads. `root` is the repository root. Returns `{ services, problems }`: the
 * number of records written per service, and what the generator could not read.
 */
export async function generate({ root = REPO, surfaces = join(here, "surfaces.json"), out }) {
  const rules = JSON.parse((await readIfPresent(surfaces)) ?? "{}");
  // The factory's registry, when the repository has one, supplies each service's display name.
  const registryText = await readIfPresent(join(root, "docs/services/services.yaml"));
  const registered = registryText ? parseRegistry(registryText) : [];
  const discovered = await discoverServices(root);
  const registry = [
    ...registered.map((item) => ({ ...discovered.find((entry) => entry.id === item.short), id: item.short, short: item.short, title: item.name })),
    ...discovered.filter((entry) => !registered.some((item) => item.short === entry.id)),
  ];
  await rm(out, { recursive: true, force: true });
  await mkdir(out, { recursive: true });
  const index = [];
  const records = {};
  const report = { services: {}, problems: [] };
  for (const service of registry) {
    const short = service.short ?? service.id;
    let record = null;
    const coverageText = await readIfPresent(join(root, `docs/providers/${short}/coverage.json`));
    if (coverageText !== null) {
      try {
        record = parseCoverage(JSON.parse(coverageText));
        for (const problem of record.problems) report.problems.push(`${short}: ${problem}`);
      } catch (error) {
        report.problems.push(`${short}: ${error.message}`);
      }
    }
    let firstPage = null;
    for (const path of service.docs ?? []) {
      firstPage = await readIfPresent(join(root, path));
      if (firstPage !== null) break;
    }
    let matrix = null;
    // A service folder's pages are read as one: the tested-clients page first, then the
    // Operations page, which holds the operations table. The served API versions come from the
    // first of those pages, the root page, and the Connect a client guide that names them.
    const candidates = service.evidence ? [[service.evidence, service.operations]] : (service.docs ?? []).map((path) => [path]);
    for (const paths of record ? [] : candidates) {
      const read = [];
      for (const path of paths) {
        const markdown = await readIfPresent(join(root, path));
        if (markdown !== null) read.push({ path, markdown });
      }
      if (read.length === 0 || (service.evidence && read[0].path !== service.evidence)) continue;
      const markdown = read.map((page) => page.markdown).join("\n\n");
      const prose = [markdown];
      for (const path of service.evidence ? service.prose : []) prose.push((await readIfPresent(join(root, path))) ?? "");
      const parsed = parseDocument(markdown, rules[service.id], prose.join("\n\n"));
      for (const problem of parsed.problems) report.problems.push(`${short}: ${problem}`);
      if (parsed.entries.length > 0) {
        matrix = { paths: read.map((page) => page.path), entries: parsed.entries };
        break;
      }
    }
    service.title ??= titleOf(firstPage, service.id);
    let catalog;
    if (record) {
      const entries = record.entries.map((entry) => ({ service: service.id, ...entry }));
      catalog = {
        schema: 1,
        service: service.id,
        title: service.title,
        classifiedBy: "factory",
        generatedFrom: [`docs/providers/${short}/coverage.json`],
        acceptance: {
          requiredScenarios: record.scenarios,
          passedRecorded: entries.filter((entry) => entry.acceptance.result === "passed").length,
          clients: record.clients,
        },
        surfaceNotes: record.surfaceNotes,
        entries,
      };
    } else {
      if (!matrix) {
        index.push({ id: service.id, title: service.title });
        continue;
      }
      const { suite, pack } = await readSuites(root, service.suites);
      const entries = applyCaseVersions(matrix.entries, pack).map((entry) => ({ service: service.id, ...entry }));
      const named = [...new Set(entries.flatMap((entry) => entry.acceptance.clients))];
      catalog = {
        schema: 1,
        service: service.id,
        title: service.title,
        classifiedBy: "hand",
        generatedFrom: [...matrix.paths, ...(service.suites ?? [])],
        acceptance: {
          requiredScenarios: suite.required.length,
          // Counted from the matrix rows, because a case that declares several versions becomes several rows.
          passedRecorded: matrix.entries.filter((entry) => entry.acceptance?.result === "passed").length,
          clients: suite.clients.length > 0 ? suite.clients : named,
        },
        entries,
      };
    }
    records[service.id] = catalog;
    index.push({ id: service.id, title: service.title });
    report.services[service.id] = catalog.entries.length;
  }
  // One file holds everything the page reads, so a provider declares one fixed file whatever
  // services exist. A service listed with no record has no entry under `records`.
  await writeFile(join(out, "all.json"), `${JSON.stringify({ schema: 1, services: index, records }, null, 2)}\n`);
  return report;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const out = join(here, "../modules/catalog/data");
  const report = await generate({ out });
  console.log(`catalog: ${Object.entries(report.services).map(([id, count]) => `${id} ${count}`).join(", ") || "no records"}`);
  for (const problem of report.problems) console.warn(`catalog: ${problem}`);
}
