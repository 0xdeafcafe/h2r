# Terrain patches

Status: Partly built. The grid, the set and the point, ray, box and track queries are built; the wire, the query's extra arm and the Havok keys are separate slices; the draw is built (`game-render` `terrain_draw`, [native-objects-programs.md](../native-render/objects/native-objects-programs.md#terrain-patches)).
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

## Not verified

| What | Would verify it |
|---|---|
| A ray exactly on a patch's far edge with no neighbour misses | a test beside a seam in a running match |
| Dropping a duplicate lattice cell and patches past 256 inside `publish` suits the wire layer | the wire slice refuses both before it publishes |

## Related

[collision-queries.md](collision-queries.md) (the whole query's extra arm), [havok-structure.md](../sim-havok/havok-structure.md) (live faces), [actors-on-live-ground.md](../sim-ai/actors-on-live-ground.md) (an actor's sector on a patch).
