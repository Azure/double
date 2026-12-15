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

void showRuntimeStatus();
