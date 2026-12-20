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

## Retail banks, station drops, groves

Code: the commit that adds this section (parent `ed0048e4f4`). A second
retail field from the steep windows takes the banks and throats, the
ridge's summit gates, the fork's landmark spire and the yard margin batch
give way, the scenery cap is 64 a class and the understory gathers under
the trees. Reproduce as above.

Station pieces, tested one at a time against the 16 designs on real
windows:

| Piece | Dropped | Why |
|---|---|---|
| summit gates (`.summits:`) | yes | no check or encounter step reads them |
| landmark spire (`.cleft:`) | yes | no check or encounter step reads it |
| margin batch (`margin:0`) | yes | `with_ground` falls back to bare; no check needs it |
| veranda (`.veranda:`) | no | "veranda exposes the yard before the bend" fails on 1 Landing Compact and 2 Shore Compact shaped |

Tree size: the placement stats' scale field is 1.0 at p10, p50 and p90
for every class, so the ancient trees stand at their tag's size; the
sparse look came from the 32-a-class cap, which the retail densities
(trees 1.54 to 3.87 per 1000 wu² in the windows holding them) exceeded.

All 16 designs pass every check on real Delta windows. The banks first
failed two checks, both fixed in the overlay: the steep relief dug below
the patch height range (`BANK_DIG`, `BANK_TOP` bound it), and it buried
the fortress rooms walked before the bridge, now in `walked()`.

| Design | Moved over 0.25 wu | Archetype, procedural | retail | Objects | Trees | Tree spacing |
|---|---|---|---|---|---|---|
| 1 Landing Compact | 67% | a9 0.120 | a9 0.116 | 187 | 47 | 6.4 wu |
| 1 Landing Compact Ridge | 57% | a6 0.099 | a9 0.114 | 131 | 26 | 7.2 wu |
| 1 Freight Wide | 64% | a9 0.103 | a9 0.105 | 193 | 60 | 5.8 wu |
| 1 Freight Wide Ridge | 58% | a9 0.100 | a9 0.114 | 158 | 46 | 6.0 wu |
| 2 Shore Compact Ridge | 58% | a7 0.092 | a9 0.116 | 149 | 39 | 6.7 wu |
| 3 Landing Wide | 64% | a9 0.118 | a9 0.104 | 186 | 52 | 6.1 wu |
| 3 Landing Wide Gorge | 59% | a9 0.081 | a9 0.090 | 173 | 62 | 5.2 wu |

Tree spacing is the mean distance to the nearest tree; retail's median is
8.6 wu. The banks move far more ground but don't bring the play space
closer to an archetype: Ridge designs go from 0.092 to 0.100 to about
0.114.

In the run (seed 42, destination 1, Ridge): 144 retail objects in the
report, 140 planted (9 giant, 9 large, 10 medium and 3 angkor ancient
trees, 3 small leafy trees, 50 tree bushes, 5 beach bushes, 28 large,
12 medium and 11 small granite boulders). `world.ground` finds no hole;
neighbour steps median 0.16 to 0.33 wu. The encounter runs without the
summit gates and spire: `crew_activated` with the crew and defenders on
the deck walk, status `active`, 11 alive, no `encounter_error` or
refusal.

Looks: rolling moss with cream cliff banks rising to the skyline replaces
the cobbled band. At eye level along the road the two big boxy rocks are
the veranda (granite) and the ridge undercroft (`coag_rocks`, brown);
the trees stand on the banks, well off the road, and none is in a
walker's view until the yard.

## Undercroft dropped, groves in sight, the coast

Code: the commit that adds this section (parent `ca41606c6e`). The ridge
undercroft and its cave give way on retail ground, a quarter of each
scenery class stands in the walker's sightline, and coast destinations
take the beach family's ground. Reproduce as above, plus
`retail_ground_coast_destinations_pass_their_checks` for the coast and
`--incursion-force island` for a coast run.

All 16 Delta designs and 8 coast designs (Seafront and Island, two
shapes, destinations 1 and 2) pass every check on real windows. Without
the undercroft the Ridge run's encounter still starts (seed 42):
`crew_activated`, status `active`, 11 alive, no error or refusal.

