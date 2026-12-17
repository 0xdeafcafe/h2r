# Incursion Fold

Fold is a Studio reference map for a continuous, generated world.
The offline generator uses a fixed watershed and road network here.
It varies the bank edges, optional jumps, incident site, planting and
ground cover. [Encounters](encounters.md) describes how to move from
this study to live choices and persistent visits. The valley, two
tributaries, lake, winding outflow and ravine are authored in metres, Z up.
Studio positions use 3.048 metres per world unit. The roads are graded terrain.
The campaign variant Incursion Fold Cascade has one optional guard detail
at the south ford. The host tracks it while the player explores freely.
The startup script releases the campaign fade. There is no vehicle AI.

## Survey and replay

| Helper | What it checks |
|---|---|
| [ai](ai.md) | Candidate posts and paths across actual ground |
| [bases](bases.md) | Landmark purpose, footprint, grading, entrance and return |
| [stream](streaming.md) | Scenery publication during continuous forward and reverse travel |

The three commands operate offline. Running them leaves the Studio document
and campaign simulation unchanged. Rerun the surveys after placing geometry.

## Initial construction

Build the helper with `go build -o "$TMPDIR/fold" main.go fixtures.go terrain.go pass.go settle.go landscape.go sites.go landcover.go studio.go finish.go rechart.go cascade.go ai.go bases.go stream.go`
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
5. Check `geometry.seams` with `check.run`. Set `env.set` to
   `{"compare":"dynamic"}` and `lighting.bake.auto` to `{"enabled":false}`.
   In Live World, confirm the current area lists the single temple_pool_water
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
| 05a_deltaapproach tower | `trim.png` from `tower_metal_trim` |
| 05b_deltatowers (Regret), BSPs 1 and 2 | `grey_light_scratchy.png` and `grey_dark_scratchy.png` from the two metal shaders’ `bitmap_images[2]` |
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
   generation inputs. [Studio edits](studio.go) use full tag names. Resize
   the imported Fold `coag_grass` bitmap with
   `bitmap.reshape` to 2048 × 2048 DXT1. Save and reopen so
   `bitmap.import` sees the full destination size.
2. Check the cluster again. Use the same whole-BSP editing workflow as
   above with `edit.json`. Inspect `geometry.check` and stop on refusal.
3. Issue the generated `stage.json` Studio methods with their `params` in
   order, checking each returned scenery index against `expect_index`.
   It references local absolute paths to `ground.png`, `wall.png`, the
   three `tower-*.png` sheets and the dirt detail tile. Tower slots also
   affect any fixture using the same shader. It sets the map-local HEV default to `no_door`
   when pods are present. The list contains no save or approval actions.
4. Save, reopen and compare the actual scenery and terrain to the plan.
   Check seams and water again in Dynamic. Run the audit against
   the reopened cluster and scenery block. It samples road centrelines
   about every metre and checks planned clearances and pod contact. Verify handling and
   landing space separately in play.

```sh
"$TMPDIR/fold" audit reopened.json "$TMPDIR/seed73/scene.json" reopened-scenery.json
```

## Rebuild the fixtures and waterfall

Use a fresh Studio package to check the finished terrain before replacing
any copy. Export the finished original Fold cluster with `structure.export`,
collision and portals disabled. Use the export before adding `stone_walls`.
The helper rejects a second pass over the masonry. The helper uses this precise export schema,
including the Z-up conversion in [fixtures.go](fixtures.go).

```sh
"$TMPDIR/fold" rechart finished.glb "$TMPDIR/seed73/ground.png" "$TMPDIR/litfold"
```

Give the helper a new output directory. It writes an OBJ with the native shader names, the two non-colliding
water materials and one local terrain bitmap. Set `max_picture` to 2048
on `structure.import` with title Incursion Fold Cascade, `replace:false` and
`bake:false`. The stone shader covers the conduit supports and emitter
plinth, with a 26.21 m repeat on the plinth. The tapered upper panels use
Regret metal with a reduced highlight mask. The receiver moves with its
tube ends and extends into the floor. The stream and lake share a UV
field. The main fall bows out from its banks and uses one chart across
the full drop. Two strips of the same non-colliding waterfall material
follow the lip and the plume where the flow lands. Their UVs fade towards
the transparent margin as the froth sinks into the water. Retain the
underlying pool for reflections, surface picking and ripple contacts.

