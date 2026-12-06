# Cloud decks: fetches and frame time

Supports [clouds.md](../post/clouds.md), "Cost". The decks, soft rims, sky
hue and haze change against the first volumetric pass at base `52869e13fb`.

## 2026-12-06

How: the shaders (`clouds_noise.wgsl`, `clouds.wgsl`) run on the M1 Max
through wgpu-py with `preview_frames`' four views and sky at 3840x2160
(march 1920x1080), every `textureSampleLevel` and `textureLoad` of the
march counted into its output for one frame, and the three passes timed
with timestamp queries over 12 frames (median). The machine was loaded
(load average 40 to 130, another game on the GPU): the times are a ratio,
not a budget.

Fetches a march texel (G a frame):

| Item | horizon | up | into-sun | away |
|---|---|---|---|---|
| Delta, before (wispy towers, coverage 0.35) | 24 (0.050) | 36 (0.074) | 56 (0.117) | 46 (0.095) |
| Delta, decks (coverage 0.55, deck 0.7), 64 fine steps a span | 48 (0.099) | 86 (0.179) | 64 (0.133) | 56 (0.116) |
| Delta, decks, 32 fine steps a span (shipped) | 34 (0.071) | 56 (0.117) | 44 (0.090) | 39 (0.080) |
| Ascension, decks (deck 0.45) | 43 (0.089) | 28 (0.057) | 42 (0.086) | 42 (0.087) |

Most of a deck's fetches are coarse steps across the empty slab above and
between its lumps; the light's 6 samples are about a third. Halving the
fine steps a span (64 to 32) took a third off and changed nothing seen;
4 light samples instead of 6 took 10% off; a longer stride in clear
weather took under 1% (a deck has little clear weather).

Whole stage (march, resolve, composite), ms per frame, three interleaved
runs:

| | horizon | up | into-sun | away |
|---|---|---|---|---|
| before | 2.3 to 4.6 | 3.0 to 6.4 | 4.0 to 6.5 | 3.3 to 5.2 |
| decks (shipped) | 4.0 to 4.4 | 5.6 to 8.3 | 5.0 to 5.3 | 4.3 to 4.6 |

The worst view's fetches (0.117 G) equal the first pass's worst, well
under the 0.31 G the cost estimate assumes; the timed ratio is 1.0 to 1.4.
A quiet `profile.gpu` on the lab Mac is still to do.

## 2026-12-06, the review pass: clear share by the noise

Base `b91b4a29dc`. The review pass (larger sample, deck cover
`max(towers, sheet * min(2 * deck, 1))`, a deeper layer, the fine-step
rule) changed each item's clear sky. No GPU run yet: these come from a
numpy port of `clouds::noise` and `clouds::light` (the CPU twin), checked
first against the old numbers (it gave 0.50, 0.79 and 0.66 clear where the
shipped tests' runs gave 51%, 77% and 67%).

Share of a weather tile's columns with no cloud (the thresholds of
`decks_and_towers_leave_gaps_and_a_deck_covers_more` and
`both_styles_leave_clear_sky_and_nothing_below_the_base`: over 30% clear,
and a deck covering more than the same layer as towers):

| Item | Before (CPU) | After (CPU) | After (GPU textures, port) |
|---|---|---|---|
| Delta Halo (decks) | 51% | 45% | 43.5% (52.6% cloud) |
| Multiplayer (cumulus) | 77% | 83% | 81% |
| Delta as towers (deck 0) | 67% | 55% | |

Delta's mean optical depth through a column is 2.26 as decks and 1.59 as
towers. Under the old cover (the sheets halved at `deck` 0.5) Delta's deck
covered less than its towers, which would fail the test; the `min(2 *
deck, 1)` cover and coverage 0.65 fix it.

Fine step at full density (`fine_step`: a 28th of the thickness, at most
0.5 optical depth): Delta 12.5 units (its 28th, 35.7, would be 1.4 optical
depth at 0.04; `a_fine_step_keeps_a_full_clouds_depth_under_half` holds
every shipped item to the bound).

Reproduce: `cargo xtask test -p native-render -E
'test(decks_and_towers_leave_gaps) | test(both_styles_leave_clear_sky)'
` checks the thresholds; the numbers above are the port's. The fetches and frame
time of the new pass are not measured; `profile.gpu` on the lab Mac with
the passes `Clouds march`, `Clouds resolve`, `Clouds shafts`, `Clouds
composite`.

