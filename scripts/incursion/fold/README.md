# Incursion Fold

Fold is a Studio reference map for a continuous, generated world.
The offline generator uses a fixed watershed and road network here.
It varies the bank edges, optional jumps, incident site, planting and
ground cover. [Encounters](encounters.md) describes how to move from
this study to live choices and persistent visits. The valley, two
tributaries, lake, winding outflow and ravine are authored in metres, Z up.
Studio positions use 3.048 metres per world unit. The roads are graded terrain.
There is no vehicle AI, active encounter or mission script in this pass.

## Initial construction

Build the helper with `go build -o "$TMPDIR/fold" main.go fixtures.go terrain.go pass.go settle.go landscape.go sites.go landcover.go studio.go`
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

## Generate a landscape pass

Keep the settled map as an immutable base. Start each seed with the same
cluster from `geometry.read` and the full `scenario.list` scenery block.
Applying a second seed over a dressed scene would compound the grading
and duplicate scenery. Use a fresh copy for each Studio preview.

Use `bitmap.export` with these local sources before changing the bindings.
Keep the exports, generated texture sheets and map package out of Git.

| Source | Inputs in the tiles directory |
|---|---|
| Settled Fold | `grass.png` from the imported grass, `sand.png` from the sand-filled granite slot, `cliff.png` from cliff_walls |
| 05a_deltaapproach | `ground_moss_a.png`, `granite_mossy.png`, `detail_dirt.png` |
| Coagulation | `coag_rocks.png` |

```sh
"$TMPDIR/fold" landscape settled.json scenery.json tiles 73 "$TMPDIR/seed73"
"$TMPDIR/fold" landscape settled.json scenery.json - 42 "$TMPDIR/seed42"
```

A dash skips texture baking and Studio staging. Both modes produce
`edit.json` for `mesh.apply` and `scene.json` for inspection. Jump lips,
headings and approach points use metres and radians. Object positions
use Studio units. Both shoulders compete for a jump on each bank.
An unsuitable bank gets no jump. The roadside incident needs room for
both hulls, dry ground and a view from the road. It can be absent.
The spray anchors follow the largest vertical break in the water part.

1. Check the original cluster, material order and scenery against the
   generation inputs. The bindings in [studio.go](studio.go) apply only
   to this import. Resize the local grass bitmap `0x012c1fb8` with
   `bitmap.reshape` to 2048 × 2048 DXT1. Save and reopen so
   `bitmap.import` sees the full destination size.
2. Check the cluster again. Use the same whole-BSP editing workflow as
   above with `edit.json`. Inspect `geometry.check` and stop on refusal.
3. Issue the generated `stage.json` Studio methods with their `params` in
   order, checking each returned scenery index against `expect_index`.
   It references local absolute paths to `ground.png`, `wall.png` and
   the dirt detail tile. It sets the map-local HEV default to `no_door`
   when pods are present. The list contains no save or approval actions.
4. Save, reopen and compare the actual scenery and terrain to the plan.
   Bake lighting and check seams and water again. Run the audit against
   the reopened cluster and scenery block. It samples road centrelines about every metre
   and checks planned clearances and pod contact. Verify handling and
   landing space separately in play.

```sh
"$TMPDIR/fold" audit reopened.json "$TMPDIR/seed73/scene.json" reopened-scenery.json
```
