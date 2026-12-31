// Pages that providers add to the portal. A page has an entry in the navigation rail and a view
// that takes the place of the shell's content while its address is open: `#page?provider=...&id=...`.
//
// The shell is not edited. This file adds the rail entries and swaps the content at run time, and
// it puts everything back when the address leaves the page. If this file or a page's module fails,
// the portal's own pages are unchanged, and a page that cannot load says so in place.

import { h } from "./ui.js";

const HIDDEN = "data-extension-hidden";
const KEPT = "aside[role='note'], [data-extension-notice], [data-extension-page]";
const SUFFIX = " · Azure Double";

function addressOf(provider, id, params) {
  const query = new URLSearchParams({ provider, id });
  for (const [name, value] of params) query.append(name, value);
  return `#page?${query}`;
}

// Calls a listener a page supplied. Its failure is reported and goes no further, so one page's bug
// reaches neither its other listeners nor the host.
function call(handler) {
  try {
    handler();
  } catch (error) {
    console.warn("A page listener failed.", error);
  }
}

/**
 * Adds the navigation entries for the pages in `registry` and shows a page when its address opens.
 * `loadModule` loads a page's module and `contextFor` builds the context its `mount` receives.
 */
export function createPageHost({ registry, loadModule, contextFor, router }) {
  const rail = document.querySelector("nav.rail");
  const main = document.querySelector("main");
  const nothing = { arrived() {} };
  if (!rail || !main) return nothing;

  const links = new Map();
  for (const provider of registry.providers) {
    const pages = registry.pages.filter((page) => page.provider === provider.provider);
    if (pages.length === 0) continue;
    const entries = pages.map((page) => {
      const href = `./index.html${addressOf(page.provider, page.id, [])}`;
      const link = h("fluent-link", { role: "link", "aria-label": page.title, href }, page.title);
      links.set(`${page.provider}/${page.id}`, link);
      return link;
    });
    rail.append(h("div", { class: "ext-rail-group", role: "group", "aria-label": provider.title }, h("p", null, provider.title), entries));
  }

  // What the shell showed before a page took over, so it can be brought back: the content that was
  // hidden, the link that was current, and the document title.
  let shell = null;
  // The page that is showing: its key, its section, what to call to remove it, and how a change
  // of address reaches it.
  let open = null;
  // The address the portal opened with is the person's arrival, not a move, so focus stays where
  // the browser put it. The host calls `arrived()` once the router has handled that address.
  let moved = false;

  function takeOver() {
    if (shell) return;
    const hidden = [...main.children].filter((child) => !child.matches(KEPT));
    for (const child of hidden) child.setAttribute(HIDDEN, "");
    const current = rail.querySelector("[aria-current]");
    current?.removeAttribute("aria-current");
    shell = { hidden, current, title: document.title };
  }

  function giveBack() {
    if (!shell) return;
    for (const child of shell.hidden) child.removeAttribute(HIDDEN);
    shell.current?.setAttribute("aria-current", "page");
    document.title = shell.title;
    shell = null;
  }

  function remove() {
    if (!open) return;
    const { section, cleanup } = open;
    open = null;
    section.remove();
    for (const link of links.values()) link.removeAttribute("aria-current");
    try {
      cleanup?.();
    } catch (error) {
      console.warn("A page's cleanup failed.", error);
    }
  }

  function draw({ key, title, summary, moved }) {
    const heading = h("h1", { tabindex: "-1" }, title);
    const body = h("div", { class: "ext-page-body" });
    const section = h("section", { class: "ext-page", dataset: { extensionPage: key } }, heading, h("p", { class: "ext-page-summary" }, summary), body);
    const anchor = main.querySelector(`:scope > [${HIDDEN}]`);
    if (anchor) anchor.before(section);
    else main.append(section);
    document.title = `${title}${SUFFIX}`;
    if (moved) heading.focus();
    return { section, body };
  }

  async function mountPage(page, params, moved) {
    const key = `${page.provider}/${page.id}`;
    const { section, body } = draw({ key, title: page.title, summary: page.summary, moved });
    const handlers = new Set();
    let live = params;
    const showing = { key, section, cleanup: null, update(next) { live = next; for (const handler of [...handlers]) call(handler); } };
    open = showing;
    links.get(key)?.setAttribute("aria-current", "page");

    const api = Object.freeze({
      id: page.id,
      title: page.title,
      /** Reuse the page heading for a collection and its resources. */
      setHeader({ name, type, art }) {
        if (open !== showing) return;
        const heading = section.querySelector("h1");
        const summary = section.querySelector(".ext-page-summary");
        const previous = section.querySelector(".resource-crumbs");
        const separator = () => h("span", { "aria-hidden": "true" }, "›");
        const crumbs = h("nav", { class: "resource-crumbs", "aria-label": "Breadcrumb" },
          h("a", { href: "./index.html" }, "Home"), separator(),
          name ? [h("a", { href: addressOf(page.provider, page.id, []) }, page.title), separator()] : null,
          h("span", { "aria-current": "page" }, name || page.title));
        previous?.remove();
        heading.before(crumbs);
        heading.classList.add("resource-heading");
        heading.replaceChildren(art, name || page.title);
        summary.textContent = name ? type : page.summary;
        document.title = name ? `${name} · ${page.title}${SUFFIX}` : `${page.title}${SUFFIX}`;
        if (previous) heading.focus();
      },
      get params() { return live; },
      /** Changes the page's address parameters; an empty value removes the parameter. */
      set(values, { replace = false } = {}) {
        if (open !== showing) return;
        const next = new URLSearchParams(live);
        for (const [name, value] of Object.entries(values)) {
          if (value === "" || value === null || value === undefined) next.delete(name);
          else next.set(name, String(value));
        }
        live = next;
        const address = addressOf(page.provider, page.id, next);
        if (replace) router.replace(address);
        else router.navigate(address);
      },
      /** Calls `handler` when the address changes the page's parameters. `set` with `replace` does not. */
      listen(handler) {
        handlers.add(handler);
        return () => handlers.delete(handler);
      },
    });

    try {
      const module = await loadModule(page);
      if (open !== showing) return;
      if (typeof module.mount !== "function") throw new Error("The module exports no mount function.");
      const cleanup = await module.mount(body, contextFor(page, { page: api }));
      if (open !== showing) {
        if (typeof cleanup === "function") cleanup();
        return;
      }
      showing.cleanup = typeof cleanup === "function" ? cleanup : null;
    } catch (error) {
      console.warn(`The page ${key} could not load.`, error);
      if (open !== showing) return;
      body.replaceChildren(
        h("fluent-message-bar", { intent: "error", layout: "multiline", role: "alert" },
          h("strong", null, `${page.title} could not load`),
          h("p", { class: "ext-page-error" }, "The service's page did not start. The rest of the portal is not affected. Choose another entry in the navigation, or reload this page."),
        ),
      );
    }
  }

  function showUnavailable(moved) {
    const { section, body } = draw({
      key: "unavailable",
      title: "This page isn't available",
      summary: "The address points to a page that no installed service adds. The service that adds this page isn't installed, or it no longer offers the page.",
      moved,
    });
    body.append(h("p", null, h("a", { href: "./index.html" }, "Go to the overview")));
    open = { key: null, section, cleanup: null, update() {} };
  }

  router.listen("page", (state) => {
    if (!state) {
      remove();
      giveBack();
      return;
    }
    const provider = state.params.get("provider") ?? "";
    const id = state.params.get("id") ?? "";
    const rest = new URLSearchParams();
    for (const [name, value] of state.params) if (name !== "provider" && name !== "id") rest.append(name, value);
    const page = registry.pages.find((candidate) => candidate.provider === provider && candidate.id === id);

    if (page && open?.key === `${provider}/${id}`) {
      open.update(rest);
      return;
    }
    remove();
    takeOver();
    if (page) mountPage(page, rest, moved);
    else showUnavailable(moved);
  });
  return { arrived() { moved = true; } };
}
