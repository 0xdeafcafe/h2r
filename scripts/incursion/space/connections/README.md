# Connected floor measurements

Feed complete Studio `nav.pathfinding` sector pages as JSONL. Add the source
map to each sector and keep non-floor sectors in the input so that ambiguous
links are identifiable. Use one game per capture. Untagged captures require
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
