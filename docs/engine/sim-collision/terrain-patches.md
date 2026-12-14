# Terrain patches

Status: Partly built. The grid, the set and the point, ray, box and track queries are built; the wire, the query's extra arm and the Havok keys are separate slices; the draw is built (`game-render` `terrain_draw` and `terrain_light`, "Draw", [native-objects-programs.md](../native-render/objects/native-objects-programs.md#terrain-patches)).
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

`game-render` `terrain_draw` draws a patch as one model on the bodies' stage ([native-objects-programs.md](../native-render/objects/native-objects-programs.md#terrain-patches)), lit by the level's lightmap under it (`terrain_light`), so new ground has the brightness and hue of the level's ground beside it.

```
 5 points a patch: 4 corners + centre, 0.05 wu under the surface
      │ ask                                engine::render::ground_light
      ▼
 one ray down a point (10 wu, up to 3 starts 9.5 wu apart)       sim_lightmap::object::point
      │ answer: lightmap texel L, the level's base map texel B    (the object light pass, 16 points a call)
      ▼
 blended a vertex: corners bilinear + the centre's difference x 16u(1-u)v(1-v)
      own = 2L          a base map picture       (the level's pass: surface x L x 2)
      own = 2L x 2B     a detail picture         (the level's pass: detail x base x 2)
      ▼
 models.wgsl: picture x own x (0.5 + 0.5 x strength x min(n.l / max(l.z, 0.25), 2))
```

| Rule | Where |
|---|---|
| A corner is one point for the four patches that share it, so neighbours draw the same light along an edge; the centre's term is zero on every edge | `terrain_light::POINTS`, `blend`; tests `neighbours_share_their_corner_points_and_ask_each_once`, `the_blend_is_the_corners_along_an_edge_and_the_centre_in_the_middle` |
| Level ground under the sun draws `picture x own`, the level's lit colour. A slope facing the light is brighter, up to 1.5 times; one facing away draws half | `AMBIENT_SHARE`, `lighting`, `model_gpu::lit`; tests `a_flat_patch_under_a_known_sample_draws_the_levels_lit_colour`, `a_slope_facing_the_sun_is_brighter_than_one_facing_away` |
| A point with no answer (not sampled yet, or no level ground within reach below it) takes the mean of the patch's others; a patch with none draws `own` 1, the picture whole | `PatchLight::of`, `DEFAULT_LIGHT`; test `a_patch_with_no_sample_draws_the_default_and_a_missing_point_takes_the_others` |
| A point is asked once; one answered with nothing is asked again when its height moves 0.5 wu | `Samples::wanted` |
| Under Lighting Dynamic the slope's term takes the strength of the light that casts over the level's own sun; under every other lighting it is 1 | `terrain_light::live_strength` ([day-night.md](../native-render/lighting/day-night.md), "Strength") |
| A shader on a `detail_blend` template draws its first detail map, tinted by the level's base map texel at the points; any other draws its base map | `instance_draw::picture_index`, `terrain_light::vertex_lights` |
| The instances' `draft` light model is flat and carries no light a vertex | `instance_draw` test `each_light_model_is_a_group_and_draft_is_flat` |

`world.patches` reports each patch's light ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md), "Live terrain patches").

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
| The draw's light, blend, slope term and report | Test: `game-render` `terrain_light::tests`, `terrain_draw::tests`; `native-render` `model_gpu::tests`; `agent` `hot::patches` tests |
| The level's pass is surface x lightmap x 2, and a `detail_blend` ground is detail x base x 2 | Tool: `h2 shader coagulation 'scenarios\shaders\multi\halo\coagulation\coag_ground'` (template `tex_bump_detail_blend_detail`) |

## Not verified

| What | Would verify it |
|---|---|
| A ray exactly on a patch's far edge with no neighbour misses | a test beside a seam in a running match |
| Dropping a duplicate lattice cell and patches past 256 inside `publish` suits the wire layer | the wire slice refuses both before it publishes |
| A drawn patch matches the level's ground beside it in brightness and hue, with no step at its edge | a frame on Coagulation, and `world.patches` `light` beside `render.object` `lighting` of an object on the patch |
| A ray from under a patch reaches the level's ground where the patch stands more than 29 wu above it, or over a live hull | `world.patches` `light.source` and `samples` there |
| The slope's share (`AMBIENT_SHARE` 0.5) reads as the level's own slopes do | a frame of a raised patch beside a level hill at the same hour |
| Under Lighting Dynamic a patch follows the level's ground through the day | frames at noon, dusk and night beside the level's ground |

## Related

[collision-queries.md](collision-queries.md) (the whole query's extra arm), [havok-structure.md](../sim-havok/havok-structure.md) (live faces), [actors-on-live-ground.md](../sim-ai/actors-on-live-ground.md) (an actor's sector on a patch).
