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

// Overview's Management areas list: the areas of the running instance's management operations, grouped as
// the Management page groups them, by the first word of each command's noun. The empty state shows
// only when the instance declares no operation at all.
async function showAreas() {
  const region = document.querySelector("#areas-content");
  if (!region) return;
  if (!["http:", "https:"].includes(location.protocol)) {
    region.replaceChildren(make("p", {}, "Start the portal server to see the management areas."));
    return;
  }
  try {
    const response = await fetch(new URL("./api/management", location.href), { headers: { Accept: "application/json" } });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const { operations } = await response.json();
    if (operations.length === 0) {
      region.replaceChildren(make("div", { className: "empty" },
        make("p", { className: "empty-title" }, "No management areas"), make("p", {}, "The areas of the management operations appear here.")));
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
    region.replaceChildren(make("p", {}, "The management areas are unavailable."));
  }
}

void showRuntimeStatus();
void showAreas();
