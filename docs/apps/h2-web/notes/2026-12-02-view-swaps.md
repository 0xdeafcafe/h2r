# Switching views: what each swap waited on

Evidence for [web-room-tv.md](../web-room-tv.md), "Switching views".

## 2026-12-02: before the warm-up and the room's full stop

Measured on base `7a1f6ef67` (`bun run dev --live`, `/couch`, Chrome on a
MacBook, window 1489 x 970 CSS px at 2x, the game booted from the disc
image). Two ways: Chrome performance traces of each switch (main thread,
game worker and GPU process; the CPU profile for the long tasks), and a
page probe that hooks `Room.feed`, `cover`, `into`, `couch`, the worker's
`tube` and `size` requests and the class of `.land-game`, counts the
room's WebGL draw calls, and drives the switches with the view key and the
wheel. The GPU was shared with other pages for some runs; those rows say
so.

| Switch | Quiet GPU (median of 3) | Busy GPU | Waited on |
|---|---|---|---|
| full to TV | swap at once; the tube showed the picture from the last time it was watched for 36 ms | 150 to 500 ms of the stale picture | the first copy at 640 x 480: the game's resize and next frame, then the copy |
| TV to couch, couch to TV | no stall (frames 17 ms) | the room at 5 to 15 fps throughout | nothing of the switch's own; the GPU |
| TV to full | glide 1305 ms to the swap; no long frame untraced | a 400 to 440 ms frame as the glide starts; the glide 1.5 to 2.6 s | `flatten` making `Dashboard.sharp`'s target (4x MSAA at the window's size), whose `checkFramebufferStatus` (`fitTarget.ts`) waits for the GPU; after the swap the worker's first frame at the window's size (133 ms task against 60 to 90 ms) with the canvas already fading in |
| full to couch | as full to TV: 34 to 51 ms stale | 280 ms stale | as full to TV |
| couch to full | glide 1745 ms to the swap | 2.2 s, frames to 400 ms | as TV to full |
| the game full, the room hidden | 147 room draw calls a second (the room at a third of the frames) | | the 1/3-rate throttle |

The glide's spring takes `dt` capped at 0.1 s a frame, so at a few frames
a second it runs slower in wall time: the busy GPU's long glides are that.

Reproduce: the probe and the trace scripts are not kept in the repo; the
probe is a page script that wraps `window.h2rRoom` (exposed in dev) and
`Worker.prototype.postMessage`, as described above.
