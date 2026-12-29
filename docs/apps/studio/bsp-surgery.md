# BSP surgery: snip a piece of the level, move it or copy it

Status: Partly built. A snipped instance saves as part of the room it was cut from; saving it as Halo 2's own instanced geometry (slice 6) is not built.
Code: `crates/tools/mesh-edit/src/seal.rs` (`seal`, `Seal::added_since`), `crates/tools/mesh-edit/src/connected.rs` (`connected_faces`, `lasso_faces`), `crates/tools/mesh-edit/src/ops/snip.rs` (`MeshOp::Snip`, `SnipTo`, `Mesh::piece`, `Mesh::snip_rim`), `crates/tools/geometry-edit/src/surgery.rs` (`GeometrySession::sealed`, `apply_sealed`, `snip`, `place`, `settle_pieces`, `Placement`), `crates/tools/mesh-edit/src/ops/add.rs` (`MeshOp::AddPiece`, `Mesh::as_piece`), `crates/apps/studio/src/app/bsp_surgery.rs` (`SurgeryAction`, `Modeling::seal_status`), `crates/apps/studio/src/ui/screens/world/geometry/form.rs` (`piece`), `crates/apps/studio/src/viewport/mesh_tool.rs` (`mesh_overlay`, `about_pivot`), `crates/apps/studio/src/api/bsp_mesh.rs`. Tests: `mesh_edit::seal::tests`, `mesh_edit::connected::tests`, `mesh_edit::ops::snip::tests`, `geometry_edit::session::surgery::tests`, `app::bsp_surgery::tests`, `api::tests::bsp_mesh_tests`.
Switch: none.

Surgery takes a piece of the structure BSP (a tree, a rock, a pillar) off
the level's own geometry in the Geometry tool and moves it or copies it.
It sits on the Geometry tool's edit mode ([bsp-editing.md](bsp-editing.md)):
the same open cluster, undo, collision in step and save. The rule, the
owner's: **Halo 2 structure geometry stays sealed.** Every surgery step
leaves the structure with no open edge and no non-manifold edge it did
not have, with its collision rebuilt, or it is refused whole, changes
nothing, says why and draws the edges that would have opened in the World.

## How it works

```
pick a face ─► Select connected (stop at angle, concave only, material) / box / lasso
            ─► the piece: the selected faces
Snip ─┬─ to instance (default for props)
      │    piece:   Mesh::piece ─ the faces alone, foot capped, about its foot's centre
      │             sealed? collision_build::build compiles it?
      │    cluster: unchanged on copy, otherwise piece out and hole capped
      │             ─► Snipped { mesh, placements: [at the pivot, moved] }
      │    copy  ─► GeometrySession::place(copy) ─ one more placement
      └─ keep in structure (move or copy)
           MeshOp::Snip{move|copy} ─ piece split off (shared corners copied),
           old hole capped (move), foot capped, piece moved about the foot's
           centre, a foot flat in one face stitched into it
every step ─► GeometrySession::apply_sealed
               trial on a copy ─► seal(after).added_since(seal(before))
               ─► anything added? REFUSED, edges kept (surgery_refusal)
               ─► GeometrySession::apply: one undo step, collision in step
                  (level BSP, portals, pathfinding rebuilt; a refusal refuses)
Save ─► settle_pieces ─► every placement as faces of its room
     ─► the existing geometry patch
```

### Selection

| Way | Does | Code |
|---|---|---|
| Select connected | from the selected faces over shared edges; stops at a crease whose faces turn more than **stop angle** (default 60 degrees, off: never), by default only a concave one (a valley, where a prop meets the ground; the prop's own convex edges never stop it), and with **Stop at material** where the material changes | `connected::connected_faces` |
| Box | faces with every corner inside a world box | `bsp_mesh::box_ids` |
| Lasso | with **Lasso** in hand (`WholeTools::select`), a left-drag in the World draws a polygon and takes the elements of the select mode drawn inside it, an edge or a face by all its corners; Ctrl adds, Escape drops the stroke. The API takes the polygon's points in a plane in front of an eye | `viewport/mesh_tool.rs` (`mesh_input`), `app::mesh_tool::shape_ids`; `connected::lasso_faces` |

Each ends as one `MeshOp::Select`, so the op log replays it.

### The rim and the caps

The piece's **foot** is its edges with one piece face; the **hole** it
leaves is its edges with one face outside it. `MeshOp::Snip` walks each
into closed loops (`edge_cycles`); a set that does not close (the hole
runs into an edge the file leaves open, the rim crosses itself) is
refused: "the hole the piece leaves is not a closed loop: it ends at
(x, y, z)". Each loop is capped with one face (`add_fill_face`: wound
against the faces beside it, material and corners from them, flagged
lightmap stale). A piece open in the file (a bottomless rock) has its
open rim capped as its foot.

