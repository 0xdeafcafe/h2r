# Multiplayer bot mesh walks

This is an offline dataset from Studio `nav.bots`. The geometry comes from
the bot navigation builder. It provides no evidence of native campaign
navigation, squad placement, actual travel or player preferences.

Run at the repository root with one inventory and its captures in place.
Use `halo1`, `halo2` or `halo3`, one title per invocation.

```sh
GO111MODULE=off GOCACHE="$TMPDIR/train-gocache" go run scripts/incursion/space/botpaths/main.go -game halo2
```

The extractor reads `$RUSH_KEEP/corpus/full/<game>-inventory.json` and
`$TMPDIR/botstudy-<game>/<map>.json`. Only official `mp` entries with
status `ok` qualify. Each capture records the inventory map, game, source,
mesh origins, Studio counts, polygons and links. Keep global polygon indices
even when out-of-map polygons are omitted. Studio appends BSPs into one
array, so `from` and `to` are global indices, while `poly` is BSP-local.

Both output files live in `$RUSH_KEEP/corpus/full/botpaths/<game>/mp/`.
Rerun after new captures arrive. The output is replaced even if empty.

* `coverage.json` records inventory, capture and station hashes, origins,
  failures, excluded custom maps, measurable polygons, eligible directed
  walks, accepted reciprocal pairs, runs and station counts.
* `stations.jsonl` contains game, mode, source (`nav.bots`), map, BSP, run,
  step, area, degree and signed incoming rise. Keep these records separate
  from native paths throughout training and evaluation. Train the
  [composition model](../composition/) with matching game and mode and a
  separate output directory. At least two independent maps are needed.

## Measurements

A polygon must be in bounds and project to positive area. A pair requires
a complete common edge on exactly two measurable polygons within the same
BSP, opposite polygon winding, and exactly one explicit walk link each way
on that edge. The direction of the link's own endpoint list is irrelevant.
This intentionally skips near matches, partial step seams, jumps, drops,
lifts, one-way paths and inferred connections. Counts refer to pre-pruning
geometry. Filtering and tessellation can change measured branching.

The adapter passes measured polygons to [connections](../connections/)
in memory with `-unique-floors`. Exact shared floors across maps or BSPs
are removed before sampling. The same 5 wu path spacing and 4 wu local
footprint apply. Only current measurements and incoming rise survive.
The extractor discards look-ahead diagnostics such as pinch. The trainer
defines the target using the following station, holds out entire maps and
must not use source or identity fields as predictors. Reverse windows and
overlapping neighbourhoods remain correlated.

## Provenance checks

When present, `studio_map` must match the inventory map. Converted Halo 1
and Halo 3 maps can use the original stem or the matching title prefix.
A missing Studio name leaves `studio_identity` unverified. A conflicting
name excludes the capture.

The in-map polygon total must equal Studio's polygon count minus its
out-of-map count. Optional `retained_polys` and `retained_links` must agree
with the actual in-map records before walk filtering. Record these counts
from the complete paged capture. Do not infer them from an existing file.
Coverage reports `link_coverage` for each included map.

* `all_indices` means all raw link indices appeared exactly once.
* `retained_count` means the independently reported in-map count matches.
* `unverified` means a filtered legacy capture lacks a retained count.
  Its measurements remain usable for exploration, but dropped pages cannot
  be ruled out. With no out-of-map polygons the full link list is required.