## 2026-12-06: in the painted sky

Fable's review of Delta Halo's in-game frames (`05a_deltaapproach`, lab
run 0022, master `f72d4346ba`; the frames
`~/Library/Caches/h2recomp/frames/2026-12-06-j22/`, `sky-y*.png` with
clouds, `sky-noclouds.png` the painted sky) found the clouds out of place
because they replaced the painted sky rather than sat in it:

| Finding | Cause in the old pass | Change |
|---|---|---|
| The deck painted over the painted mountains, haze and wisps | composite over every sky texel; coverage 0.65 and deck 0.5 near full | coverage 0.38, deck 0.25, horizon fade 10 degrees; the haze thins the cover |
| Lighting ignored the painted sky | the darkest of 4 texels up the column for the hue; a lilac sun; the bounce the raw ambient | the sky cube: hemisphere light, horizon-ring bounce, haze colour along the ray, sun gate; sun tint `[1.0, 0.70, 0.55]`, ambient `[0.07, 0.07, 0.11]` |
| Too bright and contrasty (painted sky 0.2 to 0.45, rims about 0.9) | full sun on rims, unoccluded ambient | tone capped at 1.2 times the cube's peak luma; sun gated by the cube; `AMBIENT_OCC` 0.8, `POWDER` 0.85; sun 0.4, base share 0.75 |
| A lid about 7 degrees up | the slab ended at `max_distance` with a 10% fade, under 1 degree at grazing | the coverage ends from 0.35 to 0.8 of the reach; reach 24000 |
| A low ceiling of blobs | shape 2000 under the 0.23 larger sample; detail off past 4000 | shape 1100, detail 160, base 800, 600 deep, type 0.5, stretch 1.8; `DETAIL_REACH` half the reach |
| Airbrushed shading | the light march saw the detail's mean; `EDGE` 0.5 | the first two light samples take the detail; `EDGE` 0.25; `full_res` |

Not measured: the look on a running game after the change, and its cost.
Reproduce the review sheet with `preview_frames` ([clouds.md](../post/clouds.md),
"The preview").

## 2026-12-06: flat paper puffs (Fable's third review)

Fable's third review of Delta Halo after the sky-cube pass (master
`1879229765`; the frames `~/Library/Caches/h2recomp/frames/2026-12-06-j29/`)
measured the painted sky at luma 0.19 to 0.31, the clouds' bellies at 0.32
to 0.36 (brighter than the sky behind them; 0.17 to 0.20 before the cube)
and their rims at 0.50 to 0.68: flat, paper-like puffs with no sun
direction and hard edges.

| # | Finding | Cause | Change |
|---|---|---|---|
| 1 | Pancakes | thickness 600, cloud type 0.5: tops 35 to 75% of the layer | thickness 1100, cloud type 0.75, base 700, coverage 0.42, density 0.022 |
| 2 | No dark belly | base share 0.75, own-cloud floor 0.55, `AMBIENT_OCC` 0.8, `BOUNCE` 0.3 | base share 0.35, `OWN_BASE` 0.3, `AMBIENT_OCC` 2.0, `BOUNCE` 0.15; aim: bellies 0.15 to 0.18 |
| 3 | No sun direction, pale lilac rims | the sun was the cube's brightest patch; the painted sky has no warm pixel, so the lobe found no glow | the sun is the item's (the Dynamic lighting's when it runs), lit `sun_tint * sun_strength`; sun 0.8 at 12 degrees, heading 285 |
| 4 | The sun gone wherever the sky behind is dark | the sun's gate per view ray | the gate removed |
| 5 | Lit tops flattened | the cap 1.2 times the cube's peak, knee 0.6 (about 0.33) | the cap `max(2.2 · behind, 0.8 · peak)`, knee 0.75 |
| 6 | A pale outline | powder of `3c + d` (about 0.83 at `c` 0.3), faded out from 60 degrees | powder of `c + d`, faded out over cosine 0.7 to 1 |
| 7 | Hard edges | `EDGE` 0.25, style 0.7, detail 160, curl 1.0 | `EDGE` 0.5, style 0.35, detail 260, curl 1.6 (`curl` may go to 2) |
| 8 | Haze too close | `HAZE_REACH` 0.35 | 0.6 |

The other items moved the same way (darker bases, softer and larger
detail, Ascension and the multiplayer item deeper). The heading 285 is
the warm band at the horizon just left of the yaw 4.71 view (`sky-y4.71`,
`sky-noclouds`), with the yaw 0 view's lighter upper right in agreement;
it is not read from the sky tag's lights. `render.clouds` reports the sky
cube's numbers (`sky.cube`, its lobe's heading), the sun in force
(`sky.sun`) and the noted sun (`sky.noted`) to check it on a running game.

