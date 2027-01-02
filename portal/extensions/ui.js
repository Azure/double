// Small DOM helpers and icons for the portal's extension host and the modules it loads.
//
// The icons are drawn with strokes in `currentColor`, so they follow the theme's text color in
// light, dark, and contrast themes. Each one sits inside a span, never directly inside a Fluent
// button, because the button's own styles repaint an svg that is slotted into it.

const SVG = "http://www.w3.org/2000/svg";

/**
 * Creates an element. `props` sets attributes; `class` sets the class, `dataset` sets data
 * attributes, `on<event>` adds a listener, `true` adds an empty attribute, and `false`, `null`,
 * and `undefined` skip the attribute. Children are strings, nodes, or arrays of them.
 */
export function h(tag, props, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(props ?? {})) {
    if (value === undefined || value === null || value === false) continue;
    if (name === "dataset") Object.assign(element.dataset, value);
    else if (name.startsWith("on") && typeof value === "function") element.addEventListener(name.slice(2), value);
    else element.setAttribute(name, value === true ? "" : String(value));
  }
  const add = (child) => {
    if (Array.isArray(child)) child.forEach(add);
    else if (child !== undefined && child !== null && child !== false) element.append(child);
  };
  children.forEach(add);
  return element;
}

// Each icon is a list of [tag, attributes] drawn on a 20 by 20 grid.
const SHAPES = {
  storageStack: [
    ["path", { fill: "#1654a7", stroke: "none", d: "M1 5 10 1l9 4v10l-9 4-9-4z" }],
    ["path", { fill: "#2999df", stroke: "none", d: "M1 5l9 4v10l-9-4z" }],
    ["path", { fill: "#75e3ef", stroke: "none", d: "M1 5l9-4 9 4-9 4z" }],
    ["path", { stroke: "#fff", "stroke-width": ".8", d: "M1 10l9 4 9-4M4 9l2 .9M4 14l2 .9" }],
  ],
  refresh: [["path", { d: "M16 8a6.3 6.3 0 1 0-.3 5M16 3.5V8h-4.5" }]],
  columns: [["rect", { x: 2.5, y: 3.5, width: 15, height: 13, rx: 1.5 }], ["path", { d: "M7.5 4v12m5-12v12" }]],
  move: [["path", { d: "M10 4H3v12h7M7 10h10m-4-4 4 4-4 4" }]],
  storage: [["ellipse", { cx: 10, cy: 5, rx: 6.5, ry: 2.75 }], ["path", { d: "M3.5 5v10a6.5 2.75 0 0 0 13 0V5M3.5 10a6.5 2.75 0 0 0 13 0" }]],
  mail: [["rect", { x: 2.5, y: 4.5, width: 15, height: 11, rx: 2 }], ["path", { d: "M3.2 6.2 10 11l6.8-4.8" }]],
  search: [["circle", { cx: 8.5, cy: 8.5, r: 5 }], ["path", { d: "M12.3 12.3 17 17" }]],
  dismiss: [["path", { d: "M5 5l10 10M15 5 5 15" }]],
  back: [["path", { d: "M11.5 4 5.5 10l6 6M6 10h9.5" }]],
  trash: [["path", { d: "M4 6h12M8 6V4h4v2M5.5 6l.7 10h7.6l.7-10M8.5 9v4.5M11.5 9v4.5" }]],
  resource: [["path", { d: "M10 2.5 16.5 6v8L10 17.5 3.5 14V6zM3.7 6.1 10 9.8l6.3-3.7M10 9.8v7.5" }]],
  person: [["circle", { cx: 10, cy: 6.5, r: 3 }], ["path", { d: "M4 16.5c.5-3 3-4.5 6-4.5s5.5 1.5 6 4.5" }]],
  group: [["circle", { cx: 7.5, cy: 7, r: 2.5 }], ["circle", { cx: 13.5, cy: 7.5, r: 2 }], ["path", { d: "M2.5 15.5c.4-2.5 2.4-3.8 5-3.8s4.6 1.3 5 3.8M13 11.8c2.2-.2 4 .9 4.5 3.2" }]],
  key: [["circle", { cx: 6.5, cy: 10, r: 3.5 }], ["path", { d: "M10 10h7.5M15 10v3M17.5 10v2" }]],
  secret: [["rect", { x: 4, y: 9, width: 12, height: 8, rx: 1.5 }], ["path", { d: "M7 9V6.5a3 3 0 0 1 6 0V9" }]],
  certificate: [["rect", { x: 3, y: 3.5, width: 14, height: 10, rx: 1.5 }], ["path", { d: "M6.5 7h7M6.5 10h4M12.5 13.5 12 17l1.5-1 1.5 1-.5-3.5" }]],
  vault: [["rect", { x: 3, y: 3.5, width: 14, height: 13, rx: 2 }], ["circle", { cx: 10, cy: 10, r: 2.5 }], ["path", { d: "M10 7.5V6M10 14v-1.5" }]],
  tag: [["path", { d: "M3.5 3.5H10l6.5 6.5-6.5 6.5L3.5 10zM7 7h.01" }]],
  warning: [["path", { d: "M10 3 17.5 16.5h-15zM10 8v4M10 14.3h.01" }]],
  dot: [["circle", { cx: 10, cy: 10, r: 3 }]],
};

