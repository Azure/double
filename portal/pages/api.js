// Sends management operations the way the azure-double command line sends them, so a portal action
// and its command make the same request, and builds the page elements that show what comes back.

export const PREFIX = "/api/management";

// An element with attributes, properties (camel-case names, and `value`), and listeners (function
// values), then children. Text children become text nodes, never markup.
export function h(tag, props = {}, ...children) {
  const element = document.createElement(tag);
  element.append(...children.flat(Infinity).filter((child) => child !== null && child !== undefined && child !== false));
  for (const [name, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (typeof value === "function") element.addEventListener(name.slice(2), value);
    else if (name === "value" || /[A-Z]/.test(name)) element[name] = value;
    else element.setAttribute(name, value === true ? "" : value);
  }
  return element;
}

let counter = 0;
export const uid = (prefix) => `${prefix}-${(counter += 1)}`;
export const count = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

// A random version 4 GUID. crypto.randomUUID needs a secure context; getRandomValues doesn't.
export function uuid() {
  if (crypto.randomUUID) return crypto.randomUUID();
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

const inexact = (value) => typeof value === "number" && (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)));
const INEXACT = "This number is outside the portal's safe integer range. Use the CLI to read or send the original JSON.";

// The objects and arrays a parse with `omitInexact` left a number out of, and each one that holds
// them, so a page can tell which listed items are incomplete and must not be edited or sent back.
const trimmed = new WeakSet();
export const holdsInexact = (value) => trimmed.has(value);

// Parses JSON text, checking nested numbers so the portal never sends or shows a rounded integer.
// Quoted identifiers stay strings, even when they hold only digits. A number JavaScript can't hold
// exactly throws, or, with `omitInexact`, leaves out the member or item that holds it and marks
// what held it for holdsInexact.
function parseDocument(text, omitInexact = false) {
  return JSON.parse(text, function (_, value) {
    if (inexact(value)) {
      if (!omitInexact) throw new RangeError(INEXACT);
      trimmed.add(this);
      return undefined;
    }
    if (trimmed.has(value)) trimmed.add(this);
    return value;
  });
}

