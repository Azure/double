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
