# BSP surgery: snip a piece of the level, move it or copy it

Status: Design. The slices below are built in order; each slice's row says what it leaves.
Code: `crates/tools/mesh-edit/src/seal.rs` (`seal`, `Seal`), `crates/tools/mesh-edit/src/connected.rs` (`connected_faces`, `lasso_ids`), `crates/tools/mesh-edit/src/ops/snip.rs` (`MeshOp::Snip`, `Mesh::piece`), `crates/tools/geometry-edit/src/surgery.rs` (`GeometrySession::sealed`, `snip`, `place`), `crates/apps/studio/src/app/bsp_surgery.rs` (`SurgeryAction`), `crates/apps/studio/src/api/bsp_mesh.rs` (`bsp.mesh.select_connected`, `snip`, `transform`, `sealed`). Tests: `mesh_edit::seal::tests`, `mesh_edit::connected::tests`, `mesh_edit::ops::snip::tests`, `geometry_edit::surgery::tests`, `api::tests::bsp_mesh_tests`.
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
pick a face ─► Select connected (stop at angle, stop at material) / box / lasso
            ─► the piece: the selected faces
Snip ─┬─ to instance (default for props)
      │    cluster: MeshOp::Snip{Remove} ─ piece out, hole capped
      │    piece:   Mesh::piece ─ the faces alone, foot capped, about its pivot
      │             ─► a new definition + one placement (session state)
      │    copy  ─► one more placement of the same definition
      └─ keep in structure
           MeshOp::Snip{Move|Copy} ─ piece split off, foot capped (and
           stitched into a face beneath), old hole capped (Move only),
           piece moved by the matrix
every step ─► seal(before) vs seal(after) over the structure's open clusters
            ─► new open or non-manifold edge? REFUSED, edges kept for drawing
            ─► GeometrySession::apply (one undo step, collision in step:
               level BSP, portals, pathfinding rebuilt; a refusal undoes)
