import { PREFIX, send } from "../../pages/api.js";
import { collection } from "./collection.js";
import { blobs } from "./blobs.js";
import { messages } from "./messages.js";
import { entities } from "./entities.js";
import { endpoints, redundancy } from "./settings.js";
import { access } from "./access.js";

const menu = [
  ["Account", "Overview", "Activity log", "Access control (IAM)", "Tags", "Diagnose and solve problems", "Resource visualizer"],
  ["Data storage", "Containers", "File shares", "Queues", "Tables"],
  ["Security + networking", "Access keys", "Shared access signature", "Networking", "Encryption", "Microsoft Defender for Cloud"],
  ["Data management", "Redundancy", "Data protection", "Object replication", "Lifecycle management", "Inventory"],
  ["Settings", "Configuration", "Static website", "Endpoints", "Properties", "Locks"],
  ["Monitoring", "Insights", "Alerts", "Metrics", "Diagnostic settings", "Logs"],
  ["Automation", "Tasks", "Export template"],
  ["Help", "Resource health", "Support + troubleshooting"],
];

const views = {
  Overview: "overview", "Activity log": "activity", Tags: "tags", Containers: "containers", Queues: "queues", Tables: "tables",
  Redundancy: "redundancy", Endpoints: "endpoints", "Access control (IAM)": "access",
};

const glyphs = {
  Overview: "resource", "Activity log": "refresh", "Access control (IAM)": "group", Tags: "tag",
  Containers: "storage", Queues: "mail", Tables: "columns", "Access keys": "key",
  Redundancy: "storage", Endpoints: "move", Monitoring: "search", Help: "warning",
  "Security + networking": "secret", "Data management": "storage", Automation: "refresh",
};

const storageName = {
  hint: "Use 3 to 63 lowercase letters and digits. Single hyphens are allowed between them.",
  valid: /^(?=.{3,63}$)[a-z0-9]+(?:-[a-z0-9]+)*$/,
};

