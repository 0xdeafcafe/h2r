# VR render thread: where its time goes (2026-12-05)

Question: with a headset pose the game drops from about 19.5 fps to 15 to 16.5, and the render thread takes about 43 ms a frame. Where does the render thread's time go, and is it what holds the frame rate?

Source: three macOS `sample` runs of the player's `h2 vr` session (1 ms interval, about 1.1 s each, threads `guest`, `render`, `main` and `dsound-output`), kept outside the repo as `ab-pose.txt`, `ab-nopose.txt` and `ab2-nopose.txt`. The build predates `62d4dd7f2b` (the overlay's buffer reuse) on master; base for this note `22fb742f4e`. Samples are counted with a call-tree script (`/tmp/h2vrperf/st.py`, not in the repo): a function's samples include its callees, counted once per stack.

| Run | Render path | Render busy | Render idle (mailbox wait) | Guest busy |
|---|---|---|---|---|
| `ab-pose` | `walk_eyes` with the headset pose | 708 of 1090 | 382 | about 95% |
| `ab-nopose` | `walk_eyes` without a pose | 623 of 1032 | 409 | about 96% |
| `ab2-nopose` | flat `frame_graph::walk` | 288 of 1060 | 755 | about 96% |

At the session's frame rates (16 and 19.5 fps) a sample is about a millisecond, so the render thread's draw is about 44 ms a frame with the pose and 32 ms without.

## Ranking (`ab-pose`, render thread, samples)

| # | Where | Samples | Notes |
|---|---|---|---|
| 1 | wgpu's encode in `CommandEncoder::finish` (`Walk::submit`) | 275 | the passes recorded so far, encoded into Metal; 60 of it is `begin_encoding` making a Metal command buffer per pass run |
| 2 | stage recording (`Stepped::ops`, the multiview run's 20 apart) | 224 | the HUD overlay's `prepare_frame` 72 (a buffer and a bind group per draw, per eye), ribbons 30, the layers' `world_run` 25 |
| 3 | waits on wgpu's device locks | 177 | snatch lock read 116, write 30, mutex 31; 144 of the render thread's samples are `thread_yield` inside these waits. 85 of them are in `Queue::submit` (63 behind the window's present, 22 on `command_indices`) |
| 4 | `Queue::submit`, the rest | 47 | allocation, `maintain`, the Metal commit |
| 5 | buffers made per draw (`create_buffer_init`, across 2 and 3) | 105 | overlay 52, ribbons 24, glamour 7, flares 5 |
| 6 | `Renderer::present` | 22 | the window's blit and the frame sink |

The main thread spends 623 samples waiting for a drawable and 262 waiting to take the snatch lock for writing in `Queue::present` (`wait_for_readers`): it waits out the render thread's encoder finishes, and while it waits the render thread's next submit waits behind it.

The pose costs the render thread 85 samples a second over `ab-nopose`: the overlay +28, `Queue::submit` +31, `begin_encoding` +23 and `create_buffer_init` +26.

## What holds the frame rate

The guest thread is about 95% busy in all three runs, the render thread is idle 35% of the time waiting for the next frame, so the guest, not the render thread, sets the frame rate here. Of the guest's samples, 108 (pose) to 141 (no pose) wait on the guest memory mutex (`ffi::memory::Memory::lock`), which `dsound-output` takes for its mix (`Hle::render_leased_job`, `route_voice`); `dsound-output` also spends 272 samples in `audio::output::probe_default` asking CoreAudio for its devices. Neither is a render-thread cost.

## Changes on this branch

| Change | Aim | Where |
|---|---|---|
| the device's turn around the render thread's finish and submit and the window's present | rank 3: the present comes in between submits, not during a finish | `gfx::turn` ([graphics.md](../../../platform/gfx/graphics.md), "The device's turn") |
| one uniform and one vertex buffer per ribbon stage record | rank 5: 3 buffers a record instead of 2 per item plus 1 | `frame_graph::ribbons::Pack` |
| already on master, after the samples | rank 2 and 5: the overlay reuses buffers and bind groups by content | `ui_gpu::reuse` (`62d4dd7f2b`, `137d50d9f2`) |

Not changed: rank 1 is wgpu's own encode, one Metal command buffer per pass run; fewer passes, not this layer, would shrink it.

## The display-rate loop in VR

`render.stats`' `display_rate.rate_hz` is 0 in VR because the VR data directory's Frame Rate row is 30 (`Rate::Off`). It stays off ([vr-head-look.md](../vr-head-look.md), "The display rate"): at these frame rates it would draw nothing, and the frames it draws would not reach the headset.

## What a live measurement settles

- The turn's effect: the render thread's `lock_shared_slow` and `thread_yield` samples, and the main thread's `wait_for_readers`, in a `sample` of the same session.
- The draw's cost after the overlay reuse and the ribbon pack: `render.stats`' frame times with the pose.
