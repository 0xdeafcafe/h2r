# Retail-ground places

Status: Partly built. A forced Delta run lays its Delta destinations on retail ground and a forced coast run its coast on the beach family's; Ascension is built offline and previewed in game.
Code: sampler and statistics [`pathfind::terrain`](../../../crates/formats/pathfind/src/terrain.rs), CLI [`h2 playspace terrain`](../../../crates/apps/h2-tools/src/playspace_terrain.rs), builder [`retail_ground`](../../../crates/apps/studio-director/src/director/live/place/region/retail_ground.rs), disc reader and cache [`retail_disc`](../../../crates/apps/studio-director/src/director/live/place/region/retail_disc.rs), destination field [`retail_field`](../../../crates/apps/studio-director/src/director/live/place/region/retail_field.rs) and overlay [`ground/retail`](../../../crates/apps/studio-director/src/director/live/place/ground/retail.rs), export [`region-export`](../../../crates/apps/studio-director/src/bin/region-export.rs). Tests: [terrain tests](../../../crates/formats/pathfind/src/terrain_tests.rs), [retail-ground tests](../../../crates/apps/studio-director/src/director/live/place/region/retail_ground_tests.rs), [field tests](../../../crates/apps/studio-director/src/director/live/place/region/retail_field_tests.rs), `retail_ground_delta_destinations_pass_their_checks` in [place tests](../../../crates/apps/studio-director/src/director/live/place/tests.rs).
Switch: none.

An Incursion outdoor region (64 × 64 wu, the [region](incursion-regions.md)
frame: route from `(0, 32)` to `(64, 32)`) built from a Halo 2 level's own
ground and dressed with real scenery objects. The
[play-space metrics](../../formats/pathfind/play-space-metrics.md) only
score the result; they don't shape it.

```
disc map ──h2 playspace terrain──▶ windows.jsonl   (retail geometry: $RUSH_KEEP only)
                               └─▶ placement-stats.json (numbers: committed)
windows + stats ──retail_ground::build(style, seed)──▶ Region + objects
                 └─region-export REGION_RETAIL──▶ world.patch.set / sim.spawn uploads
```

## Sampling (`h2 playspace terrain`)

| Step | What |
|---|---|
| floors | campaign: visible structure surfaces with an AI pathfinding reference; multiplayer: visible surfaces facing up within 45° (as `h2 playspace`) |
| solids | every visible surface (shader, not invisible, at most 4096 wu²) |
| windows | 64 wu, 129 × 129 samples at 0.5 wu; campaign on a 64 wu lattice, at least 40% floor; multiplayer on 32 wu (overlapping), at least 25% |
| keep | at most 15% of the floor covered (a solid 0.7 to 16 wu above) and at most 30% built ground |
| per sample | height of the top floor (NaN = hole), top visible surface facing up (for filling holes), ground label (`metrics::ground_of`) |
| placements | the scenario's scenery, crates and machines, and every instanced geometry placement (`instance:<name>`, name = string id at `+0x50` of the 0x58-byte `sbsp+0x140` row) |
| per placement | tag, class, window-local XY, height over the floor, yaw, scale, slope, distance to the floor's edge, height share of the window's floor range |

Classes (`terrain::class_of`): tree, boulder, rock, bush come only from
`objects\nature\` or instanced geometry, by words in the leaf name; a
statue shard is a shard anywhere; the rest is other.

Style families (`retail_disc::family_of`): `delta` (05a, 05b, 06a,
08a, 08b), `beach` (coagulation, zanzibar, 03a_oldmombasa, beavercreek),
`ascension`.

```sh
h2 playspace terrain 05a_deltaapproach 05b_deltatowers 03a_oldmombasa ascension coagulation zanzibar \
  --out "$RUSH_KEEP/terrain/windows.jsonl" --stats content/incursion/terrain/placement-stats.json
