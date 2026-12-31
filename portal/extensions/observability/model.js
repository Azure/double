// Turns what the server reports into the nodes, edges and dots the graph canvas draws. Nothing here
// names a provider: a service, a resource type and a listener appear because the server reports
// them, so a provider installed later needs no change.

/**
 * The hub a request passes through, by the listener that accepted it: Resource Manager for the
 * resourceManager listener, none for the portal, and Entra for every other listener, so a listener
 * added later is drawn without a change here.
 */
export function hubOf(host) {
  if (host === "portal") return null;
  return host === "resourceManager" ? "arm" : "entra";
}

const HUBS = [
  { id: "arm", label: "Resource Manager", column: 1, serves: (host) => host === "resourceManager" },
  { id: "entra", label: "Entra", column: 2, serves: (host) => hubOf(host) === "entra" },
];

/** The ids `clients`, `arm` and `entra` belong to the graph, so a service with one of those names gets `service:` in front of its id. */
const RESERVED = new Set(["clients", "arm", "entra"]);
export const nodeId = (service) => (RESERVED.has(service.name) ? `service:${service.name}` : service.name);
const nodeIdOf = (service) => (service ? nodeId(service) : null);

/** The services in the server's status report: the ones that run, then the ones that do not. */
export function servicesOf(status) {
  const report = status?.providers ?? {};
  const running = (report.running ?? []).map((item) => ({ name: item.name, summary: item.summary, state: "on", hosts: item.hosts ?? [] }));
  const idle = (report.notStarted ?? []).map((item) => ({ name: item.name, summary: item.start ?? "", state: "off", hosts: [] }));
  return [...running, ...idle];
}

/** The one running service that serves `host`, or null when none or several do. */
export function receiverOf(services, host) {
  const serving = services.filter((service) => service.state === "on" && service.hosts.includes(host));
  return serving.length === 1 ? serving[0] : null;
}

/** The running service a request log entry names, else the one service that serves its listener. */
export function answererOf(services, entry) {
  return services.find((service) => service.state === "on" && service.name === entry.service) ?? receiverOf(services, entry.host);
}

/** The level counts decide which scope levels show: a level shows only when more than one exists. */
export function levelsOf(resources, tenants) {
  const count = (key) => new Set(resources.map((resource) => resource[key]?.toLowerCase()).filter(Boolean)).size;
  return { tenant: tenants.length > 1, subscription: count("subscription") > 1, resourceGroup: count("resourceGroup") > 1 };
}

/** Each tenant in the management list as `{ id, label }`: `id` is its `tenant` id, `label` its display name, else the id. */
export function tenantNames(items) {
  return items.map((item) => ({ id: item.tenant, label: item.displayName || item.tenant }));
}

/** The nodes and edges: clients, the two hubs, one box per service, and a note per tenant when there are several. */
export function buildModel({ services, resources = [], tenants = [] }) {
  const levels = levelsOf(resources, tenants);
  const servedHosts = new Set(services.filter((service) => service.state === "on").flatMap((service) => service.hosts));
  const own = (id) => resources.filter((resource) => resource.owner === id)
    .map((resource) => ({ id: resource.id, label: resource.name, type: resource.type, group: groupOf(resource, levels) }));
  const nodes = [{ id: "clients", label: "Clients", kind: "clients", state: "neutral", column: 0, summary: "Everything that calls" }];
  for (const hub of HUBS) {
    const served = [...servedHosts].some(hub.serves);
    // A write that no single service owns shows on the Resource Manager box.
    nodes.push({ id: hub.id, label: hub.label, kind: "hub", state: served ? "on" : "off", column: hub.column, resources: hub.id === "arm" ? own("arm") : undefined });
  }
  const ordered = [...services].sort((a, b) => (a.state === b.state ? a.name.localeCompare(b.name) : a.state === "on" ? -1 : 1));
  for (const service of ordered) {
    nodes.push({ id: nodeId(service), label: service.name, kind: "service", state: service.state, column: 3, summary: service.state === "on" ? "Running" : "Not loaded", resources: own(nodeId(service)) });
  }
  if (levels.tenant) tenants.forEach((tenant) => nodes.push({ id: `tenant:${tenant.id}`, label: tenant.label, kind: "scope", state: "neutral", column: 0, summary: "Tenant" }));
  const edges = [{ from: "clients", to: "arm" }, { from: "clients", to: "entra" }, { from: "arm", to: "entra" }];
  for (const service of ordered) edges.push({ from: "entra", to: nodeId(service) });
  return { nodes, edges, levels };
}

function groupOf(resource, levels) {
  const parts = [levels.subscription ? resource.subscription : null, levels.resourceGroup ? resource.resourceGroup : null].filter(Boolean);
  return parts.length ? parts.join(" / ") : undefined;
}

/** A dot for one monitor entry, or null for a request on the portal listener, which no hub carries. */
export function dotOf(entry, services) {
  const hub = hubOf(entry.host);
  if (!hub) return null;
  const receiver = answererOf(services, entry);
  const path = hub === "arm" ? ["clients", "arm", ...(receiver ? ["entra", nodeId(receiver)] : [])] : ["clients", "entra", ...(receiver ? [nodeId(receiver)] : [])];
  return { id: entry.sequence, path, ok: entry.status < 400, duration: entry.durationMs, label: `${entry.method} ${entry.path} ${entry.status}`, data: entry };
}

