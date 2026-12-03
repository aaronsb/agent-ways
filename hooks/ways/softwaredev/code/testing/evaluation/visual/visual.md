---
description: looking at what a change actually shows before anyone signs off on it; capture screenshots or renders at fixed framing, read a contact sheet of the run with before and after images side by side, judge each capture against look-for criteria and its golden, show the operator images at natural resolution, and record their accepted or not accepted verdict
vocabulary: screenshot screenshots render rendered capture captures image images picture look at it haven't looked at it what it looks like whether it looks right your read on it sign off new layout contact sheet tile side by side before and after compare visual check visual regression golden goldens golden image reference image accepted not accepted verdict natural resolution 1:1 scaled to fit look-for wrong-looks-like provisional promote kitty tmux ssh image shows as blocks
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: heuristic -->
# Visual Evaluation

A terminal screen, a web page, a desktop window or a figure is checked by looking at pictures of it. The loop runs four steps in this order:

1. **Capture**: make an image of the target in a named state, with fixed framing.
2. **Look**: read each image and say in a sentence what it shows.
3. **Judge**: compare what it shows with the criteria written for that capture, and with its golden when one exists.
4. **Record**: keep the captures and the operator's verdict, so the next run compares against them.

A golden is a capture that the operator accepted and the project committed as the reference. The child ways supply each target's capture tool, sizes and criteria.

## Capture

- Keep the framing fixed: the same camera, scale and size in every run, so two builds compare tile for tile. Name captures by target, state and size.
- Write the criteria beside each capture, in the scenario script or the capture list, so the judge step reads them instead of recalling them: `# look-for: all four key hints on one footer row` and `# wrong-looks-like: the last hint cut off`.

- When a change alters a picture, capture the same state on the base commit as well, and keep that before image.

## Look

- Tile the run's captures into one labelled contact sheet and read the sheet before opening single images. Put each before image beside its after image. documentation/adr/figure has the `montage` command.
- The agent reads every capture and says what it shows.
- Show the operator the sheet and the pairs at natural resolution (1:1), never scaled to fit. Scaling hides a one-pixel gap and a clipped glyph.
- Check that the operator can see the image. Some terminal paths, such as kitty over ssh inside tmux, draw an image as text blocks. Then give the file path, or open it in a viewer they have.

## Judge and record

- The operator's own look is a cheap, fast tier, and often the fastest one: a contact sheet takes them seconds. Ask for the verdict as lines, one capture or group per line:

  ```
  accepted: menu-80x25, menu-100x30
  not accepted: help-80x25, the footer is clipped at the right edge
  notes: the border reads heavy in dark mode
  ```

- The operator's verdict is the record. Keep it with the captures, in the PR or beside the goldens. A capture the operator has not judged carries the agent's reading, reported as the agent's.
- While the operator is still deciding the layout, keep few goldens: a handful of anchor states, with the rest provisional. Promote them once the operator accepts the layout (code/testing/gates/assertions, rapid iteration phase).
- A golden changes as code/testing/gates/assertions describes, with each intended delta listed and its before and after pair shown.

## Common Rationalizations

| Rationalization | Counter |
|---|---|
| "The change is right, I can tell from the code" | Capture it and say what the image shows. |

## See Also

- code/testing/evaluation(softwaredev) — parent: reproduce, drive the real path, count runs
- code/testing/evaluation/visual/screens(softwaredev) — child: terminal UIs
- code/testing/evaluation/visual/web(softwaredev) — child: pages rendered in a browser
- code/testing/evaluation/visual/figures(softwaredev) — child: charts, diagrams and SVG drawings
- evaluative/perceptual(evaluative) — a drivable program, and desktop windows
- code/testing/gates/assertions(softwaredev) — goldens and the rapid iteration phase