// Sends one management request with the headers the command line sends, beneath the page's own
// address so a portal served under a path prefix reaches it through the prefix. Returns the
// answer's JSON, or throws the management error as `Code: message`. An answer that holds a number
// outside the safe integer range throws too, unless `omitInexact` leaves that number out.
export async function send(method, path, body, ifMatch, { omitInexact = false } = {}) {
  const headers = { Accept: "application/json" };
  if (body !== undefined) headers["Content-Type"] = "application/json";
  if (ifMatch) headers["If-Match"] = ifMatch;
  let response;
  try {
    response = await fetch(new URL(`.${path}`, document.baseURI), {
      method, headers, body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new Error("Couldn't reach Azure Double. Check that it's running, then try again.");
  }
  const text = await response.text();
  let value = null;
  try {
    if (text) value = parseDocument(text, omitInexact);
  } catch (error) {
    if (!(error instanceof SyntaxError)) throw error;
  }
  if (response.ok) return value;
  const error = value?.error;
  // The error's code and message stay on it, so a page can tell one refusal from another.
  throw Object.assign(new Error(error ? `${error.code}: ${error.message}` : `Azure Double answered ${response.status} ${response.statusText}.`),
    { code: error?.code, detail: error?.message });
}

// The command line repeats an option for each name and value of an input that takes pairs, and
// fault set's header is the one such input. A listing that marks such inputs with `repeats` says
// so itself; for a listing without the field, the header input is marked here.
const REPEATING = { "azure-double fault set": "header" };
const marked = (operation) => ({
  ...operation,
  input: operation.input.map((input) =>
    (input.repeats === undefined && REPEATING[operation.command] === input.name ? { ...input, repeats: true } : input)),
});
export const operations = async () => (await send("GET", PREFIX)).operations.map(marked);

// The If-Match value for a version as typed: bare digits, as `list` and `show` print a version,
// become the quoted entity tag, as `--if-match` makes them. Anything else goes as typed.
export const version = (value) => (/^\d+$/.test(value) ? `"${value}"` : value);
export const bare = (etag) => (etag ?? "").replace(/^"(\d+)"$/, "$1");

// The JSON value the command line sends for an input's text.
function typed(input, text) {
  if (input.kind === "integer" && /^[+-]?\d+$/.test(text) && Number.isSafeInteger(Number(text))) return Number(text);
  if (input.kind === "boolean" && (text === "true" || text === "false")) return text === "true";
  return text;
}

// The names and text values an input that repeats takes, such as a fault rule's headers, from its
// JSON text or object. The command takes each pair as its own `name=value` option, so anything else
// is refused before it is sent, with what the input needs.
function pairs(input, value) {
  const refuse = (reason) => new Error(`${input.option} needs a JSON object of ${input.name} names and text values (${reason}).`);
  let parsed = value;
  if (typeof value === "string") {
    try {
      parsed = parseDocument(value.replace(/^\uFEFF/, ""));
    } catch (error) {
      throw refuse(error.message);
    }
  }
  if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) throw refuse(`got ${JSON.stringify(parsed)}`);
  const other = Object.entries(parsed).find(([, text]) => typeof text !== "string");
  if (other) throw refuse(`${other[0]} has ${JSON.stringify(other[1])}`);
  return parsed;
}

// The request an operation's command sends for `values`, keyed by input name: the path with each
// path input encoded as one segment; for an operation that reads, the query string of the other
// inputs given, as typed, in the order the operation declares them; and, for an operation that
// changes state, a body of the other inputs given. A document input's value is JSON text or an
// object. Throws what the command says when an input is wrong, before anything is sent.
export function request(operation, values, ifMatch) {
  const given = operation.input.filter((input) => values[input.name] !== undefined && values[input.name] !== "");
  const value = new Map();
  for (const input of given) {
    const text = values[input.name];
    if (input.repeats === true) {
      value.set(input.name, pairs(input, text));
      continue;
    }
    if (input.kind !== "object" || typeof text !== "string") {
      value.set(input.name, input.kind === "object" ? text : typed(input, text));
      continue;
    }
    try {
      value.set(input.name, parseDocument(text.replace(/^\uFEFF/, "")));
    } catch (error) {
      if (error instanceof RangeError) throw error;
      throw new Error(`${input.option} needs a JSON file (${error.message}).`);
    }
  }
  const path = operation.path.replace(/\{(\w+)\}/g, (_, name) => {
    if (!value.has(name)) {
      const option = operation.input.find((input) => input.name === name)?.option ?? `--${name}`;
      throw new Error(`Missing a value for "${option}".`);
    }
    return encodeURIComponent(values[name]);
  });
  const query = given.filter((input) => input.in === "query")
    .map((input) => `${encodeURIComponent(input.name)}=${encodeURIComponent(values[input.name])}`).join("&");
  const body = operation.changesState
    ? Object.fromEntries(given.filter((input) => input.in === "body").map((input) => [input.name, value.get(input.name)]))
    : undefined;
  return { method: operation.method, path: query ? `${path}?${query}` : path, body, ifMatch: operation.versioned && ifMatch ? version(ifMatch) : undefined };
}

export function call(operation, values, ifMatch, options) {
  const { method, path, body, ifMatch: match } = request(operation, values, ifMatch);
  return send(method, path, body, match, options);
}

// The command that sends the same request. A document input names the file that holds its JSON,
// and an input that repeats gives each name and value as its own option, as in
// `--header x-ms-a=1 --header x-ms-b=2`. Until its JSON is whole, it shows the text as typed.
const SAFE = /^[A-Za-z0-9_\-.,/:@=+%]+$/;
export const quote = (text) => (SAFE.test(text) ? text : `'${text.replaceAll("'", `'"'"'`)}'`);
export function commandLine(operation, values, ifMatch, files = {}) {
  const parts = [operation.command];
  for (const input of operation.input) {
    const value = values[input.name];
    if (value === undefined || value === "") continue;
    if (input.repeats === true) {
      let given;
      try {
        given = pairs(input, value);
      } catch {
        parts.push(input.option, quote(String(value)));
        continue;
      }
      for (const [name, text] of Object.entries(given)) parts.push(input.option, quote(`${name}=${text}`));
      continue;
    }
    parts.push(input.option, quote(input.kind === "object" ? files[input.name] ?? `${input.name}.json` : String(value)));
  }
  if (ifMatch) parts.push("--if-match", quote(ifMatch));
  return parts.join(" ");
}

// Runs `work` with `region` busy, then shows what it returned, or the error, with the outcome.
// Returns whether it succeeded.
export async function busy(region, work) {
  delete region.dataset.outcome;
  region.setAttribute("aria-busy", "true");
  try {
    region.replaceChildren(...[await work()].flat());
    region.dataset.outcome = "ok";
    return true;
  } catch (error) {
    region.replaceChildren(error.message);
    region.dataset.outcome = "error";
    return false;
  } finally {
    region.setAttribute("aria-busy", "false");
  }
}

const text = (value) => (value !== null && typeof value === "object" ? JSON.stringify(value) : String(value ?? ""));

// A table captioned `name`, in a group named by the caption that scrolls sideways when the table is
// wider than the page has room for. The group is in the Tab order, so a keyboard user can focus it
// and scroll with the arrow keys. Each cell is content, or a cell element the caller made. With
// `hiddenCaption`, only assistive technology reads the caption.
export function table(name, headings, rows, { hiddenCaption = false } = {}) {
  const caption = h("caption", { id: uid("caption"), className: hiddenCaption ? "visually-hidden" : undefined }, name);
  return h("div", { className: "scroll", role: "group", "aria-labelledby": caption.id, tabIndex: 0 },
    h("table", {}, caption,
      h("thead", {}, h("tr", {}, headings.map((heading) => h("th", { scope: "col" }, heading)))),
      h("tbody", {}, rows.map((cells) => h("tr", {}, cells.map((cell) =>
        cell instanceof HTMLTableCellElement ? cell : h("td", {}, typeof cell === "object" && !(cell instanceof Node) && !Array.isArray(cell) ? text(cell) : cell)))))));
}

// A table cell's text, which wraps only at a space or after `&`, `=`, or `/`, so a query or a path
// breaks between its parts and never inside one, such as at the hyphen in api-version.
function words(value) {
  return value.split(/(\s+)/).map((part, index) => (index % 2 === 1 ? part
    : part.split(/(?<=[&=/])/).filter(Boolean).map((word, at) => [at > 0 && h("wbr"), h("span", { className: "word" }, word)])));
}

// What an operation answered, as its output kind declares: a list as a table, an item as a
// description list, and nothing as a sentence. A table's columns follow the operation's declared
// fields, as the command's table does, then any field it doesn't declare, such as etag.
export function shown(operation, value) {
  if (operation.output.kind === "list") {
    if (!value?.length) return h("p", {}, "No items.");
    const present = new Set(value.flatMap((item) => Object.keys(item)));
    const declared = operation.output.fields.map((field) => field.name).filter((name) => present.has(name));
    const names = [...new Set([...declared, ...present])];
    return table("Result", names, value.map((item) => names.map((name) => words(text(item[name])))));
  }
  if (operation.output.kind === "item") {
    return h("dl", {}, Object.entries(value ?? {}).flatMap(([name, item]) => [h("dt", {}, name),
      h("dd", {}, item !== null && typeof item === "object" ? h("pre", {}, JSON.stringify(item, null, 2)) : text(item))]));
  }
  return h("p", {}, "Done.");
}

export const empty = (title, detail) => h("div", { className: "empty" }, h("p", { className: "empty-title" }, title), h("p", {}, detail));

// A command option, such as `--name`. The capturing group makes `split` return the options too.
const OPTION = /(?<![\w-])(--\w+(?:-\w+)*)/;

// A labelled control, with an optional hint that describes it. A command option in the hint is code,
// which the style sheet keeps on one line.
export function field(label, control, hint) {
  control.id ||= uid("field");
  const note = hint && h("span", { className: "hint", id: uid("hint") },
    hint.split(OPTION).map((part, index) => (index % 2 ? h("code", {}, part) : part)));
  if (note) control.setAttribute("aria-describedby", note.id);
  return h("div", { className: "field" }, h("label", { for: control.id }, label), note, control);
}

// Loads the operation listing, then shows the page with `show` when the service declares every
// command in `needs`, and says the service isn't installed, without sending anything, when it doesn't.
export async function start(needs, missing, detail, show) {
  const status = document.querySelector("#page-status");
  try {
    const listed = await operations();
    const find = (command) => listed.find((operation) => operation.command === command);
    if (!needs.every(find)) {
      status.dataset.state = "unavailable";
      status.replaceChildren(empty(missing, detail));
      return;
    }
    await show(find, status);
  } catch (error) {
    status.dataset.state = "error";
    status.textContent = `Couldn't load this page. ${error.message}`;
  }
}
