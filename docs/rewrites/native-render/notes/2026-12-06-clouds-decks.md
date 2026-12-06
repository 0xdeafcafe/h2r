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
