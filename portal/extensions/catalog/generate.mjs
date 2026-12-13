// Generates the service catalog's data files at build time.
//
// The catalog never holds a hand-typed list of what a service does. Each service's generated
// documentation page carries an operations table and a coverage matrix between markers, and its
// acceptance suite names the required scenarios and the released client versions. This script
// reads those, writes one `<service>.json` per service that has a matrix, and writes `index.json`
// listing every registered service, with `file: null` for a service that has no record yet.
//
// Run from the portal folder (`npm run build` does): node extensions/catalog/generate.mjs

import { mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const REPO = join(here, "../../..");

const cells = (line) => line.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((cell) => cell.trim());
const plain = (text) => text.replace(/`/g, "").replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").trim();
const firstUrl = (text) => text.match(/https?:\/\/[^\s)\]|]+/)?.[0].replace(/[.,;]+$/, "") ?? null;
const humanize = (id) => (/^[a-z0-9]+(-[a-z0-9]+)+$/.test(id) ? `${id[0].toUpperCase()}${id.slice(1).replaceAll("-", " ")}` : id);
const slug = (text) => text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 60) || "row";

function tableAfter(lines, from) {
  const rows = [];
  let index = from + 2;
  while (index < lines.length && lines[index].trim().startsWith("|")) rows.push(cells(lines[index++]));
  return rows;
}

function surfaceFor(rules, text) {
  for (const rule of rules?.rules ?? []) if (new RegExp(rule.pattern, "i").test(text)) return rule.surface;
  return "data-plane";
}

/** Parses the acceptance clients out of an evidence cell such as "Acceptance: passed with A 1.0, B 2.0." */
function acceptanceOf(evidence) {
  const match = evidence.match(/Acceptance:\s*passed with (.+?)\.(?:\s|$)/);
  if (!match) return { result: "not-recorded", clients: [] };
  return { result: "passed", clients: match[1].split(/,\s*/).map((client) => client.trim()).filter(Boolean) };
}

/** Reads the operations table and the coverage matrix of one service page. */
export function parseDocument(markdown, rules) {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const apiVersion = markdown.match(/API version `([^`]+)`/)?.[1] ?? null;
  const entries = [];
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

  const start = lines.findIndex((line) => line.includes("<!-- coverage-matrix:start -->"));
  const end = lines.findIndex((line) => line.includes("<!-- coverage-matrix:end -->"));
  if (start >= 0 && end > start) {
    const header = lines.findIndex((line, index) => index > start && index < end && /^\|\s*Behavior\s*\|/.test(line));
    if (header >= 0) {
      for (const [behavior, status, evidence = ""] of tableAfter(lines.slice(0, end), header)) {
        const emulated = /^Supported$/i.test(status);
        if (!emulated && !/^(Not implemented|Unsupported)$/i.test(status)) continue;
        const name = plain(behavior);
        const id = /^[a-z0-9]+(-[a-z0-9]+)*$/.test(name) ? name : slug(name);
        const reason = plain(evidence).split(/\s+Sources?:/)[0].trim();
        entries.push({
          id: unique(id),
          name: humanize(name),
          apiVersion,
          surface: surfaceFor(rules, `${id} ${name}`),
          state: emulated ? "emulated" : "discovered",
          ...(emulated ? {} : { reason }),
          source: firstUrl(evidence),
          acceptance: emulated ? acceptanceOf(evidence) : { result: "none", clients: [] },
        });
      }
    }
  }
  return { apiVersion, entries };
}

/** Reads the required scenarios, the excluded scenarios, and the released client versions of a suite. */
export function parseSuite(toml) {
  const text = toml.replace(/\r\n/g, "\n");
  const required = [...(text.match(/^required\s*=\s*\[([\s\S]*?)\]/m)?.[1].matchAll(/"([^"]+)"/g) ?? [])].map((match) => match[1]);
  const excluded = {};
  const clients = [];
  let section = "";
  for (const line of text.split("\n")) {
    const heading = line.match(/^\s*\[{1,2}([^\]]+)\]{1,2}\s*$/);
    if (heading) { section = heading[1]; continue; }
    const pair = line.match(/^\s*"([^"]+)"\s*=\s*"((?:[^"\\]|\\.)*)"/);
    if (!pair) continue;
    if (section === "excluded") excluded[pair[1]] = pair[2];
    else if (section === "client.versions" && !clients.includes(`${pair[1]} ${pair[2]}`)) clients.push(`${pair[1]} ${pair[2]}`);
  }
  return { required, excluded, clients };
}

async function readIfPresent(path) {
  try {
    return await readFile(path, "utf8");
  } catch (error) {
    if (error.code === "ENOENT") return null;
    throw error;
  }
}

/**
 * Writes the catalog files into `out`. `root` is the repository root the services' paths are
 * relative to. Returns `{ services }`, the number of records written per service.
 */
export async function generate({ root = REPO, services = join(here, "services.json"), surfaces = join(here, "surfaces.json"), out }) {
  const registry = JSON.parse(await readFile(services, "utf8")).services;
  const rules = JSON.parse((await readIfPresent(surfaces)) ?? "{}");
  await rm(out, { recursive: true, force: true });
  await mkdir(out, { recursive: true });
  const index = [];
  const report = { services: {} };
  for (const service of registry) {
    const markdown = service.doc ? await readIfPresent(join(root, service.doc)) : null;
    const parsed = markdown ? parseDocument(markdown, rules[service.id]) : { entries: [], apiVersion: null };
    if (parsed.entries.length === 0) {
      index.push({ id: service.id, title: service.title, file: null });
      continue;
    }
    const suiteText = service.suite ? await readIfPresent(join(root, service.suite)) : null;
    const suite = suiteText ? parseSuite(suiteText) : { required: [], clients: [] };
    const entries = parsed.entries.map((entry) => ({ service: service.id, ...entry }));
    const named = [...new Set(entries.flatMap((entry) => entry.acceptance.clients))];
    const catalog = {
      schema: 1,
      service: service.id,
      title: service.title,
      generatedFrom: [service.doc, service.suite].filter(Boolean),
      acceptance: {
        requiredScenarios: suite.required.length,
        passedRecorded: entries.filter((entry) => entry.acceptance.result === "passed").length,
        clients: suite.clients.length > 0 ? suite.clients : named,
      },
      entries,
    };
    await writeFile(join(out, `${service.id}.json`), `${JSON.stringify(catalog, null, 2)}\n`);
    index.push({ id: service.id, title: service.title, file: `${service.id}.json` });
    report.services[service.id] = entries.length;
  }
  await writeFile(join(out, "index.json"), `${JSON.stringify({ schema: 1, services: index }, null, 2)}\n`);
  return report;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const out = join(here, "../dist/catalog/data");
  const report = await generate({ out });
  console.log(`catalog: ${Object.entries(report.services).map(([id, count]) => `${id} ${count}`).join(", ") || "no records"}`);
}
