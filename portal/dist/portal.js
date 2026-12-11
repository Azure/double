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
    if (addHistory) history.pushState(null, "", url);
    main.focus();
    await showRuntimeStatus();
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
  if (url.origin !== location.origin ||
      ![prefix, `${prefix}index.html`, `${prefix}about.html`].includes(url.pathname)) return;
  event.preventDefault();
  void navigate(url, true);
}, true);

window.addEventListener("popstate", () => void navigate(location.href, false));
void showRuntimeStatus();
