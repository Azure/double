import { call, commandLine, count, empty, field, h, start, table } from "./api.js";

// The monitor projects recorded writes. Keep the original timestamp and resource ID intact.
const LIST = "azure-double monitor activity-log list";

void start([LIST], "No Activity log", "This instance does not offer the Activity log operation.", async (find, status) => {
  const list = find(LIST);
  const filter = h("input", { type: "text", name: "resourceGroupName" });
  const refresh = h("button", { type: "submit" }, "Refresh");
  const form = h("form", {}, field("Resource group", filter,
    "Enter a group name or leave this blank for all groups. Press Enter or select Refresh to apply."), refresh);
  const results = h("div", {});
  const command = h("code", { className: "command", "data-command-line": true });
  const section = h("section", { "aria-labelledby": "activity-heading" },
    h("h2", { id: "activity-heading" }, "Resource Manager writes"),
    h("p", { className: "hint" }, "The log covers the last 1,000 requests and clears on restart. ",
      "It excludes data-plane requests, portal management changes and HTTP 202 Accepted responses. ",
      "A resource group delete can leave no event. Check its status before assuming it succeeded."),
    form, results, h("p", { className: "label" }, "Command"), command);
  status.after(section);

  async function load() {
    if (section.hasAttribute("aria-busy")) return;
    section.setAttribute("aria-busy", "true");
    refresh.setAttribute("aria-disabled", "true");
    filter.readOnly = true;
    status.dataset.state = "loading";
    status.textContent = "Reading the activity log…";
    results.replaceChildren();
    try {
      const group = filter.value.trim();
      const args = group ? { resourceGroupName: group } : {};
      command.textContent = commandLine(list, args);
      const events = await call(list, args);
      results.replaceChildren(events.length
        ? table("Activity log events", ["Time", "Operation", "Resource", "Status"],
          events.map((event) => [event.eventTimestamp, event.operationName.localizedValue ?? event.operationName.value,
            event.resourceId, event.status.localizedValue ?? event.status.value]))
        : empty("No events", "No recorded writes match this view."));
      status.textContent = "Showing " + count(events.length, "event") + (group ? " for " + group : "") + ".";
      status.dataset.state = "ready";
    } catch (error) {
      status.dataset.state = "error";
      status.textContent = "Could not load events. " + error.message;
    } finally {
      filter.readOnly = false;
      refresh.removeAttribute("aria-disabled");
      section.removeAttribute("aria-busy");
    }
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void load();
  });
  await load();
});
