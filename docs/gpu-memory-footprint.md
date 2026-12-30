# GPU memory footprint (macOS)

An idle Ultra Terminal window with one empty terminal reported about 885 MB
physical footprint. `footprint <pid>` put about 772 MB of that under
"Owned physical footprint (unmapped) (graphics)". RSS was only about 134 MB and
the malloc heap about 35 MB. This note says where that memory comes from and
what the app now does about it.

The measurements were taken on an Apple M3 Ultra (60-core GPU) running
macOS 26 with a release build, an isolated `ULTRA_TERMINAL_CONFIG_HOME` and
iced 0.14 with wgpu 27 on Metal. The footprint figures are the "Dirty" column
of `footprint`.

## Attribution

| Component | Size | Ours to change? |
|---|---|---|
| Apple GPU driver pool, kept while frames are submitted periodically | ~643 MB, fixed | Yes, indirectly: stop rendering when idle |
| iced MSAA x4 for canvas meshes (4x attachment + resolve) | 20 B per physical pixel (~106 MB at 2880x1800, ~215 MB at 4928x2230) | Possible, but needed for rendering correctness (see below) |
| iced image atlas (2048x2048 RGBA), created eagerly | 16 MB | Framework |
| Glyph atlases, vertex/uniform buffers, pipelines | a few MB | Framework |

### 1. Driver pool (~643 MB): the dominant cost

- `footprint -v` shows 41 regions of exactly 16 MB, which add up to 656 MB of
  unmapped graphics memory.
- These regions are not Metal resources. A `DYLD_INSERT_LIBRARIES` hook on
  `MTLDevice` showed that all buffers and textures, and
  `MTLDevice.currentAllocatedSize`, come to only about 94 MB with MSAA off.
  Instruments' "Metal Resource Events" agrees, with about 14 MB of live
  app-visible buffers.
- A thread polling `phys_footprint` every 0.5 ms shows about 650 MB allocated
  within 20 ms after the first frames are committed. The growth happens on a
  driver thread, not inside any hooked Metal call.
- The pool stays resident only while the process keeps submitting GPU work.
  It is released within about 1–2 s of the GPU going idle, and it does not
  depend on window size:

  | Program, idle | Draws once | Redraws every 500 ms |
  |---|---|---|
  | Plain Metal + `CAMetalLayer`, render pass only | 4.5 MB | 386 MB |
  | Same, plus one blit encoder per frame | — | 643 MB |
  | iced 0.14 hello world (text widget, AA off) | 3.4 MB | 643 MB |
  | iced hello world at 400x300, 1400x900 or 2400x1400 | — | 642–645 MB |

  The plain Metal program uses no wgpu or iced. Render encoders alone keep about
  386 MB resident. Adding blit encoders, which wgpu uses for every
  `write_buffer` and staging-belt upload, keeps 643 MB. Every iced frame
  re-uploads its quads, meshes and uniforms, so blits are inherent to
  iced_wgpu.
- **Why the app always had it:** the cursor-blink subscription ticked every
  500 ms whenever the focused tab was a terminal. The subscription passed
  `focused = true` unconditionally, so the window kept rendering about 2 frames
  per second forever, even when unfocused. That was enough to keep the pool
  resident permanently.

### 2. MSAA (~106 MB at 2880x1800)

iced 0.14 defaults `Settings::antialiasing` to `true`, which means MSAA x4. The
earlier assumption that MSAA was off was wrong.

`canvas::Frame::fill_rectangle` is tessellated into triangle meshes. Every
terminal therefore goes through the MSAA path, and iced allocates a 4x
`Bgra8Unorm` attachment plus a resolve texture at full window size (logged:
`iced_wgpu::triangle::msaa::State::prepare`).

Turning MSAA off saves that memory: about 103 MB in the hello-world baseline,
and 170 → 94 MB of Metal allocations in the app at 2880x1800. The cost is that
the Powerline separator paths (`terminal_canvas::paint_powerline`) would lose
their anti-aliased edges, because they depend on it. MSAA is kept on for that
reason.

## Fix

Cursor blinking now rests (the 500 ms tick stops, with the cursor left visible)
in two cases:

