# Retail interiors, first cut and prototype · 20 December 2026

Code: the commit adding this note (parent `69b7760cac`). Design:
[retail-interiors.md](../retail-interiors.md).

## Reproduce

```sh
scripts/agent-build cargo build -p h2-tools
target/debug/h2-tools playspace interiors 05b_deltatowers 06a_sentinelwalls --out "$RUSH_KEEP/interiors"
```

The in-game prototype is a Node driver kept with the chunks
(`$RUSH_KEEP/interiors/proto.mjs`, `CHUNKS="20:0,3:4;20:3,18:3"`): Incursion,
seed 42, chunks south of the run at `(200, -300, 20)`.

## Cut

| Map | BSP | Clusters | Portals | Surfaces | Chunks | Sockets |
|---|---|---|---|---|---|---|
| 05b_deltatowers | 0 | 26 | 56 | 22,904 | 6 | 14 |
| 05b_deltatowers | 1 | 31 | 47 | 22,031 | 7 | 25 |
| 05b_deltatowers | 2 | 44 | 75 | 30,463 | 2 | 6 |
| 05b_deltatowers | 3, 4 | 19 | 17 | 10,431 | 0 | 0 |
| 06a_sentinelwalls | 0 | 213 | 315 | 46,810 | 8 | 26 |
| 06a_sentinelwalls | 1 | 274 | 429 | 49,411 | 11 | 61 |
| 06a_sentinelwalls | 2 | 30 | 38 | 21,552 | 3 | 5 |
| 06a_sentinelwalls | 3 | 35 | 37 | 16,840 | 4 | 4 |

41 chunks, 378 joins with no overlap either way, 12 of them across the two
levels (all on 05b's 1.0 × 1.0 wu doors meeting 06a's 0.99 × 1.15).

- 05b's clusters are small (most 3 to 6 wu): a room is a group of 2 to 13.
  BSPs 3 and 4 have no chunk: their groups' doorways are all level or
  wider than 6 wu.
- Door sizes, wu: 05b 1.0 × 1.0, 1.4 × 1.1, 1.71 × 1.4, 1.5 × 2.0;
  06a 0.99 × 1.15, 1.35 × 1.35, 2.4 × 3.09, 4.0 × 2.5, 4.4 × 2.7.
  Portals of 10 to 33 wu are open planes between halls, not doors.
- Surfaces per chunk: 83 (a 4 × 6 wu closet) to 13,041 (a 32 wu hall);
  a 30 wu hall is 4,000 to 7,000.

## Prototype in the game

Chunk 20 (06a BSP 0, 6.8 × 6.7 wu, 1,549 surfaces) is the anchor;
chunk 3 (05b BSP 0, 14.5 × 14.3 wu Delta room, 3,920) joins its socket 0;
chunk 18 (06a BSP 0, 31 × 25 wu hall, 7,062) its socket 3.

| Measure | Value |
|---|---|
| instances | 784 (12,531 hulls) |
| `world.instance.set` | `drawn`, `collides`, `bodies` all true |
| Havok live faces | 65,536 held, 7,943 dropped |
| player put 0.3 wu over chunk 20's floor (z 20), 60 ticks | stays at z 20.01 |
| 2 wu into chunk 3 | z 19.03: the room's floor is a step below the sill |
| 2 wu into chunk 18 | z 20.01 |
| materials | `deltatemple\stone_walls` (in the map) 3,150; starter Forerunner roles for the rest |

What the shots show (`$RUSH_KEEP/interiors/shots/`):

- The 06a rooms read as Sentinel Wall interiors: the door frames, the
  ribbed walls, the light strips and the stacked ledges of chunk 18 are
  there, at Halo 2 scale around the player.
- The Delta room has its own stone shader and reads as the Delta temple:
  pillars, a sunken floor with a stone kerb, a broken wall of rubble.
  Its metal floor takes the starter floor.
- The seam between chunks 20 and 3 is a stone door frame opening onto
  06a metal: two styles meet with no transition piece.
- Holes: some surfaces past a cluster's bounds are lost, so sky shows
  through gaps in a few walls and ceilings (fewer with `REACH`).
- Lighting is the outdoor sun and sky: rooms are as bright as outside,
  with no shadow and no lightmap.
- From outside the chunks are bare backs of walls floating in the air.
- A first run joined 06a BSP 3's Covenant room and a 05b closet to two
  sockets on one wall of chunk 20; the two rooms sat inside each other.
