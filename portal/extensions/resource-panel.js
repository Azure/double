// The resource panel: a Fluent drawer that shows one resource and a tab for each blade the
// installed providers contribute for its type. Shared blades come first, then blades for the
// resource's own type. The panel is built on first use and reused afterwards.

import { h, iconButton, uniqueId } from "./ui.js";

const LEDE = "Each tab comes from a service installed in this Azure Double. Tabs that apply to every resource come first, and tabs that apply only to this type of resource follow.";

export function createResourcePanel({ registry, loadModule, contextFor, overlay, router }) {
  let drawer = null;
  let heading = null;
  let typeLine = null;
  let body = null;
  let current = null;
  let shown = false;
  let disposeBlade = null;
  let token = 0;

  function unmountBlade() {
    token += 1;
    try {
      disposeBlade?.();
    } catch (error) {
      console.warn("A blade's dispose function failed.", error);
    }
    disposeBlade = null;
  }

  function ensureDrawer() {
    if (drawer) return;
    heading = h("h2", { slot: "title", class: "ext-panel-title" });
    typeLine = h("p", { class: "ext-type" });
    body = h("div", { class: "ext-panel" });
    const close = iconButton("dismiss", "Close", () => drawer.hide(), { slot: "close" });
    drawer = h("fluent-drawer", { type: "modal", position: "end", "data-surface": "resource" },
      h("fluent-drawer-body", {}, heading, close, typeLine, body));
    drawer.addEventListener("toggle", (event) => {
      const next = event.detail?.newState ?? event.newState;
      shown = next === "open";
      if (shown) return;
      unmountBlade();
      current = null;
      router.clear("resource");
    });
    overlay(drawer);
  }

  async function showBlade(resource, blade, region, summary) {
    unmountBlade();
    const mine = token;
    region.replaceChildren(h("p", { class: "ext-loading", role: "status" }, h("fluent-spinner", { size: "tiny" }), ` Loading ${blade.title}…`));
    summary.textContent = blade.summary;
    try {
      const module = await loadModule(blade);
      if (typeof module.mount !== "function") throw new Error("The module exports no mount function.");
      if (mine !== token) return;
      const root = h("div", { class: "ext-blade", "data-blade-root": `${blade.provider}/${blade.id}` });
      region.replaceChildren(root);
      const dispose = await module.mount(root, contextFor(blade, { resource, close: () => drawer.hide() }));
      if (mine !== token) {
        if (typeof dispose === "function") dispose();
        return;
      }
      disposeBlade = typeof dispose === "function" ? dispose : null;
    } catch (error) {
      if (mine !== token) return;
      console.warn(`The blade ${blade.provider}/${blade.id} could not load.`, error);
      region.replaceChildren(h("fluent-message-bar", { intent: "error", role: "alert" },
        `${blade.title} could not load. Close the panel and open it again to retry.`));
    }
  }

  function render(resource, wanted) {
    const blades = registry.bladesFor(resource.type);
    heading.textContent = resource.name;
    typeLine.textContent = resource.type || "Resource";
    drawer.setAttribute("aria-label", resource.name);
    // Fluent copies the host's label into its inner dialog once, so the dialog is named here as well.
    drawer.dialog?.setAttribute("aria-label", resource.name);
    if (blades.length === 0) {
      body.replaceChildren(
        h("p", { class: "ext-lede" }, LEDE),
        h("div", { class: "ext-empty" },
          h("p", { class: "ext-empty-title" }, "No installed service adds a view for this resource type"),
          h("p", {}, "Install a service that manages this type of resource, and its tabs appear here.")));
      return;
    }
    const selected = blades.find((blade) => `${blade.provider}/${blade.id}` === wanted) ?? blades[0];
    const ids = new Map(blades.map((blade) => [blade, uniqueId("ext-tab")]));
    const panelId = uniqueId("ext-tabpanel");
    const summary = h("p", { class: "ext-blade-summary" });
    const region = h("div", { class: "ext-blade-region" });
    const tabs = h("fluent-tablist", { "aria-label": `Views of ${resource.name}`, activeid: ids.get(selected) },
      blades.map((blade) => h("fluent-tab", { id: ids.get(blade), "aria-controls": panelId }, blade.title)));
    tabs.addEventListener("change", () => {
      const blade = blades.find((candidate) => ids.get(candidate) === tabs.activeid);
      if (!blade) return;
      panel.setAttribute("aria-labelledby", tabs.activeid);
      router.replace(`#resource?${new URLSearchParams({ id: resource.id, type: resource.type, name: resource.name, blade: `${blade.provider}/${blade.id}` })}`);
      void showBlade(resource, blade, region, summary);
    });
    const panel = h("div", { role: "tabpanel", id: panelId, "aria-labelledby": ids.get(selected), class: "ext-tabpanel" }, summary, region);
    body.replaceChildren(h("p", { class: "ext-lede" }, LEDE), tabs, panel);
    void showBlade(resource, selected, region, summary);
  }

  return {
    /**
     * Opens the panel for the route state `{ params }` of `#resource?id=&type=&name=&blade=`. An
     * address with no id names no resource: the panel closes, so the resource it showed before is
     * not left on screen under an address that no longer names it, and the address is cleared.
     */
    open(state) {
      const id = state.params.get("id");
      if (!id) {
        if (drawer && current) drawer.hide();
        router.clear("resource");
        return;
      }
      const type = state.params.get("type") ?? "";
      const name = state.params.get("name") || id.split("/").filter(Boolean).at(-1) || id;
      const resource = { id, type, name };
      ensureDrawer();
      unmountBlade();
      current = resource;
      render(resource, state.params.get("blade"));
      if (!shown) drawer.show();
    },
    close() {
      if (drawer && current) drawer.hide();
    },
  };
}
