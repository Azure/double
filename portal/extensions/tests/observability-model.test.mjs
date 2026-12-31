// How the server's reports become the observability graph, without a browser: which box a request
// ends at, which dots are green or red, how Activity Log events become resources, and which scope
// levels show. No test names a particular provider; the services come from the report.
//
//   node --test extensions/tests/observability-model.test.mjs

import assert from "node:assert/strict";
import { describe, test } from "node:test";
import * as model from "../observability/model.js";
import { applyDeletes, applyEvents, buildModel, dotOf, levelsOf, parseResourceId, remember, servicesOf, tenantNames, traceOf } from "../observability/model.js";

const report = (running, notStarted = []) => ({ providers: { running, notStarted } });
const run = (name, hosts) => ({ name, summary: "", reason: "asked for", hosts });
const entry = (over) => ({ sequence: 1, host: "resourceManager", method: "GET", path: "/x", status: 200, durationMs: 4, ...over });

describe("services", () => {
  test("lists running services as on and installed services that do not run as off", () => {
    const services = servicesOf(report([run("alpha", ["graph"])], [{ name: "beta", start: "--service beta" }]));
    assert.deepEqual(services.map((s) => [s.name, s.state]), [["alpha", "on"], ["beta", "off"]]);
  });

  test("a report with no providers gives no services", () => {
    assert.deepEqual(servicesOf({}), []);
  });

  test("draws a box and an Entra line for each service, a provider that is new included, and never reads its name", () => {
    const services = servicesOf(report([run("never-heard-of-it", ["keyVault"])], [{ name: "also-new", start: "" }]));
    const { nodes, edges } = buildModel({ services });
    assert.deepEqual(nodes.filter((n) => n.kind === "service").map((n) => [n.id, n.state]), [["never-heard-of-it", "on"], ["also-new", "off"]]);
    assert.ok(edges.some((e) => e.from === "entra" && e.to === "never-heard-of-it"));
    assert.ok(edges.some((e) => e.from === "clients" && e.to === "arm"));
  });
});

describe("a request's dot", () => {
  const services = servicesOf(report([run("alpha", ["keyVault"]), run("twin-a", ["graph"]), run("twin-b", ["graph"])]));

  test("runs from the clients through Entra to the one service that serves the listener", () => {
    assert.deepEqual(dotOf(entry({ host: "keyVault" }), services).path, ["clients", "entra", "alpha"]);
  });

  test("stops at the hub when several services share the listener", () => {
    assert.deepEqual(dotOf(entry({ host: "graph" }), services).path, ["clients", "entra"]);
  });

  test("goes through the Resource Manager and then Entra for a Resource Manager request", () => {
    const withArm = servicesOf(report([run("storage", ["resourceManager"])]));
    assert.deepEqual(dotOf(entry(), withArm).path, ["clients", "arm", "entra", "storage"]);
  });

  test("is green below 400 and red at 400 and above", () => {
    assert.equal(dotOf(entry({ status: 100 }), services).ok, true);
    assert.equal(dotOf(entry({ status: 302 }), services).ok, true);
    assert.equal(dotOf(entry({ status: 399 }), services).ok, true);
    assert.equal(dotOf(entry({ status: 400 }), services).ok, false);
    assert.equal(dotOf(entry({ status: 503 }), services).ok, false);
  });

  test("keeps the whole entry for the trace and has none for the portal's own requests", () => {
    const raw = entry({ sequence: 9, correlationId: "c" });
    assert.equal(dotOf(raw, services).data, raw);
    assert.equal(dotOf(entry({ host: "portal" }), services), null);
  });
});

