---
description: a visual evaluation loop for terminal UI screens; capture each screen at the terminal sizes users run and under a light and a dark terminal palette, reach each state with a scripted key sequence, read every golden image diff of a screen capture row by row, and exercise external commands through a stand-in runner
vocabulary: tui terminal ui screen screenshot snapshot capture pane frame golden image diff render layout 80x25 100x30 columns rows small terminal resize keys keypress keystroke key sequence modal popup overlay scroll wrap truncation clipped overflow stand-in runner fake command long output exit code visual tmux pty pseudo-terminal multiplexer truncated footer terminal palette
pattern: \btui\b|\b(80|100|120|132)x(24|25|30|40|43|50)\b
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: heuristic -->
# Screen Evaluation

This way supplies the capture tool, sizes and criteria for terminal UIs. The parent way, code/testing/evaluation, holds the loop itself: capture, look, judge and record. Read the parent for the rules every target shares: fixed framing, the contact sheet, before beside after, images at 1:1, and the operator's verdict as the record.

## Capture

Run the program under a terminal multiplexer or a pseudo-terminal harness in a private session, send it keys, and capture the pane as text or as an image. When the project ships a harness or a snapshot skill for this, use it. Script the key sequence that reaches each state and keep it beside the golden, with the state's `# look-for:` and `# wrong-looks-like:` lines. The script drives the real input loop, as the parent way's headless-driver rule requires.

## Sizes and palettes

Capture each screen at a small terminal and at a common one, for example 80x25 and 100x30. Add a size whenever a report names one. When the program draws in colour, capture under a light and a dark terminal palette as well.

## What wrong looks like

- A line that wraps, a footer pushed off the bottom, a column truncated, a modal wider than the terminal.
- A colour that vanishes on one palette's background, such as grey text on a light terminal.
- A capture that shows a different state from the one its name claims.

## Read every golden diff row by row

Read each changed golden, image or text capture, row by row, and name what moved in each changed row. The assertions way decides whether each change is accepted.

## Stand in for external commands

When a screen shows the output of an external command, run it against a stand-in runner that produces the edge case on purpose. A runner that prints 25 long lines and exits with status 3 exercises wrapping, scrolling, overflow, and the error path in one capture. Keep stand-ins in the test fixtures so each edge is reproducible.

## See Also

- code/testing/evaluation(softwaredev) — parent: the visual loop, contact sheets, the operator's verdict, and provisional goldens
- code/testing/gates/assertions(softwaredev) — goldens, masked volatile leaves, the enumerated-delta rule, and the rapid iteration phase
- code/testing/mocking(softwaredev) — test doubles for the commands a stand-in runner replaces
