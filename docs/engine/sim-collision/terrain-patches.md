# Terrain patches

Status: Runtime terrain sections feed collision queries, Havok faces,
visibility and the [world pass](../native-render/objects/native-objects-programs.md#terrain-patches).
Code: `crates/engine/sim-collision/src/patches.rs` and `patches/section.rs`. Tests: `crates/engine/sim-collision/src/patches/tests.rs`.
Switch: none.

A patch is a 32 wu square of ground held as 65 x 65 heights, 0.5 wu apart.
Each grid compiles to an indexed surface shared by collision, lighting and
drawing. Keys remain `(slot, generation, cell, triangle)`, independent of
the order of the surviving triangles. With no patch published the extra
collision path stays idle.

## Data

```
 lattice cell [i, j]  ->  world x 32i .. 32i+32, y 32j .. 32j+32          one patch a cell
 samples 65 x 65, index r*65 + c   (c along +x, r along +y)
 z(c, r) = (z0 + h[r*65 + c]) / 512 wu
 cell (c, r): p00 ─ p10         triangle 0 = p00 p10 p11     counter-clockwise seen from above
              │  ╱  │           triangle 1 = p00 p11 p01
              p01 ─ p11         planar when h00 + h11 == h10 + h01 (integers): one quad p00 p10 p11 p01
```

| Constant | Value | Meaning |
|---|---|---|
| `SIZE`, `CELLS`, `SAMPLES`, `CELL` | 32 wu, 64, 65, 0.5 wu | patch side, cells and samples a side, cell side |
| `Z_UNITS` | 512 | height units in a world unit; `z0` is a whole count of them |
| `MAX_PATCHES` | 256 | the key's slot is 8 bits |

| `Grid` field | Holds |
|---|---|
| `at` | lattice cell `[i, j]` |
| `z0`, `heights` | offset and 4,225 `u16` samples; `Grid::new` refuses any other length |
| `holes` | 64 words; word `r`, bit `c` set means no ground in cell `(c, r)`: no hit, no key, no face |
| `min`, `max` | lowest and highest sample, the patch's z range |

## Runtime sections

`Grid::section` in `patches/section.rs` builds an immutable `Section`.
Its axial BSP splits the longer horizontal axis on cell boundaries. Each
leaf covers at most eight by eight cells (128 triangles). Holes contribute
no triangles.

The compiler drops empty branches, folds single-child splits
and takes bounds only from vertices used by solid cells. A full grid has
127 nodes including 64 leaves. A grid of holes has no nodes or bounds.
This tree belongs to the streamed patch.

The scenario's loaded structure
and its navigation records stay in place.

| Read | Result |
|---|---|
| `positions()` | 4,225 world positions in sample order |
| `triangles()` | Two triples of `u16` indices per solid cell, in row order. Both begin at the lower-left sample |
| `bounds()`, `node_count()` | Optional world bounds and total nodes including leaves |
| `leaves()`, `leaf_triangles(leaf)` | Leaf bounds and the subset of the shared indices inside each leaf |
| `visit_leaves(test, visit)` | Skip every descendant of a rejected box |
| `any_visible(test)` | Stop at the first accepted leaf |

Staging can compile sections before the game tick and hold their
`Arc<Section>` handles until publication. A weak cache keyed by the
source grid allocation shares the result with the renderer and other
collision snapshots. A section keeps its source grid alive, preventing
address reuse while the section is held. An old snapshot remains valid
after a replacement and releases its geometry when the last reader drops it.

## Set and publish

`Set` is an immutable lattice map from `[i, j]` to a slot holding one
section and a 7-bit generation. `Set::with` reuses every retained section.
Read `current()`, then `slot_at(at)` and `section(slot)` on the same
snapshot to inspect the installed mesh and BSP.

| Change to a cell | Slot | Generation |
|---|---|---|
| Same `Arc<Grid>` | kept | kept |
| Another `Arc<Grid>` | kept | +1 |
| Gone | freed | +1 |
| New | lowest free slot | the slot's own, already bumped when it was freed |

The first grid for a lattice cell wins; grids past 256 are dropped. `publish` applies `with` to the current set under a mutex and sets one atomic, so `any()` and `current()` cost one load when nothing is published. An empty set stays held internally, so a slot keeps its generation across a clear. `register` and `registered` say that a reader exists, as `hulls::register` does.

## Queries

| Function | Answer | Notes |
|---|---|---|
| `height(set, x, y)` | `Point {z, normal, cell, hole}` | one triangle with the seam ownership described below |
| `segment(set, start, delta, limit)` | `HullHit` of the first triangle crossed from above | `delta . n < 0` only, so a patch that appears over a body does not trap it; fraction below `limit` |
| `in_box(set, min, max, cap, out)` | keys of the cells the box meets; returns the keys dropped past `cap` | a planar cell is key triangle 0 alone, a bent cell triangles 0 and 1 |
| `along(set, from, to, radius, cap, out)` | the same for the cells within `radius` of a track | a row at a time, so a long diagonal ray yields its cells, not its box |
| `face(set, slot, generation, cell, triangle)` | `Face` (4 corners for a planar quad, else 3) | `None` for a stale generation, an empty slot, a hole, a bad cell, or triangle 1 of a planar cell |

At an exact seam, the positive side owns the sample, including an explicit
hole. When that side retires, the remaining patch still supplies its outer
edge. At a corner the lookup tries northeast, northwest, southeast and
southwest in that order. Height, rays
along the seam, box and track contacts and `world.patch.at` use this rule.

`segment` clips the track to the lattice box and walks the 32 wu
patches it crosses in XY. Within a patch, each BSP split clips the ray
interval for the two children. A missed height range rejects an entire
subtree. The resulting 64-bit leaf mask filters the 0.5 wu cell walk.
The first hit wins in traversal order, including ties on a shared edge
(`EDGE` slack).

`in_box` and `along` intersect the query box with the tree and visit
the surviving column runs in row order. They append keys
`(slot, generation, cell, triangle)` as `(u8, u8, u16, u8)`, with cell
`r * 64 + c`. They keep the first `cap` keys found and sort the newly
appended keys in ascending order. The cap applies only to this call.

## Draw

`game-render` `terrain_draw` draws a patch as one model on the world pass ([native-objects-programs.md](../native-render/objects/native-objects-programs.md#terrain-patches)). Built ground (the patches, and the `quick` live instances) is lit by the sun and the sky directly, baked against the ground as it stands (`built_light`). It reads no lightmap: a level made on demand has none, and one under new ground is wrong for it.

```
 a change to the ground or a shadow caster, or the sun moved 2 degrees
      │ the patches and instance groups within 64 wu of the change        built_light::frame, game thread
      ▼
 "built-light" thread: bake(points, Scene, to_light)
      │ a vertex:  sky share = open rays / 16 cosine-spread rays on its side     (every other patch sample,
      │            sun share = 1 ray towards the light that casts                 the rest from neighbours)
      │ against:   every patch (the height grids)   patches::segment
      │            instance hulls in a box tree    hulls::enter
      │            the level's drawn triangles      sky_view::Occluders
      ▼
 bodies::ModelLight, 4 bytes a vertex [sky, sun, 0, 255]         its buffer alone is made again
      ▼
 models.wgsl, each frame, in the lightmap page's units:
      e = (mix(ground, upper, 0.5 + 0.5 n.z) + bounce x max(0.5 - 0.5 n.z, 0)) x sky share
        + sun x max(n.l, 0) x sun share
      colour = picture x e x 2
```

| Part | Value | Where |
|---|---|---|
| The sky's upper and lower colours, bounce and sun | Lighting Dynamic's outdoor record of the loaded world, read each frame: followed through the day under Dynamic, the authored day's under every other lighting; a plain day with no world | `built_light::sky`, `cluster_light::ClusterSet::outdoor` ([dynamic-cluster-light.md](../native-render/lighting/dynamic-cluster-light.md)) |
| The light that casts | the live light's direction under Dynamic (the moon at night), else the world's sun | `built_light::to_light` |
| Shadow reach | 64 wu: a ray looks that far for built ground (the level at any distance), and a change relights what lies within it in x and y | `REACH`, `changed`, `box_near` |
| Sun step | 2 degrees. Only direct visibility changes with the sun. Geometry edits also invalidate the affected sky shares. Colour and strength change without a bake | `SUN_STEP_COS` |
| Sky floor | 0.2: a crevice is never black; a face turned straight down takes 0.5 | `SKY_FLOOR`, `SKY_UNDER` |
| Until a first bake comes back | the model draws open to the whole sky and sun (`source: "pending"`); a patch edited keeps its last bake until the next lands | `built_light::frame` |
| `draft` instances | flat, no light a vertex | `instance_draw::lighting` |

Repainting a surface keeps its sky and sun shares when the vertex positions
and normals match in order. A reordered model gets a fresh bake. Heights,
holes and changes to a hull's opacity affect nearby receivers. Moving a
fixture rebakes the faces within its reach along with the light on objects.

Incursion builds rooms outside the start pad's lightmap. For that map,
`built_light::Balance` keeps 55% of the outdoor record's direct sun and
adds a cool share of that sunlight to the upper and lower hemispheres.
The ambient multiplier is `0.61 + 0.39 × sky share` so a roof still admits
indirect light.

Incursion's light fixtures (`starter/forerunner_light` faces: a light well,
a lit column, a console) also light the built faces turned towards them.
There are no trim strips: walls and rims stay unlit. Within 12 wu, and with
no solid in between, the fixtures add up to 0.5 to the ambient share, so a
stores room reads from its well and column alone. A room with neither
stays dim. `Scene::glow` bakes this
with the shares, once per change of the built set, never per frame.

Terrain, `quick` structures and objects standing on them
share this lighting. The sun's visibility and the reported `sky_seen`
remain the bake's ray measurements.

A solid with `starter/forerunner_glass` on every face admits sun, sky
and local fixture light. Its planes still support objects. The surrounding
frame casts a shadow even when it shares the same instance as the pane.

Under Dynamic, Incursion resolves the casting light once per frame from
the map's sky tag, clock and live overrides. The same direction drives
the terrain, structures and shadow rays even when the launch pad leaves
the view. With live geometry present and no visible BSP parts, the world
stage updates the sun and moving shadows without drawing the pad.

Cost. A patch is 4,225 sun rays and 1,089 x 16 sky rays, about 21,650 rays, on one background thread; `world.patches` gives the measured `ms` a patch. A change to one patch relights at most the 25 patches of the 5 x 5 cells about it. A patch holds 16.9 KiB of light on the CPU and on the GPU. The level's triangles are held once a level for the rays (`sky_view::occluders`, set at the world's load).

Under Lighting Dynamic built ground also joins the live sun ([dynamic-lighting.md](../native-render/lighting/dynamic-lighting.md)):

| Role | How |
|---|---|
| Caster | each drawn model within 128 wu of the camera is a mesh of the sun's moving map (`built_light::casters`, `SunMesh`, about 0.2 MiB a patch). The map reaches 64 wu toward the light even when the base level holds only a small pad. |
| Receiver | a second pipeline of the world pass reads the sun's block and maps (`model_gpu::receive_source`, group 3): the sun takes the block's tint, strength and exposure as the cluster stage does, and where the moving map covers a fragment its lit fraction stands in the baked sun share's place, so a vehicle or an enemy shadows built ground. Past the map the baked share is the shadow |

Under every other lighting the baked share is the whole shadow.

An object over built ground is lit from the same rays at its own point, not from the lightmap below (`built_light::BuiltGround`, the level-light seam, [native-objects-programs.md](../native-render/objects/native-objects-programs.md), "Object lighting"): when the nearest ground within 2 wu under its sphere is a patch or an instance, its ambient is the sky it sees, its primary the sun where nothing stands between. Any other object keeps the level's lightmap sample.

A shader on a `detail_blend` template draws its first detail map times twice its base map's mean colour; any other draws its base map (`level_objects::ground::picture`: `picture_index`, `tinted`).

`world.patches` reports each patch's light and `world.instances` each instance's ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md), "Live terrain patches").

