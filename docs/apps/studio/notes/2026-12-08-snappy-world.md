# Snappy World: reading every frame, no ack waits

Dated 2026-12-08. Design of the World's picture path and how to measure it.
Design page: [game-view.md](../game-view.md#frames).

## Findings

| Cause | Effect |
|---|---|
| Shared-surface slots were released after 1 s when no GPU submit released them | Headless Studio held both slots; the game skipped frames (1 fps read, 29 dropped) |
| Frames were taken only while the pane's UI was built | A frame without a UI turn went unread; after 1 s the game stopped copying |
| Camera calls queued one after another, each waiting its reply | Poses piled up behind a slow answer; the game drew old poses |

## Design (`crates/apps/studio/src`)

- `play/picture.rs`: `Picture::show(now)` is said by the pane each frame;
  `Picture::pump(now)` (called by `about_to_wait` in `main.rs`) takes the
  newest frame every turn for 500 ms after the last `show`. The overdue
  release of a held surface slot is 100 ms.
- `play/link.rs`: `Link::call_latest` keeps one waiting call per method and
  purpose; the camera uses it (`play/camera.rs`), so the game gets the
  newest pose, sent once per Studio frame, with no ack wait. Input
  (`input.pad`, one send per game tick when changed) already queued with no
  wait; coalescing it would lose key edges and mouse motion, so it is not.
- Pacing: the surface asks for one frame of latency
  (`desired_maximum_frame_latency: 1`), and the frame is taken after the
  vsync wake of `get_current_texture`, then shown at the next vsync.
- Redraw follows the game's frames: with the picture shown, each new
  frame `pump` takes wakes a draw, and the loop looks again every 4 ms
  while idle. The window idles (`perf::TICK`) only while no new frame
  comes in. `Picture::at_rest` (no send and no tick change for 1 s) is
  reported by `view.stats` but does not slow the redraw: the game's
  picture moves on its own (water, clouds, the clock, the bake swap).

## Measure with `view.stats`

`render_view` gives:

| Field | Meaning |
|---|---|
| `game_fps` | Frames a second the game presented (rise of its present count) over 1 s |
| `read_fps` (also `fps`) | Frames a second Studio took over 1 s |
| `dropped` | Frames the game published that Studio never took |
| `input_to_photon_ms` | From the newest camera or input send to the first frame taken after the one in flight; an estimate to the take, not to the display |
| `at_rest` | No camera or input send and no game tick change for 1 s |

Move the World camera, then read
`view.stats` a few times: `read_fps` should match `game_fps`, `dropped`
stay near 0, and `input_to_photon_ms` stay near two game frames.
