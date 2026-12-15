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

Base `64a979b08d`. `level::export` writes the level's own collision and its
rigid instances' as the `collision` mesh and its portals as `portals`; the
import compiles them again (`a_disc_level_goes_out_and_comes_back`).

| Figure | The `empty` template's base | A larger multiplayer level |
|---|---|---|
| Drawn triangles out | 18,379 | 23,397 |
| Collision surfaces out, own and instances | 6,666 and 3,208 | 6,562 and 4,771 |
| Portals out, clusters of the level | 95, 48 | 125, 55 |
| Collision surfaces in | 9,526 | 10,401 |
| Collision faces under another on one plane, left out | 18 of 22 overlapping | 306 of 339 overlapping |
| Rooms | 61 | 55 |
| Pockets found, clusters folded | 102, 111 | 215, 426 |
| Portals written, portal faces in, idle | 106, 115, 29 | 111, 135, 29 |
| Drawn faces cut, unplaced | 533, 229 | 813, 593 |
| Drawn triangles out again | 20,801 | 26,367 |
| Time, debug build | 28 s | 28 s |

The pocket rule (`pockets`, `POCKET`) is what brings the rooms near the
level's own count. At `966c39f427`, with every portal-named cluster kept, the
same two levels gave 81 and 71 rooms, 697 and 1,329 faces cut, and 22,116 and
29,528 drawn triangles out again.

| Check at `64a979b08d` | Result |
|---|---|
| Unit tests, the four packages | 290 pass |
| Disc tests | 8 of 8 pass |
| `cargo check --tests`, the four packages, `blockout-build` and `studio` | Pass |

A campaign level (88,895 drawn triangles, 17,286 collision surfaces of its
own, 16,311 of instances, 246 portals, 120 clusters) does not import at this
commit: after 387 s it stops at 803 rooms, over the 512 a structure holds. A
sample of the run has its time in `nearest`, which `place` calls for each
face in no open leaf. At `966c39f427` the same level stopped at 519 rooms
in about a minute.

Not explained: why collision surfaces of a compiled level overlap on one
plane, how many of the 306 are an instance's base on the ground, why 29
portals of each level join no two rooms when compiled again, and why the
drawn triangles still grow by 13%.

## Rooms by name

Base `00c521af3e`. An exported level's drawn meshes are named
`cluster_<n>`; the import takes its rooms from those names (`named_zone`,
`by_name`) and compiles once, with no flood, no automatic plane and no
face cut. Same test, three levels.

| Figure | The `empty` template's base | A larger multiplayer level | A campaign level |
|---|---|---|---|
| Clusters of the level, cluster meshes out | 48, 48 | 55, 55 | 120, 119 |
| Rooms in | 48 | 55 | 119 |
| Portals of the level, portal faces in | 95, 115 | 125, 135 | 246, 413 |
| Portals written, idle | 115, 14 | 137, 6 | 430, 39 |
| Idle in solid | 14 | 4 | 33 |
| Collision surfaces in | 9,526 | 10,401 | 30,417 |
| Faces of other meshes: by leaf, by nearest face | 4,081, 325 | 9,443, 546 | 29,188, 1,908 |
| Leaves with no named face: through open space, by nearest face | 3,727, 469 | 3,057, 1,404 | 11,035, 2,324 |
| Drawn triangles out, back | 18,379, 18,379 | 23,397, 23,397 | 88,895, 88,893 |
| Test time, debug build, busy machine | 22 s | 23 s | 58 s |

The campaign level's two missing triangles have no area and are dropped
on the way in (`Report.degenerate`). Its import stages, of 55 s:
compile 9.9 s, render 12.6 s, bitmaps 9.0 s, closure 3.5 s, structure
3.1 s, pack 1.5 s, collision 1.3 s, place 0.1 s.

Before this, by the flood, the same campaign level was refused: 2,430
clusters compiled, 285 of its 413 portal faces joining no two rooms, one
room drawing 252,462 of the level's 293,214 corners and indices, and 529
rooms after three rounds of automatic planes, over the 512 a structure
holds. With the instances' collision kept out of the `collision` mesh the
flood passed with 110 rooms and 203 idle portal faces.

| Check at `00c521af3e` | Result |
|---|---|
| Unit tests, the four packages | 348 pass |
| `a_disc_level_goes_out_and_comes_back`, three levels | Pass |
| `cargo check --tests`, the four packages, `blockout-build` and `studio` | Pass |
| Studio window, Blender, a game | Not run |

## Portal faces as convex pieces

Base `86a8b3f574`. Portals of one plane that share an edge come in as
one non-convex outline; `convex_pieces` splits it into convex pieces
where it was read triangle by triangle.

| Figure | The `empty` template's base | A larger multiplayer level | A campaign level |
|---|---|---|---|
| Portals exported | 95 | 125 | 246 |
| Portal faces in, triangle by triangle | 115 | 135 | 413 |
| Portal faces in, convex pieces | 106 | 135 | 357 |
| Portals written, idle | 110, 10 | 137, 6 | 382, 31 |
| Portal faces in, corners within 0.01 of the plane | 101 | 128 | 270 |
| Portals written, idle | 105, 10 | 129, 6 | 311, 14 |

The last two rows are at the commit after `86a8b3f574` that sets
`PORTAL_PLANAR`; 353 unit tests and the three levels pass there. On the
campaign level the import found 346 edge-joined groups for the 246
portals at the old tolerance of 0.0001: 13 with a non-convex outline, and
111 beside a triangle of the same facing whose corners lay 0.0001 to
0.01 off the group's plane.

| Check at `86a8b3f574` | Result |
|---|---|
| Unit tests, the four packages | 352 pass |
| `a_disc_level_goes_out_and_comes_back`, three levels | Pass |
| Studio, headless (`h2-editor --serve`, debug build): `structure.import` of the exported base level | Opens in 14.9 s: 48 rooms by name, 106 portal faces, 110 portals |
| `view.snapshot`, top and perspective | The level draws textured, lit flat (the bake was skipped: no `h2` with `h2 lighting lightmaps`) |
| `check.run` | 0 errors, 5 warnings (the template's territory and hill markers find no floor) |
| `structure.export` from Studio | 18,379 drawn triangles, 110 portals |
| Studio window, Blender, a game | Not run |

Not explained: the portal faces still in beyond the portals that went
out (270 of 246 on the campaign level), and what the portal faces in
solid are.