## Rules and limits

| Rule | Where |
|---|---|
| A hole cell gives no hit, key or face; `height` reports `hole` | `Grid::hole`; tests `a_ray_through_a_hole_passes_and_one_beside_it_hits`, `height_flags_a_hole` |
| A key from before a change or removal is stale | `face`; test `face_refuses_a_stale_generation_an_empty_slot_a_hole_and_a_bad_cell` |
| Generation is 7 bits and wraps | `Set::with`; a key lives one Havok step, so 128 generations do not alias in practice |
| The global set belongs to one test | `a_published_set_is_read_and_a_cleared_one_is_gone`; other tests build a `Set` with `Set::new().with(..)` |

## Evidence

| Claim | Label |
|---|---|
| Queries, keys and generations behave as above | Test: `crates/engine/sim-collision/src/patches/tests.rs` |
| BSP traversal covers exactly the indexed surface | `the_section_mesh_and_leaves_partition_exactly_the_non_hole_triangles`, `split_plane_rays_and_diagonal_crossings_match_an_exhaustive_surface_walk` |
| Visibility skips empty nodes and stops on a visible leaf | `bsp_bounds_ignore_unused_peaks_and_frustum_checks_stop_at_the_first_visible_leaf` |
| Edge contacts survive a neighbour's retirement | `retiring_a_patch_preserves_edge_contacts_and_invalidates_only_retired_box_keys`, `patch_at_keeps_the_shared_edge_when_the_positive_side_retires` in the agent |
| Slot, generation and key layout | Design |
| The rays, the shares, the reach of a change, the object's light and the shader's arithmetic | Test: `game-render` `built_light::tests`, `terrain_draw::tests`, `instance_draw::tests`; `native-render` `model_gpu::tests`; `agent` `hot::patches` tests. Written, not run |
| The cluster stage's light: `hemisphere(n) + bounce + sun x n.l x lit`, in the page's units | Code: `shaders::psh::DYNAMIC_LIGHT_WGSL` (`xps_dl_light`) |
| A `detail_blend` ground is detail x base x 2 | Tool: `h2 shader coagulation 'scenarios\shaders\multi\halo\coagulation\coag_ground'` (template `tex_bump_detail_blend_detail`) |

