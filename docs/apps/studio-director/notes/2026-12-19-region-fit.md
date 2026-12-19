# Region fit to the Halo 2 archetypes · 19 December 2026

The first full fit of the [Incursion region](../incursion-regions.md)
controls to the 14 retail archetypes and their main levels. 9 of the 14
archetypes are matched at or under their retail baseline on held-out seeds.
The built ramp spaces (a3, a4) and built inside halls (a7) are not; a2 (open
Delta slopes) and a9 (sand and snow) miss by 0.006 and 0.022.

## Reproduce

On the commit that adds this note, with the retail play-space files from
`h2 playspace ... --tiles` and `h2 playspace archetypes --groups 14 --out`:

```sh
scripts/agent-build cargo build --release -p studio-director --bin region-train
REGION_RETAIL=<dir> REGION_REPORT=content/incursion/regions/archetypes.json \
REGION_BUDGET=700 REGION_LEVELS=2 scripts/agent-build --worker target/release/region-train
```

39 targets (14 archetypes, 25 levels), 700 evaluations each on seeds 1–3,
4 threads: 26 minutes on a loaded M1 Max. 8448 retail spaces.

## Archetypes

Loss = mean profile distance + weighted feature gap + reach charge. The
baseline is that loss for 4 of the archetype's own retail spaces drawn at
random. Held-out is the fitted controls rebuilt on seeds 11–14. Perceptron
is the controls the perceptron gives for the archetype's centre, on the same
seeds.

| Archetype | Spaces | Ground | Baseline | Fitted | Held-out | Perceptron | Most missed features (ours − retail) |
|---|---|---|---|---|---|---|---|
| a0 Delta slopes | 1399 | unknown | 0.414 | 0.208 | **0.270** | 0.299 | span −0.21, sightline −0.08 |
| a1 built open, big drops | 630 | built | 0.424 | 0.338 | **0.389** | 0.592 | span −0.27, sightline −0.25, step +0.21 |
| a2 Delta open slopes | 2074 | unknown | 0.404 | 0.341 | 0.410 | 0.425 | span −0.53, sightline −0.49, inside +0.24 |
| a3 built ramps, inside | 215 | built | 0.256 | 0.347 | 0.389 | 0.444 | slope −0.40, step −0.32 |
| a4 built ramps, open | 297 | built | 0.389 | 0.482 | 0.585 | 0.582 | span −0.50, sightline −0.49, slope −0.46 |
| a5 rock slopes | 684 | rock | 0.466 | 0.267 | **0.341** | 0.318 | span −0.38, sightline −0.33 |
| a6 earth streets | 347 | earth | 0.358 | 0.226 | **0.264** | 0.475 | ceiling +0.15, inside −0.13 |
| a7 built inside halls | 461 | built | 0.284 | 0.271 | 0.339 | 0.467 | drop −0.33, ceiling +0.26, inside −0.19 |
| a8 earth plazas | 271 | earth | 0.463 | 0.355 | **0.413** | 0.504 | symmetry −0.39, span −0.36 |
| a9 sand and snow | 190 | snow | 0.351 | 0.323 | 0.373 | 0.390 | step +0.22, span −0.14 |
| a10 built flat open | 280 | built | 0.435 | 0.348 | **0.346** | 0.429 | clearance −0.23, ceiling −0.23 |
| a11 built slopes, open | 446 | built | 0.381 | 0.265 | **0.306** | 0.321 | slope −0.17, span −0.16 |
| a12 Delta flats | 802 | unknown | 0.470 | 0.271 | **0.296** | 0.331 | span −0.20, drop −0.18 |
| a13 Delta caves | 352 | unknown | 0.278 | 0.161 | **0.190** | 0.174 | slope +0.10, span −0.08 |

Bold: held-out at or under the baseline. The most missed histogram is
`wall` for 12 of 14 (0.43–0.81): retail levels carry over twice their floor
area in walls.

## Levels

Of the 25 level targets, 14 are held out at or under their own baseline.
The 11 that are not:

| Target | Baseline | Held-out | Most missed |
|---|---|---|---|
| a1/06b_floodzone | 0.411 | 0.527 | span −0.44, slope +0.37 |
| a2/05a_deltaapproach | 0.374 | 0.424 | span −0.43, sightline −0.43 |
| a2/05b_deltatowers | 0.389 | 0.418 | sightline −0.43, span −0.40 |
| a3/07b_forerunnership | 0.225 | 0.310 | step −0.35, slope −0.33 |
| a3/06b_floodzone | 0.251 | 0.418 | slope −0.46, step −0.21 |
| a4/06a_sentinelwalls | 0.381 | 0.673 | span −0.71, sightline −0.63 |
| a4/06b_floodzone | 0.345 | 0.661 | span −0.61, sightline −0.60 |
| a7/06b_floodzone, a7/07b_forerunnership | 0.270, 0.230 | 0.401, 0.323 | ceiling +0.28, drop −0.19 |
| a8/03b_newmombasa | 0.461 | 0.536 | drop −0.70, clearance −0.26 |
| a10/03b_newmombasa | 0.393 | 0.442 | clearance −0.64, span −0.40 |
| a13/06b_floodzone | 0.249 | 0.407 | step −0.29, drop −0.18 |

The last two fit their search seeds (0.380, 0.262) but not the held-out ones.

## Reading

- Spans and sightlines run short almost everywhere: open retail spaces see
  32 wu past steep floors, and a region's own rough ground, cover and cells
  block its side rays.
- Built ramps and stairs (a3, a4): the retail floors stand at 30–45°; a
  region has no sloped walkable hulls.
- Drops (a1, a7, a8): floors with others over 6–12 wu below them nearby; a
  heightfield cannot stack floors and tiers top out at 10 wu.
- The perceptron (1836 pairs, mean squared error 0.018) beats or matches
  the search only on a4, a5 and a13; it needs more targets than 39
  centres to place controls between archetypes.
