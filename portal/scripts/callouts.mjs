// The numbered red callouts that the portal guide's screenshots share, drawn as a DOM overlay so
// every box is positioned from the real element it points at. Pass to page.evaluate with a list
// of { number, selector } entries: `selectors` encloses the union of several elements, and
// `edge: "bottom"` encloses only the element's bottom border.
export function drawCallouts(callouts) {
  const overlay = document.createElement("div");
  overlay.id = "docs-callout-overlay";
  // forced-color-adjust keeps the callouts red in a contrast theme, which would otherwise repaint
  // them in its own colors like the page.
  overlay.style.cssText = "position:absolute;inset:0;z-index:999999;pointer-events:none;forced-color-adjust:none;";
  for (const { number, selector, selectors, edge } of callouts) {
    const targets = (selectors ?? [selector]).map((sel) => {
      const target = document.querySelector(sel);
      if (!target) throw new Error(`callout ${number}: no element matches ${sel}`);
      return target;
    });
    const rects = targets.map((target) => {
      const rect = target.getBoundingClientRect();
      if (edge !== "bottom") return rect;
      const border = parseFloat(getComputedStyle(target).borderBottomWidth) || 1;
      return { left: rect.left, right: rect.right, top: rect.bottom - border, bottom: rect.bottom };
    });
    const union = {
      left: Math.min(...rects.map((rect) => rect.left)),
      top: Math.min(...rects.map((rect) => rect.top)),
      right: Math.max(...rects.map((rect) => rect.right)),
      bottom: Math.max(...rects.map((rect) => rect.bottom)),
    };
    // The box and its badge stay inside the page, so a full-width element such as the top bar
    // doesn't widen the screenshot.
    const pageWidth = document.documentElement.clientWidth;
    const pad = 4;
    const left = Math.max(0, union.left + scrollX - pad);
    const top = union.top + scrollY - pad;
    const width = Math.min(pageWidth, union.right + scrollX + pad) - left;
    const height = union.bottom - union.top + pad * 2;
    const frame = document.createElement("div");
    frame.style.cssText = `position:absolute;left:${left}px;top:${top}px;width:${width}px;height:${height}px;border:2px solid #c00000;box-sizing:border-box;`;
    overlay.appendChild(frame);
    const badgeSize = 24;
    // Clamp so the badge for a box flush with the page edge (for example the skip link, which
    // sits at the very top-left when focused) isn't cropped out of the screenshot.
    const badgeLeft = Math.min(pageWidth - badgeSize, Math.max(0, left + width - badgeSize / 2));
    const badgeTop = Math.max(0, top - badgeSize / 2);
    const badge = document.createElement("div");
    badge.textContent = String(number);
    badge.style.cssText = [
      "position:absolute",
      `left:${badgeLeft}px`,
      `top:${badgeTop}px`,
      `width:${badgeSize}px`,
      `height:${badgeSize}px`,
      "border-radius:50%",
      "background:#c00000",
      "color:#ffffff",
      "font:bold 14px/24px sans-serif",
      "text-align:center",
    ].join(";");
    overlay.appendChild(badge);
  }
  document.body.appendChild(overlay);
}
