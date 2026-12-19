// Fictional catalog records the catalog tests and the documentation screenshots use. They have the
// shape the build generates, for two invented services and one service with no record yet.

export const DESCRIPTOR = {
  provider: "catalog",
  title: "Service catalog",
  summary: "What each emulated service answers today and what it does not yet.",
  headerAction: { id: "catalog", label: "Service catalog", module: "./extensions/catalog/catalog.js" },
  blades: [],
  search: [],
};

const entry = (id, name, surface, state, extra = {}) => ({
  id, name, surface, state, apiVersion: "2024-01", source: `https://example.test/docs/${id}`,
  acceptance: { result: "none", clients: [] }, ...extra,
});
const passed = (...clients) => ({ acceptance: { result: "passed", clients } });

export const ALPHA = {
  schema: 1,
  service: "alpha",
  title: "Alpha Store",
  acceptance: { requiredScenarios: 5, passedRecorded: 2, clients: ["Alpha.Client 3.1.0"], source: "https://example.test/acceptance/alpha" },
  entries: [
    entry("list-widgets", "List widgets", "data-plane", "emulated", { request: "GET /widgets", ...passed("Alpha.Client 3.1.0") }),
    entry("create-widget", "Create a widget", "data-plane", "emulated", { request: "PUT /widgets/{id}", ...passed("Alpha.Client 3.1.0") }),
    entry("create-store", "Create a store", "control-plane", "emulated", { request: "PUT /stores/{name}" }),
    entry("widget-mail", "Send a notice email when a widget expires", "side-effect", "discovered", { reason: "Needs a fake mail system." }),
    entry("widget-timer", "Expire widgets on a timer", "external-trigger", "discovered", { reason: "No clock trigger is modeled." }),
    entry("widget-v2", "List widgets with paging", "data-plane", "emulated", { apiVersion: "2025-06", request: "GET /widgets?page", ...passed("Alpha.Client 4.0.0") }),
    entry("widget-v2-labels", "Labels on widgets", "data-plane", "discovered", { apiVersion: "2025-06" }),
    entry("metrics", "Emit request metrics", "cross-cutting", "discovered", { apiVersion: null, source: null }),
  ],
};

export const GAMMA = {
  schema: 1,
  service: "gamma",
  title: "Gamma Queue",
  classifiedBy: "factory",
  surfaceNotes: {
    "side-effect": { state: "not_applicable", reason: "Sending a message calls no system outside Azure." },
    "external-trigger": { state: "discovered_not_covered", reason: "A dead-letter timer is known but not modeled." },
  },
  acceptance: { requiredScenarios: 1, passedRecorded: 1, clients: ["Gamma.Sdk 1.0.0"] },
  entries: [
    entry("send", "Send a message", "data-plane", "emulated", { apiVersion: "2024-01", ...passed("Gamma.Sdk 1.0.0") }),
    { id: "broken-state", name: "Receive a message", surface: "data-plane", state: "mostly", apiVersion: "2024-01" },
    { id: "broken-surface", name: "Peek a message", surface: "everywhere", state: "emulated", apiVersion: "2024-01" },
    { id: "broken-source", name: "Delete a message", surface: "data-plane", state: "emulated", apiVersion: "2024-01", source: "javascript:alert(1)" },
    { id: "no-name", surface: "data-plane", state: "emulated" },
    "not an object",
  ],
};

export const INDEX = {
  schema: 1,
  services: [
    { id: "alpha", title: "Alpha Store", file: "alpha.json" },
    { id: "beta", title: "Beta Topic", file: null },
    { id: "gamma", title: "Gamma Queue", file: "gamma.json" },
  ],
};

/** Fixture-server routes that serve the sample catalog; `files` overrides single files. */
export function catalogRoutes(files = {}) {
  const table = { "index.json": INDEX, "alpha.json": ALPHA, "gamma.json": GAMMA, ...files };
  const serve = (value) => (typeof value === "function" ? value() : value === undefined ? [404, { error: "not found" }] : [200, value]);
  // The page reads one bundle. It is composed from the per-file samples, so a test can still make one
  // service's records unreadable (a function stands for a file that failed) or the index unreadable.
  const bundle = () => {
    const index = table["index.json"];
    if (typeof index === "function") return index();
    const records = {};
    for (const service of index.services ?? []) {
      if (typeof service.file !== "string") continue;
      const value = table[service.file];
      records[service.id] = typeof value === "function" ? "unreadable" : value;
    }
    return [200, { schema: 1, services: (index.services ?? []).map(({ id, title }) => ({ id, title })), records }];
  };
  return {
    "GET /extensions/catalog/data/*": (request, url) => {
      const name = url.pathname.slice("/extensions/catalog/data/".length);
      if (name === "all.json") return typeof table["all.json"] === "undefined" ? bundle() : serve(table["all.json"]);
      return serve(table[name]);
    },
  };
}
