# Logo assets

[azure-double.svg](azure-double.svg) is the reusable, text-free vector artwork for Azure Double. It pairs the Azure mark with a matching cyan outline to represent a real service and its local test double. The background is transparent.

## Reuse

Use the SVG directly in documentation or an image editor. Preserve its aspect ratio and leave the built-in clear space intact. No fonts, linked images, scripts, external stylesheets, or build tools are required.

For a small version in the repository README:

```html
<img src="assets/azure-double.svg" alt="Azure Double: the Azure mark and its outlined test double" width="180">
```

In another directory, adjust the relative path. For a raster export, open the SVG in an SVG-capable image editor and export as PNG at the required width, preserving the aspect ratio and transparency.

## SVG construction instructions

The canvas is `72 x 34` SVG units, with an intrinsic export size of `720 x 340` pixels. The two marks use the same path definitions from `<defs>`; update those shared definitions rather than tracing or editing the two copies independently.

1. Keep the Azure mark's source geometry, colors, gradients, and shading unchanged in the left group at `translate(2 1)`.
2. Reuse the three primary ribbon paths in the right group at `translate(38 1)`, with `fill="none"`, `stroke="#00b5e2"`, `stroke-width="0.9"`, and rounded joins and caps. Keep the two masks that hide edges behind the overlapping ribbons; otherwise hidden edges appear as crossed lines. The masks preserve the transparent background. The outline intentionally omits the filled mark's shading layers.
3. Keep the artwork free of visible text. The SVG `<title>` and `<desc>` provide accessible metadata, not a wordmark.
4. Scale with the `viewBox`; do not stretch, crop, mirror, rotate, or change the proportions of the Azure mark.
5. After edits, preview at both the intrinsic size and the README's `180`-pixel width. Check that the marks are unclipped, the outline remains legible, and both render without external resources.

The SVG is the source of truth. Regenerate any raster exports from it rather than editing them separately.

## Source and brand usage

The Azure mark's path geometry, gradients, and shading come from Microsoft's [Azure SVG in vscode-azuretools](https://github.com/microsoft/vscode-azuretools/blob/d38498f0085deb912675e4d2cb376f973c12f31e/azure/resources/azure.svg). The source is pinned to commit `d38498f0085deb912675e4d2cb376f973c12f31e`; local identifiers were renamed so both marks can share the paths.

The paired composition and cyan outline are project-specific artwork, not an official Microsoft brand asset. Microsoft and Azure names and marks remain subject to [Microsoft's trademark and brand guidelines](https://www.microsoft.com/legal/intellectualproperty/trademarks). The repository's MIT license does not grant trademark rights.

Obtain appropriate Microsoft brand approval before publishing this composite as project branding. The [Azure icon usage guidelines](https://learn.microsoft.com/azure/architecture/icons/) restrict modifying icons and using product icons to represent another product or service; inclusion in this repository is not evidence of approval.