- the window is unfocused, using the real `window.focused` state instead of a
  hard-coded `true` (#12 landed this focus gate in parallel);
- 15 s have passed without a key press or a window focus change. This matches
  kitty's `cursor_stop_blinking_after` default.

A key press or regaining focus resumes blinking. Blinking text (SGR 5) still
keeps the tick alive while it is on screen.

## Before / after (`footprint`, total (unmapped graphics))

`--project <repo>`, fresh config, window focused at launch:

| | t=5 s | t=10 s | t=20 s | t=30 s |
|---|---|---|---|---|
| before | 887 MB (772) | 886 MB (772) | 887 MB (772) | 887 MB (772) |
| after | 885 MB (772) | 886 MB (772)* | 210 MB (116) | 210 MB (116) |

\* The figure depends on when the window got focus. One run that never
received focus was already at 210 MB by 10 s.

Window unfocused (Finder activated at 6 s), measured 3 s later: before
886 MB (772), after 211 MB (116).

Fixture scenarios (`--ui-test-fixture … --ui-workbench-scenario …`, t=22 s):

| Scenario | before | after |
|---|---|---|
| current-single-terminal | 884 MB (771) | 208 MB (115) |
| terminal-workspaces-two-live | 887 MB (772) | 211 MB (116) |
| heterogeneous-pane-tabs (focused tab is not a terminal, so it never blinked) | 234 MB (117) | 233 MB (117) |

How it scales: a second live terminal workspace adds about 1 MB. The pool does
not depend on window size. Only the MSAA textures grow with window size, at
20 bytes per physical pixel.

While the user is typing, or within 15 s of the last key press, the ~643 MB
pool is resident again. That is driver behaviour for any app that renders
continuously.

## Core Animation caret

Resting the blink still leaves 15 s of Metal frames after every key press,
and blinking stops. `src/native_caret.rs` removes the Metal frames from
blinking altogether, following zgx's approach
([zeronsh/zgx#740](https://github.com/zeronsh/zgx/pull/740),
[#753](https://github.com/zeronsh/zgx/pull/753)):

- The focused terminal's caret is a `CALayer` added as a sublayer of wgpu's
  `CAMetalLayer`. Its frame is the rectangle the Metal caret would fill,
  snapped to physical pixels.
- An `NSTimer` in the run loop's common modes flips the layer's opacity
  every 500 ms. Blinking sends no Iced message and presents no frame.
- The layer's colour uses the window's colour space. The Metal layer has no
  colour space and renders `BGRA8Unorm`, so its bytes reach the display
  unconverted. This makes the two carets' bytes match.
- A root `CaretFrame` widget brackets each base-layer draw. During the draw,
  the canvas claims the caret and leaves it out of its Metal geometry. When
  the draw ends, the layer is moved, shown or hidden in the same run-loop turn
  that presents the frame, so exactly one of the two carets is drawn.
- The layer is drawn above all Metal content, so it is only used while
  nothing can paint over the terminal:
  - It is off while a modal, drawer, drag preview or foreground surface is
    open, and in fixture/capture modes.
  - Toasts and Iced overlays (tooltips, popovers) are checked geometrically
    and hide the layer only when they cover the caret.
- A block caret over a visible glyph repaints the glyph inverted, which a
  solid layer cannot match. In that case, and for SGR blinking text, the Metal
  blink and its 15 s rest stay in charge. Ownership changes are announced
  through a subscription so the Iced blink tick follows them.
- `ULTRA_TERMINAL_NATIVE_CARET=0` turns it off.

Measured with the window held focused and a warm config, footprint total
(unmapped graphics):

| | t=3 s | t=6 s | t=10 s | t=14 s | t=18 s | t=22 s |
|---|---|---|---|---|---|---|
| Metal caret (`ULTRA_TERMINAL_NATIVE_CARET=0`) | 882 (771) | 882 (771) | 882 (771) | 883 (771) | 207 (115), rested | — |
| Core Animation caret | 883 (771) | 883 (771) | 207 (115) | 207 (115) | 207 (115) | 207 (115) |

With the Core Animation caret, the caret flipped 42 times over the run and no
frame was presented after start-up. The first seconds are the start-up
frames, plus a startup toast whose 250 ms expiry tick redraws the window
while it is visible.

Not covered yet:

- The caret's on-screen position and colour were checked numerically (layer
  frame against the canvas rectangle, flip state, colour space), not with
  screenshots. This shell has no screen-recording permission.
- The Metal present is not transactional, so while typing the layer can move
  one display frame before the glyphs.

## Possible follow-ups

- Toasts redraw every 250 ms until they expire (`NotificationTick`). A single
  timer at the earliest expiry would avoid holding the driver pool for their
  lifetime.

- Draw Powerline separators without meshes (for example as glyphs or with
  analytic anti-aliasing) and then set `.antialiasing(false)`. That saves about
  20 B per physical pixel, roughly 100–215 MB.
- The eagerly created 16 MB image atlas is iced_wgpu internals (`image::Cache::new`).