Save ─► the existing geometry patch (bsp-editing.md "Saving")
```

### Selection

| Way | Does | Code |
|---|---|---|
| Select connected | from the picked faces over shared edges; stops where two faces meet at more than **stop angle** (default 60 degrees, off = no limit) and, with **stop at material**, where the material changes | `connected::connected_faces` |
| Box | faces with every corner inside a world box | `bsp_mesh::box_ids` (built) |
| Lasso | faces whose every corner, seen from the eye, falls inside a polygon drawn in the World | `connected::lasso_ids` |

Each ends as one `MeshOp::Select`, so the op log replays it.

### The rim and the caps

The piece's **rim** is its edges that also touch a face outside it.
`MeshOp::Snip` walks the rim into closed loops (`rim_loops`); a rim that
does not close (it runs into an edge the file already leaves open) is
refused: "the piece's rim is not a closed loop". Each loop is capped with
one face (`add_fill_face`: wound against the faces beside it, material
and corners from them, flagged lightmap stale). A piece that stood on
its own (its rim open in the file, a bottomless rock) has its open rim
capped as its foot.

| `SnipTo` | The cluster afterwards |
|---|---|
| `Remove` | piece deleted, each rim loop on the structure side capped |
| `Move { matrix, pivot }` | piece split off (its rim verts copied), old hole capped, piece's foot capped, piece moved |
| `Copy { matrix, pivot }` | piece kept; a copy split off, its foot capped, the copy moved |

**Stitch.** After a move or copy, a foot cap that lands flat on one face
of the surface beneath (coplanar within 0.01, every foot corner inside
that face) is imprinted into it: the floor face and the cap are replaced
by the ring between them (`stitch_into`), so the piece joins the floor
with no hidden faces. A foot that lands across several faces keeps its
cap: the piece is a closed shell resting on the floor, still sealed.

### Snip to instance

The default for props: Halo 2 draws a repeated prop as instanced
geometry (`sbsp+0x138` definitions, `sbsp+0x140` placements of scale,
basis and position, `tags::structure::InstancedGeometryInstance`).
`GeometrySession::snip` removes the piece from the cluster
(`SnipTo::Remove`) and keeps `Mesh::piece` (the piece's faces alone,
foot capped, moved so its pivot, the foot's centre, is the origin) as a
**new definition** with one placement at the pivot. A copy is one more
placement; a move changes a placement. Placements are rigid with a
uniform scale, as the format holds them. The definition must be sealed
itself and its collision must compile (`collision_build::from_render`),
or the snip is refused.

### The seal checker

`mesh_edit::seal::seal(&[&Mesh])` welds corners by exact position over
every mesh it is given and counts each edge's faces: one face is an
**open** edge, three or more is a **non-manifold** edge. It returns the
counts and the edges' end points. The session runs it over every open
cluster of the structure (`GeometrySession::sealed(structure)`).

Retail clusters are not closed one by one: a cluster ends at its portals,
and a wall meeting a floor puts three faces on one edge
(docs/tools/mesh-edit/modeling.md). So the rule is relative: a step is
refused when `after` has an open edge `before` did not have (by position),
or more non-manifold edges than `before` (less the piece's own, copied).
**Sealed** in the tool means: open 0 and non-manifold 0 over the open
clusters; otherwise the counts.

### Undo, save, light, collision

| Concern | What happens |
|---|---|
| Undo | one step per surgery (`GeometrySession::apply` with the snip's ops, the new definitions and placements in the same undo `State`) |
| Save, keep in structure | the cluster's grown raw write, through the existing geometry patch (`geometry_map`, `put_map_patch`) |
| Save, to instance | the definition and placement blocks grow by appended metadata (`GrownBlock`), the definition's section is a `RawAppend`, its collision BSP the compiled one; until slice 6 a save with a snipped instance is refused by name |
| Lightmap | caps and moved faces are flagged stale: "Needs rebake" ([bsp-editing.md](bsp-editing.md) "Lightmaps") |
| Collision | the cluster's level BSP, portals and pathfinding rebuild in step (`stroke_collision`); a refusal refuses the surgery |

## Interfaces

| Method | Params | Does |
|---|---|---|
| `bsp.mesh.select_connected` | `angle?` (degrees, default 60, `null` no limit), `material?` (default true), `op?` | the selected faces grown to the connected piece, one step |
| `bsp.mesh.select` | `lasso: {eye, points}` | faces inside the lasso |
| `bsp.mesh.snip` | `to: "instance" \| "structure"`, `translate?`, `rotate?` (degrees about z), `copy?` | snip the selected piece; REFUSED with `open_edges` when it cannot seal |
| `bsp.mesh.transform` | `translate?`, `rotate?`, `copy?`, `instance?` | move the selection (sealed) or a snipped instance; `copy` places another |
| `bsp.mesh.sealed` | | `{sealed, open, non_manifold, open_edges, non_manifold_edges, instances}` |

| Control (Geometry tool) | Kind | Action |
|---|---|---|
| Sealed: N open, M non-manifold | Status | `readout` |
| Show open edges | Toggle | draws them in the World |
| Select connected, stop angle, stop at material | Action, number, toggle | `SurgeryAction::SelectConnected` |
| Snip to instance / Snip in structure | Action | `SurgeryAction::Snip` |
| Move X Y Z, Rotate | number fields | `SurgeryAction::Transform` |
| Copy, Alt-drag on the gizmo | Action | `SurgeryAction::Transform { copy: true }` |

## Rules and limits

- A step that adds an open or non-manifold edge is refused whole, with
  the reason and the edges drawn in the World (`last_refusal_edges`).
- A rim that is not closed loops is refused.
- An instance placement is rigid with a uniform scale.
- The seal is checked over the open clusters of the structure; a piece
  on a cluster seam needs both clusters open.

## Slices

| # | Slice | Leaves |
|---|---|---|
| 1 | Seal checker, Select connected, lasso (mesh-edit); `bsp.mesh.sealed`, `select_connected`; the Sealed row and Show open edges | |
| 2 | `MeshOp::Snip` (Remove, Move, Copy) with capped rims; `Mesh::piece` | stitch |
| 3 | The session's sealed surgery: snip keep in structure, snip to instance, placements, copies, refusals with edges; undo | save of instances |
| 4 | Studio: `SurgeryAction`, `bsp.mesh.snip`, `bsp.mesh.transform`, the rows, numeric move and rotate, Copy, Alt-drag copy | |
| 5 | Stitch: a foot landing in one face is imprinted into it | |
| 6 | Save of new definitions and placements (grown blocks, raw append, the definition's collision, the cluster's instance list) | |

## Not verified

- Any surgery on a retail map; all tests run on the invented level map.
- The game drawing and colliding with a snipped instance (slice 6).

## Related

[bsp-editing.md](bsp-editing.md), [modeling.md](../../tools/mesh-edit/modeling.md),
[realtime-edits.md](realtime-edits.md), [frame.md](frame.md) "Controls".
