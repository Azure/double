// The portal's extension host. The shell loads this one script. It reads which providers are
// installed, adds their header actions to the header, their pages to the navigation, and opens
// their blades in the resource panel. A provider that is not installed has no entry, so nothing of
// it loads or appears.
//
// A module a provider contributes exports `mount(root, context)` and may return a function that
// removes what it added. The context is the host's whole API to a module.

import "@fluentui/web-components/avatar/define.js";
import "@fluentui/web-components/badge/define.js";
import "@fluentui/web-components/button/define.js";
import "@fluentui/web-components/checkbox/define.js";
import "@fluentui/web-components/counter-badge/define.js";
import "@fluentui/web-components/divider/define.js";
import "@fluentui/web-components/drawer/define.js";
import "@fluentui/web-components/drawer-body/define.js";
import "@fluentui/web-components/dropdown/define.js";
import "@fluentui/web-components/field/define.js";
import "@fluentui/web-components/listbox/define.js";
import "@fluentui/web-components/message-bar/define.js";
import "@fluentui/web-components/option/define.js";
import "@fluentui/web-components/spinner/define.js";
import "@fluentui/web-components/switch/define.js";
import "@fluentui/web-components/tab/define.js";
import "@fluentui/web-components/tablist/define.js";
import "@fluentui/web-components/text-input/define.js";
import "@fluentui/web-components/textarea/define.js";
import "@fluentui/web-components/tooltip/define.js";
import { resolveApiUrl } from "./api-url.js";
import { createPageHost } from "./page-host.js";
import { createRegistry } from "./registry.js";
import { createResourcePanel } from "./resource-panel.js";
import { createRouter } from "./router.js";
import { field, formatTime, group, h, icon, iconButton, button, table, tooltip, uniqueId } from "./ui.js";

const DESCRIPTOR = "./api/portal/extensions";
const ui = Object.freeze({ h, icon, iconButton, button, tooltip, field, group, table, formatTime, uniqueId });

function addStyles() {
  const href = new URL("./extensions/host.css", document.baseURI).href;
  if ([...document.styleSheets].some((sheet) => sheet.href === href)) return;
  document.head.append(h("link", { rel: "stylesheet", href }));
}

async function readDescriptor() {
  try {
    const response = await fetch(new URL(DESCRIPTOR, document.baseURI), { headers: { Accept: "application/json" } });
    if (!response.ok || !(response.headers.get("content-type") ?? "").includes("json")) return { extensions: [] };
    return await response.json();
  } catch {
    return { extensions: [] };
  }
}

// Tells a person which services the server left out of the portal, and why, under the notice that
// this is a test double. The words come from the server's descriptor and are shown as text only.
// A problem the server wrote for a provider already starts with the provider's name, so the name
// is set apart once and the line carries the rest.
function refusedLine({ provider, problem }) {
  const prefix = `${provider}: `;
  return h("li", {}, h("code", {}, provider), ": ", problem.startsWith(prefix) ? problem.slice(prefix.length) : problem);
}

function showRefused(registry) {
  const refused = registry.refused;
  const main = document.querySelector("main");
  if (!main || refused.length === 0) return;
  const count = refused.length;
  const notice = h("fluent-message-bar", { intent: "warning", layout: "multiline", role: "status", "data-extension-notice": "refused" },
    h("span", { slot: "icon" }, icon("warning")),
    h("div", { class: "ext-refused" },
      h("strong", { class: "ext-refused-title" }, `${count} ${count === 1 ? "service" : "services"} could not add to the portal`),
      h("p", { class: "ext-refused-explain" },
        "The other services and the portal are not affected. Each line below says what to correct in that service's portal declaration."),
      h("ul", { class: "ext-refused-list" }, refused.map(refusedLine))));
  const testDouble = main.querySelector(":scope > aside[role='note']");
  if (testDouble) testDouble.after(notice);
  else main.prepend(notice);
}