## Not verified

| What | Would verify it |
|---|---|
| A ray exactly on a patch's far edge with no neighbour misses | a test beside a seam in a running match |
| Dropping a duplicate lattice cell and patches past 256 inside `publish` suits the wire layer | the wire slice refuses both before it publishes |
| Any of the draw's light on a GPU: the stream, the frame's rows, the receiving pipeline's shader and its sun group | a frame of a built hill and a site's walls on the empty scenario and on Coagulation, Lighting Retail and Dynamic |
| Under Dynamic built ground matches the level's ground beside it, and under Retail it sits well beside a lightmapped level | the same frames; `world.patches` `light.sun_colour` and `sky` beside `render.cluster.*`'s outdoor record |
| The world pass and the sun block share clip w and world space, so the receiving pass looks the maps up at the right place | under Dynamic, a vehicle's shadow on a patch lies under the vehicle |
| A patch and the moving sun map agree: no acne on a patch that casts on itself | a low sun over a ridged patch under Dynamic |
| The bake's time a patch (estimated 5 to 40 ms from the ray count) and the time to relight 25 | `world.patches` `light.ms` and `relit` after one `world.patch.stroke` |
| A running day relights every patch each 2 degrees without falling behind | `sun.time.speed` up with 100 patches live, `light.sun` beside the live sun |
| An object over built ground reads the bake's rays, and one beside it the lightmap | `render.object` `lighting` of an object on a patch behind a ridge and of one on the level |

## Related

[collision-queries.md](collision-queries.md) (the whole query's extra arm), [havok-structure.md](../sim-havok/havok-structure.md) (live faces), [actors-on-live-ground.md](../sim-ai/actors-on-live-ground.md) (an actor's sector on a patch).