describe("resources", () => {
  const services = servicesOf(report([run("storage", ["resourceManager"])]));
  const sub = (id, rg, name, extra = {}) => ({
    resourceId: `/subscriptions/${id}/resourceGroups/${rg}/providers/Microsoft.Anything/things/${name}`,
    status: { value: "Succeeded" }, operationName: { value: "Microsoft.Anything/things/write" }, properties: { requestSequence: "1" }, ...extra,
  });

  test("reads the subscription, resource group, type and name from any resource id", () => {
    assert.deepEqual(parseResourceId("/subscriptions/s/resourceGroups/g/providers/Contoso.Widgets/gadgets/g1/parts/p1"),
      { subscription: "s", resourceGroup: "g", type: "Contoso.Widgets/gadgets/parts", name: "p1" });
    assert.equal(parseResourceId("/nope"), null);
  });

  test("adds a resource of a type nobody has heard of, and removes it on delete", () => {
    const known = new Map();
    const added = applyEvents(known, [sub("s1", "g1", "w1")], new Map(), services);
    assert.deepEqual(added.map((r) => [r.name, r.type, r.owner]), [["w1", "Microsoft.Anything/things", "storage"]]);
    applyEvents(known, [sub("s1", "g1", "w1"), sub("s1", "g1", "w1/parts/p1")], new Map(), services);
    assert.equal(known.size, 2);
    applyEvents(known, [sub("s1", "g1", "w1", { operationName: { value: "Microsoft.Anything/things/delete" } })], new Map(), services);
    assert.equal(known.size, 0);
  });

  test("removes a resource deleted with 202 only once its own route answers 404, and ignores an older write", () => {
    const resource = "/subscriptions/s1/resourceGroups/g1/providers/Microsoft.Anything/things/w1";
    const request = (sequence, method, status, over = {}) => ({ sequence, host: "resourceManager", method, path: resource, status, answeredBy: "route:things", ...over });
    const known = new Map();
    const deletes = new Map();
    applyEvents(known, [sub("s1", "g1", "w1")], new Map(), services);
    applyDeletes(known, deletes, [request(2, "GET", 404)]);
    assert.equal(known.size, 1, "a 404 with no delete pending");
    applyDeletes(known, deletes, [request(3, "DELETE", 202), request(4, "GET", 200), request(5, "GET", 404, { answeredBy: "fault:flaky" })]);
    assert.equal(known.size, 1, "the delete has not finished");
    applyDeletes(known, deletes, [request(6, "GET", 404)]);
    assert.equal(known.size, 0);
    applyEvents(known, [sub("s1", "g1", "w1")], new Map(), services, deletes);
    assert.equal(known.size, 0, "a write from before the delete, read late");
    applyEvents(known, [sub("s1", "g1", "w1", { properties: { requestSequence: "7" } })], new Map(), services, deletes);
    assert.equal(known.size, 1, "created again");

    applyDeletes(known, deletes, [request(8, "DELETE", 202), request(9, "PUT", 200), request(10, "GET", 404)]);
    assert.equal(known.size, 1, "a later write ends the wait");
    const group = "/subscriptions/s1/resourcegroups/g1";
    applyDeletes(known, deletes, [request(11, "DELETE", 202, { path: group }), request(12, "GET", 404, { path: group })]);
    assert.equal(known.size, 0, "a deleted parent takes its resources");
  });

  test("keeps a finished delete when the resource is deleted again, so a late child write adds nothing", () => {
    const parent = "/subscriptions/s1/resourceGroups/g1/providers/Microsoft.Anything/things/w1";
    const request = (sequence, method, status) => ({ sequence, host: "resourceManager", method, path: parent, status, answeredBy: "route:things" });
    const known = new Map();
    const deletes = new Map();
    applyDeletes(known, deletes, [request(2, "DELETE", 202), request(3, "GET", 404), request(4, "DELETE", 202)]);
    applyEvents(known, [sub("s1", "g1", "w1/parts/p1")], new Map(), services, deletes);
    assert.equal(known.size, 0);
  });

  test("ignores a failed write", () => {
    assert.equal(applyEvents(new Map(), [sub("s1", "g1", "w1", { status: { value: "Failed" } })], new Map(), services).length, 0);
  });

  test("puts a write nobody owns on the Resource Manager box", () => {
    const none = servicesOf(report([run("other", ["graph"])]));
    assert.equal(applyEvents(new Map(), [sub("s1", "g1", "w1")], new Map(), none)[0].owner, "arm");
  });

  test("shows a level only where more than one exists", () => {
    const of = (...ids) => ids.map(([s, g]) => ({ subscription: s, resourceGroup: g }));
    assert.deepEqual(levelsOf(of(["s1", "g1"], ["s1", "g1"]), ["t"]), { tenant: false, subscription: false, resourceGroup: false });
    assert.deepEqual(levelsOf(of(["s1", "g1"], ["s1", "g2"]), ["t"]), { tenant: false, subscription: false, resourceGroup: true });
    assert.deepEqual(levelsOf(of(["s1", "g1"], ["S1", "g1"]), ["t"]).subscription, false, "ids differ only by case");
    assert.deepEqual(levelsOf(of(["s1", "g1"], ["s2", "g1"]), ["a", "b"]), { tenant: true, subscription: true, resourceGroup: false });
  });

  test("names each tenant from the management list: its display name, else its id", () => {
    // The fields are the ones docs/management-reference.md lists for GET /api/management/tenants.
    assert.deepEqual(
      tenantNames([{ tenant: "t-1", displayName: "Contoso" }, { tenant: "t-2", displayName: "" }, { tenant: "t-3" }]),
      [{ id: "t-1", label: "Contoso" }, { id: "t-2", label: "t-2" }, { id: "t-3", label: "t-3" }],
    );
    assert.deepEqual(tenantNames([]), []);
  });

  test("keeps two tenants with the same display name as two nodes keyed by tenant id", () => {
    const tenants = tenantNames([{ tenant: "t-1", displayName: "Contoso" }, { tenant: "t-2", displayName: "Contoso" }]);
    const { nodes } = buildModel({ services, tenants });
    const scopes = nodes.filter((n) => n.kind === "scope");
    assert.deepEqual(scopes.map((n) => n.id), ["tenant:t-1", "tenant:t-2"]);
    assert.deepEqual(scopes.map((n) => n.label), ["Contoso", "Contoso"]);
  });

  test("keeps a bounded set of entries: no portal requests, none the Activity Log has passed", () => {
    const entries = new Map();
    const requests = Array.from({ length: 5000 }, (_, i) => ({ sequence: i + 1, host: i % 3 === 0 ? "portal" : "resourceManager" }));
    remember(entries, requests, 0, 200);
    assert.ok(entries.size <= 200, `kept ${entries.size}`);
    assert.ok([...entries.values()].every((e) => e.host !== "portal"));
    assert.ok(entries.has(4999) || entries.has(4998), "keeps the newest");
    remember(entries, [], 4990, 200);
    assert.ok([...entries.keys()].every((s) => s > 4990));
  });

  test("shows only the fields the monitor records in a trace", () => {
    const trace = traceOf({ sequence: 7, host: "keyVault", method: "GET", path: "/x", status: 200, service: "key-vault", client: "curl", authorization: "Bearer x", body: "secret" });
    assert.deepEqual(Object.keys(trace), ["sequence", "host", "method", "path", "status", "service", "client"]);
  });

  test("labels a resource with its level only when that level shows", () => {
    const resource = (name, s, g) => ({ id: `/${name}`, name, type: "T/t", subscription: s, resourceGroup: g, owner: "storage" });
    const one = buildModel({ services, resources: [resource("a", "s1", "g1")] });
    assert.equal(one.nodes.find((n) => n.id === "storage").resources[0].group, undefined);
    const two = buildModel({ services, resources: [resource("a", "s1", "g1"), resource("b", "s1", "g2")] });
    assert.deepEqual(two.nodes.find((n) => n.id === "storage").resources.map((r) => r.group), ["g1", "g2"]);
  });
});