/** Fields of a request log entry the trace shows: the ones the log records, and nothing else a response might carry. */
export const TRACE_FIELDS = ["sequence", "time", "host", "method", "path", "status", "answeredBy", "service", "client", "durationMs", "correlationId"];

export function traceOf(entry) {
  return Object.fromEntries(TRACE_FIELDS.filter((key) => entry[key] !== undefined && entry[key] !== null).map((key) => [key, entry[key]]));
}

/**
 * Keeps the monitor entries Activity Log events may still refer to: not the portal's own requests,
 * not a request the Activity Log cursor has passed, and at most `limit` of the newest.
 */
export function remember(entries, requests, cursor, limit = 200) {
  for (const entry of requests) if (entry.host !== "portal") entries.set(entry.sequence, entry);
  for (const sequence of entries.keys()) if (sequence <= cursor) entries.delete(sequence);
  for (const sequence of entries.keys()) { if (entries.size <= limit) break; entries.delete(sequence); }
  return entries;
}

const ID = /^\/subscriptions\/([^/]+)(?:\/resourceGroups\/([^/]+))?(?:\/providers\/(.+))?$/i;

/** The pieces of a resource id: its subscription, resource group, type and name, or null. */
export function parseResourceId(id) {
  const match = ID.exec(id ?? "");
  if (!match) return null;
  const [, subscription, resourceGroup, rest] = match;
  let parts = (rest ?? "").split("/");
  // An extension resource names itself, not its parent: use the last `providers` segment that leaves a namespace and a type and name.
  for (let at = parts.length - 4; at >= 0; at -= 1) {
    if (parts[at].toLowerCase() === "providers" && (parts.length - at - 2) % 2 === 0) { parts = parts.slice(at + 1); break; }
  }
  if (parts.length < 3) return { subscription, resourceGroup, type: "Microsoft.Resources/resourceGroups", name: resourceGroup ?? subscription };
  const types = parts.filter((_, index) => index > 0 && index % 2 === 1);
  return { subscription, resourceGroup, type: `${parts[0]}/${types.join("/")}`, name: parts[parts.length - 1] };
}

const within = (id, parent) => id === parent || id.startsWith(`${parent}/`);

/**
 * The Activity Log leaves out a delete answered `202 Accepted`, so the request log says when it has
 * finished: a later read of the resource answers 404, and the resource and its children leave
 * `known`. `deletes` maps a lowercase resource id to whether a delete of it is `pending` and to
 * `gone`, the sequence of the latest 404 that finished one, which a later delete keeps.
 */
export function applyDeletes(known, deletes, requests) {
  for (const { host, method, path, status, answeredBy, sequence } of requests) {
    if (host !== "resourceManager") continue;
    const key = path.toLowerCase().replace(/\/$/, "");
    const state = deletes.get(key);
    if (method === "DELETE" && status === 202) deletes.set(key, { gone: 0, ...state, pending: true });
    else if (!state?.pending) continue;
    // A later write means the resource is wanted again.
    else if ((method === "PUT" || method === "PATCH") && status < 400) state.pending = false;
    // Only the resource's own route proves it is gone, not a fault rule or an unserved path.
    else if ((method === "GET" || method === "HEAD") && status === 404 && answeredBy?.startsWith("route:")) {
      deletes.set(key, { pending: false, gone: sequence });
      for (const id of known.keys()) if (within(id, key)) known.delete(id);
    }
  }
}

/**
 * Applies Activity Log events to `known`, a map from lowercase resource id to resource: a succeeded
 * write adds or keeps the resource and a succeeded delete removes it and its children. `entries` maps a request's
 * sequence to its request log entry, which says which service took the write. A write older than
 * a finished delete in `deletes` adds nothing.
 */
export function applyEvents(known, events, entries, services, deletes = new Map()) {
  const added = [];
  for (const event of events) {
    if (event.status?.value !== "Succeeded") continue;
    const parsed = parseResourceId(event.resourceId);
    if (!parsed || parsed.type === "Microsoft.Resources/resourceGroups") continue;
    const key = event.resourceId.toLowerCase();
    const verb = String(event.operationName?.value ?? "").split("/").pop();
    if (verb === "delete") {
      for (const id of known.keys()) if (within(id, key)) known.delete(id);
      continue;
    }
    // Only a write adds a resource: the Activity Log names its operation as <type>/write or <type>/delete.
    if (verb !== "write") continue;
    const written = Number(event.properties?.requestSequence);
    if (known.has(key) || [...deletes].some(([id, { gone }]) => gone > written && within(key, id))) continue;
    // The Activity Log holds only Resource Manager writes, so an event whose request has left the log still proves that listener.
    // A request still in the log says which service answered it; if it has no one owner, the hub keeps the resource.
    const seen = entries.get(Number(event.properties?.requestSequence)) ?? { host: "resourceManager" };
    const reported = event.resourceType?.value;
    const resource = { id: event.resourceId, ...parsed, type: typeof reported === "string" && reported ? reported : parsed.type, owner: nodeIdOf(answererOf(services, seen)) ?? "arm" };
    known.set(key, resource);
    added.push(resource);
  }
  return added;
}
