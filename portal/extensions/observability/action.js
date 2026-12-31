// The header action: a button in the portal's top navigation that opens the
// observability page. The icon is drawn here, so the portal's own icon set stays untouched.

const PAGE = "#page?provider=observability&id=view";
const NS = "http://www.w3.org/2000/svg";

function glyph() {
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 20 20");
  svg.setAttribute("width", "20");
  svg.setAttribute("height", "20");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("slot", "start");
  const draw = (tag, attributes) => {
    const part = document.createElementNS(NS, tag);
    for (const [name, value] of Object.entries(attributes)) part.setAttribute(name, value);
    svg.append(part);
  };
  const line = { fill: "none", stroke: "currentColor", "stroke-width": "1.5", "stroke-linecap": "round" };
  draw("path", { ...line, d: "M4 10h5M9 10l5-5M9 10l5 5" });
  for (const [cx, cy] of [[4, 10], [15, 5], [15, 15]]) draw("circle", { cx, cy, r: 2.2, fill: "currentColor" });
  return svg;
}

export function mount(root, context) {
  const { h } = context.ui;
  // Subtle, like the other header actions: a primary button's label is under 4.5:1 in Windows high contrast.
  const open = h("fluent-button", { appearance: "subtle", title: "Watch requests flow between Azure Double services", "data-action": "observability" }, glyph(), "Observe services");
  open.addEventListener("click", () => context.navigate(PAGE));
  root.append(open);
  return () => open.remove();
}