describe("listeners and names nobody planned for", () => {
  test("sends every listener but the portal through a hub, Resource Manager for its own and Entra for the rest", () => {
    assert.equal(model.hubOf("portal"), null);
    assert.equal(model.hubOf("resourceManager"), "arm");
    for (const host of ["devOps", "keyVault", "someFutureListener"]) assert.equal(model.hubOf(host), "entra", host);
  });

  test("ends a request on an unrecognized listener at its one declared owner, and at the hub when two services share it", () => {
    const services = servicesOf(report([run("devops", ["devOps", "portal"]), run("one", ["shared"]), run("two", ["shared"])]));
    assert.deepEqual(dotOf(entry({ host: "devOps" }), services).path, ["clients", "entra", "devops"]);
    assert.deepEqual(dotOf(entry({ host: "shared" }), services).path, ["clients", "entra"]);
    assert.deepEqual(dotOf(entry({ host: "nobody" }), services).path, ["clients", "entra"]);
  });

  test("gives a service named arm or entra its own node id, apart from the hubs, and sends its resources to it", () => {
    const services = servicesOf(report([run("arm", ["armListener"]), run("entra", ["entraListener"])]));
    const model = buildModel({ services });
    assert.deepEqual(model.nodes.filter((n) => n.kind === "service").map((n) => n.id), ["service:arm", "service:entra"]);
    assert.equal(model.nodes.filter((n) => n.id === "arm").length, 1);
    assert.deepEqual(dotOf(entry({ host: "armListener" }), services).path, ["clients", "entra", "service:arm"]);
    const known = new Map();
    applyEvents(known, [{ status: { value: "Succeeded" }, operationName: { value: "A.B/c/write" }, resourceId: "/subscriptions/s/resourceGroups/g/providers/A.B/c/x", properties: { requestSequence: "1" } }],
      new Map([[1, entry({ host: "armListener" })]]), services);
    assert.equal([...known.values()][0].owner, "service:arm");
  });

  test("names an extension resource by its own type and prefers the type the event reports", () => {
    const parsed = parseResourceId("/subscriptions/s/resourceGroups/g/providers/Contoso.Parent/sites/p/providers/Contoso.Child/configs/c");
    assert.equal(parsed.type, "Contoso.Child/configs");
    assert.equal(parsed.name, "c");
    assert.equal(parseResourceId("/subscriptions/s/resourceGroups/g/providers/Contoso.Parent/sites/p/slots/x").type, "Contoso.Parent/sites/slots");
    const services = servicesOf(report([run("example", ["resourceManager"])]));
    const known = new Map();
    applyEvents(known, [{ status: { value: "Succeeded" }, operationName: { value: "Contoso.Child/configs/write" }, resourceType: { value: "Contoso.Child/configs" }, resourceId: "/subscriptions/s/resourceGroups/g/providers/Contoso.Parent/sites/p/providers/Contoso.Child/configs/c", properties: { requestSequence: "1" } }], new Map(), services);
    assert.equal([...known.values()][0].type, "Contoso.Child/configs");
  });

  test("adds a resource on a succeeded write, removes it on a delete, and ignores any other operation or a failure", () => {
    const services = servicesOf(report([run("example", ["resourceManager"])]));
    const id = "/subscriptions/s/resourceGroups/g/providers/A.B/c/x";
    const event = (verb, status = "Succeeded") => ({ status: { value: status }, operationName: { value: `A.B/c/${verb}` }, resourceId: id, properties: { requestSequence: "1" } });
    const known = new Map();
    applyEvents(known, [event("action")], new Map(), services);
    applyEvents(known, [event("read")], new Map(), services);
    applyEvents(known, [event("write", "Failed")], new Map(), services);
    assert.equal(known.size, 0);
    assert.equal(applyEvents(known, [event("write")], new Map(), services).length, 1);
    applyEvents(known, [event("delete")], new Map(), services);
    assert.equal(known.size, 0);
  });

  test("puts a write whose request has left the log on the one service that declares Resource Manager, and a write whose request is there but whose listener is shared or unknown on the hub", () => {
    const write = { status: { value: "Succeeded" }, operationName: { value: "A.B/c/write" }, resourceId: "/subscriptions/s/resourceGroups/g/providers/A.B/c/x", properties: { requestSequence: "9" } };
    const one = servicesOf(report([run("example", ["resourceManager"])]));
    const missing = new Map();
    applyEvents(missing, [write], new Map(), one);
    assert.equal([...missing.values()][0].owner, "example", "the one service that declares the listener, though the request left the log");
    const two = servicesOf(report([run("one", ["resourceManager"]), run("two", ["resourceManager"])]));
    const shared = new Map();
    applyEvents(shared, [write], new Map([[9, entry({ host: "resourceManager" })]]), two);
    assert.equal([...shared.values()][0].owner, "arm");
    const unrelated = servicesOf(report([run("arm-owner", ["resourceManager"]), run("a", ["sharedListener"]), run("b", ["sharedListener"])]));
    for (const host of ["sharedListener", "nobodyListens"]) {
      const kept = new Map();
      applyEvents(kept, [write], new Map([[9, entry({ host })]]), unrelated);
      assert.equal([...kept.values()][0].owner, "arm", `a ${host} request leaves it on the hub, not on the unrelated unique Resource Manager service`);
    }
  });

  test("ends a request and its resource at the service the log names, though several services share the listener", () => {
    const services = servicesOf(report([run("one", ["resourceManager"]), run("two", ["resourceManager"])]));
    const named = entry({ service: "two" });
    assert.deepEqual(dotOf(named, services).path, ["clients", "arm", "entra", "two"]);
    assert.deepEqual(dotOf(entry({ service: "gone" }), services).path, ["clients", "arm"]);
    const write = { status: { value: "Succeeded" }, operationName: { value: "A.B/c/write" }, resourceId: "/subscriptions/s/resourceGroups/g/providers/A.B/c/x", properties: { requestSequence: "1" } };
    assert.equal(applyEvents(new Map(), [write], new Map([[1, named]]), services)[0].owner, "two");
  });
});
