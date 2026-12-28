# Studio frame timing (`studio.perf`)

Status: Built.
Code: `crates/apps/studio/src/perf.rs` (`Recorder`, `span`, `Redraw`), `crates/apps/studio/src/api/perf.rs`. Tests: `crates/apps/studio/src/perf.rs`, `crates/apps/studio/src/api/tests/perf_tests.rs`.
Switch: `H2_STUDIO_REDRAW` (unset: on demand), listed in [switches.md](../../../runtime/switches.md).

The window times every frame and the named stages inside it, keeps the
last 240, and sums them for `studio.perf`. The game's own frames are the
[Profiler](../design/profiler.md)'s. It also
decides when the window draws at all: at full rate while the user works or
something moves, otherwise ten frames a second. A window whose surface gives
no frame because it is covered, minimized or on another Space tries one
every 100 ms (`Win::covered`, `COVERED_RETRY` in `main.rs`) until it is
shown again; a shown game picture is still taken every 4 ms meanwhile. A `studio.perf` read then has no drawn frames to time.

## Calling it

```
h2 studio studio.perf '{"reset":true}'   # read, then start a fresh window
# ... do the thing being measured ...
h2 studio studio.perf '{"top":10}'
```

| Param | Default | |
|---|---|---|
| `frames` | every frame kept (240) | sum the last n frames only |
| `top` | 10 | stages listed, 1 to 64 |
| `reset` | false | answer, then forget the frames |

| Result | |
|---|---|
| `frames` | frames summed |
| `frame_ms` | `mean`, `p50`, `p95`, `max`: redraw start to present |
| `fps` | from the gaps between frame starts; an idle window reads 10 |
| `allocations` | `mean` and `max` heap allocations a frame; `null` with no counting allocator (tests) |
| `top` | `[{stage, mean_ms, max_ms, frames}]`, costliest first; `mean_ms` is over every frame summed |
| `redraw` | `mode` (`on-demand` or `continuous`), `drawn` since start, `skipped` idle turns, `reason` the last frame was drawn |

Stages are inclusive spans (`perf::span`): a nested span's time is in its
parent's too.

| Stage | What |
|---|---|
| `ui.frame` | the whole UI build (`Studio::frame`) |
| `ui.<panel>` | one panel: `ui.browser`, `ui.outliner`, `ui.viewport`, `ui.inspector`, `ui.log`, `ui.game`, ... |
| `viewport.render`, `viewport.live`, `viewport.labels` | the 3D view's render, the game's mirrored scene, the labels and overlays |
| `play.sync` | the game link's update |
| `poll.*` | the background polls (jobs, conversions, outside saves) |
| `io.package_set` | a read of the package set from disk on the window's thread (`app::package_set`). An action reads none: the package thread does |
| `gpu.acquire`, `gpu.render`, `gpu.present` | the surface texture (includes the vsync wait, and waits for as long as the two frames before it are not shown yet), Dear ImGui's draw, the present |
| `ui.spark`, `ui.spark.float` | Guilty Spark in a whole frame, and the times between two frames in which only he is drawn |
| `agent.pump` | agent calls answered between frames, counted in the next frame |
| `actions` | the frame's actions run |

## Redraw

The window draws on demand (`perf::Redraw`, `main.rs`):

| When | Frames |
|---|---|
| input, or an agent request | full rate for 600 ms after it |
| a key or mouse button held | full rate until released |
| a game on the link or started here, a sound playing, a camera glide, an animation playing, a workspace extraction | full rate (`perf::keep_drawing` for anything else that moves) |
| nothing | one every 100 ms, so polls land and the text cursor blinks. Between them [Guilty Spark](../spark.md#what-the-float-costs) alone is drawn over the last one, up to 30 times a second |

A queued agent request wakes the loop at once (`server::set_waker`).
`H2_STUDIO_REDRAW=continuous` draws every turn instead.

## `studio.threads`

CPU per thread name, as the game's [`host.threads`](../../../extensions/agent/agent-api-host.md#hostthreads)
gives it (`crates/apps/studio/src/api/perf.rs`, `Threads`; sampling in
`crates/extensions/agent-proto/src/host_threads.rs`). Studio answers calls
between frames, so the call never waits out a window: it keeps the previous
snapshot and answers the CPU since the previous call. The first call takes
the snapshot and answers `UNAVAILABLE`; so does a host that cannot list its
threads (neither macOS nor Linux). No params.

```
h2 studio studio.threads    # starts the window: UNAVAILABLE
# ... do the thing being measured ...
h2 studio studio.threads    # the CPU since that call
```

| Result | |
|---|---|
| `window_ms` | wall time since the previous call |
| `process_cpu_percent` | whole process over the window; 100 is one core |
| `threads` | `[{name, count, cpu_percent, cpu_ms}]` by thread name (`"(unnamed)"` for none), costliest first, rows under 0.1% left out |

## Related

- [agent-api.md](agent-api.md): the editor API.
- [game-view.md](../game-view.md): the Game panel, which draws at full rate while a game is on the link.
