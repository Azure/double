# Logo assets

[azure-double.svg](azure-double.svg) is the reusable, text-free vector artwork for Azure Double: a blue cube tilted on its corner, with a half-filled circle on its face. The filled half stands for the real service. The open half, which echoes the curve of the letter D, stands for its local test double. The background is transparent.

[azure-double-stacked-mark.svg](azure-double-stacked-mark.svg) is the same text-free mark for the stacked README layout. The project name and tagline remain Markdown text beneath it.

## Reuse

Use the SVG directly in documentation or an image editor. Preserve its aspect ratio. No fonts, linked images, scripts, external stylesheets, or build tools are required.

For a small version in the repository README:

```html
<img src="assets/azure-double.svg" alt="Azure Double: a tilted blue cube with a half-filled circle for the real service and its open-sided test double" width="180">
```

In another directory, adjust the relative path. For a raster export, open the SVG in an SVG-capable image editor and export as PNG at the required width, preserving the aspect ratio and transparency.

## SVG construction instructions

The canvas is `64 x 64` SVG units. The artwork is one group rotated `-25` degrees about the canvas center.

1. Draw a `42 x 42` rounded square (`rx="2"`) centered on the canvas in `#0078D4`.
2. Draw a circle of radius `15` at the center with `fill="none"`, `stroke="#FFFFFF"`, and `stroke-width="3"`.
3. Fill the left half of that circle with `#FFFFFF` using the path `M32 17 A15 15 0 0 0 32 47 Z`.
4. Keep the artwork free of visible text. The SVG `<title>` and `<desc>` provide accessible metadata.
5. Scale with the `viewBox`; do not stretch, crop, mirror, or change the proportions.
6. After edits, preview at both the intrinsic size and the README's `180`-pixel width. Check that the shapes are unclipped and the open half of the circle stays legible.

The SVG is the source of truth. Regenerate any raster exports from it rather than editing them separately.

## Source and brand usage

The mark is original geometric artwork. It does not reuse or modify the Azure logo or any Azure service icon, and it contains no Azure "A". It uses the Azure blue (`#0078D4`) and white only.

The mark is project-specific artwork. Microsoft and Azure names and marks remain subject to [Microsoft's trademark and brand guidelines](https://www.microsoft.com/legal/intellectualproperty/trademarks). The repository's MIT license does not grant trademark rights.

The [Azure icon usage guidelines](https://learn.microsoft.com/azure/architecture/icons/) restrict modifying Azure icons and using product icons to represent another product or service. The mark does not use an Azure icon. Brand and trademark review is separate from the repository's license.