export function accountView(root, { page, ui }, path, name) {
  const { h, tooltip, uniqueId } = ui;
  const view = page.params.get("view") || "overview";
  const container = page.params.get("container");
  const queue = page.params.get("queue");
  const table = page.params.get("table");
  const clearChild = {
    container: null, containerVersion: null, queue: null, table: null, tableVersion: null, accountVersion: null,
  };
  const pane = h("div", { class: "account-pane" });
  const filter = h("input", {
    type: "search", "aria-label": "Filter account menu", placeholder: "Filter account menu",
    oninput: () => {
      const query = filter.value.trim().toLowerCase();
      for (const section of groups) {
        const matches = section.firstChild.textContent.toLowerCase().includes(query);
        for (const entry of section.querySelectorAll(".menu-entry")) {
          entry.hidden = !matches && !entry.firstChild.getAttribute("aria-label").toLowerCase().includes(query);
        }
        section.hidden = !section.querySelector(".menu-entry:not([hidden])");
      }
      empty.hidden = groups.some((section) => !section.hidden);
    },
  });
  const empty = h("p", { role: "status", hidden: true }, "No matching menu items.");
  const groups = menu.map(([group, ...items]) =>
    h("div", null, h("h3", null, group), items.map((label) => {
      const id = views[label];
      const unavailable = `${label} is not available in Azure Double yet.`;
      const button = h("button", {
        "aria-label": label,
        "aria-current": id === view ? "page" : null, "aria-disabled": id ? null : "true",
        onclick: () => { if (id && (id !== view || container || queue || table)) page.set({ ...clearChild, view: id }); },
      }, ui.icon(glyphs[label] ?? glyphs[group] ?? "resource", { size: 18 }), label);
      if (id) return h("div", { class: "menu-entry" }, button);
      const tip = h("div", { id: uniqueId("menu-help"), role: "tooltip", hidden: true }, unavailable);
      button.setAttribute("aria-describedby", tip.id);
      // The note sits outside the button so the button's visible text is its name; the disabled state and the description say it to assistive technology.
      return h("div", {
        class: "menu-entry",
        onmouseenter: () => { tip.hidden = false; },
        onmouseleave: () => { tip.hidden = !button.matches(":focus-visible"); },
        onfocusin: () => { tip.hidden = false; },
        onfocusout: () => { tip.hidden = true; },
        onkeydown: (event) => { if (event.key === "Escape") tip.hidden = true; },
      }, button, h("small", { "aria-hidden": "true" }, "Not available"), tip);
    })));
  const navigation = h("nav", { "aria-label": "Account menu" },
    h("div", { class: "menu-search" }, ui.icon("search"), filter,
      tooltip(filter, "Find an account page or a group of pages. Clear the search to show all pages.")),
    empty, groups);
  root.replaceChildren(h("div", { class: "account-view" },
    h("div", { class: "account-content" }, navigation, pane)));

  function overview(account) {
    const fields = {
      "Resource group": account.id.split("/")[4],
      Status: account.properties.provisioningState,
      Location: account.location,
      Subscription: account.id.split("/")[2],
      Kind: account.kind,
      Replication: account.sku.name,
      "Resource ID": account.id,
    };
    const tags = Object.entries(account.tags ?? {});
    pane.replaceChildren(h("h3", null, "Overview"),
      h("p", null, "Review this account’s configuration and the tags that identify it."),
      h("details", { open: true, class: "account-essentials" },
        h("summary", null, "Essentials"),
        h("dl", null, Object.entries(fields).map(([key, value]) =>
          h("div", null, h("dt", null, key), h("dd", null, value))))),
      h("h4", null, "Tags"), h("div", null, tags.length
        ? tags.map(([key, value]) => h("span", { class: "resource-tag" }, `${key}: ${value}`))
        : "No tags on this account."),
      h("div", { class: "actions" }, h("button", { onclick: () => page.set({ view: "tags" }) }, "Edit tags")));
  }

  function tags(record, message = "") {
    const fields = h("div", null);
    const alert = h("p", { role: "alert" });
    const status = h("p", { role: "status" }, message);
    const draft = Object.entries(record.account.tags ?? {});
    const field = (entry, index, column, label, hint) => {
      const input = h("input", {
        "aria-label": `Tag ${label} ${index + 1}`, value: entry[column], title: hint,
        oninput: () => { entry[column] = input.value; status.textContent = ""; },
      });
      return h("div", null, input, tooltip(input, hint));
    };
    function draw() {
      fields.replaceChildren(...draft.map((entry, index) => h("div", { class: "account-tag" },
        field(entry, index, 0, "name", "Use a unique name up to 128 characters."),
        field(entry, index, 1, "value", "Enter up to 256 characters. An empty value is allowed."),
        ui.iconButton("trash", `Remove tag ${index + 1}`, () => {
          draft.splice(index, 1);
          draw();
          add.focus();
        }))));
      add.disabled = draft.length >= 15;
      status.textContent = "";
    }
    const add = h("button", { onclick: () => {
      draft.push(["", ""]);
      draw();
      fields.lastChild.querySelector("input").focus();
    } }, "Add tag");
    const save = h("button", { class: "primary", onclick: async () => {
      const names = new Set(draft.map(([key]) => key.toLowerCase()));
      if (names.size !== draft.length || draft.some(([key]) => !key.trim())) {
        alert.textContent = "Give each tag a different, nonempty name.";
        return;
      }
      alert.textContent = "";
      status.textContent = "Saving tags…";
      form.inert = true;
      try {
        const updated = await send("PUT", `${path}/${encodeURIComponent(name)}/tags`,
          { tags: Object.fromEntries(draft) }, record.etag);
        tags(updated, "Tags saved.");
      } catch (error) {
        form.inert = false;
        status.textContent = "";
        alert.textContent = error.message;
        save.focus();
      }
    } }, "Save tags");
    const reload = h("button", { onclick: load, title: "Discard unsaved changes and read the current tags." }, "Reload tags");
    const form = h("div", null, fields, h("div", { class: "actions" }, add, save, reload));
    draw();
    status.textContent = message;
    pane.replaceChildren(h("h3", null, "Tags"),
      h("p", null, "Organize this account with up to 15 name and value pairs. Save to replace its tags. Reload discards edits."),
      h("div", { class: "account-tag", "aria-hidden": "true" }, h("strong", null, "Name"), h("strong", null, "Value")),
      form, alert, status);
    if (message) save.focus();
  }

  function activity(account) {
    const events = h("tbody", null);
    const feedback = h("p", { role: "status" });
    const query = new URLSearchParams({
      subscriptionId: account.id.split("/")[2], resourceGroupName: account.id.split("/")[4], limit: "100",
    });
    const next = h("button", { onclick: read }, "Load more");
    async function read() {
      next.disabled = true;
      feedback.textContent = "Loading activity…";
      try {
        const batch = await send("GET", `${PREFIX}/monitor/activity-log?${query}`);
        for (const event of batch) {
          if (event.resourceId.toLowerCase() !== account.id.toLowerCase()) continue;
          events.append(h("tr", null, h("td", null, ui.formatTime(event.eventTimestamp)),
            h("td", null, event.operationName.localizedValue), h("td", null, event.status.localizedValue)));
        }
        next.hidden = batch.length < 100;
        if (!next.hidden) query.set("after", batch.at(-1).properties.requestSequence);
        feedback.textContent = events.children.length ? `${events.children.length} events shown.` : "No matching activity in these results.";
      } catch (error) {
        feedback.textContent = `Activity log unavailable. ${error.message}`;
        next.textContent = "Retry";
      } finally {
        next.disabled = false;
      }
    }
    const title = uniqueId("activity");
    pane.replaceChildren(h("h3", { id: title }, "Activity log"),
      h("p", null, "Resource Manager writes for this account appear oldest first. Each page checks 100 events in its resource group."),
      h("div", { class: "scroll", role: "region", tabindex: "0", "aria-labelledby": title },
        h("table", { "aria-labelledby": title }, h("thead", null, h("tr", null,
          ["Time", "Operation", "Status"].map((label) => h("th", { scope: "col" }, label)))), events)),
      feedback, next);
    read();
  }

  async function load() {
    pane.replaceChildren(h("p", { role: "status" }, "Loading account…"), h("div", { class: "resource-loading" }));
    try {
      const records = await send("GET", path);
      const record = records.find(({ account }) => account.name === name);
      if (!record) throw new Error("Account not found. Return to the list and select an existing account.");
      if (view === "tags") tags(record);
      else if (view === "access") access(pane, ui, record.account.name);
      else if (view === "activity") activity(record.account);
      else if (view === "redundancy") redundancy(pane, ui, path, record, load);
      else if (view === "endpoints") endpoints(pane, ui, record.account);
      else if (view === "containers" && container) {
        blobs(pane, { page, ui }, path, record.account.name, container);
      }
      else if (view === "containers") collection(pane, ui, path, record, {
        title: "Containers", label: "Container", noun: "container", field: "container", segment: "containers",
        glyph: "storage",
        link: (row) => `#page?${new URLSearchParams({
          provider: "storage", id: "accounts", account: name, view, container: row.container,
          accountVersion: record.etag.slice(1, -1), containerVersion: row.etag.slice(1, -1),
        })}`,
        description: "Containers group the block blobs in this account. Create one or remove it with all its blobs.",
        ...storageName,
        columns: { "Last modified": (row) => ui.formatTime(row.modified) },
        consequence: "Deleting the container removes every blob in it. This cannot be undone.",
      });
      else if (view === "queues" && queue) messages(pane, { page, ui }, path, name, queue);
      else if (view === "queues") collection(pane, ui, path, record, {
        title: "Queues", label: "Queue", noun: "queue", field: "queue", segment: "queues", glyph: "mail",
        link: (row) => `#page?${new URLSearchParams({
          provider: "storage", id: "accounts", account: name, view, queue: row.queue,
          accountVersion: record.etag.slice(1, -1),
        })}`,
        ...storageName,
        description: "Queues hold messages for applications to process. Counts include invisible messages but exclude expired ones.",
        columns: { Messages: (row) => row.messages.toLocaleString() },
        consequence: "Deleting the queue removes all its messages. This cannot be undone.",
      });
      else if (view === "tables" && table) entities(pane, { page, ui }, path, name, table);
      else if (view === "tables") collection(pane, ui, path, record, {
        title: "Tables", label: "Table", noun: "table", field: "table", segment: "tables", glyph: "columns",
        link: (row) => `#page?${new URLSearchParams({
          provider: "storage", id: "accounts", account: name, view, table: row.table,
          accountVersion: record.etag.slice(1, -1), tableVersion: row.etag.slice(1, -1),
        })}`,
        description: "Tables store entities. Open a table to find or insert an entity by partition and row key.",
        hint: "Use 3 to 63 letters and digits, starting with a letter. The name Tables is reserved.",
        valid: /^(?!tables$)[a-z][a-z0-9]{2,62}$/i,
        columns: {},
        consequence: "Deleting the table removes every entity in it. This cannot be undone.",
      });
      else overview(record.account);
    } catch (error) {
      pane.replaceChildren(h("p", { role: "alert" }, error.message), h("button", { onclick: load }, "Retry"));
    }
  }
  load();
}
