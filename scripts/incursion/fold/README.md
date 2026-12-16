# Incursion Fold

Fold is a single Studio campaign map for environment review. The valley, two
tributaries, lake, winding outflow and ravine are authored in metres, Z up.
Studio positions use 3.048 metres per world unit. The roads are graded terrain.
There is no vehicle AI, active encounter or mission script in this pass.

## Initial construction

Build the helper with `go build -o "$TMPDIR/fold" main.go fixtures.go terrain.go pass.go settle.go`
in this directory. Run `go test *.go` for drainage, ford and ground checks.

Use Studio's `structure.export` on BSP 0 of the supplied `halo1:a30` and
`halo1:a50` documents with portals and collision off. Use `bitmap.export`
for Coagulation's `coag_grass` and `coag_sand`. Keep exports local.

```sh
"$TMPDIR/fold" a30-0.glb a50-0.glb coag_grass.png "$TMPDIR/valley"
```

The output contains the ground, water and fixtures in `fold.obj`, a material
file, grass bitmap, `groves.json` and `fixtures.json`. The latter records
the source, cluster IDs, purpose, transforms, shader names and triangle
counts. The emitter, fixed ravine conduits and lift pad are static geometry.

Use `structure.import` once for a **new** map with title Incursion Fold,
kind campaign, template empty, base_environment true, up z and bake false.
Move starting location 0 to [-8.202, 8.858, 1.632], facing -2.36 radians.
Use `scenario.add` and `scenario.set` for the scenery palette indices, scales
and yaw in the grove file. Set sky_bsp_00 fog_a[0] colour to [0.51, 0.64,
0.72], max_density to 0.68, start_distance to 8 and opaque_distance to 116.
Save the map with `doc.save`.

## Edit the existing structure

1. Reopen the saved package with `doc.open`. Read the cluster using
   `geometry.list`, `geometry.open` and `geometry.read`. Close the target.
   The pass assumes the initial Fold topology and material order. Compare
   the complete starting mesh before applying operations to a working copy.
2. Run `"$TMPDIR/fold" pass terrain0.json ops.json`. The operations grade
   both routes and the ford, shape the bed, redistribute faces across the
   three existing ground parts, adjust ripple scale, extrude shelves and
   boulders and subdivide the shoreline.
3. In Studio, use `bitmap.import` for the map-local granite_mossy base
   bitmap with the sand export. Verify the bitmap's uses on that map.
   Use `bsp.whole.open` and `mesh.apply` on the cluster with the generated
   ops. Inspect `geometry.check` and save through Studio. The grown section
   uses Studio's unverified geometry workflow. Retain the original package.
4. Reopen and read the triangulated result and `scenario.list` scenery.
   Run `"$TMPDIR/fold" settle terrain1.json trees.json plants.json`.
   Use `scenario.move` on the returned scenery indices and save. The survey
   samples centreline grades and tree clearances. It cannot certify handling.
5. Check `geometry.seams` with `check.run` and run `lighting.bake`. In
   Live World, confirm the current area lists the single temple_pool_water
   part. Use `water.tool {"built_in_style":"freshwater"}` and verify the
   loaded style with `water.list` after reopening. Keep the water package
   item enabled alongside the map. A standalone map omits the override.
   See [Studio water](../../../docs/apps/studio/water.md).
