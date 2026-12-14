# Structure import: rooms, portals and the collision census

Measured 2026-12-14 on the development Mac. Base `35d90039e7`. The design is
[../structure-import.md](../structure-import.md), "Rooms and portals".

## How to run it

```sh
H2_DISC=disc/halo2.iso H2_STRUCTURE_OUT=/some/folder \
  cargo xtask test -p starter-map -p content-kit -p collision-build -p structure-import \
  --disc -E 'package(starter-map) & binary(disc)'
```

`crates/tools/starter-map/tests/disc.rs` holds the tests. The four
`-p` are needed: `starter-map` alone builds the `engine` crate without the
feature it needs. `H2_STRUCTURE_LEVEL` names another level of the disc for
the level tests.

## Two rooms and a portal

Two closed rooms joined by a doorway through a thick wall, one `+portal`
quad in the doorway, one floor quad under both rooms
(`rooms_and_a_portal_reach_the_structure`).

| Step | Result |
|---|---|
| Report | 2 clusters, 1 portal from 1 portal face, 0 idle, 0 automatic, 4 faces cut, 0 unplaced |
| Read back from the written structure | 2 clusters, 1 portal, each cluster listing it; the portal on the plane x = 4.25 with its 4 corners |
| Flood from the middle of one room, looking at the door | Both clusters reached, 2 nodes, 0 dropped |
| Flood looking away | The eye's cluster only, 1 node |
| `level::export` | At least the drawn triangles |

The flood is `h1_convert::flood`, the offline model of the engine's (256
nodes a view).

## A mesh over the room cap

A 170 by 170 grid of quads drawn only (`!`) over one ground quad that only
collides (`@`), no portal face (`a_big_mesh_is_cut_into_rooms`).

| Step | Result |
|---|---|
| Drawn | 115,600 corners (the cap is 65,535 a room) |
| Report | 5 clusters, 4 automatic portals, 0 faces cut, 0 unplaced |
| Read back | 5 clusters, 4 portals |
| Flood from over the middle, 8 yaws | 3 or 5 clusters a view, at most 5 nodes, 0 dropped; every cluster reached |

## Larger levels of the disc

`a_disc_level_goes_out_and_comes_back` with `H2_STRUCTURE_LEVEL` set.

| Level | Export | Import |
|---|---|---|
| The `empty` template's base | 18,379 triangles | Passes, one cluster |
| A larger multiplayer level | 117 meshes, 23,397 triangles, 6.2 MB | Fails: 2D reference count over 65,535 |
| A campaign level, first structure | 701 meshes, 88,895 triangles, 13 MB | Fails: 42,478 collision surfaces, over 32,767 |

The import derives collision from the drawn mesh. At a retail level's
density that passes the collision BSP's own limits before the rooms are
reached, so the automatic rooms are measured on the grid above and not on
a large level of the disc. A retail level stays under the limits with
separate, simpler collision; the export does not carry it.

## Collision census

`a_disc_levels_collision_census` on the `empty` template's base.

| Figure | Count |
|---|---|
| Collision surfaces | 6,666 |
| Flags `0x00` | 6,386 |
| Flags `0x01` (two-sided) | 16 |
| Flags `0x03` (two-sided, invisible) | 264 |
| Material `0xffff` (none) | 41, all with flags `0x00` |
| Collision material rows | 20, each with a shader |

On this the import gives `+sky` and `+seamsealer` faces no material. Which faces of the level the 41 are was not established.

## Checks

| Check | Result |
|---|---|
| Unit tests, `collision-build` and `structure-import` | Pass |
| Unit tests, `content-kit` and `starter-map` | 145 pass |
| Disc tests | 8 of 8 pass |
| Studio window, Blender, a game | Not run |

## Export with collision and portals

Base `966c39f427`. `level::export` writes the level's own collision and its
rigid instances' as the `collision` mesh and its portals as `portals`; the
import compiles them again (`a_disc_level_goes_out_and_comes_back`).

| Figure | The `empty` template's base | A larger multiplayer level |
|---|---|---|
| Drawn triangles out | 18,379 | 23,397 |
| Collision surfaces out, own and instances | 6,666 and 3,208 | 6,562 and 4,771 |
| Portals out | 95 | 125 |
| Collision surfaces in | 9,526 | 10,401 |
| Collision faces under another on one plane, left out | 18 of 22 overlapping | 306 of 339 overlapping |
| Rooms | 81, 159 pockets folded | 71, 558 pockets folded |
| Portals written, portal faces in, idle | 118, 115, 29 | 121, 135, 29 |
| Drawn faces cut, unplaced | 697, 200 | 1,329, 429 |
| Drawn triangles out again | 22,116 | 29,528 |
| Time, debug build | 31 s | 32 s |

The campaign level (17,286 collision surfaces of its own, 16,311 of
instances, 246 portals) does not import at this commit: its portals name
519 rooms, over the 512 a structure holds. Before `Limits::STRUCTURE` it
stopped at 65,535 2D references.

Not explained: why collision surfaces of a compiled level overlap on one
plane, and how many of the 306 are an instance's base on the ground. The
drawn triangles grow because faces are cut where they pass into a pocket.
