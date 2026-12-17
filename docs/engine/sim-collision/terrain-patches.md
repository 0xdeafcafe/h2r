# Terrain patches

Status: Partly built. The grid, the set and the point, ray, box and track queries are built; the wire, the query's extra arm and the Havok keys are separate slices; the draw is built (`game-render` `terrain_draw` and `built_light`, "Draw", [native-objects-programs.md](../native-render/objects/native-objects-programs.md#terrain-patches)).
Code: `crates/engine/sim-collision/src/patches.rs` (`Grid`, `Set`, `publish`, `height`, `segment`, `in_box`, `along`, `face`). Tests: `crates/engine/sim-collision/src/patches/tests.rs`.
Switch: none.

A patch is a 32 wu square of ground held as 65 x 65 heights, 0.5 wu apart. Every consumer reads the same two triangles a cell, so a ray, a Havok box query and a drawn mesh agree. Nothing stores a triangle: a key is `(slot, generation, cell, triangle)` and the face is computed from the grid. Float maths, not retail; with no patch published every query answers as it did.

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

## Set and publish

`Set` is immutable: a lattice map from `[i, j]` to slot, a grid a slot and a 7-bit generation a slot. `Set::with` builds the next set from a list of grids.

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
| `height(set, x, y)` | `Point {z, normal, cell, hole}` | one lattice lookup, one triangle; a point on a patch's far edge belongs to the next patch |
| `segment(set, start, delta, limit)` | `HullHit` of the first triangle crossed from above | `delta . n < 0` only, so a patch that appears over a body does not trap it; fraction below `limit` |
| `in_box(set, min, max, cap, out)` | keys of the cells the box meets; returns the keys dropped past `cap` | a planar cell is key triangle 0 alone, a bent cell triangles 0 and 1 |
| `along(set, from, to, radius, cap, out)` | the same for the cells within `radius` of a track | a row at a time, so a long diagonal ray yields its cells, not its box |
| `face(set, slot, generation, cell, triangle)` | `Face` (4 corners for a planar quad, else 3) | `None` for a stale generation, an empty slot, a hole, a bad cell, or triangle 1 of a planar cell |

`segment` clips the track to the set's lattice box, walks the lattice cells the xy track crosses (32 wu), skips a patch whose z range the segment misses, then walks the grid cells (0.5 wu) in order, skipping holes and cells whose four corners miss the segment's z range. The first cell with a hit answers. A hit on a shared edge counts on both sides (`EDGE` slack).

`in_box` and `along` append keys `(slot, generation, cell, triangle)` as `(u8, u8, u16, u8)`, with cell `r * 64 + c`. They keep the first `cap` keys found and sort what the call appended, ascending, the order of the live key. `cap` counts this call's keys, not those already in `out`. Both reject by z at patch and cell.

## Draw

`game-render` `terrain_draw` draws a patch as one model on the world pass ([native-objects-programs.md](../native-render/objects/native-objects-programs.md#terrain-patches)). Built ground (the patches, and the `quick` live instances) is lit by the sun and the sky directly, baked against the ground as it stands (`built_light`). It reads no lightmap: a level made on demand has none, and one under new ground is wrong for it.

```
 a patch or instance set or removed, or the sun moved 2 degrees
      │ the patches and instance groups within 64 wu of the change        built_light::frame, game thread
      ▼
 "built-light" thread: bake(points, Scene, to_light)
      │ a vertex:  sky share = open rays / 16 cosine-spread rays on its side     (every other patch sample,
      │            sun share = 1 ray towards the light that casts                 the rest from neighbours)
      │ against:   every patch (the height grids)   patches::segment
      │            the instances' hulls             hulls::enter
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
| Sun step | 2 degrees: the sun's direction moves that far before every share is baked again; its colour and strength cost no bake | `SUN_STEP_COS` |
| Sky floor | 0.2: a crevice is never black; a face turned straight down takes 0.5 | `SKY_FLOOR`, `SKY_UNDER` |
| Until a first bake comes back | the model draws open to the whole sky and sun (`source: "pending"`); a patch edited keeps its last bake until the next lands | `built_light::frame` |
| `draft` instances | flat, no light a vertex | `instance_draw::lighting` |

Incursion builds rooms outside the start pad's lightmap. For that map,
`built_light::Balance` keeps 55% of the outdoor record's direct sun and
adds a cool share of that sunlight to the upper and lower hemispheres.
The ambient multiplier is `0.55 + 0.45 × sky share` so a roof still admits
indirect light.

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

A shader on a `detail_blend` template draws its first detail map times twice its base map's mean colour; any other draws its base map (`instance_draw::picture_index`, `read_picture`, `tinted`).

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