```

## Placement statistics

`content/incursion/terrain/placement-stats.json`, one entry per family.
Overlapping windows count each floor sample and placement once.

| Field | Meaning |
|---|---|
| `relief` | window floor relief: lowest, 10th, 50th, 90th percentile, highest |
| `density` | placements per 1000 wu² of all floor |
| `windows_with`, `local_density` | share of windows holding the class; density over those windows |
| `window_density` | density of each window holding the class: 10th, 50th, 90th percentile |
| `nearest`, `clustering` | same-class nearest neighbour percentiles; Clark-Evans ratio (under 1 clumps) |
| `slope_preference`, `height_preference` | share of placements in a bin over the share of floor in it (slope 5/15/30°, height quarters) |
| `edge`, `on_floor`, `dz`, `scale` | distance to the floor's edge, share on floor, height over floor, scale |
| `tags` | the 12 commonest tags (instance names without their number), share, levels |

## Building (`retail_ground::build`)

| Step | What |
|---|---|
| pool | the style's windows with at least 55% floor and relief up to the family median (else all) |
| draw | window a, then b from another level when the family has one; each turned by one of the 8 square symmetries |
| fill | holes relaxed between their floors, pulled halfway to the top visible surface (if within 4 wu below to 6 wu above the floor range); floor within 3 wu of a sheer step (over 1.5 wu between samples) is softened; filled samples held to grade 1.5 |
| blend | both levelled to their median floor; low-frequency mask, a the larger share |
| warp | domain warp up to 2.5 wu at 20 wu |
| relief | rescaled to a value drawn within the family's range and 0.8 to 1.2 × the sources' reliefs |
| route | cheapest 1 wu walk `(0,32)`→`(64,32)` (grade over 0.3 costly, over 1 or holes very costly), smoothed, then the region's route bed, reach and ramps (`press_route`, `settle`) |
| retry | up to 8 draws until the route crosses walkably, else the one reaching most |
| paint | per cell by slope: ground below the style's slope (Delta 32°, beach 28°, Ascension 18°), rock to 46°, cliff past; rock leans in over filled holes and rock-labelled ground; noise breaks edges |
| scenery | per class: count = density drawn between the median and 90th percentile `window_density` × reached floor; cells weighted by slope and height preference; kept 2.5 to 3.75 wu off the route; clumped (Clark-Evans under 0.8: parents plus children at the median neighbour distance) or spread (10th-percentile gap) |

Roles: Delta paints `role:delta.grass/rock/cliff`; beach and Ascension
paint `role:ground.grass`, `role:ground.rock`, `role:cliff.rock`
(Coagulation's). Ascension's windows hold no natural scenery, so it places
only boulders and rocks, by the beach family's statistics.

Retail tags map onto what the Incursion map can spawn
(`content/new-map/incursion.yaml` imports and Coagulation's base): a
spawnable tag keeps its share; an instanced boulder or rock goes to the
granite of its size word; hanging branches and ferns don't vote; the rest
spreads over the class's list. Beach trees are Coagulation's red cedar and
alder (no palms on the base). Giant granite is left out: it draws with a
broken striped shader on the Incursion map.

## Looking at them

```sh
REGION_EXPORT=<out.json> REGION_RETAIL="$RUSH_KEEP/terrain/windows.jsonl" \
  [REGION_STATS=content/incursion/terrain/placement-stats.json] [REGION_STYLES=delta:2,beach:2,ascension:2] \
  target/release/region-export
```

Each region in the output also carries `objects` (`{tag, class, pos,
yaw}` for `sim.spawn`), `score` and `source_score` (the three nearest
archetypes of `REGION_FIT` by mean profile distance plus feature gap, for
the region and for its first window unvaried). Region `k` of a style uses
seed `REGION_SEED + 101 k`.

## In the game

With `--incursion-force delta` the in-game Director
(`incursion_live::companion::run`) reads Delta's windows before the run
starts and installs them (`retail_field::install`); with `island` or
`causeway` it reads the beach family's (Outskirts, Coagulation,
Zanzibar) into `beach.bin` too. Every Delta destination inland, and
every coast destination when the beach library is installed, is then
laid on them (`Layout::retail_style`, `Layout::retail`):

```
disc 05a + 05b ──retail_disc::sample──▶ <data>/director/retail-ground/delta.bin   (first run only)
                                         │
               retail_field::Field::lay ◀┘  3 regions along × 4 across, 64 wu, ≥16 wu overlap
                                         │
procedural surface ── low-pass 32 wu ──▶ + retail relief (high-passed) ──▶ mix by keep mask ──▶ patches
                                                                   └─▶ paint by slope over 3 wu, scenery by the placement model
