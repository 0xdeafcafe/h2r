# Retail ground in the game · 20 December 2026

Code: the commit adding this note (parent `abd0f56d0c`). Design:
[retail-ground.md](../retail-ground.md), "In the game".

## Reproduce

```sh
scripts/agent-build cargo build -p cli
target/debug/h2 play disc/halo2.iso --offline --level incursion --seed 42 --incursion-force delta --data "$TMPDIR/terrain-data" --no-audio
# checks over real Delta windows, with each surface's moved share and archetype distance
RETAIL_GROUND_WINDOWS="$RUSH_KEEP/terrain/windows.jsonl" RETAIL_GROUND_REPORT="$TMPDIR/report.txt" \
  scripts/agent-build cargo xtask test -p studio-director -E 'test(retail_ground_delta)' --no-ledger
```

Captures: a Node driver boots the run, moves the player past the
canyon's reveal line so the Director lays destination 1, reads its report
from the trace, samples `world.ground` (`live: true`) over it, and takes
the views with `render.view` and `render.capture`.

## Loading

| Run | Delta windows | Time (debug build) |
|---|---|---|
| first (05a, 05b read from the disc) | 383 | 7.6 s |
| later (`delta.bin` cache) | 383 | 0.7 s |

## Checks

Sixteen Delta designs (destinations 1 to 3; Landing, Freight, Shore;
Compact and Wide; plain, shaped, Ridge, Gorge) build and pass every check
on real Delta windows. Before the keep mask covered their walks, two
checks failed on retail ground (7 of 16 designs, synthetic windows):

| Check | Why | Kept |
|---|---|---|
| crosslink to wash | retail relief across the fork's rim-to-wash walk at u 52 gave grades of 15° to 22° | the crosslink line |
| east descent | relief on the loading turn's walk (u 111) left no walking surface at road level | the east return and dispatch walks, the installation |

| Design | Surface moved over 0.25 wu | Nearest archetype, procedural | retail |
|---|---|---|---|
| 1 Landing Compact | 38% | a9 0.120 | a9 0.115 |
| 1 Landing Compact Ridge | 29% | a6 0.099 | a6 0.096 |
| 1 Freight Wide | 35% | a9 0.103 | a9 0.097 |
| 1 Freight Wide Gorge | 33% | a9 0.083 | a9 0.083 |
| 2 Shore Compact Ridge | 29% | a7 0.092 | a6 0.095 |
| 3 Landing Wide | 34% | a9 0.118 | a9 0.104 |
| 3 Landing Wide Gorge | 30% | a9 0.081 | a9 0.093 |

The play-space profile samples floors near the route, which stays
procedural, so the distance barely moves (−0.013 to +0.012).

## Destination 1 in the run (seed 42)

Design: Ridge, Landing, Compact, south. Twelve regions (3 along × 4
across), each two windows from 05a and 05b. `world.ground` over u −16 to
272, v −96 to 96 at 0.5 wu:

| Band (local u) | Step between neighbours: median | 99th percentile | max |
|---|---|---|---|
| join 1 (72 to 88) | 0.13 | 6.0 | 15.3 |
| join 2 (120 to 136) | 0.12 | 2.4 | 9.0 |
| regions (24 to 184) | 0.18 | 4.9 | 40.9 |
| port in (−4 to 4) | 0.33 | 3.7 | 6.3 |
| port out (252 to 260) | 0.23 | 10.2 | 10.2 |

No sample over destination 1 is a hole. The steps include the live
hulls (the ridge fortress walls, rock spires), which give the maxima;
the joins step less than the regions' own ground.

## Delta's density

05a_deltaapproach, every placement block (`h2 playspace terrain` census):

| Block | Placements | tree | boulder | rock | bush | shard | other |
|---|---|---|---|---|---|---|---|
| Scenery | 325 | 82 | 0 | 0 | 91 | 1 | 151 |
| Crates | 155 | 0 | 0 | 0 | 0 | 0 | 155 |
| Machines | 7 | 0 | 0 | 0 | 0 | 0 | 7 |
| Instanced geometry | 833 | 0 | 68 | 5 | 16 | 0 | 744 |

05b_deltatowers: scenery 320 (10 trees, 25 bushes), crates 147,
machines 34, instanced geometry 805 (40 boulders, 17 bushes, no trees).

- Decorators: `h2-tools tags 05a_deltaapproach dctr` lists none.
- Tree render models: the only tree and bush `mode` tags are the ten the
  scenery tags use (tree_leafy_large/small, tree_ancient_giant, large,
  medium, angkor, bush_beach_a, bush_beachs, tree_branch, tree_bush).
- Instanced geometry in 05a's windows, commonest names: column 77,
  column_house 44, column_wide 42, moss_hanging_meh 39, wall_house_narrow_slit
  36, mast_house 32, fixture_door 26, arch_column 26, moss_hanging_tiny 21,
  hanging_vines 19, boulder_giant_b 12, bush_med_b 10. It's temple
  architecture plus hanging moss, vines, ferns and boulders.

So Delta's trees are scenario objects, which the Director can spawn; the
dense look comes from structure geometry (no placement unit) and
instanced moss, vines and boulders. `world.instance.set` takes convex
hulls with shader materials, not instance definitions, so it can't place
those; that needs a new import path (each definition as a scenery tag).

## Shapes to 32 wu, shape-scale paint, retail dressing

Code: the commit that adds this section (parent `f68521da51`). The
low-pass is 32 wu, paint reads slope over 3 wu where retail ground leads,
the bank rock kit gives way, and the retail placement model dresses the
destination. Reproduce as above.

All 16 designs still pass every check on real Delta windows, with the
bank rock kit removed: no check needed an outcrop, rib or cheek.

| Design | Moved over 0.25 wu | Archetype, procedural | retail | Retail objects | Instances |
|---|---|---|---|---|---|
| 1 Landing Compact | 42% | a9 0.120 | a9 0.117 | 104 | 121 → 91 |
| 1 Landing Compact Ridge | 33% | a6 0.099 | a6 0.100 | 91 | 73 → 54 |
| 1 Freight Wide | 38% | a9 0.103 | a9 0.103 | 102 | 130 → 97 |
| 1 Freight Wide Ridge | 33% | a9 0.100 | a6 0.107 | 100 | 75 → 53 |
| 2 Shore Compact Ridge | 33% | a7 0.092 | a6 0.098 | 101 | 77 → 54 |
| 3 Landing Wide | 39% | a9 0.118 | a9 0.108 | 102 | 123 → 93 |
| 3 Landing Wide Gorge | 35% | a9 0.081 | a9 0.101 | 102 | 73 → 53 |

In the run (seed 42, destination 1, Ridge): 98 retail objects in the
report, 95 planted (5 giant, 9 large and 11 medium ancient trees, 4 small
leafy trees, 29 tree bushes, 3 beach bushes, 16 large, 10 medium and 8
small granite boulders); the 3 statue shards aren't under
`objects\nature\` and stay unplanted. `world.ground` finds no hole;
neighbour steps at the joins: median 0.21 and 0.16 wu.

Looks: rolling moss slopes with trees on their crests now fill the
regions (`seam-u80-north`); the overview keeps a cobbled rock band on
the steep procedural banks outside the regions, the yard and roads, and
the ridge station's summit gates and the installation boxes, which stay.
