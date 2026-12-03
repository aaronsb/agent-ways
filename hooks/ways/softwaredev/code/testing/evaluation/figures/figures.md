---
description: checking how a chart, a mermaid diagram or an SVG drawing reads once rendered; render each figure to a PNG at one fixed scale with rsvg-convert, mmdc or the plotting library, on a light and a dark background, tile the renders on a contact sheet with montage, and check for colliding labels, text overflowing its box and marks that vanish in one theme
vocabulary: figure diagram chart plot graph svg png render export mermaid mmdc rsvg-convert matplotlib plotly vega graphviz scale dpi label collision overlapping labels legend axis tick labels text overflow clipped node title cut off light theme dark theme transparent background contact sheet montage tile
commands: \b(rsvg-convert|mmdc)\b
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: heuristic -->
# Figure Evaluation

This way supplies the capture tool, sizes and criteria for figures: charts, diagrams and drawings, whether they live in a document, a decision record, a slide or a PR. The parent way, code/testing/evaluation, holds the loop itself: capture, look, judge and record. Read the parent for the rules every target shares: fixed framing, the contact sheet, before beside after, images at 1:1, and the operator's verdict as the record. Choosing the figure's form and palette is in visualization and mermaid. When the harness has a chart-design skill, use it before the first render.

## Capture

- Render each source to a PNG at one scale for every figure in the run, and keep that scale across runs: `rsvg-convert -z 2 fig.svg -o fig.png` for an SVG, `mmdc -i fig.mmd -o fig.png -s 2` for Mermaid, and the plotting library's own export at a fixed DPI.
- Render on the background the reader sees. A figure with a transparent background takes the page's colour, so render it on both: `rsvg-convert -b white` and `-b '#0d1117'`, or `mmdc -t default -b white` and `mmdc -t dark -b '#0d1117'`.
- A clean render shows that the source parsed. It says nothing about how the figure reads, so look at the PNG.

## Sizes and themes

- Render at the width the figure is shown at: the document column, the slide, the PR body. Look at it at that width, 1:1.
- Render every figure in a light and a dark theme whenever the reader's viewer can show either, as GitHub can.

## Contact sheet

Tile the run's renders with the light and dark render of each figure side by side, `montage -tile 2x` for two columns. documentation/adr/figure has the full `montage` command, and the rule that puts the sheet outside the render folder.

## What wrong looks like

- Labels that collide with each other, with a line, or with the legend.
- Text that overflows its node, or is clipped at the image edge.
- A colour, line or label that disappears on one theme's background.
- A legend that does not match the marks, an axis without units, tick labels that overlap.
- A part of the source missing from the render, such as a label the renderer dropped because it read `<env>` as an HTML tag.

## See Also

- code/testing/evaluation(softwaredev) — parent: the visual loop, contact sheets, the operator's verdict, and provisional goldens
- documentation/adr/figure(documentation) — a figure in a decision record, and the contact sheet command
- mermaid(documentation) — Mermaid syntax, and a palette that reads in both themes
- visualization(softwaredev) — when a picture explains better than prose
