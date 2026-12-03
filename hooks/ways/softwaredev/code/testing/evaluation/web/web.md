---
description: checking how a web page, an HTML report or markdown looks when a browser renders it; capture the page with the browser tools the harness provides or with headless Chromium, at phone portrait, tablet and desktop widths and in the light and dark color schemes, and check for content wider than the viewport, lost contrast in one color scheme and console errors
vocabulary: web page webpage html css browser rendered markdown preview docs site static site landing page viewport width responsive breakpoint mobile phone portrait landscape tablet desktop prefers-color-scheme dark mode light mode chromium headless browser devtools cdp navigate full-page horizontal scrollbar runs off the side font fallback webfont contrast console error localhost dev server
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: heuristic -->
# Web Render Evaluation

This way supplies the capture tool, sizes and criteria for pages shown in a browser: an app's pages, an HTML report, a docs site, or markdown in the viewer its readers use. The parent way, code/testing/evaluation, holds the loop itself: capture, look, judge and record. Read the parent for the rules every target shares: fixed framing, the contact sheet, before beside after, images at 1:1, and the operator's verdict as the record.

## Capture

- Use the browser tools the harness provides when they are present, such as a devtools tool server that can navigate, take a screenshot and evaluate script in the page. Otherwise run headless Chromium and drive it over the devtools protocol (CDP).
- Capture once the page is ready, never after a fixed sleep: fonts loaded (`document.fonts.ready`), the network idle, and the element under test present, each read with an evaluate call (evaluative/perceptual).
- Turn off animations and the text caret, or wait for them to end, so two runs give the same pixels.
- Show markdown the way its readers see it, in the forge's preview or the built docs site, and capture that page.

## Sizes and themes

- Phone portrait (390x844), tablet (768x1024) and desktop (1440x900). Add phone landscape when people hold the phone sideways for the page, as for a map, a game or a video. Add any size a report names.
- When the page has light and dark themes, capture every size in both. Set the scheme through the browser's `prefers-color-scheme` emulation, so the page chooses its own theme.
- Capture the viewport at each size, and the full page as well when content below the first screen changed.

## What wrong looks like

- Content wider than the viewport, or a horizontal scrollbar. An evaluate call confirms it: `document.documentElement.scrollWidth > innerWidth`.
- Text that overflows its box, a label wrapped in the middle of a word, a button pushed off screen.
- Text or an icon that loses contrast in one theme, or an image drawn for one theme only.
- A fallback font where the design names a webfont, or a broken-image icon.
- Errors in the console while the page loads. Read the console with each capture.

## See Also

- code/testing/evaluation(softwaredev) — parent: the visual loop, contact sheets, the operator's verdict, and provisional goldens
- evaluative/perceptual(evaluative) — making an interactive page drivable, and waiting on its state
- architecture/design/ui-taste(softwaredev) — what a crafted page looks like
- code/testing/evaluation/handoff(softwaredev) — rendered static documents and the handoff
