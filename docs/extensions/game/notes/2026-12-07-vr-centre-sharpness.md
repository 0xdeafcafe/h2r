# VR centre sharpness against draw cost (2026-12-07)

Chosen default (owner, interim): the "before this lane" row, scale 1.4, margin 12 degrees, `eye_cap` 2064x2304 (2580x2760 an eye at VR Resolution 125), centre 13.4 ppd at about 31 fps. The tuning bounds, the 1.8 scale clamp and the decoder frame limits stay as the sweep set them. The follow-up is a foveated render, an inset for the centre and a coarser periphery, which raises the centre without the draw growing by the square of the scale. The "chosen" row below is the sharpest the stock warp and the decoder allow, not the default.

Question: with a 20 degree overscan margin, which `stream.render_scale` and `stream.eye_cap` put the centre clearly above the old 13.4 pixels a degree (the owner's aim is 18 or more), and what does it cost.

Method: arithmetic, not a live run. Tangent span of a 110 degree eye widened by the margin (7.46 at 20 degrees); centre px/degree is the drawn width over the span times pi/180; edge (75 degrees) is the no-warp density times `1 + tan^2` times scale over the edge ratio 4. Draw ms is `gfx::foveation::gpu_ms_at`'s model (2 ms plus 1.07 ms per drawn megapixel, fitted to the 2026-12-04 session's 31 ms at 27 megapixels). Encode ms is 2.27 ms per megapixel of the pair, the live 31 frames a second at 5160x2760 (the serial encoder, [frame budget](2026-12-04-vr-frame-budget.md)); the [encoder bench](2026-12-02-immersive-encoder-bench.md) scales the same way. Frames a second is 1000 over the larger of the two. Eye height follows the recommended extent's aspect. VR Resolution 125, so the encoded eye is the cap times 1.25. Bits per pixel are 150 Mbit/s over the frame rate (30 is the game's own tick; the last column is at the modelled rate).

| Option | Margin | Scale | Encoded eye | Pair | Centre ppd | Edge ppd | Draw ms | Encode ms | fps | bpp at 30 fps | bpp at fps |
|---|---|---|---|---|---|---|---|---|---|---|---|
| **default** (before this lane) | 12 | 1.4 | 2580x2760 | 5160 | 13.4 | 22 | 32 | 32 | 31 | 0.35 | 0.34 |
| first pick | 20 | 1.4 | 1960x2096 | 3920 | 6.4 | 24 | 19 | 19 | 52 | 0.61 | 0.35 |
| smallest at the old centre | 20 | 1.8 | 3184x3406 | 6368 | 13.4 | 50 | 77 | 49 | 13 | 0.23 | 0.54 |
| middle | 20 | 1.8 | 3700x3958 | 7400 | 15.6 | 58 | 104 | 66 | 10 | 0.17 | 0.53 |
| sharpest (not the default) | 20 | 1.8 | 4002x4300 | 8004 | 16.8 | 63 | 122 | 78 | 8 | 0.15 | 0.53 |

Limits that set the sharpest row: the stock warp (`CENTRE` 0.4, `EDGE_RATIO` 4) closes only below scale 1.818 (`Axis::new` is `None` past it), and the pair must stay under the Quest 3's `c2.qti.hevc.decoder` 8192 width and HEVC level 6.2's 35.65 million luma samples (8004x4300 is 34.4). So 16.8 is the most the stock warp and the decoder give; 18 needs a warp that closes at a larger scale. The drawn eye is 7204x7740, inside the 8192 texture limit, and the stream texture is 8004 wide.

## Cost

The sharpest row draws in about 122 ms and encodes in about 78 ms by these models: about 8 frames a second, against 31 before, for a centre 25 percent sharper and a margin of 20 degrees against 12. The 150 Mbit/s is 0.15 bits a pixel at 30 frames a second (0.35 before). Nothing here was measured; the numbers to check in the headset are `vr.stream.status` `timing` (draw, encode) and `frames.stream_fps`. Every value is a `vr.tuning.set` away: `stream.render_scale`, `stream.eye_cap`, `stream.overscan_deg`.

The margin is the cheap lever: at 14 degrees, scale 1.8 and a 1568 cap give centre 11.8 for 31 ms and a 3920 pair; at 12 degrees, 13.1.

## Fewer bits in the periphery and corners

The warp today is separable: one odd curve per axis (`foveation::Axis`), so a corner's squeeze is the product of its two axes (16 drawn pixels to one encoded at the edge of both). A radial or corner term would add little beyond that; the lever is the curve's strength. The curve closes at scale at most `1 / (CENTRE + (1 - CENTRE) / EDGE_RATIO)`: 1.82 for the stock 0.4 and 4, 2.58 for 0.3 and 8. The record carries the numbers, so the headset un-warps with whatever the frame says (`record_fov_axis`), but the shaders' tests and the app's knots (`record_test.c`) are written for the stock pair, so this is not changed here.

| Warp | Scale | Encoded eye | Pair | Centre ppd | Edge ppd | Draw ms | Encode ms | fps | bpp at 30 fps | Drawn eye |
|---|---|---|---|---|---|---|---|---|---|---|
| stock 0.4 / 4 (sharpest) | 1.8 | 4002x4280 | 8004 | 16.8 | 63 | 121 | 78 | 8 | 0.15 | 7204 |
| 0.3 / 8, same picture | 2.4 | 3002x3210 | 6004 | 16.8 | 31 | 121 | 44 | 8 | 0.26 | 7205 |
| 0.3 / 8, same frame | 2.4 | 4002x4280 | 8004 | 22.5 | 42 | 214 | 78 | 5 | 0.15 | 9605 |

A stronger warp holds the centre with a frame 25 percent smaller on a side (encode 44 ms against 78, 0.26 bits a pixel against 0.15, a pair of 6004 well inside the decoder), or, at the same frame, lifts the centre to 22.5. It does not cut the draw: the draw is the drawn eye, and the drawn eye sets the centre. Past 8192 the drawn eye needs a raised texture limit (the 9605 row). The draw is the limit at these sizes, so the next saving is in the draw (drawing the periphery smaller, which the multi-resolution or variable-rate paths of the renderer would give), not the encoder.

## VideoToolbox regions

The macOS SDK's VideoToolbox headers (`VTCompressionProperties.h`) have no region of interest or per-block QP map for HEVC. What exists is frame-wide: `kVTCompressionPropertyKey_MaxAllowedFrameQP` and `MinAllowedFrameQP`, the per-frame option `kVTEncodeFrameOptionKey_BaseFrameQP`, and `kVTCompressionPropertyKey_SpatialAdaptiveQPLevel` (macOS 15; the header says it must be off with low-latency rate control, which the stream uses). Nothing is implemented here.