The veranda check: hulls whose id holds `.veranda:` must cut the sight
line from the dismount (u 64 on the rim) to the yard, and from the
dismount and the elbow to the exit, while nothing solid cuts the line
from the mouth to the yard (`check.rs`, `veranda_walk`). It counts only
the veranda's hulls, not ground, so a retail bank can't meet it as it
stands, and the banks aren't shaped to a sight line.

| Design | Trees | Within 24 wu of the road |
|---|---|---|
| Delta, 16 designs | 52 to 64 | 0 to 18 (one Ridge design 0) |
| Coast, 8 designs | 16 to 34 | 0 to 5 |

Run, Delta (seed 42, Ridge): 202 retail objects, 190 planted (52 ancient
and 4 leafy trees, 59 tree bushes, 70 boulders). Trees are in view in 4
of the 5 walk captures (u 0, 24, 72, 96; not u 48, between the veranda
and a bank).

Run, coast (`--incursion-force island`, destination 1 Seafront): 76 beach
windows read from the disc in 2.2 s; 94 retail objects, 77 planted (red
alder and cedar, beach bushes, granite boulders). `world.ground` finds no
hole; one neighbour step inside reaches 40.9 wu (p99 5.7), not traced.
The coast reads as before: flat grass, sand and the coast's sandstone rock
kit; the retail relief takes only the land above the bed, which is
little of a seafront.

## The coast step, coast banks, a bank for the veranda

Code: the commit that adds this section (parent `821b6f0485`). Reproduce
as above.

The coast's 40.9 wu step is not the ground. Built offline, the Seafront
destination's patches never step more than 7 wu between neighbours, the
same with and without retail ground (a steep procedural face at v 61).
`world.ground` with `live` reads the top of whatever stands there: at the
largest steps in the next runs (19.6 wu at 396.5, −59 on the coast, 9.8 wu
at 360, −68.5 on Delta) every sample reports material 65535, a structure
(the station by the deck, the Ridge deck walk), not a terrain patch. The
40.9 wu was a top of the coast kit that this round removes. No fix.

The veranda check counts the ground now: the three sight lines (dismount
to yard, dismount and elbow to exit, at eye height) must be blocked, by
the veranda's hulls or the ground. On the shaped compact designs the rim
road runs 3 to 5 wu outside the dismount-to-yard line, so the bank comes
within 2 wu of the road centre (wheel tracks at 1.25). A probe of design
1 Landing Compact shaped: the line at eye height 5.2 to 5.1 meets bank
12.0 at u 68 to 72; procedural ground there is 4.0 to 4.2.

All 16 Delta designs pass with the veranda gone (the bank where the
checks walk it, nothing on Ridge and Gorge, which don't walk it). All 8
coast designs pass with the shore front, dune shelf, spire, veranda,
outcrops, ribs, overhang and margin batch gone.

| Design | Instances | Archetype, procedural | retail |
|---|---|---|---|
| Delta Ridge (3) | 72–77 → 47 | 0.092–0.100 | 0.096–0.101 |
| Delta shaped compact (2) | 89–106 → 57–70 | 0.098–0.104 | 0.119–0.121 |
| Coast Seafront (4) | 88–94 → 56–63 | 0.111–0.119 | 0.132–0.142 |
| Coast Island (4) | 95–107 → 62–75 | 0.115–0.127 | 0.136–0.142 |

The coast moves further from every archetype as its kit goes: the nearest
archetypes are Delta-fitted (a6, a9), so this measures little of
Coagulation.

Runs (seed 42): Delta Ridge, the encounter starts (`crew_activated`, 11
alive, no error); trees in all 5 walk captures; at u 48 the veranda is
gone and banks and trees stand there. Coast (`--incursion-force island`):
124 of 124 retail objects planted, the encounter starts; the veranda and
shore kit are gone, the banks are retail ground painted with Coagulation's
cliffs, the bed stays mostly flat grass with few trees in view.