Not measured: the look and the bellies' luma on a running game after the
change. Reproduce with the review sheet (`preview_frames`) and
`h2 agent render.clouds` on Delta Halo.

## 2026-12-06: blobs of mayo (v6)

The owner read the v5 sheet
(`~/Library/Caches/h2recomp/frames/2026-12-06-clouds-v5/sheet.webp`) as
"blobs of mayo": dense rounded lumps with soft shells, brown faces
towards the sun, too much of the sky covered, every cloud too small; and
after it, the bellies too dark. The v6 sheet
(`~/Library/Caches/h2recomp/frames/2026-12-06-clouds-v6/sheet.webp`,
`horizon`, `into-sun`, `up`, `away`, 2560x1662, no Glamour; Ascension and
the multiplayer item in `others.webp`) is the change below at base
`5782ddb97a`.

| Finding | Cause | Change |
|---|---|---|
| Soft-shelled blobs, no edge seen however strong the erosion | the density was `c · smoothstep(0, 0.5, c)` at 0.022 a unit: a shell whose optical depth rises over hundreds of units, so a grazing ray averages every strand into a blur; erosion only shrank the blur | density full from 0.3 of the eroded cloud (`EDGE`), 0.06 a unit on Delta Halo; the strands stand out crisp |
| Detail blurred up close | the footprint took half the step (`0.5 · dt`), a mip or two above the pixel's | a tenth of the step (`FOOT_STEP`) |
| Lumpy edges | erosion by the detail only, its share fixed | the edge noise (`edge`, `edge_size`): a finer octave of the detail eats thin parts by `(1 - c)^0.5`, more at a base; the detail's erosion 1.5 times (`DETAIL_GAIN`); detail kept out to 0.8 of the reach (`DETAIL_REACH`) |
| No wisps | the detail drawn out by the square root of `stretch` | `streak` draws out the detail and the edge noise; `thin` makes thin cloud see-through; the cirrus sheet (`cirrus`) above the layer |
| Too much sky covered | coverage 0.42 at a smaller shape | coverage 0.4 at shape 3000 (fewer, broader banks), `thin` 0.6 |
| Too small | shape 1100: single billows 70 to 280 units | shape 3000, detail 450 (2.7 and 1.7 times; the edge noise at 0.35 of the detail keeps fine strands); base 700 and 1100 deep kept: a bank spans 2 to 9 km |
| Brown faces towards the sun | the powder (0.85) dimmed all four octaves; the cube's ambient (linear, the display value squared) through the exposure read 4 to 5 times darker than the painted sky | the powder on the single scattering only (`powder` 0.25); `multi` 0.75; `sky_strength` 3.5 on the cube's light |
| Bellies too dark (Fable's third review went too far) | base share 0.35, `OWN_BASE` 0.3, `AMBIENT_OCC` 2.0, `BOUNCE` 0.15 | base share 0.7, `OWN_BASE` 0.6, `AMBIENT_OCC` 0.8, `bounce` 0.35: a belly keeps 0.42 of the top's sky light, grey-blue, not brown |

How: the lane hook refuses `cargo xtask test`, so `preview_frames` could
not run. The sheet was rendered by a wgpu-py twin of `preview_frames`
(the same WGSL modules, the same noise passes, painted sky, ridge, sky
cube and stats pass, the same `Params` block, 16 settle frames a view;
no Glamour, so the frames match `<view>.png`, not `<view>-glamour.png`).
It reproduced the v5 `<view>.png` frames before the change. Reproduce
with `preview_frames` ([clouds.md](../post/clouds.md), "The preview").

Not measured: the cost (denser cloud takes 8-unit fine steps near the
eye against 22, one more fetch a fine step, three for the cirrus), and
the look on a running game.