/** A decorative icon for `name`, hidden from assistive technology. Unknown names draw a dot. */
export function icon(name, { size = 20 } = {}) {
  const svg = document.createElementNS(SVG, "svg");
  for (const [key, value] of Object.entries({ viewBox: "0 0 20 20", width: size, height: size, "aria-hidden": "true", focusable: "false" })) {
    svg.setAttribute(key, String(value));
  }
  for (const [tag, attributes] of SHAPES[name] ?? SHAPES.dot) {
    const shape = document.createElementNS(SVG, tag);
    for (const [key, value] of Object.entries(attributes)) shape.setAttribute(key, String(value));
    svg.append(shape);
  }
  return h("span", { class: "ext-icon", "aria-hidden": "true" }, svg);
}

/**
 * A Fluent button that shows only an icon. `label` is its accessible name and its tooltip. The
 * button states its `button` role in markup because assistive technology and checkers that cannot
 * read a custom element's built-in role would otherwise find a name on an element with no role.
 */
export function iconButton(name, label, onclick, props = {}) {
  return h("fluent-button", { appearance: "subtle", ...props, role: "button", "icon-only": true, "aria-label": label, title: label, onclick }, icon(name));
}

/** A Fluent button with a text label; `props.appearance` is `primary`, `secondary`, or `subtle`. */
export function button(label, onclick, props = {}) {
  return h("fluent-button", { appearance: "secondary", ...props, role: "button", onclick }, label);
}

/**
 * A Fluent tooltip for `anchor`. The tooltip refers to the anchor by its id, so the anchor gets one when
 * it has none, and the browser reads the tooltip's text as the anchor's description when the anchor
 * is a checkbox, a switch, or a button. The tooltip opens on pointer hover and on keyboard focus,
 * and Escape closes it. Put the tooltip next to the anchor, not inside it. A text input and a text
 * area keep their editable element inside their own shadow tree, which an id on the outside cannot
 * reach, so `field` describes those from the inside.
 */
export function tooltip(anchor, text) {
  if (!anchor.id) anchor.id = uniqueId("ext-anchor");
  const tip = h("fluent-tooltip", { anchor: anchor.id }, text);
  // Fluent queues the hover callback even if navigation removes the blade before it fires.
  // Only connected elements can enter the browser's popover layer.
  const show = tip.showPopover.bind(tip);
  tip.showPopover = (...args) => { if (tip.isConnected) show(...args); };
  return tip;
}

