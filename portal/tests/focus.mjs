// Measures a focus indicator: its outline color against what is painted next to it.

// WCAG 2.2 contrast ratio against an opaque background, including the foreground's alpha.
export function contrast(first, second) {
  const [r, g, b, alpha = 1] = first.match(/[\d.]+/g).map(Number);
  const background = second.match(/[\d.]+/g).map(Number);
  const painted = [r, g, b].map((channel, index) => channel * alpha + background[index] * (1 - alpha));
  const luminance = (color) => {
    const [r, g, b] = color.match(/[\d.]+/g).slice(0, 3).map((value) => {
      const channel = value / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const [lighter, darker] = [luminance(`rgb(${painted.join(", ")})`), luminance(second)].sort((a, b) => b - a);
  return (lighter + 0.05) / (darker + 0.05);
}

// Reads the focused element's outline color and, at the middle of the part of each edge of the outline
// inside the viewport, the background of the element painted under it. Where no element paints a
// background, the page background shows through.
export function readRing() {
  const focused = document.activeElement;
  if (focused === document.body) return null;
  const label = focused.localName === "main" ? "main" : focused.innerText.trim();
  const style = getComputedStyle(focused);
  if (style.outlineStyle === "none") return { label, outline: "none", edges: [] };
  const transparent = "rgba(0, 0, 0, 0)";
  const canvas = [document.body, document.documentElement]
    .map((element) => getComputedStyle(element).backgroundColor)
    .find((color) => color !== transparent) ?? "rgb(255, 255, 255)";
  const box = focused.getBoundingClientRect();
  const out = parseFloat(style.outlineOffset) + parseFloat(style.outlineWidth) / 2;
  const [left, right, top, bottom] = [box.left - out, box.right + out, box.top - out, box.bottom + out];
  const visible = (start, end, size) => (Math.max(start, 0) + Math.min(end, size)) / 2;
  const [midX, midY] = [visible(left, right, innerWidth), visible(top, bottom, innerHeight)];
  const points = { top: [midX, top], right: [right, midY], bottom: [midX, bottom], left: [left, midY] };
  const edges = [];
  for (const [edge, [x, y]] of Object.entries(points)) {
    if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
    let under = document.elementsFromPoint(x, y).find((element) => element === focused || !focused.contains(element));
    while (under && getComputedStyle(under).backgroundColor === transparent) under = under.parentElement;
    edges.push({ edge, background: under ? getComputedStyle(under).backgroundColor : canvas });
  }
  return { label, outline: style.outlineColor, edges };
}