async function start() {
  const header = document.querySelector("header");
  if (!header) return { registry: createRegistry(null), settled: Promise.resolve() };
  addStyles();
  const registry = createRegistry(await readDescriptor());
  for (const problem of registry.problems) console.warn(`Portal extensions: ${problem}`);
  showRefused(registry);

  const router = createRouter();
  const overlays = h("div", { class: "ext-overlays" });
  const live = h("div", { id: "ext-live", class: "ext-visually-hidden", role: "status", "aria-live": "polite" });
  document.body.append(overlays, live);

  const announce = (message) => {
    live.textContent = "";
    queueMicrotask(() => { live.textContent = message; });
  };

  const modules = new Map();
  function loadModule(part) {
    const url = new URL(part.module, document.baseURI);
    if (url.origin !== location.origin) return Promise.reject(new Error("A module must come from the portal's own origin."));
    if (!modules.has(url.href)) {
      const loading = import(url.href);
      loading.catch(() => modules.delete(url.href));
      modules.set(url.href, loading);
    }
    return modules.get(url.href);
  }

  // What a module may use. It reads the portal's own JSON API and never another origin.
  const api = Object.freeze({
    fetch(path, init) {
      return fetch(resolveApiUrl(path, document.baseURI), init);
    },
  });
  // The routes the host follows itself. A module may add routes of its own, but cannot listen to
  // or clear these, so one module cannot close the resource panel or the open page.
  const RESERVED = new Set(["resource", "page"]);
  const own = (route) => {
    if (RESERVED.has(route)) throw new Error(`The route ${route} is the portal's own.`);
    return route;
  };
  const contextFor = (part, extra = {}) => Object.freeze({
    provider: part.provider,
    api,
    ui,
    announce,
    navigate: (hash) => router.navigate(hash),
    routes: Object.freeze({ listen: (route, handler) => router.listen(own(route), handler), clear: (route) => router.clear(own(route)) }),
    overlay: (element) => { overlays.append(element); return () => element.remove(); },
    ...extra,
  });

  const panel = createResourcePanel({ registry, loadModule, contextFor, overlay: (element) => overlays.append(element), router });
  router.listen("resource", (state) => (state ? panel.open(state) : panel.close()));
  const pages = createPageHost({ registry, loadModule, contextFor, router });

  const mounted = [];
  if (registry.headerActions.length > 0) {
    const tools = h("div", { class: "ext-header-tools" });
    header.append(tools);
    for (const action of registry.headerActions) {
      const slot = h("div", { class: "ext-slot", dataset: { extensionSlot: `${action.provider}/${action.id}` } });
      tools.append(slot);
      mounted.push((async () => {
        try {
          const module = await loadModule(action);
          if (typeof module.mount !== "function") throw new Error("The module exports no mount function.");
          await module.mount(slot, contextFor(action));
        } catch (error) {
          console.warn(`The header action ${action.provider}/${action.id} could not load.`, error);
          slot.setAttribute("role", "status");
          slot.replaceChildren(h("span", { class: "ext-unavailable", title: String(error?.message ?? error) }, `${action.label} is unavailable`));
        }
      })());
    }
  }
  router.start();
  pages.arrived();
  return {
    registry,
    loadModule,
    router,
    // Resolves when every header action has mounted or failed. Nothing else waits for it.
    settled: Promise.all(mounted),
    openResource({ id, type = "", name = "" }) {
      router.navigate(`#resource?${new URLSearchParams({ id, type, name })}`);
    },
  };
}

// The host's public surface, for the portal's own scripts and for tests.
//   `started` resolves once `registry`, `loadModule` and `openResource` are published, which is as
//   soon as the descriptor is read and the router runs. It does not wait for any header action.
//   `loadModule(part)` imports a declared module from the portal's own origin, once; the portal's
//   search box passes it to `runSearch` to load the search providers.
//   `ready` resolves when every header action has also mounted or failed. A header action whose
//   `mount` never finishes keeps `ready` pending and leaves its own slot empty; it does not hold
//   back the other actions, the resource panel, or `started`.
const surface = { started: undefined, ready: undefined, registry: undefined, loadModule: undefined, openResource: undefined };
window.portalExtensions = surface;
const starting = start().then((host) => {
  Object.assign(surface, { registry: host.registry, loadModule: host.loadModule, openResource: host.openResource });
  return host;
});
surface.started = starting.then(() => undefined);
surface.ready = starting.then((host) => host.settled).then(() => undefined);
