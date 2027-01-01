// The Faults page: rules that make a service answer the next matching requests with an error, such
// as Microsoft Graph's 429 Too Many Requests, or hold them for a delay before the service answers
// as usual. Every action runs a declared fault operation,
// and the form shows the command that makes the same change. A request the rule answers or holds
// changes its version, so Edit and Delete read the rule again first. Edit fills in every input the rule has,
// so saving keeps what the form doesn't change. A rule whose JSON holds an integer outside the safe
// range still lists and deletes, because neither shows nor sends that value, but Edit refuses it so
// saving can't round it.

import { bare, busy, call, commandLine, count, empty, field, h, start, table } from "./api.js";

const SET = "azure-double fault set";
const LIST = "azure-double fault list";
const SHOW = "azure-double fault show";
const DELETE = "azure-double fault delete";

const METHODS = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];
// How the form shows each input the set operation declares. An input not named here gets a text
// box, or a JSON box for an object, labelled with its name, so a new input still appears.
const FIELDS = {
  name: ["Name", () => text(), "Letters, digits, and hyphens, such as graph-users."],
  host: ["Service", ({ choices }) => h("select", {},
    choices.map(({ value, label }) => h("option", { value, selected: value === "graph" ? true : undefined }, label))),
    "The service whose requests the rule matches."],
  method: ["Method", () => h("select", {}, h("option", { value: "" }, "Any"), METHODS.map((method) => h("option", {}, method))),
    "Match only requests with this method."],
  path: ["Path", () => text(), "Starts with /. A * matches one path segment, such as /v1.0/users/*. The query is ignored."],
  principal: ["Caller object ID", () => text(), "Optional. Only requests whose access token has this object ID (oid) match."],
  status: ["Answer status", () => text("numeric"), "Optional. 400 to 599. An error rule without it answers 429 Too Many Requests."],
  body: ["Answer body (JSON)", () => json(), "An error rule needs it, except for Microsoft Graph's 429, which has a documented body."],
  header: ["Answer headers (JSON)", () => json(),
    "Optional. Header names with text values, such as {\"x-ms-ratelimit-remaining-subscription-reads\": \"0\"}."],
  latencyMs: ["Delay (milliseconds)", () => text("numeric"),
    "Optional. 1 to 60000. Holds each matching request this long, then the service answers as usual. Leave the answer inputs empty."],
  count: ["Requests to match", () => text("numeric"), "How many matching requests the rule answers or holds before requests go through again."],
  retryAfter: ["Retry after (seconds)", () => text("numeric"), "Optional. The Retry-After value each answer carries."],
};

function text(mode) {
  return h("input", { type: "text", autocomplete: "off", spellcheck: "false", inputMode: mode });
}

function json() {
  return h("textarea", { rows: 3, spellcheck: "false" });
}

// The text an input shows for a rule's value: JSON for an object.
const shown = (value) => (value !== null && typeof value === "object" ? JSON.stringify(value, null, 2) : String(value ?? ""));

function ruleForm(operation, reload) {
  const files = {};
  const line = h("code", { className: "command", "data-command-line": true });
  const result = h("div", { role: "status", className: "result notice", "aria-live": "polite" });
  const form = h("form", { noValidate: true, className: "panel", "data-command": SET, "aria-labelledby": "rule-heading" },
    h("h2", { id: "rule-heading" }, "Set a rule"));
  for (const input of operation.input) {
    const [label, make, hint] = FIELDS[input.name] ?? [input.name, () => (input.kind === "object" ? json() : text()), input.summary];
    const control = make(input);
    control.name = input.name;
    if (input.required) control.setAttribute("aria-required", "true");
    form.append(field(label, control, hint));
  }
  const version = text();
  version.name = "if-match";
  form.append(field("Version (if-match)", version, "Edit fills this in. Leave it empty to create a new rule."));
  const values = () => Object.fromEntries(operation.input.map((input) => [input.name, form.elements[input.name].value]));
  const changed = () => { line.textContent = commandLine(operation, values(), version.value, files); };
  form.addEventListener("input", changed);
  form.addEventListener("change", changed);
  form.append(h("p", { className: "label" }, "Command"), line,
    h("div", { className: "actions" }, h("button", { type: "submit", className: "primary" }, "Save rule")), result);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const name = values().name;
    void busy(result, async () => {
      await call(operation, values(), version.value);
      form.reset();
      changed();
      await reload();
      return `Saved ${name}.`;
    });
  });
  changed();
  // Fills the form with a rule as it is now, at its current version. A value a list doesn't offer
  // is added to it, so nothing the rule has is lost.
  const fill = (rule) => {
    for (const input of operation.input) {
      const control = form.elements[input.name];
      const value = shown(rule[input.name]);
      if (control instanceof HTMLSelectElement && value && ![...control.options].some((option) => option.value === value)) {
        control.append(h("option", { value }, value));
      }
      control.value = value;
    }
    version.value = bare(rule.etag);
    changed();
    form.elements[operation.input[0].name].focus();
  };
  return { form, fill, result };
}

void start([SET, LIST, SHOW, DELETE], "No fault service installed", "This instance doesn't declare the fault operations.", async (find, status) => {
  const rules = h("div", {});
  const notice = h("div", { role: "status", className: "notice", "aria-live": "polite" });
  const refresh = h("button", { type: "button" }, "Refresh");
  let editor;
  const reload = async () => {
    const listed = await call(find(LIST), {}, undefined, { omitInexact: true });
    rules.replaceChildren(listed.length === 0
      ? empty("No fault rules", "Set a rule above to make a service answer matching requests with an error, such as Microsoft Graph's 429 Too Many Requests, or to slow them down.")
      : table("Fault rules", ["Name", "Service", "Method", "Path", "Caller", "Answer", "Requests left", "Retry after", "Actions"],
        listed.map((rule) => [rule.name, rule.host, rule.method ?? "Any", h("code", {}, rule.path), rule.principal ?? "Any",
          rule.latencyMs === undefined ? String(rule.status ?? 429) : `Delay ${rule.latencyMs} ms`, `${rule.remaining} of ${rule.count}`,
          rule.retryAfter === undefined ? "None" : `${rule.retryAfter} s`, actions(rule.name)])));
    return listed;
  };
  const current = (name) => call(find(SHOW), { name });
  function actions(name) {
    const edit = h("button", { type: "button", "aria-label": `Edit ${name}` }, "Edit");
    const remove = h("button", { type: "button", "aria-label": `Delete ${name}` }, "Delete");
    edit.addEventListener("click", () => void busy(editor.result, async () => {
      editor.fill(await current(name));
      return `Editing ${name}. Change it, then save.`;
    }));
    remove.addEventListener("click", () => void busy(notice, async () => {
      const rule = await call(find(SHOW), { name }, undefined, { omitInexact: true });
      await call(find(DELETE), { name }, rule.etag);
      await reload();
      refresh.focus();
      return `Deleted ${name}.`;
    }));
    return h("td", {}, h("div", { className: "actions" }, edit, remove));
  }
  editor = ruleForm(find(SET), reload);
  refresh.addEventListener("click", () => void busy(notice, async () => `Showing ${count((await reload()).length, "rule")}.`));
  await reload();
  status.replaceChildren();
  status.dataset.state = "ready";
  status.after(editor.form, h("section", { "aria-labelledby": "rules-heading" },
    h("h2", { id: "rules-heading" }, "Rules"), h("div", { className: "actions" }, refresh), rules, notice));
});
