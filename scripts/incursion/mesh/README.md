# Incursion convex geometry pilot

Use a private Ick socket with H2_STUDIO set. From this directory, capture
twelve offline director.incursion geometry receipts, then fit and compare.
The capture requires jq and h2 on PATH or H2_BIN. The output is diagnostic.
The game does not load it.

```sh
bash capture.sh "$TMPDIR/mesh-sites"
go test main.go mesh.go main_test.go
go run main.go mesh.go "$TMPDIR/mesh-sites" "$RUSH_KEEP/mesh-pilot"
```

Freight and landing supply training profiles. Shore supplies evaluation
profiles. Each uses index 1, north, split, both widths and both exits.
Only starter human and Forerunner solids participate. Each profile is
the first occurrence of 20 normalized support insets rounded to 0.001
for deduplication. Repeated profiles count once across all files, in
training-first order. The kit supplies position, orientation in world
axes, box dimensions and material. This study does not generate layouts.

Each net uses six tanh units and a linear readout clipped below zero at
inference. Three seeds train for 300 shuffled passes. summary.json
records mean squared error over the 20 measurements on unique shapes.

- net compresses a complete profile. Reconstruction sees the target.
- generator predicts it from box dimensions, aspect ratios and material.
  Compare to the box, mean profile and nearest input in feature space.
- corners predicts eight hidden corner cuts given twelve edge cuts.
  Its file includes separate eight-coordinate errors against the average,
  nearest outline and maximum incident edge inset. This last rule is a
  geometric lower bound on each corner cut.

Seed 7 emits architecture-only OBJ triangle soups and paired statistics for
each shore site. These include familiar and novel profiles. RawBlocks counts
new hull/segment intersections before preserving the three exact walk
supports named by Ick. NewBlocks counts them after preservation. The two
polylines are to_deck and stores_walk. The sweep mirrors the constants in
pathfind::incursion::blocks_walk. Invalid counts hulls with fewer than four
faces after clipping. Neither check proves topology, ground contact,
navigation, visibility, aesthetics or runtime acceptance. Never publish
these files as a checked region.
