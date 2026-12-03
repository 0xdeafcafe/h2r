# Eye stream latency: the sidecar's frame delay (2026-12-03)

Question: the headset shows pictures whose pose is 400 to 550 ms old at display, with the game at 15 to 25 fps. How many frames does the sidecar (`ffmpeg`, `h264_videotoolbox`) hold between its stdin and its stdout, and which options remove them?

Base: `vr-camera` at 2ef0f578b7. Machine: Apple Silicon Mac, ffmpeg 9.0.1 (Homebrew), under heavy load from other sessions (load average 56 to 79 during the runs, one of them a live game with its own sidecar), so absolute times are pessimistic; the comparisons are the result.

## Method

`$TMPDIR/lat/bin/bench.py` (not in the repo; about 40 lines of Python): 16 distinct `testsrc2` frames at 3360x1760 RGBA (two 1680x1760 eyes, the immersive stream's size for a 1680x1760 headset extent) looped from memory, written to the sidecar's stdin at a fixed rate with `perf_counter` stamps, while a reader thread stamps the arrival of every access-unit delimiter (`00 00 00 01 09`, the `h264_metadata=aud=insert` the sidecar adds) on stdout. The k-th delimiter is frame k's first byte. Everything else is the sidecar's real command line (`immersive_args`): `-vf format=nv12 -c:v h264_videotoolbox -bf 0 -g 72 -b:v 40M -profile:v high -bsf:v h264_metadata=aud=insert -fps_mode passthrough -flush_packets 1 -f h264 pipe:1`, plus the option under test. "Latency" is the start of the frame's write to its first byte out; "ahead" is how many later frames had been written by then.

## Frame delay by option (20 fps feed, 40 to 60 frames, median)

| Options (on top of the base line) | Latency | Frames ahead |
|---|---|---|
| `-realtime 0` (the profile before this note) | 213 to 268 ms | 4 to 5 |
| `-realtime 1` | 212 ms | 4 |
| `-realtime 1 -prio_speed 1` | 214 ms | 4 |
| `-realtime 1 -max_ref_frames 1 -power_efficient 0` | 196 ms | 3 |
| `-realtime 0 -flags +low_delay` | 27 to 36 ms | 0 to 1 |
| `-realtime 1 -flags +low_delay` | 42 ms | 1 |
| `-realtime 1 -prio_speed 1 -flags +low_delay` | 41 ms | 1 |
| `-realtime 0 -flags +low_delay -max_ref_frames 1` | 39 to 85 ms | 0 to 1.5 |

The base line holds about four frames, whatever the encoder's own realtime and speed hints say: the last frames of a run only came out when stdin closed (the 1.1 s p95 in the raw runs is those). Across feed rates, base `-realtime 0`: 10 fps 212 ms (2 frames), 30 fps 249 ms (7), 40 fps 163 to 242 ms (6 to 9); with `-flags +low_delay`: 10 fps 29 ms, 30 fps 43 ms, 40 fps 38 ms. The first unit comes later with low delay (550 to 950 ms against 240 to 340 ms: the session start), which a connecting client pays once.

`-flags +low_delay` is the option. It does not cost throughput: an unpaced 96-frame feed ran at 43.4 fps with it and 43.1 and 44.1 without (both limited by the loaded machine and the feeder, not by the flag), 46.3 with `-max_ref_frames 1` added.

## The SPS

VideoToolbox's SPS says `max_num_ref_frames` 5 and `max_dec_frame_buffering` 5 (`num_reorder_frames` is 0). A device decoder may size its output delay by the buffering, not the reorder count. `-max_ref_frames 1` makes both 1 (`-bsf trace_headers` shows it), at no measurable latency cost on the encoder side; the decoder's side is the Quest's to confirm.

## What is not in these numbers

- The unit's end: the sidecar's units are cut at the next frame's delimiter, so a unit leaves `read_units` one frame interval after its first byte; the bench stamps the first byte, the game used to wait for the next delimiter and now releases a unit when its slice is in and the pipe has been quiet for 1 ms (`head_eyes::read_units`).
- The sidecar's stdin: a 3360x1760 RGBA frame is 23.7 MB; the write itself is part of every figure above (about 5 to 10 ms of it).
- The game's own stages (draw latch, readback, ring, socket) and the headset's (adb reverse, splitter, MediaCodec, swapchain): the game's are logged per frame once a second (`head eyes: latency`, `vr-head-look.md`, "Latency"), the app's by `xr.c`'s existing line. A run on the headset with the new build is what the end-to-end figure needs; none was possible in this lane.

## Not adopted

| Option | Why |
|---|---|
| `-realtime 1` | no latency change; sustained 55 fps against 72 at 3840x1920 in [the encoder bench](2026-12-02-immersive-encoder-bench.md) |
| `-prio_speed 1` | no change on the base line or with low delay |
| `-fflags nobuffer` | not measured: the sidecar's comment records that it drops a frame, and the render records line up with the units one to one |
