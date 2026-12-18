// The Feature flags page: the flags that keep functionality in preview off until a test turns it
// on. Each row shows what the flag guards and its versions, with a switch that turns it on or off
// in this running instance. A switch sends the request `azure-double flag set` sends, at the
// version the page last read, so a change made elsewhere since then is refused, not overwritten,
// and the page reads every flag again.

import { bare, busy, call, commandLine, count, empty, h, start, table, uid } from "./api.js";

const LIST = "azure-double flag list";
const SET = "azure-double flag set";

const HINT = "Each switch turns its flag on or off in this running instance until the instance stops, as azure-double flag set does. "
  + "A flag that's on runs functionality in preview, which can change in any release.";

void start([LIST, SET], "No feature flag service", "This instance doesn't declare the flag operations.", async (find, status) => {
  const set = find(SET);
  const flags = h("div", {});
  const notice = h("div", { role: "status", className: "notice", "aria-live": "polite" });
  const hint = h("p", { id: "flags-hint", className: "hint" }, HINT);
  const line = h("code", { className: "command", "data-command-line": true }, LIST);
  const again = h("span", { id: "flags-refresh-hint", className: "hint" },
    "Read every flag again, with changes made through the command line or the API.");
  const refresh = h("button", { type: "button", "aria-describedby": again.id }, "Refresh");

  const reload = async () => {
    const listed = await call(find(LIST), {});
    flags.replaceChildren(listed.length === 0
      ? empty("No feature flags", "This version of Azure Double has no functionality in preview.")
      : table("Feature flags", ["Name", "Description", "Added", "On by default", "Remove by", "On"], listed.map(row)));
    return listed;
  };

  // As field() does for an input, a hint beside each switch says what selecting it does, and the
  // switch's description reads that hint first, then the page's. The Fluent UI switch reports its
  // role and state to the browser through its own internals; the role and aria-checked attributes
  // say the same in the DOM, where tests and axe-core read them.
  function row(flag) {
    const name = h("td", { id: `flag-${flag.name}` }, h("code", {}, flag.name));
    const action = h("span", { id: uid("hint"), className: "hint" },
      `Turn ${flag.name} ${flag.on ? "off" : "on"} in this running instance.`);
    const toggle = h("fluent-switch", {
      role: "switch", name: flag.name, checked: flag.on, "aria-checked": String(flag.on),
      "aria-labelledby": name.id, "aria-describedby": `${action.id} ${hint.id}`,
    });
    toggle.addEventListener("change", () => void busy(notice, async () => {
      toggle.setAttribute("aria-checked", String(toggle.checked));
      const values = { name: flag.name, on: String(toggle.checked) };
      line.textContent = commandLine(set, values, bare(flag.etag));
      try {
        await call(set, values, flag.etag);
      } finally {
        await reload();
        flags.querySelector(`fluent-switch[name="${flag.name}"]`)?.focus();
      }
      return `Turned ${flag.name} ${values.on === "true" ? "on" : "off"}.`;
    }));
    const state = h("span", { "aria-hidden": "true" }, flag.on ? "On" : "Off");
    return [name, flag.description, flag.added, flag.onByDefault ? `Since ${flag.onByDefault}` : "No", flag.removeBy,
      h("td", {}, h("div", { className: "actions" }, toggle, state), action)];
  }

  refresh.addEventListener("click", () => void busy(notice, async () => {
    line.textContent = LIST;
    return `Showing ${count((await reload()).length, "flag")}.`;
  }));
  await reload();
  status.replaceChildren();
  status.dataset.state = "ready";
  status.after(h("section", { "aria-labelledby": "flags-heading" },
    h("h2", { id: "flags-heading" }, "Flags"), hint, h("div", { className: "actions" }, refresh, again), flags,
    h("p", { className: "label" }, "Command"), line, notice));
});
