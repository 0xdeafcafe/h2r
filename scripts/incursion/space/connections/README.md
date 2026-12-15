# Connected floor measurements

Feed complete Studio `nav.pathfinding` sector pages as JSONL. Add the source
map to each sector and keep non-floor sectors in the input so that ambiguous
links are identifiable. Use one game per capture. The extractor accepts halo1, halo2 and halo3. Untagged captures require
the explicit source flag. Conflicting game labels fail.

```sh
cat "$CAPTURES"/*.jsonl | go run scripts/incursion/space/connections/main.go -game halo2 > stations.jsonl
```

Input fields are `map`, `bsp`, `sector`, `index`, `links`, `ring`, `center`,
`floor` and optional `game`. The output contains scalar observations only.

| Field | Interpretation |
| --- | --- |
| game, map, bsp, run, step | Source, run ID and zero-based station |
| area | Approximate connected floor footprint in square world units |
| degree, branch | Distinct floor neighbours of this sector, branch when at least three |
| rise, delta_area | Signed change from previous station, zero at the start |
| rejoin | Two distinct nearby neighbours connect locally without going through this sector |
| pinch | Strict interior area minimum relative to both adjoining stations |

`pinch` uses the next station. Exclude it from predictors of future geometry.

## Sampling

Within a map and BSP, link i begins at ring vertex i. Require two distinct
floor owners and exactly reversed, nondegenerate edge endpoints. Ignore
ambiguous, orphan and non-floor links. Sort by sector and link for repeatable
tie breaks. From each unused seed run Dijkstra through shared edge midpoints
and sector centres to the first settled distance at least 35 world units or
the farthest reachable centre. Interpolate every 5 units of 3D path length.
Keep 3–8 stations spanning at least three sectors. Reserve accepted paths
against reuse and stop at 400 stations per BSP. Lower sector numbers get
priority in saturated BSPs.

Flood from the station sector over shared edges entering a sphere of radius
4. Scan the horizontal union of the reached rings with cells of side 0.25.
Count a cell once when its centre lies on a floor projection and the whole
cell fits within the radius-4 disc. This bounds contributions from large
triangles and overlapping projections. Very thin strips can alias or vanish.
Reject a complete candidate run if any station returns zero area.

These are graph and projection estimates. Branches can reflect tessellation.
The data does not establish body clearance, a traversable route or actor
behaviour. Group shared campaign geometry together across training and
evaluation. Map names alone can split overlapping BSPs across folds.

## Overlap audit

```sh
cat "$CAPTURES"/*.jsonl | go run scripts/incursion/space/connections/overlap/main.go -game halo2 > overlap.json
```

The audit sorts each floor ring's exact XYZ triples, normalizes signed zero
and hashes the vertex list internally. Winding and starting vertex do not
matter. Repeated rings within one BSP count once. The result exports no
vertices or hashes.

* `pairs` gives all nonzero pair intersections, including same-map BSPs.
* `fold_groups` groups maps transitively on any exact floor match, including
  proposed exclusions. Even a small shared object can join maps. A distinct
  placement, translation or coordinate perturbation may evade this check.
* `plan` processes the largest distinct floor sets first, breaking ties by
  map then BSP. `repeated_in_kept` counts exact matches against the union
  of previously retained BSPs. `suggest_omit` flags at least 80% overlap.
  This heuristic supports sensitivity analysis and may discard novel
  sectors. Nothing is removed automatically. Re-audit any subset used for
  evaluation and record which BSPs are included.

## Excluding all shared floor geometry

```sh
cat "$CAPTURES"/*.jsonl | go run scripts/incursion/space/connections/main.go -game halo2 -unique-floors > unique-stations.jsonl
```

Supply all maps in **one invocation**. The extractor computes the same exact
ring signatures as the audit. If a signature occurs in two or more distinct
(map, BSP) groups, every copy is excluded before graph construction,
including its first appearance. These sectors still count as link owners
so removing an ambiguous edge owner cannot create a shortcut. Stderr gives
the excluded floor count. Duplicates confined to one BSP remain eligible.

This mode runs independently of the audit's 80% recommendation. It changes
connectivity, local area and which paths are available. The retained set
will underrepresent shared places and may contain very few runs for a map.
Translated copies, minor geometric differences and coincident scalar
measurements can still occur across folds.

## Preparing a game inventory for training

Run one command per game from the repository root. The command accepts
`halo1`, `halo2` or `halo3`.

```sh
scripts/incursion/space/connections/fit-inputs.sh halo2
```

The wrapper uses the Go standard library with `main.go -game halo2 -fit-inputs`.
It reads `$RUSH_KEEP/corpus/full/<game>-inventory.json`, an array containing
one entry per map with `map`, `mode` (sp or mp) and `status`. Official maps
require `status: "ok"` by default. An independent `nav_status` takes precedence
so a capped material survey can still supply verified navigation. This requires
`nav_status: "ok"`, `nav_errors: 0`, `pathfinding.sectors` matching total BSP
sectors less declared broken indices and `pathfinding.links` matching the raw
BSP link total. Reported navigation errors exclude a map in either case.
Coverage retains the overall status and records `qualification` as `inventory`
or `nav.pathfinding` after verification.

Entries marked `custom: true` remain in coverage as `custom_excluded` and increment `custom_maps_excluded`. They cannot contribute or remove floors. An optional game tag must agree. Raw Studio captures stay
in `$TMPDIR/navstudy` for Halo 2, `$TMPDIR/navstudy-halo1` for Halo 1 and
`$TMPDIR/navstudy-halo3` for Halo 3. Use the exact inventory map name for
each file pair.

* `<map>.counts` contains Studio's BSP summaries. Broken indices must be
  distinct, in range and absent from the capture.
* `<map>.jsonl` contains every remaining sector exactly once in global
  index order. Map identity, game when tagged, link bounds, BSP membership
  and counts must agree. A `.partial` file marks an unfinished capture.
* Missing or invalid pairs are recorded as unavailable and excluded as
  whole maps. Missing inventories, duplicate map IDs and unsupported modes
  on eligible entries fail the invocation.

All validated maps enter one shared-floor exclusion pass **before** splitting
by mode. An exact floor ring found on multiple maps loses every copy.
When the same ring occurs across BSPs of just one map, the full fit keeps
the lowest BSP number and breaks ties by lowest sector number. The retained
sector keeps its original links. Runs never join BSPs. Duplicates confined
to one BSP are unchanged. The standalone `-unique-floors` command still
excludes all copies across BSPs.

Coverage reports `within_map_floor_sectors_removed` and
`across_map_floor_sectors_removed` per map and in total. Cross-map removal
takes precedence, so the two totals sum to `shared_floor_sectors_removed`.
Rerun after new captures arrive, since later maps can remove floors
from earlier ones. This operation checks exact floor duplication and
station identity. It does not discard independently encountered stretches
with equal scalar measurements.

Each successful invocation replaces both `sp/stations.jsonl` and
`mp/stations.jsonl` in `$RUSH_KEEP/corpus/full/paths/<game>/`, even when
one split is empty. Each row carries the game and mode. The last file
written is `coverage.json`. Check its inventory and station SHA-256 values,
per-map states, broken sector counts, run totals and retained floor counts
before training. An empty split or unavailable map supplies no evidence.
The standalone overlap command above is scoped to Halo 2.

A multiplayer floor can therefore remove the matching campaign floor, and
a campaign floor can remove the matching multiplayer floor. This deliberate
whole-title check compares exact floor signatures only. It passes no
learned labels, targets or fitted weights between modes. The separate
`nav.bots` multiplayer dataset does not enter this native-floor check.
