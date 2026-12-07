# VR frame budget at 72 Hz (2026-12-04)

Correction (2026-12-07): the encoder does not run two frames in flight. That change was reverted in 9b7827c35e (flushing from a `vt-complete` thread stopped the encoder's output after about 3 s); `CompleteFrames` runs on the encoder thread, one frame inside, so the encode bound stays near 31 frames a second and the "2 in flight" rows below are not what runs. `stream.render_scale` is 1.4 again (2026-12-07); the "default 1" row is that day's history.

Question: why did the headset get about 20 pictures a second against a 72 Hz display, and what does each stage cost once frames overlap.

Measured in the player's session (`vr.stream.status` timing, p50, from the pose's arrival; VR Resolution 125, foveated at `RENDER_SCALE` 1.4, 3600x3750 drawn per eye): drawn 4 ms, gpu_done and mapped 35 ms, fed 36 ms, encoded 68 ms, sent 68 ms. Not reproduced here; the numbers below that are not that run are the model in `gfx::foveation` (`gpu_ms_at`), which is 2 ms fixed plus 1.07 ms per drawn megapixel, fitted to the one point.

## Cause

| Stage | Cost | Why | Where |
|---|---|---|---|
| Draw | 31 ms (drawn to gpu_done) | two eyes of 13.5 megapixels, 27 million drawn pixels in all, on one GPU queue | `head_pose_server::draw_sample` (`render_extent`), `Renderer::compose_eyes` |
| Readback | about 1 ms | map and row copy, 3 reads in flight, the render thread does not wait | `gfx::readback::PipelinedReader` |
| Encode | 32 ms (fed to encoded) | one frame inside the encoder: `VTCompressionSessionCompleteFrames` ran on the encoder thread right after each submit and blocked until that frame came out, so the next submit waited a whole encode | `head_eyes/vt.rs` `submit` |

The encoder thread's inbox keeps the newest frame, so while it was blocked, drawn frames were replaced rather than queued: about one in two reached the encoder. With the draw at 31 ms and the serialized encode at 32 ms, each stage alone allows about 31 frames a second and the pair, out of step, gave about 20.

## Changes

| Change | Effect |
|---|---|
| `CompleteFrames` on a `vt-complete` thread; up to 2 frames inside the session (`hevc_units::InFlight`) | the submit of frame N+1 starts while N encodes; the encode bound becomes latency / 2 if the hardware overlaps two frames |
| `stream.render_scale` in the VR tuning, default 1 (was the constant 1.4) | the draw is the encoded size: about 17 ms at VR Resolution 125 instead of 31 |

Not changed: VideoToolbox already had RealTime, no reordering and MaxFrameDelayCount 0 (`hevc_units::properties`); the sidecar path (off macOS, the preview) is untouched.

## Expected budget at 72 Hz (13.9 ms a frame)

| Stage | VR 125, scale 1 | VR 100, scale 1.1 | Fits 13.9 ms |
|---|---|---|---|
| Draw (model) | 16.9 ms | 13.9 ms | 100 only; 125 is 3 ms over (about 59 frames a second) |
| Readback | 1 to 2 ms, overlapped | same | yes |
| Encode, 2 in flight | about 30 ms latency, 15 ms a frame if two overlap | about 19 ms (fewer pixels), 10 ms a frame | 100 yes; 125 about 66 frames a second |
| Frames a second | about 59 if the encode overlaps, 31 if not | 72 | |
| Pose to sent | latch 4 + draw 17 + readback 2 + encode 30, about 53 ms | about 39 ms | against 68 before |

## What a live measurement settles

- The hardware's overlap: `vr.stream.status` frames a second with the encoder at 2 in flight, against 31 if VideoToolbox serializes (the in-flight depth and `InFlight::stalls` are not exported to the status yet).
- The draw's split between the per-pixel and fixed parts (2 ms assumed): drawn to gpu_done at scale 1 and at 1.4 on the same pose.
- Whether `vt-complete` flushes without costing the overlap (frames out in order; `head eyes: CompleteFrames failed` in the log would say otherwise).

Trade: scale 1 sends the eye unwarped. The centre's pixels per degree fall from 10.7 to 7.6 and the edge's rise from 17.5 to 50 (the table in "Foveated encoding"). The encoded size and the 150 Mbit/s are the same. `vr.tuning.set {tuning: {stream: {render_scale: 1.4}}}` brings the old look back live, at the old GPU time.