| `SnipTo` | The cluster afterwards |
|---|---|
| `remove` | piece deleted, each hole loop capped |
| `move` | piece split off (every corner it shares with a face outside copied), old hole capped, foot capped, piece moved |
| `copy` | piece kept; a copy split off, its foot capped, the copy moved |

The move is `matrix` about `pivot`, by default the foot's centre
(`Mesh::snip_pivot`).

**Stitch** (`Mesh::stitch`). A moved foot cap flat on a face facing it
(normals opposite within 0.8 degrees, every corner within 0.01 of its
plane and inside it):

| Foot lands | Result |
|---|---|
| on the face's own corners (within 0.0001) | welded: the cap and the face go, the piece's sides take the face's corners |
| inside the face, 0.01 clear of its edges, both loops turning steadily round the foot's centre | the cap and the face go; a ring of triangles (one per corner of each loop) joins them, its texture and lightmap coordinates fitted to the face's plane |
| anywhere else | the cap stays: the piece is a closed shell resting where it landed |

### Snip to instance

The default for props. Halo 2 draws a repeated prop as instanced
geometry (`sbsp+0x138` definitions, `sbsp+0x140` placements of scale,
basis and position, `tags::structure::InstancedGeometryInstance`).
`GeometrySession::snip(t, SnipKind::Instance, matrix)` takes
`Mesh::piece` (the piece's faces alone, foot capped, its foot's centre
moved to the origin), refuses it unless it is sealed itself and its
collision compiles (`from_render`, `collision_build::build`), removes it
from the cluster (`SnipTo::Remove`) and keeps a `Snipped` with one
`Placement` at the pivot, moved by `matrix`. The definition rides the
session's undo state, so one undo takes the snip back.

With `{"to":"instance","copy":true}`, `SnipKind::InstanceCopy` runs the
same checks on the piece. It leaves the cluster, selection and level
collision intact. A copy can succeed even when cutting a hole across a
cluster boundary would fail.

Record the original function at extraction. For example,
`bsp.mesh.snip {"copy":true,"role":"spillway entrance","landmark":true}`
identifies a distinctive entrance. The role describes the source,
independently of what might fit against the cut.

Only instances accept
these labels. A landmark requires a nonempty role.

In `bsp.mesh.sealed`, each instance's `sources` list names the map,
source cluster (`from`), original world-space `pivot`, `role` and
`landmark`. An unclassified piece has a null role.

Placement changes
leave the source intact. A join keeps both lists in order, including
earlier joins. Like the instances, the labels live in the session.

Each definition reports its material slots
and local `bounds` relative to the pivot. These include the cap. A closed
piece may have a cap across what used to be a doorway.

`GeometrySession::place` moves a placement or adds a copy, one undo step;
a placement stays rigid with one scale (`Placement::moved` refuses shear,
stretch and mirror).

### Set into the level

A save writes no instance of its own. `GeometrySession::settle_pieces`
first puts each placement into the cluster its piece was cut from, as one
undo step: `Mesh::as_piece` gives the piece's faces where the placement
stands, `MeshOp::AddPiece` adds them with their materials, draw parts and
texture coordinates.

| Part | Rule |
|---|---|
| Foot | flat in a face, it is stitched into it as a moved piece's is; anywhere else the piece stays a closed shell |
| Seal, collision | as every surgery step: the level stays sealed and its collision is rebuilt, or nothing changes and the edges are drawn |
| Room | the one the piece was cut from, wherever it stands: a face stays in its cluster ([bsp-editing.md](bsp-editing.md)) |
| Reopened | the piece is faces of its room and no placed piece; **Take the rest of the piece** picks it |
| Copies | each is written out in full, and counts against the room's 65,535 corners |

`bsp.mesh.settle` and **Set them into the level** do it without a save. A
save the format or the switch refuses leaves the placed pieces as they were.

Until then the World's picture has them where they stand, with their
materials: its copy of the level is written from
`GeometrySession::changes_seen`, which puts each into its room without
touching the draft, sealed or not. Its collision has them not. A running
game and any other copy are not given them.

### Join two copies

`bsp.mesh.sealed` lists the generated `caps` of each definition in index
order, with local centre, normal and corner count. Source faces are never
join targets. `bsp.mesh.join` takes two definition indices and one cap
index for each. Both definitions must belong to the same BSP and have
one placement apiece. The first placement anchors the joined mesh.

`GeometrySession::join_snipped` in `geometry-edit/src/surgery_join.rs`
turns the second definition about up and centres its cap on the first.
Every corner must match in reverse order within 0.001 world units. The
pieces must sit on opposite sides of the plane.

