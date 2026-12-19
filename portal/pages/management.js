// The Management page: one form for each management operation the instance declares, built from
// the listing, so a new service's operations appear here without portal changes. Each form sends
// exactly the request its command sends, and shows that command as it's filled in.

import { busy, call, commandLine, count, empty, field, h, operations, shown, table, uid } from "./api.js";

const summary = document.querySelector("#operations-summary");
const container = document.querySelector("#operations");

// A control for one input: a text area and a file picker for a JSON document, a list of true and
// false for a boolean, and a text box otherwise.
function control(input, changed, files) {
  const required = input.required ? " (required)" : "";
  const hint = `${input.summary} ${input.option}`;
  if (input.kind === "object") {
    const text = h("textarea", { name: input.name, rows: 4, spellcheck: "false", "aria-required": input.required ? "true" : undefined });
    const picker = h("input", { type: "file", accept: ".json,application/json" });
    text.addEventListener("input", () => { delete files[input.name]; changed(); });
    picker.addEventListener("change", async () => {
      const [file] = picker.files;
      if (!file) return;
      text.value = (await file.text()).replace(/^\uFEFF/, "");
      files[input.name] = file.name;
      changed();
    });
    return [field(`${input.name}${required}`, text, `${hint}. Type JSON, or choose a file to fill it in.`), field(`${input.name} file`, picker)];
  }
  if (input.kind === "boolean") {
    const list = h("select", { name: input.name }, h("option", { value: "" }, "Not set"), h("option", {}, "true"), h("option", {}, "false"));
    list.addEventListener("change", changed);
    return [field(`${input.name}${required}`, list, hint)];
  }
  const box = h("input", { type: "text", name: input.name, autocomplete: "off", spellcheck: "false",
    inputMode: input.kind === "integer" ? "numeric" : undefined, "aria-required": input.required ? "true" : undefined });
  box.addEventListener("input", changed);
  return [field(`${input.name}${required}`, box, hint)];
}

// The operation's method and path as code, with a line break opportunity after each slash, so a
// narrow window wraps the path between its segments.
function route(operation) {
  const segments = operation.path.split(/(?<=\/)/);
  return h("code", {}, `${operation.method} `, segments.flatMap((segment, index) => (index === 0 ? [segment] : [h("wbr"), segment])));
}

function form(operation) {
  const heading = uid("operation");
  const files = {};
  const line = h("code", { className: "command", "data-command-line": true }, operation.command);
  const result = h("div", { role: "status", className: "result", "aria-live": "polite" });
  const element = h("form", { className: "operation", noValidate: true, "data-command": operation.command, "aria-labelledby": heading },
    h("h3", { id: heading }, h("code", {}, operation.command)),
    h("p", {}, operation.summary),
    h("p", { className: "request" }, route(operation)));
  const values = () => Object.fromEntries(operation.input.map((input) => [input.name, element.elements[input.name].value]));
  const version = () => element.elements["if-match"]?.value ?? "";
  const changed = () => { line.textContent = commandLine(operation, values(), version(), files); };
  for (const input of operation.input) element.append(...control(input, changed, files));
  if (operation.versioned) {
    const match = h("input", { type: "text", name: "if-match", autocomplete: "off", spellcheck: "false" });
    match.addEventListener("input", changed);
    element.append(field("Version (if-match)", match, "Use the ETag returned by List or Show to require a matching version. Leave it blank to send the request without a version."));
  }
  element.append(h("p", { className: "label" }, "Command"), line,
    h("div", { className: "actions" }, h("button", { type: "submit", className: "primary" }, "Run")), result);
  element.addEventListener("submit", (event) => {
    event.preventDefault();
    void busy(result, async () => shown(operation, await call(operation, values(), version())));
  });
  return element;
}

async function load() {
  let listed;
  try {
    listed = await operations();
  } catch (error) {
    summary.dataset.state = "error";
    summary.textContent = `Couldn't load the management operations. ${error.message}`;
    return;
  }
  summary.textContent = count(listed.length, "operation");
  if (listed.length === 0) {
    container.replaceChildren(empty("No management operations", "Installed services add the operations that manage them here."));
    summary.dataset.state = "ready";
    return;
  }
  const reference = table("Management operations", ["Command", "Request", "Changes state", "Summary"],
    listed.map((operation) => [h("code", {}, operation.command), route(operation),
      operation.changesState ? "Yes" : "No", operation.summary]));
  const parts = [h("h2", {}, "Operations"), reference];
  let group = "";
  for (const operation of listed) {
    const service = operation.noun.split(" ")[0];
    if (service !== group) parts.push(h("h2", {}, `${service[0].toUpperCase()}${service.slice(1)}`));
    group = service;
    parts.push(form(operation));
  }
  container.replaceChildren(...parts);
  summary.dataset.state = "ready";
}

void load();
