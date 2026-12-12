const runtimeSummary = () => document.querySelector("#runtime-summary");

async function showRuntimeStatus() {
  const summary = runtimeSummary();
  if (!summary) return;
  if (!["http:", "https:"].includes(location.protocol)) {
    summary.textContent = "Start the portal server to see live runtime status.";
    return;
  }
  try {
    const response = await fetch(new URL("./api/status", location.href), {
      headers: { Accept: "application/json" },
    });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const status = await response.json();
    if (status.status !== "ready" || status.portal?.status !== "running") {
      throw new Error("The runtime is not ready");
    }
    summary.textContent = `Ready · Azure Double ${status.version}`;
    document.querySelector("#runtime-address").textContent = status.portal.address;
    document.querySelector("#runtime-capabilities").textContent = status.capabilities.join(", ");
  } catch {
    summary.textContent = "The local runtime status is unavailable.";
    document.querySelector("#runtime-address").textContent = "Unavailable";
    document.querySelector("#runtime-capabilities").textContent = "Unavailable";
  }
}

// Makes an element with its properties and children.
const make = (name, properties = {}, ...children) => {
  const element = Object.assign(document.createElement(name), properties);
  element.append(...children);
  return element;
};

// Overview's Services list: the areas of the running instance's management operations, grouped as
// the Management page groups them, by the first word of each command's noun. The empty state shows
// only when the instance declares no operation at all.
async function showServices() {
  const region = document.querySelector("#services-content");
  if (!region) return;
  if (!["http:", "https:"].includes(location.protocol)) {
    region.replaceChildren(make("p", {}, "Start the portal server to see the installed services."));
    return;
  }
  try {
    const response = await fetch(new URL("./api/management", location.href), { headers: { Accept: "application/json" } });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const { operations } = await response.json();
    if (operations.length === 0) {
      region.replaceChildren(make("div", { className: "empty" },
        make("p", { className: "empty-title" }, "No services installed"), make("p", {}, "Installed services appear here.")));
      return;
    }
    const areas = new Map();
    for (const { noun } of operations) {
      const area = noun.split(" ")[0];
      areas.set(area, (areas.get(area) ?? 0) + 1);
    }
    const items = [...areas].map(([area, total]) =>
      make("li", {}, `${area[0].toUpperCase()}${area.slice(1)} · ${total} management operation${total === 1 ? "" : "s"}`));
    region.replaceChildren(make("p", {}, "The running instance declares management operations in these areas:"), make("ul", {}, ...items),
      make("p", {}, make("a", { href: "./management.html" }, "Open Management")));
  } catch {
    region.replaceChildren(make("p", {}, "The installed services are unavailable."));
  }
}

// The address of the page `main` shows, without its fragment. Moving to a fragment, as the skip
// link and Back from it do, stays on that page, so it needs no fetch.
const withoutFragment = (address) => {
  const url = new URL(address, location.href);
  url.hash = "";
  return url.href;
};
let shown = withoutFragment(location.href);

async function navigate(url, addHistory) {
  try {
    const response = await fetch(url, { headers: { Accept: "text/html" } });
    if (!response.ok) return;
    const documentText = await response.text();
    const next = new DOMParser().parseFromString(documentText, "text/html");
    const main = next.querySelector("main");
    const navigation = next.querySelector(".rail");
    if (!main || !navigation) return;
    document.querySelector("main").replaceWith(main);
    document.querySelector(".rail").replaceWith(navigation);
    document.title = next.title;
    shown = withoutFragment(url);
    if (addHistory) history.pushState(null, "", url);
    main.focus();
    await Promise.all([showRuntimeStatus(), showServices()]);
  } catch {
    location.assign(url);
  }
}

document.addEventListener("click", (event) => {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey ||
      event.shiftKey || event.altKey || !["http:", "https:"].includes(location.protocol)) return;
  const link = event.composedPath().find((item) =>
    item instanceof Element && item.matches("a[href], fluent-link[href]"));
  if (!link || link.hasAttribute("download") || link.getAttribute("target") ||
      link.getAttribute("href")?.startsWith("#")) return;
  const url = new URL(link.getAttribute("href"), location.href);
  const prefix = new URL(".", location.href).pathname;
  // Only the pages without a page script swap in place; a page with one loads normally, so its
  // script runs, and so does Back to it.
  const swaps = [prefix, `${prefix}index.html`, `${prefix}about.html`];
  if (url.origin !== location.origin || !swaps.includes(url.pathname) || !swaps.includes(location.pathname)) return;
  event.preventDefault();
  void navigate(url, true);
}, true);

window.addEventListener("popstate", () => {
  if (withoutFragment(location.href) !== shown) void navigate(location.href, false);
});
void showRuntimeStatus();
void showServices();