// Gives the editable element inside a text input or text area a description. The element is made
// when the component first connects, so this waits for it. The description is a hidden line inside
// the same shadow tree, which `aria-describedby` can reach.
function describeInside(control, text) {
  const apply = () => {
    const inner = control.shadowRoot?.querySelector("input, textarea");
    if (!inner) return false;
    const line = h("span", { id: "ext-description", hidden: true }, text);
    control.shadowRoot.append(line);
    inner.setAttribute("aria-describedby", line.id);
    return true;
  };
  if (apply() || !control.shadowRoot) return;
  const watch = new MutationObserver(() => { if (apply()) watch.disconnect(); });
  watch.observe(control.shadowRoot, { childList: true });
}

/**
 * One labelled control with an explanation of what it controls. `control` is a Fluent text input,
 * text area, checkbox, switch, or dropdown, and `label` is the text that gives it its accessible name. A text input
 * and a text area show the label above their edge. A checkbox and a switch show it after the
 * control, and a click on it toggles the control. A dropdown shows it above, in a Fluent field.
 * `description` says what the control changes: it opens in a tooltip when the pointer or the
 * keyboard reaches the control, and assistive technology reads it as the control's description.
 * Returns the control, its label, and its tooltip as one element.
 */
export function field({ label, description, control }) {
  if (!control.id) control.id = uniqueId("ext-control");
  const kind = control.localName;
  const inside = kind === "fluent-text-input" || kind === "fluent-textarea";
  let body = control;
  if (kind === "fluent-text-input") control.prepend(label);
  else if (kind === "fluent-textarea") control.prepend(h("span", { slot: "label" }, label));
  else if (kind === "fluent-checkbox" || kind === "fluent-switch") body = h("div", { class: "ext-check" }, control, h("label", { for: control.id }, label));
  else {
    control.setAttribute("slot", "input");
    body = h("fluent-field", { "label-position": "above" }, h("label", { slot: "label", for: control.id }, label), control);
  }
  if (description && inside) describeInside(control, description);
  return h("div", { class: "ext-field" }, body, description ? tooltip(control, description) : null);
}

/**
 * A group of related controls under a heading: a native fieldset with a legend and a line of text
 * that says what the group configures. Assistive technology announces the legend with each control.
 */
export function group({ title, text, children }) {
  return h("fieldset", { class: "ext-group" }, h("legend", null, title), text ? h("p", { class: "ext-group-text" }, text) : null, children);
}

/**
 * A native table for a list of rows: a caption, column headers, and one cell per column. A column
 * with `rowHeader: true` holds each row's name and is announced as that row's header. The Fluent
 * web components have no table, so `host.css` styles this one with the theme tokens. The table
 * scrolls sideways inside its own region on a narrow window, and the region takes keyboard focus so
 * a keyboard user can scroll it. With no rows, the table gives way to `empty.title` and `empty.text`.
 */
export function table({ caption, columns, rows, empty }) {
  if (!rows.length) {
    return h("div", { class: "ext-empty" }, h("p", { class: "ext-empty-title" }, empty?.title ?? "Nothing to show"), empty?.text ? h("p", null, empty.text) : null);
  }
  const cell = (column, row) => {
    const value = row[column.key];
    return h(column.rowHeader ? "th" : "td", column.rowHeader ? { scope: "row" } : null, value instanceof Node ? value : String(value ?? ""));
  };
  return h(
    "div",
    { class: "ext-table-wrap", role: "region", "aria-label": caption, tabindex: 0 },
    h(
      "table",
      { class: "ext-table" },
      h("caption", null, caption),
      h("thead", null, h("tr", null, columns.map((column) => h("th", { scope: "col" }, column.label)))),
      h("tbody", null, rows.map((row) => h("tr", null, columns.map((column) => cell(column, row))))),
    ),
  );
}

/**
 * Formats an instant for people: an absolute date and time in the viewer's locale and time zone.
 * The portal shows absolute times because the service clock can be frozen or moved.
 */
export function formatTime(value) {
  if (value === null || value === undefined || value === "") return "";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return String(value);
  return date.toLocaleString(undefined, { year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
}

let counter = 0;
/** A document-unique id for linking labels, tabs, and panels. */
export const uniqueId = (prefix) => `${prefix}-${++counter}`;
