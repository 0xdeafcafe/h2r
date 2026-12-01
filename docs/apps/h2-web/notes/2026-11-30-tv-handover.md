# The TV's handover and the game on the tube

Evidence for [web-room-tv.md](../web-room-tv.md), "In the game and watching it" and
"The aspect's morph".

## 2026-11-30: where the menu lands at the handover

Measured on the branch that adds the morph (base `d8f4e2b50`). Reproduce
with `cd web && bun test test/halo2/couchView.test.ts`, which prints the
numbers.

The test builds the replica's scene (`createXdashScene`, words drawn on a
stand-in canvas), takes the boxes of the orb and the four bars, and puts
them in the window two ways: as the site's page draws them (the lens for
the window's shape, stretched to the window), and as the room draws them
on the tube's glass at the handover (the TV's lens, the 4:3 picture laid on
the glass, the glass's size in the window from the camera's distance). The
camera's distance comes from the glide's own spring (`glide`, 60 frames a
second, from the TV's close-up). The figure is the worst corner of the five
boxes, in CSS pixels. These are computed, not read off screenshots.

Before: the TV's lens fixed at aspect 1.5, the page going to the site 1.3 s
after the glide starts (`TV_GLIDE`) with the glide aimed at just covering
the window, and the room's first frame out of the TV at just covering.
After: the lens morphs over `flatten`'s stretch, the page goes when the
glass covers the window, and the glide aims at 0.97 of that distance.

| Window | Into the glass, before | Out of it, before | Into, after | Out, after |
|---|---|---|---|---|
| 1280 x 720 | 78.7 (the glass at 96.1% of covering) | 97.8 | 0.50 (the glass at 100.13%) | 0.00 |
| 1920 x 1080 | 118.0 (96.1%) | 146.7 | 0.75 (100.13%) | 0.00 |
| 1440 x 1080 | 10.9 (98.0%) | 0.0 | 0.23 (100.04%) | 0.00 |
| 900 x 1200 | 231.7 (94.2%) | 267.4 | 0.13 (100.04%) | 0.00 |

Into the glass, what is left after is the last frame's overshoot past
covering. Before, a 4:3 window already matched out of the glass: the
replica's lens is 1.5 on both sides there.

Not in the figures: before, the TV's replica ran on the room's clock and the
site's on the time since its page mounted, so their drift (up to 1° of yaw
and pitch) differed by an unknown phase; both now run on `performance.now()`.

Not verified in a browser: the dev server could not be started from the
lane, so there are no screenshots of either handover.

## 2026-11-30: the game's picture to the tube

The game draws with WebGPU on an `OffscreenCanvas` in its worker; the room
is WebGL on the page. Tried in Chrome on this Mac with a stand-in worker
that clears a 640 by 480 WebGPU `OffscreenCanvas` to a moving colour each
frame (no Halo 2 disc was at hand, so not the game itself):

| Way | Result |
|---|---|
| `texImage2D` on the page from the placeholder canvas (the one `transferControlToOffscreen` came from), 2D context in the worker | works: 1.1 ms median at 1280 by 720, with a 1-pixel read to wait for the GPU |
| The same, WebGPU in the worker | the page hung on the upload and the tab died |
| `createImageBitmap(canvas)` in the worker after each frame, transferred, then `texImage2D` on the page | works: 0.2 ms median in the worker (1.7 ms at worst), under 0.1 ms for the upload's call on the page; 120 frames, the colour moving |

The room takes the third. The whole frame's cost with the game on the tube
is not measured.
