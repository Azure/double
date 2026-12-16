// The adopted concern keys of the coverage format (49), each with its concept, the dispositions it
// allows and the surfaces it names, and the six retired keys with the current keys that replace them.
// This is the format's own table, copied as data: the reader checks a record against it and never
// extends it. A decision for a retired key is context only and never a decision for a current key.

const CONCEPT_NAMES = new Map([
  ["service-surfaces", "Service surfaces"], ["shared-platform", "Shared platform"], ["geography-resilience", "Geography and resilience"],
  ["ambient-conditions", "Ambient conditions"], ["outside-world", "World outside Azure"], ["harness", "Harness"],
]);
const SURFACE = { c: "control-plane", d: "data-plane", x: "cross-cutting", s: "side-effects", t: "external-triggers" };
const OWN = ["emulate", "not-emulated"];
const ANY = ["emulate", "not-emulated", "provided-by-shared-service"];

// key, dispositions (O = own service only, A = any, E = emulate only), surfaces (see SURFACE).
const TABLE = `
service-surfaces.control-plane O c
service-surfaces.data-plane O d
service-surfaces.api-versions O cd
service-surfaces.errors O cd
service-surfaces.long-running-operations O cd
service-surfaces.eventual-consistency A cdx
service-surfaces.concurrency O cd
service-surfaces.soft-delete-retention O cd
service-surfaces.import-export O cd
service-surfaces.limits O cd
shared-platform.resource-hierarchy A cx
shared-platform.deployments A cx
shared-platform.arm-throttling-quotas A cx
shared-platform.authentication A cdx
shared-platform.managed-identity A dx
shared-platform.service-permissions A dx
shared-platform.rbac-role-definitions A cdx
shared-platform.rbac-assignments A cx
shared-platform.rbac-scope-inheritance A x
shared-platform.rbac-control-plane-enforcement A c
shared-platform.rbac-data-plane-enforcement A d
shared-platform.network-access A cd
shared-platform.policy A cx
shared-platform.locks A cx
shared-platform.tags A c
shared-platform.activity-log A cx
shared-platform.resource-logs A cxs
shared-platform.metrics A x
shared-platform.request-correlation A cdx
shared-platform.events A xs
geography-resilience.location-validity A c
geography-resilience.regional-endpoints A cd
geography-resilience.national-clouds A cdx
geography-resilience.availability-zones A c
geography-resilience.workload-location A dx
geography-resilience.outage-failover A cd
ambient-conditions.time A x
ambient-conditions.caller-origin A x
ambient-conditions.randomness A x
ambient-conditions.latency A x
ambient-conditions.sign-in-device A x
ambient-conditions.faults A x
outside-world.side-effects A s
outside-world.external-triggers A t
harness.names-trust A x
harness.lifecycle A x
harness.controls A x
harness.state-inspection A xs
harness.catalog E x
`;

export const CONCERN_KEYS = new Map(TABLE.trim().split("\n").map((line) => {
  const [key, code, surfaces] = line.split(" ");
  return [key, {
    key,
    concept: CONCEPT_NAMES.get(key.split(".")[0]),
    dispositions: code === "A" ? ANY : code === "E" ? ["emulate"] : OWN,
    surfaces: [...surfaces].map((letter) => SURFACE[letter]),
  }];
}));

export const RETIRED_KEYS = new Map([
  ["service-surfaces.async-consistency", ["service-surfaces.long-running-operations", "service-surfaces.eventual-consistency"]],
  ["shared-platform.identity-access", ["shared-platform.authentication", "shared-platform.managed-identity", "shared-platform.service-permissions",
    "shared-platform.rbac-role-definitions", "shared-platform.rbac-assignments", "shared-platform.rbac-scope-inheritance",
    "shared-platform.rbac-control-plane-enforcement", "shared-platform.rbac-data-plane-enforcement"]],
  ["shared-platform.governance", ["shared-platform.policy", "shared-platform.locks", "shared-platform.tags", "shared-platform.activity-log", "shared-platform.arm-throttling-quotas"]],
  ["shared-platform.observability", ["shared-platform.resource-logs", "shared-platform.metrics", "shared-platform.request-correlation"]],
  ["geography-resilience.regional-endpoint", ["geography-resilience.regional-endpoints", "geography-resilience.national-clouds"]],
  ["harness.inspection-catalog", ["harness.state-inspection", "harness.catalog"]],
]);
