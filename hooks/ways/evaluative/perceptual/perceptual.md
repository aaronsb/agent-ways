---
description: a perceptual evaluative loop for an interactive program such as a game, web page or desktop GUI app; make it drivable with simulated input and development-build handles that read and force state, read state before pixels, wait on game or app state rather than time, add a named scenario per feature, and capture a desktop window under a virtual display at fixed sizes and scales
vocabulary: play it myself after each change to see whether the screen still renders right game browser headless puppeteer playwright canvas webgl three.js render frame animation simulated input keypress click tap touch dev build debug handle window global force state smoke scenario playtest sleep timing state-anchored desktop app gui window toolkit gtk qt electron xvfb virtual display wayland headless compositor hidpi scale factor minimum window size
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: heuristic -->
# Perceptual Loop

The product is a running program a person looks at. The agent makes it drivable, drives it headlessly, reads its state, and then looks at it. The look runs the visual loop of capture, look, judge and record in code/testing/evaluation, with its child ways for terminal UIs and web pages. Nothing can call the result right without someone reading the image, so the agent is one of the instruments here, and the shared core in `evaluative` keeps that honest.

## When it applies

A change to something people see or play: a page layout, a dashboard, a chart's colours or labels, a menu, the feel of a game's controls or physics. The code compiles and the change seems right, but nobody has opened the running program and looked.

## Make the program drivable

- **Expose state in development builds.** A global handle the harness can read (scene, score, player position, open dialog), behind the build's dev flag so it never ships. Read numbers before reading pixels.
- **Expose handles that set state.** Jump to a level, force a spawn, grant invulnerability, skip a banner. A scenario that sets state directly reaches the case in a second, where playing to it takes minutes and varies between runs.
- **Add counters to make behaviour countable.** When a test needs "the player bounced twice", give the code a bounce counter. The counter is part of the dev surface.
- **Drive real input.** Send key and pointer events through the browser's or toolkit's input path. A test that calls the movement function directly skips the input handling it should be exercising.

## Wait on state, never on time

Poll the exposed state until the condition holds, then act or capture. A fixed sleep drifts: capture calls cost time, timers run differently headless, and a screenshot lands after the animation it was meant to catch. Anchor each capture to an observed state value.

## State first, then pixels

Assert on the exposed state first. It answers whether the thing happened. The capture answers how it looks, and it is judged in the visual loop. A change is not called right from the code alone.

## A scenario per feature

Each feature adds a named scenario that drives to it, asserts on state, and contributes captures with their look-for lines. Scenario names, debug keys, and the playtest list derive from one registry so they cannot drift apart. A bug a person hits in play becomes a scenario before the fix.

## Desktop windows

A desktop GUI app, or a game that runs in its own window, has no child way of its own. Its capture tool, sizes and criteria are here.

- **Capture.** Run the app under a virtual display so the size and scale stay the same in every run: Xvfb (`xvfb-run`), or a headless Wayland compositor. Use the toolkit's own screenshot call when it has one, or the display's capture tool, such as `import -window root` under X or `grim` under wlroots.
- **Sizes.** The app's minimum window size, its default size and a large window. Add a 2x scale factor when the app runs on high-DPI screens, and the light and dark system theme when the toolkit follows it.
- **What wrong looks like.** Widgets clipped at the minimum size, blurry or misaligned drawing at 2x, a dialog placed off screen, text in a fallback font, a control that keeps one theme's colours in the other.

## See Also

- evaluative(evaluative) — parent: author and judge, the shared core, choosing the loop
- code/testing/evaluation(softwaredev) — the visual loop of capture, look, judge and record; drive the path the real program takes
- code/testing/evaluation/web(softwaredev) — capture, sizes and themes for a program that runs in a browser
- code/testing/evaluation/screens(softwaredev) — capture, sizes and criteria for a terminal program
- code/testing/gates/assertions(softwaredev) — goldens and the rapid iteration phase
