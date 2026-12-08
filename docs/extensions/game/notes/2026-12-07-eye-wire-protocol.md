# Eye wire: our own protocol for the Quest eye stream (2026-12-07)

Design record for `h2-eye-wire/1`, the binary protocol between the game's VideoToolbox HEVC encoder (Apple Silicon, M1 Max) and the Quest 3 app's MediaCodec decoder. It replaces chunked HTTP `GET /eyes?profile=immersive&feedback=1` with acks riding on `POST /pose`. The design page is [vr-head-look.md, "The eye wire"](../vr-head-look.md#the-eye-wire); this note keeps the reasoning and the evidence. Base: master at 2f779e398b. Nothing here was measured on the headset (the lane ran no game and no Quest build); the expected gains are estimates from the code paths, to be checked against the `vr.stream.status` `perf.wire` block.

## What the old path cost

| Cost | Where | Size |
|---|---|---|
| Key unit every second | `hevc_units::KEY_INTERVAL` 72 at 72 fps | a 1 to 2 MB burst at 150 Mbit/s: 30 to 60 ms of USB at the link's rate, a visible hitch each second |
| Rate change restarts the encoder | `send_feedback_eyes` → `restart_immersive` (new epoch, new session) | a key burst on every step, and the window drained first |
| Acks ride on the next pose post | `eyes_ack` in `POST /pose` | the ack waits for the 2 ms pose loop and the HTTP round trip; it is a receipt, not a decode |
| Splitter on the headset | `stream.c` `feed_units` | a full copy of every unit into a held buffer, a scan for start codes, a malloc a chunk |
| No clock | none | transport time and pose-to-photon were estimates (`stream_perf::pose_to_photon`) |
| Lost frames | ring key-jump (`BACKLOG` 6) | the stream waits for the next key (up to a second) |

## Evidence

| Question | Source | Finding |
|---|---|---|
| Can VideoToolbox slice an HEVC frame? | macOS SDK `VTCompressionProperties.h` | Only `kVTCompressionPropertyKey_MaxH264SliceBytes` exists; there is no HEVC slice or slice-count property. The output callback delivers one whole `CMSampleBuffer` a frame. |
| Intra refresh? | same header | No intra-refresh property. |
| Loss recovery without an IDR? | same header, `kVTCompressionPropertyKey_EnableLTR` (macOS 12) | Long-term references: each LTR frame carries `kVTSampleAttachmentKey_RequireLTRAcknowledgementToken`; the client returns tokens through `kVTEncodeFrameOptionKey_AcknowledgedLTRTokens`; `kVTEncodeFrameOptionKey_ForceLTRRefresh` encodes a P frame from an acknowledged LTR, "or an IDR if no LTR frames have been acknowledged". |
| GOP under low latency | same header, `kVTVideoEncoderSpecification_EnableLowLatencyRateControl` | "Infinite GOP (all P frames following the beginning IDR)", no reordering, no lookahead. Our `MaxKeyFrameInterval` 72 overrode it. |
| Live bitrate | same header | `AverageBitRate` is read/write on a live session; no restart needed. |
| MediaCodec low latency | Android `MediaFormat.KEY_LOW_LATENCY` (API 30); ALVR `alvr/session/src/settings.rs` (MIT), `mediacodec_extra_options` | ALVR sets `operating-rate` `i32::MAX`, `priority` 0, `vendor.qti-ext-dec-low-latency.enable` 1; it leaves `low-latency` off for API 29 devices. The Quest 3 is API 32+, so we keep `low-latency` 1 as well. |
| Partial frames into MediaCodec | Android `MediaCodec.BUFFER_FLAG_PARTIAL_FRAME` (API 26) | Allowed, but the docs promise no early decode; ALVR queues whole frames. Since VideoToolbox gives no slices, there is nothing to decode early. |
| Loss handling | ALVR `alvr/packets/src/lib.rs` (`ClientControlPacket::RequestIdr`), settings `avoid_video_glitching`, `max_queued_server_video_frames` ("The server discards video packets if it can't push them to the network. This could happen on TCP. A IDR frame is requested in this case."), `minimum_idr_interval_ms` 100 | Drop on the server when the socket backs up, then ask the encoder to recover; the client drops until a decodable frame and asks too; recoveries are rate-limited. |
| Rate control inputs | ALVR `BitrateMode::Adaptive`: `max_network_latency_ms` (8), `decoder_latency_limiter` (30 ms, 90 frames, ×0.99), `encoder_latency_limiter` | Network latency and decoder latency both cap the rate. |
| Latency without a shared clock | ALVR `ClientStatistics` (`target_timestamp` identifies the frame) | The pose's own timestamp rides the frame. Ours already does (`render_record.time_ns`, the pose's `XrTime`), so pose-to-photon is measured on the headset's clock alone; the shared clock is needed only to split transport from the Mac's stages. |

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Transport | TCP over `adb reverse tcp:8771` (owner). The socket opens as `GET /eyes/wire` with `upgrade: h2-eye-wire/1`, answered `101`. After that, messages only, both ways. | One port, one listener. A LAN or USB-accessory transport starts at the messages and skips the upgrade: nothing in the framing names HTTP or TCP. |
| Framing | 8-byte header (kind, flags, length) and a payload, little-endian. | No chunk-size lines to parse, no splitter, feedback on the same socket. |
| Per-frame header | `FRAME`: seq, frame id, pose id, epoch, flags (key, refresh, LTR, HUD), slice count, unit bytes, the Mac's pose-received, encoded and sent times, the LTR token, then the render record's body. | The record leaves the bitstream: no SEI to insert, find, un-emulate or strip on the headset. |
| Slices | `SLICE` messages carry byte ranges of the access unit, at most 64 KiB, in order. A slice is NAL-aligned when the encoder makes several slice NALs (VideoToolbox HEVC makes one). | The app dequeues the decoder's input buffer at `FRAME` and copies each slice straight into it as it arrives: no held buffer, no second copy. Pings interleave between frames for the clock. `BUFFER_FLAG_PARTIAL_FRAME` stays off (no early decode to gain). |
| Key bursts | No periodic key: `MaxKeyFrameInterval` 0 (the encoder's choice: an infinite GOP under low-latency rate control). Keys only when a client joins or a recovery needs one. | Removes the once-a-second 1 to 2 MB burst. |
| Loss recovery | LTR on: the app reports each decoded frame (`DONE`), the Mac returns the tokens of decoded LTR frames to the encoder, and a recovery is `ForceLTRRefresh` (a P-sized frame). Where the session refuses `EnableLTR`, a recovery is a key (`ForceKeyFrame`), logged once. At most one recovery in flight, at most one key per 100 ms (ALVR's `minimum_idr_interval_ms`). | The only IDR-free recovery VideoToolbox offers. |
| Stale frames | Inbox: newest wins (as before). Mac send queue: with three or more frames waiting, drop them all and ask for a recovery; any frame after a gap that is not a key or refresh is dropped. App: a frame that finds no free decoder input buffer is dropped (`DONE` outcome `busy`), the app sends `RECOVER` and drops deltas until a key or refresh. GL thread: only the newest decoded picture is rendered (as before; the others are `DONE` outcome `stale`). | A drop never shows corruption, and recovery costs one P frame with LTR. |
| Flow | At most two frames on the wire without a `RECEIVED` (was three). | One frame on the link and one behind it is the least that keeps the link busy. |
| Bitrate | In place (`AverageBitRate` on the live session; the sidecar still restarts). ×0.85 when a delta's one-way time passes 1.5 frame intervals (21 ms) or the app's decode passes 0.8 of one (11 ms) for 18 frames in a row (quarter second); +5 % per second of calm, up to the configured rate; floor 20 Mbit/s. | No key bursts or drained windows for a rate step, so it can react within a quarter second instead of three. |
| Clock | The Mac sends `PING` every 250 ms; the app answers `PONG` with its receive and send times (`CLOCK_MONOTONIC`). Offset and round trip as NTP computes them, keeping the sample with the least round trip of the last 16. | adb's USB hop has a few-ms round trip with spikes; the min-RTT sample bounds the offset error by half its round trip. |
| Status | `vr.stream.status` `perf.wire`: clock offset and round trip, one-way time, the app's decode, queue, display, measured pose-to-photon, drops by stage, recoveries, keys asked, LTR on. `perf.transport.pose_to_photon_ms` takes the measured figure when the wire has one. | Real numbers instead of the estimate. |
| 10-bit | `HELLO` carries the bit depth (8 today) and the app's `HELLO` a Main10 decode capability bit. | The 10-bit lane sets the session's profile and the depth; the framing does not change. |
| Old path | `GET /eyes` stays for the browser preview (H.264) and `questsim` (`/eyes?profile=immersive`, SEI-stamped). `?feedback=1`, its ticket and `eyes_ack` in `/pose` are deleted. | The preview page needs `/eyes`; nothing else needs the feedback variant. |

## Expected gain (estimates, to be checked in the headset)

| Change | Estimate |
|---|---|
| No key burst a second | removes a 30 to 60 ms stall every 72 frames; the interval p99 should fall to near p50 |
| Rate steps without restarts | no key burst and no drained window per step |
| Recovery by LTR refresh | a lost frame costs one P frame (tens of KB), not a wait for the next key |
| Feedback on the socket | the ack no longer waits for the pose loop: 2 to 5 ms sooner, and the window of two frees a frame slot earlier |
| No splitter | one copy and one scan fewer per frame on the headset: about 1 ms at 300 KB |
| Window of two | one frame less queued when the link is slow: up to 14 ms |

Total: a few ms in the steady state, and the end of the one-second hitch and the multi-hundred-ms recoveries. Pose-to-photon in steady state stays dominated by the draw, the encode (about 30 ms at the stream's size) and the decode.

## Reproduce

Run the game with `H2_HEAD_POSE=8771 H2_HEAD_POSE_ADB=1`, open the app, and read `vr.stream.status` (`perf.wire`, `perf.frames.interval_p99_minus_p50_ms`, `perf.encoding.keyframes`) and the app's `wire:` and `codec: 1 s` lines (`adb logcat -s h2quest`).
