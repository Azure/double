// Measures a focus indicator: its outline color against what is painted next to it.

// WCAG 2.2 contrast ratio after compositing the outline over an opaque sRGB background.
export function contrast(first, second) {
  const components = (color) => color.match(/[\d.]+/g).map(Number);
  const background = components(second).slice(0, 3);
  const [red, green, blue, alpha = 1] = components(first);
  const outline = [red, green, blue].map((value, index) => value * alpha + background[index] * (1 - alpha));
  const luminance = (channels) => {
    const [r, g, b] = channels.map((value) => {
      const channel = value / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const [lighter, darker] = [luminance(outline), luminance(background)].sort((a, b) => b - a);
  return (lighter + 0.05) / (darker + 0.05);
}

// Reads the focused element's outline color and the background under the visible part of each
// outline edge. Where no element paints a background, the page background shows through.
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
  const midpoint = (start, end, limit) => {
    const first = Math.max(0, start);
    const last = Math.min(limit, end);
    return first < last ? (first + last) / 2 : -1;
  };
  const midX = midpoint(box.left, box.right, innerWidth);
  const midY = midpoint(box.top, box.bottom, innerHeight);
  const points = { top: [midX, box.top - out], right: [box.right + out, midY], bottom: [midX, box.bottom + out], left: [box.left - out, midY] };
  const edges = [];
  for (const [edge, [x, y]] of Object.entries(points)) {
    if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
    let under = document.elementsFromPoint(x, y).find((element) => element === focused || !focused.contains(element));
    while (under && getComputedStyle(under).backgroundColor === transparent) under = under.parentElement;
    edges.push({ edge, background: under ? getComputedStyle(under).backgroundColor : canvas });
  }
  return { label, outline: style.outlineColor, edges };
}
