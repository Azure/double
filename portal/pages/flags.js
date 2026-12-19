// Each flag has a switch that sends the same versioned request as `azure-double flag set`.
// A change made elsewhere since the page last read the flag is refused, not overwritten.

import { bare, busy, call, commandLine, count, empty, h, start, table, uid } from "./api.js";

const LIST = "azure-double flag list";
const SET = "azure-double flag set";

const HINT = "Each switch turns its flag on or off in this running instance until the instance stops, as azure-double flag set does. "
  + "The row describes what the flag guards.";

void start([LIST, SET], "No feature flag service", "This instance doesn't declare the flag operations.", async (find, status) => {
  const list = find(LIST);
  const set = find(SET);
  const flags = h("div", {});
  const notice = h("div", { role: "status", className: "notice", "aria-live": "polite" });
  const hint = h("p", { id: "flags-hint", className: "hint" }, HINT);
  const line = h("code", { className: "command", "data-command-line": true }, LIST);
  const again = h("span", { id: "flags-refresh-hint", className: "hint" },
    "Read every flag again, with changes made through the command line or the API.");
  const refresh = h("button", { type: "button", "aria-describedby": again.id }, "Refresh");
  let pending = false;
  let confirmed = true;
  let writeFailure = "";

  const reload = async () => {
    const listed = await call(list, {});
    const active = document.activeElement;
    const focused = flags.contains(active) && active.getAttribute("name");
    flags.replaceChildren(listed.length === 0
      ? empty("No feature flags", "This version of Azure Double has no functionality in preview.")
      : table("Feature flags", ["Name", "Description", "Added", "On by default", "Remove by", "On"], listed.map(row)));
    confirmed = true;
    writeFailure = "";
    if (focused) flags.querySelector(`fluent-switch[name="${CSS.escape(focused)}"]`)?.focus();
    return listed;
  };

  const confirm = async (result = "", context = "") => {
    try {
      return await reload();
    } catch (error) {
      confirmed = false;
      if (flags.contains(document.activeElement)) refresh.focus();
      throw new Error([writeFailure || result, "Flag state is unconfirmed. Select Refresh before editing.", context + error.message]
        .filter(Boolean).join(" "));
    }
  };

  // Keep the controls focusable while an action is pending, but do not accept another action.
  const updateAvailability = () => {
    refresh.setAttribute("aria-disabled", String(pending));
    for (const toggle of flags.querySelectorAll("fluent-switch")) {
      toggle.setAttribute("aria-disabled", String(pending || !confirmed));
    }
  };
  const run = async (command, work) => {
    if (pending) return;
    pending = true;
    updateAvailability();
    if (!writeFailure) {
      line.textContent = command;
      notice.textContent = "Waiting for Azure Double…";
    }
    await busy(notice, work);
    pending = false;
    updateAvailability();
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
    toggle.addEventListener("change", () => {
      const on = toggle.checked;
      toggle.checked = flag.on;
      if (!confirmed || on === flag.on) return;
      const values = { name: flag.name, on: String(on) };
      void run(commandLine(set, values, bare(flag.etag)), async () => {
        const result = `Turned ${flag.name} ${on ? "on" : "off"}.`;
        try {
          await call(set, values, flag.etag);
        } catch (error) {
          writeFailure = error.message;
          await confirm();
          throw error;
        }
        await confirm(result);
        return result;
      });
    });
    const state = h("span", { "aria-hidden": "true" }, flag.on ? "On" : "Off");
    return [name, flag.description, flag.added, flag.onByDefault ? `Since ${flag.onByDefault}` : "No", flag.removeBy,
      h("td", {}, h("div", { className: "actions" }, toggle, state), action)];
  }

  refresh.addEventListener("click", () => void run(LIST, async () => {
    const listed = await confirm("", writeFailure ? `Refresh (${LIST}) failed: ` : "");
    line.textContent = LIST;
    return `Showing ${count(listed.length, "flag")}.`;
  }));
  await reload();
  status.replaceChildren();
  status.dataset.state = "ready";
  status.after(h("section", { "aria-labelledby": "flags-heading" },
    h("h2", { id: "flags-heading" }, "Flags"), hint, h("div", { className: "actions" }, refresh, again), flags,
    h("p", { className: "label" }, "Command"), line, notice));
});
