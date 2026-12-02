# Immersive VR hardware encode bench (2026-12-02)

Question: can the sidecar's ffmpeg encode the immersive eye frame (both eyes side by side) at 72 fps with VideoToolbox, and do frames keep coming (the in-process VideoToolbox encoder once encoded only the first frame, see `crates/extensions/game/src/head_eyes.rs`).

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

The immersive profile uses hardware H.264 with `-realtime 0 -bf 0`. Quest decode support for the chosen codec is a separate check.
