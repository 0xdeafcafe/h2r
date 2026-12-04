# Immersive VR hardware encode bench (2026-12-02)

Question: can the sidecar's ffmpeg encode the immersive eye frame (both eyes side by side) at 72 fps with VideoToolbox, and do frames keep coming (the in-process VideoToolbox encoder once encoded only the first frame, see `crates/extensions/game-vr/src/head_eyes.rs`).

Setup: Apple Silicon Mac, ffmpeg from Homebrew, `-c:v {h264,hevc}_videotoolbox -realtime 1 -bf 0 -b:v 40M -g 72`, raw `testsrc2` frames read from a file (`-stream_loop`, 720 frames, `-r 72`), so the source costs nothing. Reproduce: generate `testsrc2` raw frames in `nv12` and `rgba`, loop them into ffmpeg as above; the paced latency run is a 72 fps writer into `pipe:` with `-flush_packets 1`, timing when bytes come out.

## Sustained throughput (720 frames, 72 fps target)

| Frame | Codec | NV12 in | RGBA in (ffmpeg converts) |
|---|---|---|---|
| 3840x1920 (2 x 1920) | h264 | 59 fps | 59 fps |
| 3840x1920 | hevc | 95 fps | 90 fps |
| 2880x1440 (2 x 1440) | h264 | 97 fps | 97 fps |
| 2880x1440 | hevc | 153 fps | 153 fps |

With `-realtime 1`, h264 at 3840x1920 does not reach 72 fps; hevc at 3840x1920 and either codec at 2 x 1440 do. With `-realtime 0` (still `-bf 0`, no lookahead) every case clears 72 fps:

| Frame | h264 `-realtime 0` | hevc `-realtime 0` |
|---|---|---|
| 3840x1920 | 107 fps | 103 fps |
| 2880x1440 | 181 fps | 170 fps |

The paced pipe run at 3840x1920 h264 sustains 72 fps with `-realtime 0` (144 frames in 2.02 s) and falls to about 55 fps with `-realtime 1` (2.59 s). The immersive profile therefore uses `-realtime 0`. RGBA input costs nothing measurable over NV12 here (ffmpeg's swscale on a looped file keeps up at these rates; the conversion cost is in the sidecar, so convert on the GPU before the pipe when the readback is the limit).

## Output check

All 8 runs (720 frames each) decode with `ffprobe -count_frames`: 720 frames out of 720 in, h264 High / hevc Main, so frames keep coming past the first.

## Latency (paced 72 fps, pipe in, `-bf 0 -realtime 1`)

Approximate: median write-to-first-new-bytes 6 to 12 ms, p95 32 to 44 ms; first output 205 to 340 ms after the first frame (encoder start). The static source gives tiny packets, so treat this as an upper-level check that nothing is held back (no lookahead), not a codec latency figure. Real per-frame latency is measured in the sidecar with the render record's frame id.

## Consequence

The immersive profile used hardware H.264 with `-realtime 0 -bf 0`; the HEVC section below is what it uses now. Quest decode support for the chosen codec is a separate check.

## HEVC at 150 Mbit/s (2026-12-03)

Question: which eye size does the immersive stream's `hevc_videotoolbox` encode hold at 72 fps, and where is the next limit.

Setup: M1 Max, ffmpeg 9.0.1, the real sidecar arguments (`head_eyes::encoder::immersive_args`: `scale=...,format=nv12`, `hevc_videotoolbox -realtime 0 -flags +low_delay -bf 0 -max_ref_frames 1 -g 72 -b:v 150M -profile:v main`, the `hevc_metadata` bsf, `-fps_mode passthrough -flush_packets 1 -f hevc`). Input: 36 raw RGBA `testsrc2` frames looped ten times with `-stream_loop` (360 frames), two eyes side by side. Time is wall time for the whole run. The machine was loaded the whole time (load average 21 to 25: a running game at about 200 percent CPU, Meta Quest Virtual Display, Ghidra), so every figure is a lower bound; a calibration run (3840x1920 hevc 40M, NV12 in, the first section's case) gave 54.7 fps against 103 quiet, about 0.53 of it.

| Frame (two eyes) | Per eye | Loaded fps | Output Mbps | Loaded fps / 0.53 |
|---|---|---|---|---|
| 4096x2304 | 2048x2304 | 34.5 to 35.7 | 144 | about 65 to 67 |
| 4128x2208 | 2064x2208 (the headset's recommended) | 33.6 to 36.2 | 157 | about 63 to 68 |
| 4608x2560 | 2304x2560 | 28.0 to 28.7 | 157 | about 53 |
| 5120x2816 | 2560x2816 | 23.5 to 23.9 | 157 | about 44 |

Same-load comparison at 4096x2304, 60M, NV12 in, null output: `h264_videotoolbox` 41.4 fps, `hevc_videotoolbox` 33.9 fps. The encode rate does not move with the bitrate (NV12 in, 4096x2304: 38.2 fps at 40M, 37.3 at 100M, 38.7 at 150M), and RGBA in with swscale costs about 10 percent over NV12 in. The output is Main profile, level 6.2 (VideoToolbox picks it; ffmpeg has no tier option for it), BT.709 limited range with the sRGB transfer in the VUI, 150 Mbit/s targets coming out at 144 to 157 Mbit/s on this high-detail source.

Pipe: feeding a 4096x2304 RGBA frame (37.7 MB) through a pipe to `ffmpeg -f null` runs at 47 fps from `cat` and 64 fps from one `write` a frame (`python3`), with nothing else in the path; the file-fed runs above skip it. At 72 fps a 4096x2304 RGBA frame is 2.7 GB/s, past what the pipe moved here, so the RGBA pipe into the sidecar is a limit of its own at these sizes, ahead of the encoder on a quiet machine.

Consequence: on this loaded machine none of the sizes holds 72 fps; scaled by the calibration ratio only 4096x2304 and the headset's own 4128x2208 come close (about 65), and 4608x2560 and above do not. `EYE_CAP` is 2064x2304 (4128x2304 at most, 9.5 million pixels, the 4096x2304 class). A quiet-machine run (`h2 lab` on the laptop, the same script) should confirm it, and is the way to find whether the cap can grow; the sidecar's pipe carries NV12 converted on the GPU (`gfx::nv12`), 1.0 GB/s for a 4128x2304 frame at 72 fps against the 2.7 GB/s RGBA needed, so the encoder is the limit for anything larger. Not tried: Main10 (10-bit), which the decoder takes and VideoToolbox encodes.