```

| Step | What |
|---|---|
| cache | `<data>/director/retail-ground/<style>.bin` (`delta`, `beach`): name, origin, fill, inside, heights, tops and ground of each window, little-endian (`retail_disc::encode`); read back when present, else sampled from the disc and written |
| regions | local u 24 to 184 (clear of both ports' throats) × v −96 to 96: 3 × 4 regions, each two pool windows varied as in building; neighbours overlap by at least 16 wu and blend by weights that ramp across the overlap |
| relief | the joined field less its 32 wu low-pass: retail shelves, knolls and hollows up to that size |
| banks | a second field from the steep windows (fill at least 0.4, relief in the top quarter; `Library::steep`, `Field::lay_banks`) spans u 8 to len − 8 and its relief, high-passed at 48 wu (`BANK_PASS`) and lifted 3 wu, rides wherever the destination's 32 wu low-pass stands 3 to 11 wu above the bed: the banks and throats outside the middle span become retail cliffs and ledges, rising to the skyline |
| surface | `mix(procedural, low-pass(procedural) + relief, w)`: the destination keeps its canyon, banks, shelves and ports, and takes retail ground below 32 wu in the middle and below 48 wu on the banks |
| keep mask | `w` is 0 within 9 wu of every line the checks walk (both roads, the deck approach, the east return, the dispatch shortcut, the fork crosslink, an environment's outbound, back, intel and drive), within 6 wu of each stop (yard, deck, side room, arrivals, ports) and over the installation (u 100 to 132, out to depth + 12); it rises to 1 over the next 8 wu |
| paint | where retail ground leads, the slope is read from the surface smoothed over 3 wu (`SHADE`) and painted moss below 32°, rock to 46°, cliff past, edges broken by noise (`retail::paint`), with no procedural stone; blended by `w` into the procedural paint |
| rock kit | the bank rock kit gives way: outcrops (`.stone:`), ribs and exit cheeks (`.wall:`) and the wash overhang (`kit::RETAIL_DROPS`), the yard margin batch (`assemble`), and the ridge station's summit gates, the fork's landmark spire and the ridge undercroft with its cave (`kit::RETAIL_STATION_DROPS`), and the veranda. The installation, side room, gate, webs, sanctuary and the gorge dressing stay. On the coast the outcrops, ribs, overhang, margin batch and veranda give way too, with the shore front, the dune shelf and the fork's spire (`kit::COAST_DROPS`); the seabed stays |
| screen | where the checks walk the veranda (no environment, compact, shaped), a retail bank stands in for it (`Layout::screen`): five blocks where the veranda's masses stood (the west wall, beside the dismount up to the rim road, south of the walk, the return at the mouth, the outer headland), 5.5 to 15 wu over the bed, rising over 1 wu inside each footprint, kept 2 wu off every walked line and rising over the next 1 (the wheel tracks), topped with the retail relief. The veranda check counts the ground as a screen (`World::ground_obscures`): the yard hidden from the dismount and the exit from the dismount and elbow, by the veranda's hulls or the ground |
| scenery | the retail placement model (`content/incursion/terrain/placement-stats.json`, embedded) places trees, bushes, boulders and shards (`retail_ground::place_in`) on 1 wu cells where retail ground leads at least 0.9 and at least 10 wu from a walked line, u 8 to len − 8, at most 64 of a class: first a quarter of each class within 24 wu of a line (`SIGHT`, the walker's sightline), then the rest around them; trees first in clumps, 7 times likelier on the first rise above the bed, and the understory up to five times likelier within about 6 wu of a trunk (groves); the Director plants those the map has (`edit.tags` under `objects\nature\`), clear of every hull, in place of its Delta clumps and boulders (`scenery::retail`) |
| coast | a Seafront or Island destination lays the beach family's windows the same way on the bed and the land above it (from 0.5 wu below the bed, `COAST_FOOT`, eased over 1.5 wu): the beach, shallows and sea keep their grades, and on the bed the relief only rises (dunes, knolls, grass rises). The retail paint takes it with Coagulation's ground (`coag_ground`, `coag_rocks`, `blood_cliffs`, the base map's roles); sand tiles keep Zanzibar's beach sand (`hot::BEACH_SAND`). The beach family's placement model dresses it |
| report | the destination's report carries `retail_ground`: span, overlap, each region's origin and windows, and the scenery as `{tag, class, pos, yaw}` |

Edges: the bank field rides the destination's own banks, which rise to
the skyline, so ground never ends in a cut or a drop; the ports stay
procedural for 8 wu and ease in over the next 10. The island's own
patches past v ±96 keep procedural ground. Without a disc, or when it
can't be read, the run logs why and the style stays procedural.

## Rules and limits

- Retail geometry stays on the disc, in the player's data folder and in
  `$RUSH_KEEP`; only the statistics are committed.
- The yard, the roads and the installation stay procedural: the checks
  need their grades and flats.
- Delta's trees are all scenario scenery (82 on 05a); no tree is
  instanced geometry or a decorator. Its instanced geometry is boulders,
  hanging moss, vines and ferns, which `world.instance.set` can't place:
  it takes convex hulls with shader materials, not instance definitions.
  The rest of Delta's density is structure geometry, so retail placement
  densities are low (Delta's densest window holds 16 trees, 19 bushes, 26
  boulders). Counts: [in the game](notes/2026-12-20-retail-ground-in-game.md).
- Retail scenery stands at its tag's own size: the scale field of every
  class is 1.0 at p10, p50 and p90, so `sim.spawn`, which takes no scale,
  matches it.
- An offline region's window edges drop to the void; in a run, regions
  join each other and the destination's banks.
- The route bed is pressed into the ground and can show as a trench.

Numbers: [first look](notes/2026-12-20-retail-ground.md), [in the game](notes/2026-12-20-retail-ground-in-game.md).
