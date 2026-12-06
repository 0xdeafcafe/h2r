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