The join removes both
caps, welds their rims, retains corner UVs and material slots, marks the
lightmaps stale and checks the seal and collision before replacing the
two placements with one. Unused caps remain available for another join.
Undo restores both placements. The source clusters stay untouched.

`crossing` is null for a single piece. On a join it reports a collision
sample at the latest seam. Three tracks across a vertical opening, at
offsets −0.2, 0 and 0.2, test both directions at heights 0.05, 0.4 and
0.75. Each track checks floor support within 0.03 of the sill at distances
0.02 and 0.25 on either side.

Measurements are in definition units.
A solid prop can join with `crossing:false`. A pass covers the sampled
rays only. Actor clearance and navigation need separate checks.

### The seal checker

`mesh_edit::seal::seal(&[&Mesh])` welds corners by exact position over
every mesh it is given and counts each edge's faces: one face is an
**open** edge, three or more a **non-manifold** edge, each kept by its end
points. `GeometrySession::sealed(structure)` runs it over every open
cluster of the structure (an edited cluster stays open).

Retail clusters are not closed one by one: a cluster ends at its portals,
and a wall meeting a floor puts three faces on one edge
([modeling.md](../../tools/mesh-edit/modeling.md)). So the rule is relative:
`Seal::added_since(before, allowed)` names every open edge `before` did
not have (by position, nor as a part of a longer one: a level's own rim, cut
across, was open already), and, when there are more non-manifold edges than
`before` plus `allowed` (a copied piece's own), the new ones. A step with
anything added is refused. The tool says **Sealed** until an edit opens an
edge ([bsp-editing.md](bsp-editing.md#whether-the-game-takes-it));
`bsp.mesh.sealed` counts the file's own as well.

### Undo, save, light, collision

| Concern | What happens |
|---|---|
| Undo | one step per surgery: the cluster's mesh, its rebuilt level and the snipped definitions are in one undo state |
| Save, in structure | the cluster's grown raw write through the existing geometry patch (`geometry_map`, `put_map_patch`) |
| Save, to instance | the pieces are [set into the level](#set-into-the-level) first; `GeometrySession::changes` refuses by name (`SNIPPED_SAVE_REFUSAL`) while one is not |
| Lightmap | caps, rings and moved faces are flagged stale: "Needs rebake" ([bsp-editing.md](bsp-editing.md) "Lightmaps") |
| Collision | the cluster's level BSP, portals and pathfinding rebuild in step (`stroke_collision`); a rebuild the compiler refuses refuses the surgery |

## Interfaces

| Method | Params | Does |
|---|---|---|
| `bsp.mesh.select_connected` | `angle?` (degrees, default 60, `null` never stops), `concave?` (default true), `material?` (default true) | the selected faces grown to the piece, one step |
| `bsp.mesh.select` | `lasso: {eye, points}`, `op?` | the faces seen inside the lasso |
| `bsp.mesh.snip` | `to?` (`instance`, default, or `structure`), `translate?`, `rotate?` (degrees about up), `copy?`, `role?`, `landmark?` | copy keeps the source in place. The piece must seal |
| `bsp.mesh.join` | `first`, `first_cap`, `second`, `second_cap` (zero-based indices) | snap and weld two single-placement definitions |
| `bsp.mesh.transform` | `translate?`, `rotate?`, `copy?`, `instance?` (`{definition, placement}`) | move or copy the selected piece within the structure, or a snipped placement |
| `bsp.mesh.settle` | | every placed piece set into its room, one step |
| `bsp.mesh.sealed` | | `{sealed, open, non_manifold, open_edges, non_manifold_edges, refused, instances}` |

Each but `sealed` answers `bsp.mesh.state`, which carries `sealed`
(`{sealed, open, non_manifold}`) and `instance`.

| Control (Geometry tool, **Pieces**) | Kind | Action |
|---|---|---|
| Stops at, Material | number, checkbox | how far a piece reaches (`Surgery::connected`) |
| Take the rest of the piece | button | `SelectConnected` |
| Moved by, Turned by | number fields | the matrix Move and Copy use |
| Pivot | choice | turns about the middle of the foot or of the whole piece |
| Move the piece, Copy the piece | button | `Snip { structure }` on the piece, or `Place` on the picked placement |
| Make a placed piece | toolbar button | `Snip { instance }` |
| Set them into the level | button | `Settle` |
| Keep here, Bring here | cap pickers | generated ends of two single placements in the same structure |
| Join caps | button | checks the weld and seam collision before enabling the one-step join |
| Find a flat face | button | frames the nearest face that can contain the first retained cap centred on it |
| Placed piece N, copy M | list row | `PickInstance` |
| Alt-drag on the gizmo | gizmo | a ghost of the copy follows; the release sends `Snip { structure, copy }` about the foot's centre (`about_pivot`) |

**Pieces** brings **Stops at** and **Material** to the top of the inspector.
The **Stops at** label menu offers **No corner** to ignore the angle.
The reset marks restore 60° and **Stop at a change**.
**Move from cut** groups the translation and rotation with Move and Copy.
The mark beside **Moved by** resets all three axes to zero.
The pivot starts in the middle of the foot. A closed piece uses its middle.
The latest cut in the undo stack has a dashed original outline and an
amber foot. A dashed line joins the cut to the moved piece. Its callout
shows the X, Y and Z offset in world units. The moved faces stay selected.
Undo and Redo follow the cut and each placement.
These marks belong to the editing session. Reopening a saved piece shows
the faces in its room.

The sortable **Checks** table below the picture frames the old opening,
collision, cap, changed light or save room. **Open Light** takes the Light
tool when a custom map needs baking. **Show in package** opens the working
package. **What follows** counts the materials of the cut while the faces
are available. **Show rim** under **Join to the ground** frames a retained
cap. **Saved in** shows the destination and frames the room.

**Room limits** shows corner use including the placements that Save would
set into the room. Its **More tools** button shows the structure limits,
**Save the geometry** and the other selection and editing tools.
The face finder tests the same opposite normal, plane and containment as
the stitch and leaves the piece in place. A candidate still needs matching
corners or a clear ring. The seam samples after **Join caps** say nothing
about an actor's clearance. **Copy the piece** makes a linked placement
when a placed piece is picked. **Shared copies** picks the next placement
of that definition. Save puts each copy into its room as faces.

Snipped instances draw as cyan wires at each placement, and the edges the
last refused step would have opened in red (`surgery_lines`), with one area
open or the whole level.

## Rules and limits

- A step that adds an open or non-manifold edge is refused whole, with
  the reason and the edges drawn in the World.
- A hole or foot that is not closed loops is refused, its rim drawn.
- A copy in place within the structure coincides with the piece and is refused
  (non-manifold).
- An instance placement is rigid with a uniform scale.
- The seal is checked over the open clusters of the structure: all of them
  with the whole level open. A cut takes faces of one cluster, so a piece
  over a seam is refused (`TWO_AREAS`).
- The stitch takes one face; a foot across several faces keeps its cap.

## Slices

| # | Slice | State |
|---|---|---|
| 1 | Seal checker, Select connected, lasso (mesh-edit) | built |
| 2 | `MeshOp::Snip` (remove, move, copy) with capped rims, the stitch, `Mesh::piece` | built |
| 3 | The session's sealed surgery: snip to instance, in structure, placements, copies, refusals with edges, undo | built |
| 4 | Studio: `SurgeryAction`, the four methods, the pane's **Pieces**, numeric move and rotate, Copy, Alt-drag copy, the World's edges and instance wires | built |
| 5 | A lasso drawn in the World | built |
| 6 | Save of new definitions and placements: the definition block grown (`GrownBlock`), its section appended (`RawAppend`), its collision BSP compiled into the definition's `+0x70` blocks, the placement block grown, the cluster's instance index list, and what "What slice 6 needs" lists | not built |

### What slice 6 needs

With it a placed piece stays one when it is saved, and its copies share one
definition.

The game reads a placement through more than its two blocks. A saved
instance needs each of these, or it is drawn and not solid, or read past
the end of a table:

| Part | Where | State |
|---|---|---|
| A definition whose section pointer lies in a grown block | `RawAppend` places a pointer in the source's metadata only | to write |
| Blocks nested in a grown definition | `GeometryGrown` has no relocations; `TreeGrown::rebase` has | to write |
| The definition's collision BSP | definition `+0x70` | the compiler exists |
| The definition's physics shape | definition `+0xb0` | a writer exists in `tag_writers::bsp_physics` |
| The level MOPP, keyed for every placement: Havok finds an instance through it alone | `sbsp +0x1e0` | a writer exists in `tag_writers::instances::level_mopp` |
| The cluster's instance MOPP and index list | cluster `+0xa8` and its index block | the MOPP: a writer exists in `tag_writers::instances`; the list, which the volume query `0x16a440` and the drawing go by: to write |
| The lightmap group's per-placement tables, indexed by placement with no bounds check | `ltmp` group `+0x30`, `+0x48`, `+0x50` | to write |

The two writers are in `tag-writers`, which names no game. The result has to
be seen and walked into in the game.

## Not verified

- Any surgery on a retail map; the tests use the invented level map.
- The native world drawing a snipped instance on a retail map.
- The game colliding with a snipped instance (slice 6).

## Related

[bsp-editing.md](bsp-editing.md), [modeling.md](../../tools/mesh-edit/modeling.md),
[realtime-edits.md](realtime-edits.md), [frame.md](frame.md) "Controls".
