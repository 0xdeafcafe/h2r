# Retail interiors

Status: Partly built. Chunks and joins are cut offline; placing them in a run is a prototype driver outside the repo, and nothing in the Director lays them yet.
Code: cutter [`pathfind::interior`](../../../crates/formats/pathfind/src/interior.rs) (`cut`, `socket`, `join`, `overlap`, `slab`), CLI [`h2 playspace interiors`](../../../crates/apps/h2-tools/src/playspace_interiors.rs). Tests: [interior tests](../../../crates/formats/pathfind/src/interior_tests.rs).
Switch: none.

Incursion interiors built from real Halo 2 rooms: a level's structure BSP
is cut into roofed chunks at its doorways, each doorway kept as a socket,
and chunks from different places are joined where their sockets match.
The chunks are retail geometry, so they live only in `$RUSH_KEEP` and the
player data folder; the repo holds the code and plain numbers.

```
disc map ──h2 playspace interiors──▶ chunks.jsonl  (retail geometry: $RUSH_KEEP only)
                                 └─▶ joins.json    (socket pairs, yaw, offset)
chunks + joins ──place (yaw, offset)──▶ world.instance.set (one slab hull per surface)
```

## How it works

| Step | What |
|---|---|
| read | per structure BSP: cluster bounds (`StructureRender`), portals (`sbsp+0x5c`, 0x24 bytes: clusters `i16` at `+0`/`+2`, polygon at `+0x1c`), collision surfaces of the structure and its instances, each with its shader (collision material row `sbsp+0x0c`, 0x14 bytes, shader at `+0x10`); rings wound to face along their plane |
| group | from the widest unclaimed cluster of at most `MAX_SPAN` (48 wu; wider is outdoors), take neighbours through portals while the group spans at most `CHUNK_SPAN` (32 wu) or the seed's span |
| surfaces | centroid within a member cluster's bounds + 0.5 wu, every corner within the group's bounds + `REACH` (2 wu) |
| keep | span at least `MIN_SPAN` (3 wu); `ROOFED`: downward area at least 0.6 of upward area; at least one socket |
| socket | a portal with one side in the group, normal within `UPRIGHT_NZ` (0.35) of level, width 0.8 to 6 wu and height 0.9 to 4 wu (retail doors are about 1 to 1.7 wide, 1 to 1.4 high); `at` is the centroid in XY at the lowest corner, `normal` points out |
| join | sockets match when width and height are each within 15%; the second chunk turns by `yaw` about Z so its socket faces the first's, then moves by `offset` so the two `at`s meet |
| overlap | the share of the second chunk's surface centroids inside the first's bounds shrunk by 1 wu; joins.json keeps pairs at 0 both ways, across levels first |
| slab | each surface as a convex hull: the ring pushed 0.25 wu back; face 0 is the ring, planes are outward |

## Placing a chunk in a run (option a)

Each surface is one hull: its ring is the only face drawn, its slab's
planes collide. Hulls are packed 16 to an instance.

| Option | Render | Collision | AI | Cost |
|---|---|---|---|---|
| a. hulls through `world.instance.set` (chosen) | world-planar UVs (2.56 wu repeat), base map only, `quick` light, no lightmaps; a shader the map lacks maps to a `starter/forerunner_*` role | the hull query and Havok live faces | none yet: needs bound strips or flights like `world.region.set {walk}` | no map build |
| b. a new method placing structure geometry (render + collision BSP) as a movable piece | retail UVs, shaders and lightmaps | a second structure BSP | none | new render and collision paths |
| c. scenery tags built from chunks at import (as the donor imports) | retail UVs and shaders; object lighting | `coll` and `phmo` | avoidance discs only | tag writers, the MP tag budget, a map rebuild per change |

## Rules and limits

- `world.instance.set`: 1024 instances of 16 hulls; Havok live faces stop at
  262,144 (`sim_collision::live_faces::MAX_FACES`) and count every face of
  every slab (about 5.9 a surface), so a run holds about 44,000 surfaces of
  chunks at once.
- Retail rooms run 80 to 13,000 collision surfaces; a 30 wu hall is 4,000
  to 7,000.
- Joins are checked pairwise; a chain must check every placed chunk against
  every other (two sockets on one wall put their chunks on top of each other).
- Socket `at` is the doorway's sill; a room's floor can sit a step lower.
- A chunk's lighting is the outdoor sun and sky: no shadow, no interior dark.
- Shaders: a retail shader is used only when the running map has it
  (`edit.tags {group: "shad"}`); Incursion carries three Delta temple
  shaders, so 06a and Covenant rooms take starter Forerunner roles.

## Evidence

Counts, joins and the in-game prototype:
[2026-12-20-retail-interiors.md](notes/2026-12-20-retail-interiors.md).

## Not verified

- AI walking through joined chunks.
- Frame time with 12,000 instance faces drawn.

## Related

[Retail-ground places](retail-ground.md),
[live instances](../../extensions/agent/agent-api-edit.md#live-instances),
[actors on live ground](../../engine/sim-ai/actors-on-live-ground.md).
