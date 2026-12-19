# Play-space metrics

Status: Partly built. Retail maps and generated places are measured the same way. Procedural regions are fitted to the archetypes ([Incursion regions](../../apps/studio-director/incursion-regions.md)); the destination builder is not tuned against them yet.
Code: `crates/formats/pathfind/src/metrics.rs` (`measure`, `measure_in`, `tiles`, `cluster`, `distance`). Retail: `crates/apps/h2-tools/src/playspace_cmd.rs` (`h2 playspace`). Halo 1: `crates/games/h1-convert/src/playspace.rs`, `crates/apps/cmd-h1/src/h1_playspace.rs` (`h2 h1 playspace`). Files: `crates/formats/pathfind/src/metrics_json.rs`. Generated: `crates/apps/studio-director/src/director/live/place/playspace.rs` (`profile`). Tests: `crates/formats/pathfind/src/metrics_tests.rs`.
Switch: none.

One set of measurements runs on any polygon soup, so a Halo 2 level's collision and an Incursion place can be compared directly. Inside spaces (rooms, halls, corridors) and outside spaces (yards, terraces, open ground) are measured separately, so each can be trained on its own. A profile holds only normalised histograms. No coordinates, geometry or tag data leave the disc, so a retail profile may be committed.

## How it works

```
soup (polygons, wu, Z up)
  ├─ sample floors: normal within 45° of up, or given regions → 1.5 wu XY lattice
  ├─ keep samples with ≥ 0.7 wu headroom
  ├─ per sample: 1 up ray, 8 side rays at 0.6 wu (stop at 32)
  ├─ inside = ceiling < 16 and ≥ 5 side rays hit within 16; else outside
  └─ histograms below, each summing to 1
```

Each per-sample measure is kept three times: for all samples (`ceiling`), for inside samples (`inside.ceiling`) and for outside samples (`outside.ceiling`). A class with no samples stays all zero.

| Measure | Value | Bin edges |
|---|---|---|
| `ceiling` | height of the first hit straight up (a miss counts as open) | 3, 8, 16 |
| `clearance` | nearest of the 8 side hits | 2, 4, 8, 16 |
| `sightline` | median of the 8 side hits | 4, 8, 16, 32 |
| `slope` | floor angle from level, degrees | 5, 15, 30 |
| `relief` | floor height range in the surrounding 3×3 cells of 8 wu | 0.5, 1.5, 3, 6 |
| `span` | narrowest wall-to-wall width through the sample (opposite rays summed) | 3, 6, 12, 24 |
| `step` | rise or drop to the nearest other floor tier in those cells. A tier is a run of heights with no gap over 1 wu. | 1.5, 3, 6, 12 |
| `inside_share` | share of samples inside, one per place | 0.05, 0.15, 0.3, 0.5 |
| `wall` | wall area (normal within 17° of level) over floor area, one per place | 0.25, 0.5, 1, 2 |

Ray casts use a 4 wu XY grid over the triangles.

`distance` is the mean earth mover's distance across the histograms, each scaled to 0..1. Zero means identical. A class that is empty on one side only counts as 1. `mean` averages several maps' profiles with equal weight.

## Spaces and archetypes

`tiles` cuts a soup into spaces 32 wu across and 12 wu tall. Each space with at least 40 samples (at most 160 per space) gets its own profile and a feature vector:

| Feature | Value |
|---|---|
| `inside` | share of samples inside |
| `ceiling` | mean ceiling, capped at 16, over 16 |
| `clearance`, `sightline` | medians, capped at 32, over 32 |
| `span` | median, capped at 48, over 48 |
| `flat`, `drop` | share with relief under 0.5, over 6 |
| `step` | share with another tier within 6 |
| `slope` | mean floor angle, capped at 45, over 45 |
| `symmetry` | best of a mirror across X, across Y and a half turn: share of 2 wu floor cells whose image is floor within 1 wu of the same height |
| `ground.*` | share of samples on each ground type |

Ground types come from each collision surface's shader name (`ground_of`: sand, earth, rock, snow, built, else unknown). On a retail `sbsp` the shader is the second reference of each 0x14-byte collision material row.

Retail samples stand only on visible surfaces: the material names a shader, the invisible flag (bit 1) is clear, and the surface is at most 4096 wu². Bigger surfaces are boundary planes under or around a level.

`h2 playspace MAP... --tiles FILE` writes one JSON line per space. `h2 playspace archetypes FILE --groups N` groups the spaces by k-means on their features and prints each group's centre and source maps; `--out` writes each group's mean profile. Only inside spaces of the gas mine (`04a_gasgiant`, `04b_floodlab`) join the groups, because its exteriors don't belong on the ring (`--inside-only` changes the list).

## Interfaces

| Side | Input | Samples on |
|---|---|---|
| Retail, `h2 playspace MAP... [--bsp N] [--out FILE]` | every scenario BSP's collision surfaces (`scenario_edit::collision_view::LevelCollision`) | visible structure surfaces with an AI pathfinding reference (campaign), else visible floors (multiplayer) |
| Halo 1, `h2 h1 playspace MAP... [--disc ISO] [--out FILE] [--tiles FILE]` | every structure BSP's collision surfaces (`h1_convert::playspace::level`), ground from each collision material's shader name; files as the retail row's plus `"game":"h1"` | visible floors (a shader, not invisible or breakable, facing up, at most 4096 wu²) whose `sbsp+0x1e4` pathfinding surface byte is non-zero when that block covers every surface |
| Generated, `place::playspace::profile` | a built `Place`: terrain patches at 1 wu cells, plus every hull face | floors within 16 wu across and 12 wu up or down of its route (waypoints, walk to the deck, arrivals, alternative, entry, yard, deck, exit) |

The retail profiles live in `content/incursion/playspace/`: `delta.json` (05a_deltaapproach, 05b_deltatowers, 06a_sentinelwalls, 08a_deltacliffs, 08b_deltacontrol), `mp-outdoor.json` (ascension, coagulation, zanzibar, headlong, waterworks, burial_mounds) and `interior.json` (01b_spacestation, 03a_oldmombasa, 04b_floodlab, 07b_forerunnership, midship, lockout). Each is one `h2 playspace ... --out` run.

The report test writes, for each test design, every histogram beside the retail one and their distance. It runs only when both variables are set:

```sh
h2 playspace 05a_deltaapproach 05b_deltatowers --out "$TMPDIR/delta.json"
PLAYSPACE_RETAIL="$TMPDIR/delta.json" PLAYSPACE_REPORT="$TMPDIR/report.txt" scripts/agent-build cargo xtask test -p studio-director -E 'test(report_distance_to_retail)' --no-ledger
```

## Rules and limits

- Multiplayer soups include invisible boundaries and skybox shells. They block rays and add floors the player never reaches.
- Surfaces with pathfinding references cover where AI walks, which is close to, but not the same as, where the player goes.
- Generated places omit live scenery (trees, boulders), because it is placed at run time.
- The measurements are geometric. Facade style (rooflines, openings, materials) and routes are not measured yet.
