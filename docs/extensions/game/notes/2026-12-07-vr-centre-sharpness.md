# VR centre sharpness against draw cost (2026-12-07)

Warp defaults (owner, interim): the "before this lane" row, scale 1.4, margin 12 degrees, `eye_cap` 2064x2304 (2580x2760 an eye at VR Resolution 125), centre 13.4 ppd at about 31 fps. The tuning bounds, the 1.8 scale clamp and the decoder frame limits stay as the sweep set them. The stream's default is inset foveation ("Inset foveation" below): a 20 degree margin and an 18 ppd centre at a modelled 36 to 38 fps; `warp` keeps scale 1.4 and the cap, and wants the 12 degree margin back. The "chosen" row below is the sharpest the stock warp and the decoder allow, not the default.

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

## Inset foveation

The single view's cost is its width: every degree of margin is drawn at the centre's density in the tangent, so 18 pixels a degree over a 150 degree span is about 8 frames a second (above). Inset foveation ([vr-head-look.md](../vr-head-look.md), "Inset foveation") draws each eye twice from one pose: a periphery over the whole field and margin at low density, warped by the stock curve, and a 40 degree centre inset at high density, sent one to one. The rows below are its model.

Method: the same arithmetic and cost models as above (the 110 degree eye, the eye height from the recommended extent's aspect, 2 ms plus 1.07 ms per drawn megapixel, 2.27 ms of encode per encoded megapixel, 150 Mbit/s), with the sizes from `gfx::foveation::InsetPlan::new` as the game makes them (`head_pose_server::inset_plan`). The periphery's density is set where the inset ends; at its own centre it is that over `1 + tan^2` of the inset's half-angle. Each walk the insets add is taken as 1 ms (the per-walk work the measured model does not split out): one walk where the device draws multiview, two where it does not. Reproduce with the commit's `gfx::foveation` tests or the same sums; nothing here was measured.

| Option | Margin | Inset (deg) | Inset ppd | Periphery ppd at the seam | at its centre | Periphery drawn | encoded | Inset | Frame | Drawn MP | Draw ms | Encode ms | fps | bpp at 30 fps |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| default, multiview (1 inset walk) | 20 | 40 | 18.0 | 8.0 | 7.1 | 3022x3450 | 1678x1916 | 752x752 | 4108x1916 | 22.0 | 27 | 18 | 38 | 0.64 |
| default, no multiview (2 inset walks) | 20 | 40 | 18.0 | 8.0 | 7.1 | 3022x3450 | 1678x1916 | 752x752 | 4108x1916 | 22.0 | 28 | 18 | 36 | 0.64 |
| sharper inset | 20 | 40 | 22.0 | 8.0 | 7.1 | 3022x3450 | 1678x1916 | 916x916 | 4272x1916 | 22.5 | 28 | 19 | 35 | 0.61 |
| wider inset | 20 | 50 | 18.0 | 8.0 | 6.6 | 2810x3208 | 1562x1782 | 960x960 | 4084x1920 | 19.9 | 25 | 18 | 39 | 0.64 |
| softer periphery | 20 | 40 | 18.0 | 6.0 | 5.3 | 2266x2588 | 1258x1438 | 752x752 | 3268x1504 | 12.9 | 18 | 11 | 56 | 1.02 |
| margin 12, multiview | 12 | 40 | 18.0 | 8.0 | 7.1 | 1908x2086 | 1060x1158 | 752x752 | 2872x1504 | 9.1 | 13 | 10 | 78 | 1.16 |
| margin 12, no multiview | 12 | 40 | 18.0 | 8.0 | 7.1 | 1908x2086 | 1060x1158 | 752x752 | 2872x1504 | 9.1 | 14 | 10 | 73 | 1.16 |
| margin 30 (texture-limited) | 30 | 40 | 18.0 | 3.2 | 2.8 | 3710x5794 | 2062x3218 | 752x752 | 4876x3218 | 44.1 | 51 | 36 | 19 | 0.32 |

Against the single view at the same 20 degree margin: the centre goes from 16.8 to 18 pixels a degree and the model from about 8 frames a second to 36 to 38, with a frame of 7.9 million pixels against 34.4 (0.64 bits a pixel at 30 against 0.15). The periphery is the draw: 21 of the 22 drawn megapixels. Past the seam the planar periphery gets denser outward (about 12 pixels a degree at 45 degrees, 21 at 55), so the softest ring is the one just outside the inset; `inset_feather` blends across it. A 30 degree margin is out of reach: the vertical field widened by 30 degrees on both sides is 5794 pixels tall at the seam's density, and the drawn atlas's 8192 limit shrinks the periphery to 3 pixels a degree.

What to check in the headset: `vr.stream.status` `timing` (draw, encode) and `frames.stream_fps` against the 36 to 38 modelled, the seam (a soft ring about 20 degrees out, widest on fast detail such as grates and text), and that the inset stays put through a fast head turn (both views share the pose, so the compositor moves them together).
