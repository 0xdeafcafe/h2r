# MP4 video files

`crates/platform/video-file` writes local SDR MP4 files at 30 or 60 frames a second. The encoder reads tightly packed RGBA or BGRA pictures up to 3840 × 2160, including portrait rotation. An odd right or bottom edge is padded to the next even dimension. For pictures smaller than the Mac encoder’s raster minimum, the MP4 stores the intended playback size in its clean aperture.

Picture colour primaries, transfer and matrix are tagged Rec.709.

| Host | Encoder |
|---|---|
| macOS | AVFoundation writes H.264 or HEVC and AAC through the system encoders. |
| Other desktop systems | An `ffmpeg` on PATH writes H.264 with `libx264` or HEVC with `libx265`, with AAC when sound is enabled. |
| A browser | The crate mixes the sound and works the rate out; the page's own encoder writes the file ([a film's video](../../apps/studio-web/web-editor.md#a-films-video)). Built without the `encode` feature. |

Studio offers H.264 for all sizes and HEVC for 4K. On phones and in browsers, H.264 is the broadly supported choice. HEVC playback depends on the device and browser.

## Picture and sound clocks

The caller supplies one picture and the corresponding stereo float PCM together. At 48 kHz, each 30 fps picture has exactly 1,600 stereo sample frames. At 60 fps it has 800. Audio starts at the same time as picture and both clocks advance by integer ticks.

A silent interval in an enabled sound track gets zero-valued samples. Pass an empty slice when sound is disabled.

The mixer places clips by their start time, applies linear gain and fades, and lowers music with an attack and release around dialogue. A common gain across the whole stereo mix preserves balance and leaves headroom for AAC. Resolve media from the local project or disc before mixing.

The encoder stages the MP4 in the destination folder and publishes the completed file under the chosen name. Stop discards the staged file. An existing name is preserved, including one created while encoding.

## Studio export

`crates/apps/studio/src/app/film_render.rs` moves the film snapshot, draw request and sound plan to a worker. The scene adapter draws at the chosen dimensions and chooses prepared larger textures when requested. A subtitle returned by the adapter is drawn onto the exported picture. Square uses the short edge of Wide and Tall swaps the Wide edges.

The page polls for the latest reduced-size picture, the frame number and an estimate based on observed drawing and encoding speed. The finished list records each completed path and the file's actual byte count.

## Verification

Run the `video-file` library tests on macOS. AVFoundation reads back two-second moving pictures with stereo tone at 720p and 1080p in Wide and Tall. The minute-long case checks the sound and picture endpoints and odd-size padding. The throughput test prints encode and finalisation speed separately from test-picture generation.
