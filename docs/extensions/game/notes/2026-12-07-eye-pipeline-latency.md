# Eye pipeline latency: pose to encoder input (2026-12-07)

Question: the owner finds the headset "noticeably a bit laggy". Between the pose's arrival and the encoder's input, which stages can be cut without touching the draw's or the encoder's own cost, and by how much?

Base: master at `2f779e398b`. Method: reading the code and the measured stages of the [frame budget note](2026-12-04-vr-frame-budget.md) (p50 from the pose: drawn 4, gpu_done and mapped 35, fed 36, encoded 68, sent 68 ms) and the [render thread note](2026-12-05-vr-render-thread.md). Nothing below was measured after the change: no game or headset run was possible in this lane. The figures are estimates; the check is `vr.stream.status` `timing` before and after (and `H2_VR_EYE_READBACK=1` for the readback half of an A/B).

## The path before

```
pose post ─► latch at draw start ─► blend, cameras ─► eye walk (record + submit)
          ─► window present: acquire drawable, blit eyes to the mirror, submit
          ─► compose eyes, NV12 pass, copy to staging ─► map (worker poll)
          ─► row copy into the CVPixelBuffer ─► answer thread ─► encoder inbox ─► VT
```

## Changes and expected savings

| Change | Where | What it removes from pose to encoder input | Expected p50 saving |
|---|---|---|---|
| Late latch | `immersive::relatch`, `Renderer::draw` | the CPU time between the draw's start and the eye walk (a display frame's scene blend, the camera set-up); the pose used is that much newer. The latch's mode stays the first latch's; a sample of another extent, encoded eye, generation or overscan waits for the next draw | 0 to 2 ms (more on blended frames); the `draw` stage does not shrink, since the pose's age at the latch is set by the post rate |
| Eyes first | `FrameOwner::swap`, `FrameOwner::read_eyes` | the window present's drawable acquire (it can wait for a free drawable, up to a display interval) and the mirror's blit, which sat before the compose and NV12 pass on the CPU and on the GPU queue | 1 to 8 ms (the acquire's wait varies with the window's display) |
| Zero copy | `gfx::surface`, `Nv12Pass::convert_into`, `PipelinedReader::start_surface`, `head_eyes::Landing` | the 21 MB staging copy on the GPU (replaced by a copy into the IOSurface planes), the map callback and the worker's poll for it, and the CPU row copy into the pool buffer on the readback worker | 1 to 3 ms (the 12-04 session's `mapped` to `fed` was about 1 ms on an idle encoder; more under load) |
| Thread priority | `background::raise_current` on `gfx-readback`, `gfx-readback-answer`, `head-eyes-encode`, `head-eyes-read`, `head-pose-serve` | descheduling of the hand-off threads on a loaded machine (the guest thread is about 95% busy) | little at p50; the p95 of `copy` and `encode_queue` |
| Stage stamps | `immersive::note_eyes_submitted`, `head_eyes::latency` | nothing; adds `record` (latch to eyes submitted), `encoder_in` and `zero_copy_frames` so every stage is seen | 0 |

Total expected: about 3 to 13 ms off pose to encoder input at p50, against about 36 ms before. The two large stages are untouched: the GPU's draw of the eyes (about 31 ms at VR Resolution 125, scale 1.4) and the encode (about 32 ms, one frame inside the encoder). Those are other lanes' (foveated inset draw, sliced encode).

## What a live run settles

- `timing.zero_copy_frames` equal to `timing.frames`: the route is taken. A `head eyes: zero-copy NV12 off (...)` log line names why it is not.
- `timing.readback` near 0 and `timing.copy` under 1 ms with zero copy; the same session with `H2_VR_EYE_READBACK=1` gives the readback's figures.
- `timing.record` (render thread recording the eyes) and `timing.gpu` (the GPU's part) apart, which the old `gpu` stage mixed.
- `timing.draw` against the old 4 ms, and `total` against the old 68 ms.

## Risks

- The IOSurface textures are made per frame through wgpu's Metal HAL (`Device::texture_from_raw`, `create_texture_from_hal`); a driver that refuses them turns the route off for the process.
- The pool's buffers must be IOSurface-backed `'420v'` NV12 or, for the Main10 session (`stream.ten_bit`, the default), `'x420'` P010 (`vt::Picture::io_surface` checks the format against the session's depth). P010's planes are wrapped as `R16Uint`/`RG16Uint` (the copy moves the pass's u16 samples as bytes, so wgpu's 16-bit norm feature is not needed). A buffer of another format declines the route and the readback takes the frame.
- The relatch's pose is newer than the one the game's gather used for the cull; the cull margin (`cull.latency_ms`) covers the head's turn over the extra time, as it did for the draw-start latch.
