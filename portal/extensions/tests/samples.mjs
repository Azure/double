// The providers and resources the extension tests and the documentation screenshots use.
//
// SAMPLE and OTHER are read from the golden descriptor, the same file the Rust crate's tests check
// against what the registry emits, so the browser tests start from exactly what a server sends.
// PROBE and STALL are deliberately different: each exists to try one behavior that the standard
// providers must not have, so each is written out here.

import { readFileSync } from "node:fs";

export const GOLDEN = JSON.parse(readFileSync(
  new URL("../../../crates/azure-double-portal-extension/tests/descriptor.golden.json", import.meta.url),
  "utf8",
));

function standard(provider) {
  const entry = GOLDEN.extensions.find((extension) => extension.provider === provider);
  if (!entry) throw new Error(`The golden descriptor lists no provider ${provider}.`);
  return entry;
}

export const SAMPLE = standard("sample");
export const OTHER = standard("other");

export const VAULT = { id: "/vaults/contoso-vault", type: "Microsoft.KeyVault/vaults", name: "contoso-vault" };
export const STORAGE = { id: "/accounts/storage1", type: "Microsoft.Storage/storageAccounts", name: "storage1" };

/** A header action that keeps its context where a test can reach it, to try what a module may call. */
export const PROBE = {
  provider: "probe",
  title: "Probe",
  summary: "A provider that lets a test try what a module may call.",
  headerAction: { id: "probe", label: "Probe", module: "./extensions/probe/probe.js" },
  blades: [],
  pages: [],
  search: [],
};

/** A header action whose module never finishes mounting, to try that it blocks nothing else. */
export const STALL = {
  provider: "stall",
  title: "Stall",
  summary: "A provider whose header action never finishes mounting.",
  headerAction: { id: "stall", label: "Stall", module: "./extensions/stall/stall.js" },
  blades: [],
  pages: [],
  search: [],
};

/** Pages a test moves between, and two pages that fail: no `mount` function, and no module file. */
export const TRAIL = {
  provider: "trail",
  title: "Trail",
  summary: "A provider whose pages the tests move between.",
  blades: [],
  pages: [
    { id: "first", title: "First stop", summary: "The first page of the trail.", module: "./extensions/trail/first.js" },
    { id: "second", title: "Second stop", summary: "The second page of the trail.", module: "./extensions/trail/second.js" },
    { id: "nomount", title: "No mount", summary: "A page whose module exports nothing to mount.", module: "./extensions/trail/nomount.js" },
    { id: "gone", title: "Missing module", summary: "A page whose module file does not exist.", module: "./extensions/trail/gone.js" },
    { id: "throws", title: "Throwing page", summary: "A page whose address listener throws.", module: "./extensions/trail/throws.js" },
  ],
  search: [],
};

/** Two search scopes: one whose provider answers with more matches than a group shows, one whose provider fails. */
export const FINDER = {
  provider: "finder",
  title: "Finder",
  summary: "A provider that answers the portal's search box.",
  blades: [],
  pages: [],
  search: [
    { id: "notes", scope: "Notes", label: "Note names", module: "./extensions/finder/notes.js" },
    { id: "broken", scope: "Broken", label: "A search that fails", module: "./extensions/finder/broken.js" },
  ],
};

/** The address of a provider's page, as the portal's navigation links to it. */
export const pageAddress = (provider, id, params = {}) => `#page?${new URLSearchParams({ provider, id, ...params })}`;

/** The descriptor a server returns when these providers are installed. */
export const installed = (...extensions) => ({ extensions, refused: [] });