Restore the spawn, the scenery palette, scales and rotations,
and all planned positions. Resolve the map-local shader and bitmap names
again before replaying material edits. In `stage.json` rebind `incursion_fold`
to `incursion_fold_cascade` in `params.tag`, `params.value` and `params.bitmap`
when they are strings. Skip `scenario.move` for trees restored at their
planned positions and skip the `coag_grass` import to keep the ground page.
Do not apply the mesh operations twice. Check the reopened triangle count,
roads and scenery. The built-in water ID can change on reimport.
Select the current `temple_pool_water` ID, apply `freshwater` and confirm
`loaded_style` after reopening Live World. Keep lighting dynamic during
iteration. If baking the final map, verify occupied texels with
`h2 lighting measure --pages` on the `lighting.bake` output.

For the integration tests, put the pre-rechart `geometry.read` result in
`saved-mesh.json`, the reopened result in `finished-mesh.json` and its
scenery list in `finished-trees.json`. Keep the two landscape plans as
`rules-42.json` and `rules-73.json` in the same directory. With `survey`
set to that directory, run the full suite from here.

```sh
FOLD_EXPORTS="$survey" go test *.go -v -fold-survey "$survey"
```

## Play the south ford

Use a Cascade campaign package with the unmodified starter encounter
layout. Verify the one starter squad is `courtyard_elites`, the first
character and equipment palette slots match the starter and zone 0 has
one area with six posts. Generate the Studio edits from the [AI survey](ai.md).

```sh
"$TMPDIR/fold" ford posts.json ford-stage.json incursion_fold_pursuit
```

The optional package argument includes surveyed pursuit posts when
available. With **Edit > Allow growing full blocks** enabled, the edits
append area 1 (`ford_approach`) and its positions to zone 0 and add the
area to order 0's primary set. Apply those additions only once. The
original six positions stay in area 0. Omitting the package argument
or using a survey without pursuit legs leaves the order unchanged.

Replay the edits through `script.compile` in Studio and save with
`doc.save`. The unmodified import lacks navigation sectors. The optional
last argument names a new package directory and adds a final `nav.build`
call to the stage. Run it on the saved map. Its anchor follows the first
south ford post in the survey for this seed.
With pursuit posts, Custom Maps lists the result as
`Incursion Fold - Ford pursuit (<seed>)`.

Open the new package with `doc.open`, verify all posts with
`encounters.check` and inspect `nav.pathfinding` before starting a fresh
solo Play session with the agent-enabled game. The original package
remains available for editing.

### Airlift

For Cascade seed 73, add the [Grunt squad](ai.md#optional-grunt-squad)
and replay the opening edits before the final `nav.build`. Use the
finished terrain mesh and the Studio scenery export with the two
spent pods. Set the build directory to `incursion_fold_airlift`.
The start keeps the player's loadout and looks west across the ford.

```sh
"$TMPDIR/fold" opening incursion_fold_cascade-mesh.json incursion_fold_cascade-trees.json opening-stage.json
```

[The ford host](../../../crates/extensions/game/src/agent_methods/incursion/ford.rs)
places two Elites at the most distant pair of posts in area 0.
The first defeat calls a Phantom. A defeat from that flight and at most
one survivor trigger a second flight. The host samples damage, shields
and health during contact within 15 world units. Injuries soften a
pending wave. A hit followed by two seconds in danger grants one boost.

| Contact | Launch delay | Troops | Interval |
|---|---:|---|---:|
| Struggling | 7 s | Two Grunts | 40 ticks |
| Steady | 3 s | Grunt and Elite | 24 ticks |
| Strong | 1 s | Two Elites | 15 ticks |

One scripted aircraft uses the corridor at a time, starting with a
Banshee pass. The host places native troops under the transport during
hover. Without a flight they arrive on foot. Blocked posts wait until
clear. On packages without Grunts, the first two tiers send one Elite.

Defeating both waves and the guards grants an overshield. Progress
during sustained healthy contact earns a Pelican supply drop after
the fight. A battle rifle appears beside the settled capsule. Losing a
guard handle without a recorded defeat fails the encounter.

### Ravine sites

Run `fold spaces mesh.json catalogue_dir exports_dir output_dir` for
the seed 73 valley. The catalogue selects sections from Studio
`geometry.read` exports `cluster:81f01fa4:57.json` and
`cluster:81f01fa4:72.json`. The generated hulls in
`content/incursion/fold` frame the conduit ends and the downstream
recess. Both are exterior studies with solid rock behind them.

The Director weighs travel, facing, bank, range, tier and prior visits.
On the Airlift layout the chosen site starts forming within 20 world
units of its approach. Wire outlines fill over 120 simulation ticks
once materials are ready. Collision waits for a rendered frame and a
clear footprint. Sites persist for the visit. The next objective is a
proposal in [incursion.status](../../../docs/extensions/agent/agent-api-sim.md).
The player can explore either bank during the fight.
