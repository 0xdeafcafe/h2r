# Modeling: mesh, BSP and texture editing in h2studio

Status: Partly built. The mesh kernel (slice 1), the in-place
geometry path (slices 2 and 3, for clusters, instanced definitions and
`mode` sections), edit mode in the viewport and the Game panel's picture
(slice 2: vertex, edge and face selection by click, box and loop, the
component gizmo, the overlays, the Blender keymap, the tool panel and
its redo panel), the loop tools (slice 4), sculpting (slice 14),
retopology, unwrap and automatic lower LODs (slice 15), the
level collision rebuilt with a stroke (slice 13), grown raw writes (slice 7, with
`MapEditor::append_raw` and **Use for lower LODs**, a checkbox on a model
section and `geometry.lower_lods`), the collision compiler with `coll`
BSPs as meshes, `coll_bsp` targets and **From render** (slice 8),
in-place physics shape edits (slice 9),
adding solids to a structure's level collision (slice 11, with a box
solid as the editor's one level collision control) and the Textures tool
(slices 5 and 6: painting, exporting, and writing edited images with
the map's save) are
implemented; the Modeling window is a section of the map inspector, and
its outliner, object mode, the circle and lasso selections, the *Editor*
key preset and the overlays past wire, selection and normals are
designs. A structure's
level collision is not a `geometry-edit` target, so the mesh session does
not reach it; a `coll` BSP is (`coll_bsp:<tag>:<n>`). The one level collision edit is a box:
the section's collision box tool (an icon: the box that wraps the
selected vertices, each side at least 0.1 world units, drawn in the
World in collision's colour while the tool is pointed at) and
`geometry.collision.add_box` (two corners) add a closed box solid to the
picked target's structure (`ModelAction::AddCollisionBox`), onto the boxes added
before; `geometry.collision.clear` drops them. `GeometrySession::collision_boxes`
holds the edit (`App::set_level_collision`), the save writes it, and Play
sends it to a paired game (realtime-edits.md, "The editor"). Converted
map overlays, lightmap relighting for mesh edits and markers are
designs. The physics tool edits the local
`phmo` tag in Modeling’s **Physics shapes** panel or through
`model.physics.shapes` and `model.physics.set`. Each edit is one step
in the tag document's undo history and saves with the map.
Code: `crates/tools/mesh-edit`, `crates/tools/geometry-edit`,
`crates/tools/collision-build`,
`crates/tools/collision-build/src/{merge,level}.rs`,
`crates/tools/geometry-edit/src/coll_target.rs`,
`crates/tools/geometry-edit/src/level_collision.rs`,
`crates/formats/tags/src/geometry_write.rs`,
`crates/formats/map/src/writer.rs` (`append_raw`, `append_metadata`),
`crates/tools/scenario-core/src/save.rs`,
`crates/platform/assets/src/{encode,write}.rs`,
`crates/apps/studio/src/app/{modeling,mesh_tool,textures}.rs`,
`crates/apps/studio/src/viewport/{mesh_tool,tools,sculpt}.rs`,
`crates/apps/studio/src/ui/modeling/tools.rs`,
`crates/apps/studio/src/api/bitmaps.rs`,
`crates/apps/studio/src/api/geometry.rs`,
`crates/apps/studio/src/api/geometry/physics.rs`,
`crates/formats/tags/src/collision/shape_edit.rs`,
`crates/apps/studio/src/ui/modeling.rs`.
Tests: `crates/tools/mesh-edit/tests`,
`crates/tools/bitmap-edit/tests`,
`crates/tools/geometry-edit/src/{session,write,grow,level_collision}_tests.rs`,
`crates/tools/collision-build/src/{build,coll,merge}_tests.rs`,
`crates/tools/geometry-edit/src/coll_target_tests.rs`,
`crates/formats/tags/src/geometry_write_tests.rs`, the `append*raw*`
tests in `crates/formats/map/src/tests.rs`,
`a_geometry_raw_append_*`, `a_geometry_grown_block_*` and `bitmap_changes_*` in
`crates/tools/scenario-edit/src/tests.rs`,
`crates/platform/assets/src/encode_tests.rs`, the write tests in
`crates/apps/studio/src/api/tests/bitmaps_tests.rs`,
`crates/apps/studio/src/app/mesh_tool_tests.rs`,
`crates/apps/studio/src/api/tests/mesh_tool_tests.rs`, the `geometry_*` and `doc_undo_on_the_map_*` tests in
`crates/apps/studio/src/api/tests.rs`.
Switch: none in the environment. Two session switches in the Edit menu: **Allow growing full blocks** (the existing one) and **Allow unverified geometry writes** (off by default).

The editor gains two tools. **Modeling** edits the triangles the game
draws and collides with: a structure BSP's clusters and instanced
geometry, its collision, render models and collision models. **Textures**
paints and replaces `bitm` images. Both edit the open map as the Scenario
and Tags tools do: in memory with undo, saved with the map as a `.map` or
a package ([scenario-editor.md](../scenario-edit/scenario-editor.md) §5), every command
also a method of the agent API. The rule that must hold: **an unedited
target writes back byte for byte, and an edit changes only the bytes it
has to**, so everything the decoders do not interpret survives.

Evidence labels are those of [docs-style.md](../../meta/docs-style.md):
**Code** read from this repository, **Design** our choice, **S** supposed.
**V** and **E** facts are cited from the format pages, which hold their
evidence.

## What exists to build on

| Piece | Where | State |
|---|---|---|
| Section decoder (parts, subparts, indices, vertex streams) for `sbsp`, `ltmp` and `mode` | `crates/formats/tags/src/geometry.rs` (`decode_section`, `Section::vertices`), [structure-bsp.md](../../formats/tags/structure-bsp.md) | read only (**Code**) |
| Section writers | `h1_convert::structure::raw_block` (structure, `0x44` struct), `crates/games/h1-assets/src/models/mode.rs` (`build_section`, `0x70` struct) | each writes its own layout from Halo 1 data (**Code**) |
| Collision BSP codec and validator | `tags::collision::Bsp` (`decode_blocks`, `decode_structure`, `encode_blocks`, `validate`), [collision.md](../../formats/tags/collision.md) | reads and writes the eight blocks (**Code**) |
| Collision BSP from polygons | `collision_build::build` (below, "The collision compiler") | compiles a tree from convex polygons; `h1-convert` also re-encodes Halo 1's compiled tree and unites trees (`h1_convert::scenery_collision::{transformed, merge}`) (**Code**) |
| Engine's collision walks, modelled | `collision_build::query` (`vector`, `locate`, `surface_at`), and the same model over both games' encodings in `h1_convert::surface_query` | the oracle a compiled tree is tested against (**Code**) |
| Havok MOPP, pathfinding | `mopp::build_structure`, `mopp::build`, `pathfind::generate` | regenerate from a `Bsp` (**Code**) |
| Clusters, portals, visibility MOPP per section | `h1_convert::clusters`, `h1_convert::structure::visibility_mopp`, `h1_convert::flood` | written from Halo 1's data; the flood model checks portals (**Code**) |
| In-place map patches, metadata growth, raw data | `map::MapEditor` (`patch_tag`, `patch_metadata`, `append_metadata`, `patch_raw`, `append_raw`), [map-format.md](../../formats/map/map-format.md) "Growing the metadata" and "Inserting raw data" | `append_raw` places new raw data where the tag index starts; the index and metadata follow (**Code**) |
| Whole-map builder with pinned retail tags | `map::build::TagSet` ([map-builder.md](../../formats/map/map-builder.md)) | adds raw data and built tags; retail `sbsp` and `ltmp` do not relocate ([tag-repo.md](../../formats/tags/tag-repo.md)) (**Code**) |
| Bitmap decode and encode | `assets::bitmap` (`texture_desc`, `decode_bytes`, `decode_image`), `assets::encode` (`encode_lod`, `encode_tiles`), `assets::write` (`plan_image`, `reshaped`), `gfx::swizzle` (both directions), [bitmaps.md](../../platform/assets/bitmaps.md) | the editor's encoder; `h1_assets::bitmaps::mask::encode_dxt5` and `tags::rgba_bitmap` (linear ARGB) are the converters' (**Code**) |
| Viewport, picking, gizmo, snapshot undo | `scenario_edit::render::Viewport`, `scenario_edit::scene`, `crates/apps/studio/src/viewport.rs`, `editor_core::UndoStack` | reused as they are (**Code**) |

## The mesh kernel (`crates/tools/mesh-edit`)

A crate with no dependencies in the workspace: no `tags`, no `map`, no
wgpu. It sits in `tools` with the other UI-free editor cores
([crate-structure.md](../../dev/crate-structure.md)); it is not a format, so
not in `formats`. It holds one type, `Mesh`, its operations, and
`MeshOp`, the operations as values. The model and level editors share
two more pieces of it: `modal.rs` (`Modal`, Blender's modal G, R and S
as a value that ends in one `MeshOp::Transform`) and `inspect.rs`
(`Mesh::stats`, the live counts, and `Mesh::ids_in_box`, a world-box
selection).

### Seam analysis

`seams.rs` finds what shows in the game as a crack, a sparkling line, a hard
shading line or a lightmap step, over the vertex and index streams of a
section (`Source`), with no `Mesh`: open edges, T-junctions, cracks, normal
splits, lightmap seams and bleeds, degenerate triangles and instance gaps,
each a `Finding` with a point, a size and a reason. It also answers what
lies across each edge of one face (`neighbours`). Studio's Face lens and
`check.run geometry.seams` call it
([inspect.md](../../apps/studio/inspect.md#a-face)).

### Representation

A radial-edge mesh (Blender's BMesh shape) in index arenas, not a plain
half-edge mesh (**Design**). Halo 2's geometry is not manifold: clusters
are open shells with T-junctions, three faces meet on one edge where a
wall meets a floor, and collision surfaces are convex polygons of up to
eight vertices. A half-edge mesh needs every edge to have at most two
faces and would have to split such edges on import, which loses the very
adjacency the tools walk. In a radial-edge mesh a loop is a half-edge and
an edge's radial ring has one loop (boundary), two (manifold) or more.

| Element | Fields |
|---|---|
| `Vert` | position `[f32; 3]`, one incident edge, skin (up to four `(node, weight)` bytes), flags |
| `Edge` | two verts, a disk link per end, one loop of its radial ring, flags (seam, sharp) |
| `Loop` (a face corner) | vert, edge, face, next and previous in the face, next and previous in the radial ring, corner attributes |
| `Face` | first loop, corner count, material `u16`, group `u16` (the part it came from), flags |

Corner attributes are what a vertex buffer stores apart from position:
texture coordinate, lightmap coordinate, normal, binormal, tangent,
incident light direction, and `src`, the index of the source vertex with
a dirty bit per attribute. A UV seam or a hard edge is two corners of one
`Vert` with different attributes, which is how the source stores it.
Corners of a vert whose source normals are bit-equal form a **smooth
fan**; a fan survives every operation that keeps its faces, and its
normal is recomputed (angle-weighted) only when one of its faces moves.

Ids are `u32`, allocated by appending and never reused within a session;
a deleted element is a dead slot until export. So applying the same
`MeshOp`s to the same mesh gives the same ids.

### Invariants (`Mesh::validate`)

1. A live edge joins two different live verts; at most one edge joins a
   pair of verts.
2. A face has at least three corners; its loop cycle closes; `next.prev`
   is the loop itself; every loop names its face; consecutive corners'
   verts are the loop's edge's ends; no vert appears twice in a face.
3. An edge's radial ring holds exactly the loops that name the edge. A
   vert's disk cycle holds exactly its live edges.
4. No two faces have the same vert cycle in either direction.
5. Positions, coordinates and normals are finite; a normal is unit or
   zero; skin weights sum to 255 or the vert has none.
6. The selection names live elements only.

Every operation leaves a valid mesh or returns an error and changes
nothing (it works on a copy-on-write clone and swaps at the end).

### Operations

Selection is three bit sets (verts, edges, faces) and a mode. Changing
mode converts as Blender does: an edge is selected when both ends are, a
face when all its edges are. Counts below are the change in live
elements; `S` is the selected face set, `B` its boundary edges (a
selected face on one side only), `Vb` the verts on `B`.

| Op (`MeshOp`) | Semantics | Counts |
|---|---|---|
| `Select` | set, add, remove or toggle ids; `all`, `none`, `invert`, `more`, `less`, `linked` (flood over edges), `by_material`, `by_group` | none |
| `SelectLoop` | from an edge, at each end continue through a vert with exactly four edges, all with two faces, to the edge sharing no face with the current one; on a boundary edge, follow the boundary. Stops at any other vert or on return | none |
| `SelectRing` | from an edge, cross each quad to its opposite edge, both ways, until a face that is not a quad, an edge without exactly two faces, or the start | none |
| `Transform` | a 4x3 matrix about a pivot on the selection's verts; the touched fans' normals and frames are marked dirty | none |
| `MoveVerts` | verts set to absolute positions by id; one already there is skipped, a dead id fails the op; the moved verts' corners are marked position-dirty, their faces lightmap-stale and their fans' normals recomputed. What a whole-BSP edit that reads many clusters (`geometry_edit::whole`: soft falloff, smoothing, a brush) hands each cluster | none |
| `ExtrudeFaces` | each vert of `Vb` is copied; `S` is rewired to the copies; one quad joins each edge of `B` to its copy; interior verts of `S` stay. The copies and interior verts then move by `offset`. A side quad takes material, group and both coordinates from the corner of `S` beside it, and its faces are marked lightmap-stale | V +\|Vb\|, E +\|B\|+\|Vb\|, F +\|B\| |
| `ExtrudeAcross` | `ExtrudeFaces` with no side made on the `seam` edges, past which the region goes on in another mesh: what the whole BSP hands each cluster | F +\|B\|-\|seam\| |
| `Slice` | the selected faces cut in two by the plane through `point` across `normal`: `keep` `both` halves with the front one selected, or the `front` or `back` one, its cut capped with `fill`, one face a closed loop. Corners within 0.0001 of the plane are on it. A face the plane crosses more than twice is cut as triangles. An edge is cut at the same point whichever mesh or direction it is read from (`ops/slice.rs`) | k edges and m faces crossed: V +k, E +k+m, F +m |
| `SplitEdge` | corners put on an edge at exact points between its ends: what closes a cluster seam whose copy next door was cut | V +k, E +k |
| `Mirror` | the selection turned over a plane; with `copy`, a mirrored copy of the selected faces joined to them along it, and to any corner it lands on. Mirrored faces are wound the other way, so they still face out | copy: F +\|S\| |
| `ExtrudeEdges` | each selected edge's verts are copied and a quad joins the edge to its copy (boundary or wire edges only) | V +\|Ve\|, E +\|Es\|+\|Ve\|, F +\|Es\| |
| `Duplicate` | selected faces, edges and verts are copied, unattached, and the copy becomes the selection | V +\|Vs\|, E +\|Es\|, F +\|S\| |
| `Delete` | `faces`: the faces, then edges left with no face and verts left with no edge. `edges`: the edges and their faces. `verts`: the verts, their edges and faces. `only_faces` keeps the wire | as stated |
| `Dissolve` | an edge with exactly two different faces joins them into one face when the result is a simple polygon; a vert with two edges joins them | edge: E -1, F -1; vert: V -1, E -1 |
| `Merge` | selected verts become one, at the centre, the first, the last, or the cursor; faces left with under three verts, doubled edges and doubled faces go. Corner attributes of the kept corner win | V -(n-1) |
| `Weld` | verts of the selection within `distance` are clustered (grid hash, lowest id first) and each cluster merged at its lowest id | as `Merge` per cluster |
| `LoopCut` | the ring of `SelectRing` from an edge; each ring edge gets `cuts` new verts at `factor`, each quad becomes `cuts + 1` quads. Position, coordinates and skin interpolate; weights are renormalised to 255 | ring of k edges, m quads: V +cuts·k, E +cuts·(k+m), F +cuts·m |
| `Fill` | one face from an ordered vert cycle or a closed chain of selected edges; attributes from the neighbouring corners | F +1, E +missing edges |
| `Flip` | reverses the selected faces' loop order and negates their corner normals | none |
| `RecalcNormals` | per connected component, orient faces alike across two-face edges; a closed component faces out (positive volume), an open one agrees with the majority of its source normals. Then every fan is recomputed | none |
| `SmoothNormals` | the selected faces share a normal at a vert where they meet at no more than `angle` degrees (default 30), going from face to face round it; every other edge of them is sharp, the border with the rest included, and flagged so. Positions stay (`crates/tools/mesh-edit/src/ops/shade.rs`) | none |
| `TrisToQuads` | pairs of selected triangles sharing a two-face edge join when their normals differ by at most `angle` degrees (default 1), they are of one material and group, continuous in both coordinates across the edge, and the quad is convex; flattest pair first, ties by lowest edge id, a triangle joins once. The lower face id keeps its id and corners; it refuses when nothing joins (`crates/tools/mesh-edit/src/ops/quads.rs`) | F -pairs, E -pairs |
| `Triangulate` | a convex face as a fan from its first corner, any other by ear clipping from its first corner | F +(n-3) per face |
| `SetMaterial` | assigns the face material | none |
| `BindWeights`, `PaintWeights`, `SetWeights` | which nodes a vertex follows and how much: from the bones, by a brush, or exactly. A vertex's weights still sum to 255 on at most four nodes (`ops/weights.rs`; [the rig](../anim-edit/animation-documents.md#weights)) | none |
| `UvTransform` | applies two affine rows to selected, unpinned corners in UV space | none |
| `UvPinCorners` | pins and unpins corners, each by its face and its number round it; the selection is neither read nor changed | none |
| `UvSeam` | flags sides, each by its face and the corner it starts from, as seams or as none; `UvUnwrap` cuts there. Coordinates and the selection stay | none |
| `UvPlace` | lays each corner that is named, by its face and its number round it, where it says; pinned corners stay, and the selection is neither read nor changed | none |
| `UvProject` | projects in mesh space onto XY (planar), the face normal's dominant plane (box), or around Z with Z as V (cylindrical) | none |
| `UvSelectIsland`, `UvPin` | extends the selection across edges whose UVs match at both ends, or pins and unpins selected corners for subsequent UV operations | none |
| `Remesh` | the selected faces remeshed into near-equilateral triangles of `edge_length`, or about `faces` of them, keeping features ("Retopology, unwrap and LODs"); the new faces are selected (`ops/remesh.rs`) | F to the budget, within 3% where the features allow |
| `Simplify` | the selected faces as triangles, collapsed cheapest first by quadric error to `ratio` of their count or to `faces` (`ops/simplify.rs`) | F to the target, within 2 |
| `Snip` | BSP surgery ([bsp-surgery.md](../../apps/studio/bsp-surgery.md)): the selected faces as a piece; `to` `remove` deletes it and caps each loop of the hole it leaves, `move` splits it off (corners it shares copied), caps the hole and its foot and moves it by `matrix` about `pivot` (default the foot's centre), `copy` does the same to a copy and leaves the piece. A moved foot flat on a face facing it is welded to that face's corners or joined to its edges by a ring of triangles; else its cap stays. Refuses a rim that is not closed loops (`ops/snip.rs`) | remove: F −\|S\| + holes |
| `AddPiece` | BSP surgery: a placed piece put into a room's mesh, its points and faces carried in the op; a face marked `foot` that lies flat on what is there is stitched into it, so a piece set down where it was cut closes the level. Adds, and selects what it added |
| `UvUnwrap` | seams, charts, a conformal flatten and a packing of the selected faces' coordinates into 0 to 1; edges between charts flagged seams (`ops/unwrap.rs`) | none |
| `Inset` | the selected faces as one region (or with `individual`, each alone) are rewired to copies of their border verts, as `ExtrudeFaces` does, and a quad joins each border edge to its copy; the copies then move into the face by `thickness` (measured across the plane from each border edge, so a corner runs along its bisector, at most four times as far) and the region's verts move along its normal by `depth`. Coordinates stay on the faces: the inset face keeps its own, a side takes the border's. Refuses a region with no border (`ops/inset.rs`) | V +\|Vb\|, E +\|B\|+\|Vb\|, F +\|B\| per region |
| `Bevel` | each selected edge with two faces that run it in opposite directions is replaced by one strip face. At each end the two faces' other edges are cut `width` from the end (at most half the edge, new verts interpolating position, coordinates and skin); a face round the end between the cuts takes them in place of the end, an end no face is left on goes, and any other end stays with the strip passing through it. The strip takes material and group from the first face and a flat normal. The bevelled edges may not share an end, and no edge may be cut by two of them; `Mesh::can_bevel` says whether the selection will do (`ops/bevel.rs`) | edge whose ends each have three edges: V +2, E +3, F +1 |

| `Sculpt` | one brush stroke: refine the faces it reaches, then raise, lower, smooth, flatten or cut ("Sculpting" below; `ops/sculpt.rs`) | refine: V +1 per split edge and per split face, an n-corner face becomes ⌈n/2⌉ faces; deform: none; cut: V +1 per rim edge split, then as `Delete` `faces` |

`ExtrudeFaces` on one face of a closed cube: V 8 to 12, E 12 to 20, F 6
to 10, and V - E + F stays 2. That, and the count column for every row,
is a test.

Halo's meshes are triangles, and loops and rings need quads, so
`TrisToQuads` is part of the loop slice, not an extra.

Select coplanar is a query, not an op: `mesh_edit::coplanar::coplanar_faces`
grows the selected faces over shared edges to the faces in their plane
(within an angle and a distance), and the caller selects the result with
one `Select` ([bsp-editing.md](../../apps/studio/bsp-editing.md), "Select
coplanar").

### Sculpting

`MeshOp::Sculpt(Stroke)` is one brush stroke: one op in the log, one
undo step (`crates/tools/mesh-edit/src/ops/sculpt.rs`). It ignores the
selection and keeps it, less what a cut removes.

| `Stroke` field | Default | Meaning |
|---|---|---|
| `brush` | | `raise`, `lower`, `smooth`, `flatten`, `cut` |
| `points` | | brush centres in order; one point is a dab |
| `radius` | | world units, measured across `axis` |
| `strength` | 1 | world units at the centre (raise, lower); a fraction 0 to 1 (smooth, flatten); unused (cut) |
| `falloff` | `smooth` | weight from 1 at the centre to 0 at the rim |
| `height` | first centre's | flatten's target, along `axis` |
| `axis` | +z | the brush's up; a wall takes its normal |
| `detail` | radius / 4 | the longest edge the stroke leaves; at least radius / 64 |

The **footprint** is the path swept by the radius, seen down the axis. A
point's weight is the falloff of its distance from the path over the
radius, so a stroke is its path, not its dabs summed.

| Falloff | Weight at `t` = distance / radius |
|---|---|
| `smooth` | 1 - (3t² - 2t³) |
| `linear` | 1 - t |
| `sphere` | sqrt(1 - t²) |
| `constant` | 1 |

| Brush | Moves each vertex along the axis by |
|---|---|
| `raise` | strength · w |
| `lower` | -strength · w |
| `smooth` | (mean height of its edge neighbours - its height) · strength · w, every vertex reading the heights before the stroke |
| `flatten` | (height - its height) · strength · w |
| `cut` | nothing: the faces inside go |

```
stroke ─► refine ─► raise | lower | smooth | flatten ─► refresh fans
                └─► cut: split rim edges ─► split faces on the rim ─► delete inside
```

- **Refine.** A face the footprint reaches with an edge longer than
  `detail` has each long edge split at its midpoint, then becomes quads
  round a new centre vert (a corner and its two neighbours each, a
  triangle closing an odd count), so a quad grid stays a quad grid.
  New corners interpolate; new faces are lightmap-stale. At most eight
  passes (`MAX_PASSES`). Raise, lower, smooth and flatten refine only
  faces that face along the axis; cut refines every face.
- **Deform.** Only verts of a face facing along the axis move, and only
  along it, so a terrain's plan and its underside stay. The fans of the
  moved faces are recomputed.
- **Cut.** Each edge crossing the rim is split on it, and an edge that
  dips into the circle with both ends outside is split at both
  crossings. An edge is inside when an end is, or, rim to rim, when its
  middle is. Each face splits into its inside chains and outside runs:
  the runs stay as faces, the chains go, and every face with no edge
  outside goes, with its loose edges and verts. The hole's edge is on
  the brush circle, and it goes through every layer under the path,
  whichever way the faces face.

Refused, with `MeshError::Stroke` and the mesh unchanged: no points, a
point not finite, a radius not above 0, a zero axis, a strength not above
0 (or above 1 for smooth and flatten), a detail under radius / 64, a
stroke that moves no vertex or a cut that reaches no face, and a stroke
that would leave more than 65,535 vertices (`MAX_VERTS`).

`GeometrySession::apply` rewrites a stroke's collision with it
(`stroke_collision`), before it keeps the stroke:

| Target | What the stroke rewrites |
|---|---|
| `coll` BSP | the BSP, compiled as its save compiles it (`CollSource::writes`) |
| Structure cluster | the level: collision, per-leaf block, MOPP, portals, pathfinding (`geometry_edit::level_rebuild`) |
| Instanced definition | refused: sculpt the cluster it stands in |
| Model section | nothing: it has no collision of its own |

A cluster's level is rebuilt from every edited cluster of its structure
(`collision_build::rebuild`, `Level::rebuild`), on the stroke and on every
later edit of that structure:

1. Collision surfaces that are not on the render triangles stay.
   Surfaces on a changed triangle go; the changed triangles' new faces
   come in (`from_render`), with the attributes of the old surfaces of
   the same render material, and the unchanged triangles under a gone
   surface come back.
2. The tree is compiled again (`build_with`), each portal's plane kept
   and renumbered, then checked (`verify::check`, the limits).
3. Each new leaf takes the per-leaf element of the old leaf its cell's
   centre stood in, else the nearest edited cluster's. The MOPP is built
   again (`level::rebuild_mopp`).
4. A portal whose ground edge (both corners and its middle on the old
   surface) crosses the change has that edge laid along the new surface:
   the portal plane's cut through the new triangles, corner to corner,
   with its centre and radius again (`level_rebuild::follow`).
5. Pathfinding's sectors, links, refs, 2D nodes and vertices are
   generated again (`pathfind::generate`).

The save (`StructureLevel::writes`) patches each block whose count
holds and grows the rest in the ordinary metadata. `GeometrySession::
level_change` gives the rebuilt level while the undo state holds it.

A paired game gets the rebuilt level as a collision swap and the
portals as writes ("In a running game").

A stroke is refused as `Error::Refused`, naming the target, and nothing
is logged or stepped, when the level cannot be read (not one collision
BSP), the compiler refuses the rebuilt tree, a cut leaves a gap under a
portal's edge (`portal <k>: ...`), or the pathfinding has hints or object
references that name sectors. Studio refuses a save of a structure that
has both added collision boxes (`level_collision`) and a sculpted level.

### Retopology, unwrap and LODs

Three ops clean up generated or imported meshes, which come in at 100k
triangles and more where a Halo 2 prop has 500 to 5,000. None uses AI or
outside code; they are the kernel's own.

| Op | API | Method |
|---|---|---|
| `Remesh` | `mesh.retopo` | isotropic remesh (Botsch and Kobbelt, 2004) to one edge length `L` |
| `UvUnwrap` | `mesh.uv.unwrap` | seams, normal-cone charts, least squares conformal maps (Lévy and others, 2002), shelf packing |
| `Simplify` | `mesh.apply`, `geometry.lower_lods auto=` | quadric edge collapse (Garland and Heckbert, 1997) |

```mermaid
flowchart LR
  S[selected faces] --> L[lift: triangles, features, locks]
  L --> R[Remesh: split, collapse, flip, relax] --> W[write back: corners and skins resampled]
  L --> Q[Simplify: quadric collapses] --> W
  S --> U[UvUnwrap: seams, charts, flatten, pack] --> C[corner coordinates, seam flags]
```

**The lift** (`ops/trimesh.rs`). `Remesh` and `Simplify` triangulate the
selected faces into an indexed mesh. They refuse an edge on three
faces and faces that disagree on their direction.

- A **feature** is an edge the result keeps as a line: the selection's
  boundary, an edge flagged sharp or seam, an edge between materials or
  groups, an edge whose corners differ in texture coordinate or normal
  (a seam or a hard edge), and for `Remesh` an edge whose faces meet at
  more than `sharp` degrees (default 30).
- A **locked** vertex never moves or goes: one on a face outside the
  selection, one where one feature edge or three or more meet, and one
  whose triangles are not a single fan.
- A **frozen** edge (shared with a face outside the selection) is never
  split, so the selection still meets its neighbours edge to edge.
- **Write back**: the selected faces are replaced by the triangles.
  Each corner takes the barycentric mix of the nearest source triangle
  facing its way, sought a little inside its face so a corner on a seam
  takes its own side. A new vertex's skin is the nearest triangle's
  skins blended. Kept vertices keep theirs. New faces are
  lightmap-stale, flagged features keep their sharp and seam flags, and
  the new faces are the selection.

**`Remesh`** (`ops/remesh.rs`) takes `edge_length`, or `faces` and
finds `L` from the area (`L = sqrt(4A / (sqrt 3 · faces))`). Each of
`iterations` (default 5) passes:

1. splits edges over 4/3 `L` at the midpoint, put back on the source
   surface unless a feature;
2. collapses edges under 4/5 `L` when no edge passes 4/3 `L`, the link
   condition holds and no triangle turns over. A feature vertex goes
   only along its line and only where the line turns under 8 degrees;
3. flips non-feature edges toward valence 6 (4 on the boundary);
4. relaxes free vertices toward their neighbours' centre in the tangent
   plane, then projects them back onto the source surface.

With `faces`, `L` is corrected from the count and three more passes
run, up to four times, until the count is within 3%. A remesh that
would pass `MAX_REMESH_FACES` (400,000) triangles is refused.

**`Simplify`** (`ops/simplify.rs`) gives each vertex its triangles'
area-weighted plane quadrics, plus a plane 1,000 times heavier through
each feature edge, upright to its triangle. Edges collapse cheapest
first to the point of least error, or an end or the middle when the
quadric does not fix one. It skips a collapse that breaks the link
condition, turns or doubles a triangle, or moves a locked vertex.
`ratio` (above 0, at most 1) or `faces` sets the target. A target at or
above the count changes nothing.

**`UvUnwrap`** (`ops/unwrap.rs`) keeps the topology and the selection.

1. **Seams**: the selection's boundary, edges on other than two selected
   faces, edges flagged seam or sharp, and edges whose faces meet at
   more than `angle` degrees (default 66).
2. **Charts**: faces grow from the lowest unassigned face across
   non-seam edges while within `angle` of the seed's normal. A chart
   that is not a disc (Euler characteristic 1, one boundary loop) is
   cut across its longest extent at the median face centre, and each
   connected piece tried again.
3. **Flatten**: least squares conformal maps by conjugate gradients
   from the chart's projection on its mean plane, the two ends of its
   longer extent pinned. The result stands when every triangle keeps its
   orientation and the boundary does not cross itself, so a chart never
   overlaps itself. Failing that the projection stands if it passes, and
   failing both the chart is cut again.
4. **Pack**: each chart scaled to its surface area, turned to its
   smallest bounding box, and set on shelves, tallest first, with
   `margin` (default 0.01 of the side) round each, then scaled into 0
   to 1.

Pinned corners keep their coordinates. Edges between charts are flagged
seams. A seam edge with the same chart on both sides stays continuous.
A section without an editable coordinate stream refuses it, as it does
the other UV ops.

**Lower LODs, auto** (`geometry-edit/src/lod_auto.rs`).
`GeometrySession::auto_lower_lods` fills the sections that a model
section's lower levels name. `lower_lod_targets` finds them: in each
permutation whose highest level naming the section is `k`, each other
section below `k`, nearest level first. Each one gets the section's
current mesh, `Simplify`'d to its ratio. The ratios are `auto`'s list,
or 0.5, 0.25, 0.125, 0.0625 and 0.03125 (`DEFAULT_LOD_RATIOS`), and past
the list's end the last is halved per level (`lod_ratio`).

- A filled section keeps its own source to export against
  (`Mesh::with_geometry_of`), so it saves as a grown write over its
  block.
- Skins pass through both sections' node maps. A node the lower section
  lacks is refused by name.
- Its op log is the high section's log, then `mode`, `select_all` and
  `simplify`.
- All the levels are one undo step, and the section stops being **Use
  for lower LODs** itself.

### Import and stable export

#### Import and export

`Mesh::from_triangles(Source)` in `crates/tools/mesh-edit/src/io.rs` welds
source vertices that have bit-equal positions (and equal skin) into one
`Vert` and keeps each source vertex's attributes on its corners.
`Mesh::from_polygons` takes convex polygons (collision surfaces).

`Mesh::export()` gives vertices, indices and groups for a writer:

- A face that is a source triangle and has no dirty corner comes out as
  that triangle, at its place in its group. A corner with clean
  attributes comes out as its source vertex, with the source's packed
  bytes.
- So a mesh with no topology change exports the source's vertex and index
  order, and only edited vertices differ: the output has the source's
  size. With no edit at all it is the source.
- New and changed faces follow, per group, triangulated by ear clipping
  in the plane that drops the face normal's largest axis
  (`triangulate.rs`). A corner whose turn there is under a sine of 1e-5
  (a split edge's midpoint) is no ear, and a corner on an ear's edge
  blocks it, so a sculpted face whose plan has a corner on the line of
  its neighbours gives no triangle edge-on to the plan; a new vertex is
  made per distinct (vert, attributes) pair, and tangent frames are
  computed from the texture coordinates for dirty corners only.

### Undo and the op log

The document is `Vec<Arc<Mesh>>` (one per open object) plus the
selection, in an `editor_core::UndoStack` (**Design**): a step is a
snapshot, as in every other tool, and only the mesh an op touched is
cloned. A gizmo drag is one step (`record_coalesced` with the gesture's
key, sealed when the drag ends), as the scenario gizmo's is. Beside the
stack the session keeps the **op log**, the `MeshOp`s applied since the
target was opened. Replaying the log on the source gives the current
mesh; `geometry-edit` tests that after every op in its fixtures. The log
is what `doc.diff` prints, what an agent sends, and what a converted
Halo 1 map stores (below).

## The collision compiler (`crates/tools/collision-build`)

`collision_build::build(&[Polygon]) -> Result<Compiled>` (**Code**). A
`Polygon` is convex and planar, wound counter-clockwise seen from its
open side, with a material, surface flags (bit 0 two-sided) and a
breakable-surface byte. `Compiled` holds the `tags::collision::Bsp` and,
per surface, the input polygon it came from. The steps are
modeling-targets.md's ("Structure collision", step 1):

- **Prepare** (`prep.rs`): weld within 0.001 world units; drop a polygon
  left with under three corners or no area; triangulate one that is not
  planar within 0.001 or not convex; split a ring over eight into fans
  of at most eight. `Report` names each polygon so treated.
- **Planes**: one per distinct plane (normals within 1e-6 of cosine,
  distances within 0.001); a surface facing the plane's back sets bit 15.
- **Edges** (`edges.rs`): the surface that runs an edge from start to
  end is its left surface and names its next edge as the forward edge;
  one running it the other way is the right surface and names its next
  edge as the reverse edge. So `Bsp::surface_ring` gives every ring in
  its input winding. An edge with no right surface names itself as its
  reverse edge.
- **3D tree** (`tree.rs`): partition on a fragment's plane or, with many
  fragments, on a plane between them
  ([The depth of a tree](#the-depth-of-a-tree)). Fragments on the plane
  stay at the node. An empty side is solid when a one-sided fragment there
  faces away from it and none faces it, else an open leaf.
- **References and 2D trees** (`tree.rs`, `tree2d.rs`): an open leaf
  takes one reference per plane of its path where a fragment kept at that
  node, seen from its side, still has area clipped to the leaf; the flip
  bit is set on the back. Those clips run on the way down, each kept
  fragment clipped once per node below its own, so a leaf reads its
  surfaces off what its parent hands it. The 2D tree over those surfaces splits on their
  edge lines, or on lines across them when there are many; a surface
  reaching both sides goes to both, unsplit.
  Overlapping coplanar surfaces have no separating line and are refused.
  Leaf flag bit 0 is set where a reference reaches a two-sided surface.

`Limits::STRUCTURE` is `HALO2` with 2D references up to the 23 bits a
leaf's first reference holds (16 at `+2` and 7 in its flags byte, which
every query reads); the mesh importer compiles a level with it.

`Limits::HALO2` refuses what the packed fields cannot hold: 32,767
surfaces, 65,535 edges and vertices, 32,768 planes and 2D nodes, 65,535
references, 2^23 3D nodes, 2^23 - 1 leaves (leaf `0x7fffff` would encode
as the "none" child), 255 references a leaf. `verify::check` is the
acceptance and the check an edited BSP gets: `Bsp::validate`, rings of
at most eight, every centroid walking its reference's 2D tree back to
its surface, every reference on its leaf's path on its flip bit's side,
and the leaf flag rule. A surface with no material (`NO_MATERIAL`, `0xffff`) passes, as retail structure surfaces carry it.

### The depth of a tree

The engine's walks (`crates/engine/sim-collision/src/bsp`, `MAX_DEPTH`)
visit 256 nodes on the way down and give up. In a level deeper than that a
point is in no leaf, so a player has no body, and a shot or a step finds
nothing. Every tree is built well under it.

| | Deepest | Mean depth of a leaf |
|---|---|---|
| The disc's levels, most of them | 19 to 52 | 6 to 17 |
| The disc's deepest (High Charity) | 79 | |
| The disc's 2D trees | 12 | |
| Refused by a build (`MAX_DEPTH`) | over 192 | |
| Given up on by the game (`WALKED_DEPTH`) | 256 | |

The plane a node takes, `tree::choose`:

| Fragments at the node | Candidates | Taken |
|---|---|---|
| 24 or fewer | their own planes | fewest splits, then the most even sides, then the lowest index. One stays at each node, so this adds 24 levels at most |
| More | 48 of their own planes, and the best plane across each axis that no fragment lies on | the least of the difference between the sides and 4 for each split; a plane of no surface also pays a sixteenth of the fragments, as it is a node more |

A plane of no surface is what divides ground. All of a hill lies behind the
plane of each of its triangles, so with only those planes the tree is a
chain, a node for each triangle. The disc's levels have such nodes too: up
to a fifth of a tree's, most of them across an axis. Such a node keeps no
surface, and a walk looks a hit up on the plane it crossed, so the plane is
taken only where:

- a whole fragment lies on each side, so neither side is empty and has to be
  called solid or open;
- no fragment lies on it, so no surface is met on a plane that is not its
  own.

A 2D tree with more than 16 surfaces weighs balance the same way and may
take a line across `u` or `v` (`tree2d.rs`).

Solids merged one after another (`merge.rs`) each go below the last in the
leaf they share. A level of many starts from `scaffold::scaffold`: planes of
no surface that part the solids' boxes first
([blockout.md](../../apps/studio/blockout.md)).

`too_deep` measures a finished BSP (`tags::collision::Bsp::depth`,
`depth_2d`). A build, `Level::add_solid`, `verify::check` and the stage's kit
refuse one past `MAX_DEPTH` with its depth; the 64 levels left are for
solids merged later. Studio reads a level made here when it opens and says
when the game cannot walk it (`app/level_tree.rs`).
`depth_tests.rs` prints the depth, the node count and the build time of a
field of hills, a cliff, a cave and a ruin, and holds their walks to brute
force.

**Clusters from portals** (`zones.rs`).
`build_zoned(polygons, portals, options)` compiles the polygons with
each portal polygon as a splitter and says which cluster (room) each
leaf is in and which clusters each portal joins.

| Step | Rule | Code |
|---|---|---|
| Prepare | A portal is welded with the surfaces' welder and takes a plane in the shared list after every surface's, so the surfaces, vertices and plane indices are those `build_with` gives | `prep.rs` |
| Tree | A splitter fragment is partitioned like a surface fragment but never decides a solid side and gives a leaf no reference. A node holding a surface fragment picks its plane from the surface fragments alone. A side left with splitters only is solid when the node's surfaces make it so, and otherwise splits on them, so no open leaf has portal area inside it | `tree.rs` |
| Links | Each node's cross-section (a quad over the surface points' bounds grown by 10% plus 1.0, clipped by its ancestors) goes down its front subtree, then its back. Of a piece between two open leaves, what the node's surfaces leave uncovered is a portal link under a splitter the node kept and an open link elsewhere | `links` |
| Width | A part counts when its area is over 1e-4 and its area over perimeter over 5e-3, so a hairline gap joins nothing | `MIN_AREA`, `MIN_WIDTH` |
| Clusters | Leaves joined by open links are one cluster, numbered by their lowest leaf | `build_zoned` |
| Portals | A `ZonePortal` (welded polygon, the node's plane, the clusters behind and in front) for each distinct pair of clusters a portal's links join. One that joins none, floating in a room or short of its doorway, is idle | `Zoned::portals`, `Zoned::idle` |
| Links kept | Each open link's leaves (in front, behind), the centre of its widest part and that part's area over perimeter (its width, about half the gap's); each portal link's portal, leaves, the area-weighted centre of its wide parts and the plane of the node that kept it; each input portal's welded polygon | `Zoned::open_links`, `Zoned::portal_links`, `Zoned::portal_points` |
| Why idle | No portal link: `Idle::Solid` (in solid, or every part under the width rule). Otherwise `Idle::Leak`: per portal link, a breadth-first search over the open links from the leaf in front to the leaf behind, neighbours by lower leaf then lower link index, keeping the route with the fewest links (the first on a tie). The `Leak` gives the path (portal link centre, each open link's centre, the portal link centre), the link count, the narrowest width on it and that link's centre. It also gives the widest way round (`widest`, `widest_at`): the open links by width, widest first, make a spanning forest, and the one route in it between a portal link's two leaves has the greatest narrowest link of any route; the least such width over the portal's links closes the portal. All of it depends only on the input | `Zoned::idle_why`, `Zoned::idle_whys`, `Tracer` |
| Sides seen | For each cluster, the area of one-sided surface its leaves border on the surface's front and on its back. A leaf borders a back only inside a solid | `Zoned::facing`, `Zoned::behind` |

With no portals every leaf is in cluster 0 and the BSP is `build_with`'s.
A portal larger than the level covers a whole cross-section, so it cuts
an open level in two. `Zoned::cluster_at` gives the cluster at a point,
`None` in solid; `Zoned::areas` sends a polygon down the tree and gives
its area in each cluster, `Zoned::leaf_areas` the same in each leaf.

**`coll`** (`coll.rs`). `mesh_from_bsp` opens a BSP as a mesh: a vert per
BSP vertex, a face per surface wound about its open side, the material
as the face material, and the surface flags and breakable byte as the
face group (`group_of`: flags low, breakable high), so kernel ops carry
them. `polygons_from_mesh` turns it back. `rebuild` compiles polygons
into a permutation's BSP, keeps its leading word, refuses a material
past the tag's list, and gives a BSP physics slot its box
(`bsp_box`) and a MOPP code object keyed by plain surface index
(`bsp_mopp`), keeping the slot's `+0x30` datum. `encode_collision`
writes a whole `coll` payload, every block 16-aligned after the root,
with retail's slot words (`0x81`, `0x80`, `0x81`). `stage_blocks` gives
one BSP's eight blocks by name (`BLOCK_NAMES`, the fields of
`tags::collision::Bsp`) for `edit.collision.stage`
([realtime-edits.md](../../apps/studio/realtime-edits.md), "Collision").

**Adding solids** (`merge.rs`, `level.rs`; slice 11).
`merge::merge(level, piece)` appends a compiled solid to a level's BSP
by modeling-targets.md's method ("Structure collision", step 2), the
method of `h1_convert::scenery_collision::merge` on this crate's types
and `Limits`, with the cells and cuts they share in `cell.rs`: the piece's
planes, 2D nodes, surfaces, edges, vertices and references go after the
level's, one copy of its 3D tree per open level leaf its solid reaches,
each through six nodes testing its box grown by `BOX_MARGIN` (0.05), and
the copy's open leaves carry the references of the level leaves they stand
in, each cut down by `cell::narrowed` to the surfaces the leaf's cell
reaches (Halo 2's sphere walk, `0x001ddea0`, tests every surface of a
matched reference once per leaf that holds it and caps at 128 planes, so a
reference over a whole floor is not copied into every leaf on it). With
`Options::pocket` (`merge::merge_pocket`), a placed object's bounding
centre, a solid that holds it keeps a cube of side `2 * cell::POCKET`
there open: an open leaf with no references in the stand-in's cluster,
so the engine's placement search (`0x000bf510`) finds room instead of
running the volume search at the object's radius.

Every existing index holds; only the parent of a gated leaf
changes a child. The piece's surfaces keep material and flags but get no
breakable surface (bit 3 cleared, byte `0xff`). `Merged` names, per added
leaf, its stand-in (the first level leaf it stands in) and every host.
A copy stands in one level leaf, so its leaves carry that leaf's
references only, each on the path to the copy; `verify::check`'s path
rule holds on a merged level.

`level::Level` is a structure's level collision as plain data: the BSP,
the per-leaf block (`sbsp+0x2c`, `LEAF_SIZE` 8 bytes a leaf, the cluster
an `i16` at `+0`), the MOPP block (`sbsp+0x1e0`) and the collision
material count (`sbsp+0x0c`). `Level::add_solid(polygons, options)`
compiles the solid, refuses a material past the list, merges it, refuses
a solid that reaches no open space or a merged BSP that fails
`Bsp::validate`, copies each added leaf's stand-in element whole (so the
leaf is in its stand-in's cluster), and rebuilds the MOPP over every
structure surface plus every other key of the old program as the box its
old path guarantees (`level::rebuild_mopp`, as `replaced_retail_levels`
in `crates/formats/mopp/tests/disc.rs` does; an old program that does not
parse is refused, not dropped). `Added::stage` gives the eight blocks by
name, the per-leaf block and the MOPP for `edit.collision.stage`
(`level::LevelStage`). The structure checksum (`sbsp+0x08`) is kept: it
is not a hash of the collision.

`geometry_edit::level_collision` reads a `Level` from a map (`read`,
each block where its pair points, in the structure's region or the
ordinary metadata) and writes an added solid back
(`LevelEdit::writes`): a block whose count holds is patched in place, one
whose count grows is a `GrownBlock`, appended to the ordinary metadata
16-aligned with its pair pointed there, and the MOPP goes over the old
program when it fits (count set to the new length, the old tail zeroed),
else it grows too. Adding a solid grows all eight blocks that gain
elements and the per-leaf block. The save takes grown blocks as
`scenario_edit::GeometryChanges::grown` (`MapEditor::append_metadata`,
then `patch_metadata` or `patch_bsp` for the pair), and the writer
repairs the header checksum. `LevelEdit::stage` sends the same bytes.
`LevelEdit::add_solid` adds another solid to an edit's level and keeps its
source, so one edit holds every solid added since the map was read, and
its writes and stage start from the file's blocks. `box_solid` is the
closed box the editor adds (`LevelSource::add_box`, `LevelEdit::add_box`;
a box with no volume or a corner not finite is refused by target).

**As a target** (`geometry-edit/src/coll_target.rs`). `geometry.list`
gives each BSP of each `coll` as `coll_bsp:<tag>:<n>`, `n` counting
region, permutation, BSP in order; `geometry.open` opens it as
`mesh_from_bsp`'s mesh, which has no source triangles, so nothing is
welded or passed through. `CollSource::read` walks the tag for each
block, slot box and slot MOPP in the ordinary metadata. A save runs
`rebuild` on the mesh's polygons and writes the eight blocks as
patches where the count holds, else as grown blocks
(`Patches::grown`, saved as `GeometryGrown`, pairs at `element + 4 + 8k`),
the slot's box as patches and its MOPP over the old program when it fits
(`LevelWrites::mopp`). A BSP whose polygons are as imported writes
nothing, so an undone edit is unedited. A compile the tag cannot hold (a
material past its list, the limits) refuses the save naming the target. A
paired game gets the compiled BSP as a collision swap ("In a running
game").

**From render** replaces an open `coll_bsp` mesh with polygons made from
an open render section's current mesh. Open the render section, then the
collision BSP, and pick the source in Modeling or call
`model.collision_from_render`. Both meshes use the same coordinate
space. The command uses collision material 0 by default. The API also
accepts a mapping indexed by render material. The destination keeps its
node binding.

`collision_build::from_render` welds, drops degenerate and repeated
triangles (one drawn both ways becomes two-sided), then joins neighbours
across shared edges with the same collision material and flags, within
0.5 degrees and 0.001 of each other's plane, while the result is convex
with at most eight vertices. `GeometrySession::collision_from_render`
records one `replace_polygons` op after the replacement passes the
destination's compiler and material checks. Undo and redo restore the
meshes with their op logs, and saving uses the collision BSP's existing
block and physics-slot write path.

## Targets and the save

[modeling-targets.md](modeling-targets.md) has the round trip for each
thing a mesh comes from: what is read, what an edit may change, what is
written and recomputed, the limits and the risks. In short:

| Target | Opens as | Simplest write | Hard part |
|---|---|---|---|
| Structure cluster, instanced geometry definition | triangle mesh, parts as face groups | moved vertices and bounds, in place | a changed vertex count needs a new raw block, a new visibility MOPP and table; bucket-lit sections keep their vertex order |
| Instanced geometry placement, `mode` marker | an object with a transform | a fixed patch | none |
| Structure collision | polygon mesh | none: it is rebuilt | a BSP compiler, and every table that indexes surfaces, leaves and planes |
| Portals, clusters, visibility | overlay, read-only | not written | a face is culled with its section's cluster, so checks report faces outside it |
| Lightmap | stale marks on faces | kept as it is, with a warning | new texels and a rebake behind `geometry_edit::Relighter` |
| `mode` section | triangle mesh with skin | requantised vertices in place | the model's one compression box; other LODs go stale |
| `coll` BSP | polygon mesh | recompiled, blocks grown | the compiler; BSP physics slots |
| `phmo` shape | primitive, or hull points | fixed patches | mass and inertia stay as they were |

### In a running game

Collision a geometry edit compiles again reaches a paired game whole, as
a collision swap (`edit.collision.stage`, then `edit.collision.commit`;
[agent-api-edit.md](../../extensions/agent/agent-api-edit.md), "Collision edits"),
not as patches. `GeometrySession::live_collision`
(`crates/tools/geometry-edit/src/live.rs`) lists each BSP to swap:

| Edit | Swapped | Left to the save | Shows |
|---|---|---|---|
| Sculpt a structure cluster | the rebuilt level: eight blocks, per-leaf block, MOPP | the pathfinding (the game keeps the file's, `keep_pathfinding`) | rays next tick; bodies and object locations after the structure activation |
| Edit a `coll` BSP | its eight blocks | the physics slot's box and MOPP | rays next tick; bodies when the object is made again |

`GeometrySession::changes_live` is the save without them, which
`play/raw_sync.rs` sends as raw entries and writes: the render mesh, and
a sculpted structure's portals, whose planes are numbered in the rebuilt
BSP. A portal polygon that grows is an **After reload** row.
`play/collision_sync.rs` stages a BSP once its want has held still for
250 ms (`QUIET`), so a stroke, a drag or a run of quick strokes is one
stage and one commit; undo stages the file's blocks again. Only a
structure's commit asks for the activation, and only when the stage's
reply offers it: the game refuses it for a structure that is not the
active one, where the swap goes without and the next BSP switch builds
its bodies.

`geometry_edit::GeometrySession` holds the open targets with no UI and
hands its changes to the map's save, so the dirty mark, **Save map
as...** and packages count them. An edit falls into one of three write
classes, named in the status bar and by `geometry.check`: **in place**
(no count changes; fixed patches only; behind Allow unverified geometry
writes until a game run has loaded one), **grown raw** (a
new raw block; behind Allow unverified geometry writes until a game run
has loaded one) and **grown blocks** (a tag block with more elements;
behind Allow growing full blocks as well). A `coll` BSP edit is always
the last, named `grown_blocks`: the BSP is compiled whole, a block whose
count holds is patched and one that changed is appended.

### In the World

The World is the paired game's picture, and Studio draws no second copy
of the level over it. An edit shows there once `play/raw_sync.rs` (the
mesh) or `play/collision_sync.rs` (a `coll` BSP, a structure's level
collision) has sent it and the game has taken it. A changed count
(extrude, inset, bevel, loop cut, delete) goes as a new block and an
evict, so the level rebuilds for a moment before the section shows.

The Modeling panel, under each open target's check line, and the whole
BSP's strip say how far the edit has got (`App::modeling_in_game`,
`App::geometry_in_game`, `app/modeling/in_game.rs`). The state comes from
what Play published (`edits_blocked`) and Pending's rows: the row whose
path is the target's id, a cluster's `structure_collision` row, and for
a cluster or instanced geometry the structure's `grown:<block>:<pair>`
rows (by the row's `tag`). The strip shows the furthest-behind state of
the whole BSP's own targets (`Desk::whole_targets`), not of other open
targets.

Pending lists what the game has not acknowledged. An edit with nothing
pending was taken by the game; that is not proof the picture shows it,
so the line says "Sent", not "shown".

| State | When | Line, and what to do |
|---|---|---|
| Sent | paired, sending, nothing of it pending | green, "the game took it". A grown section shows once its block pages in and the level reloads; a `mode` section in each native copy of its model after that copy reloads |
| Sending | a `now` row | dim; "the level rebuilds for a moment" for a grown section |
| Partly after a reload | a structure's grown block row (a sculpted structure's portal) | amber, with the row's reason: the mesh went, the block waits; Reload map in Play's Pending list |
| No game | Play has not paired | amber; Play the map, and Play sends the edit |
| View mode | paired, edits off | amber; turn on Send edits to game |
| Not sent | another reason Play sends nothing (another map, a refused game) | amber, with the reason |
| After reload | a `reload` row: a bucket-lit section or a sky grown, a tag the game has not loaded, a grown section a Play copy holds, a refusal | amber, with the row's reason; Reload map in Play's Pending list, or undo. Until then the World shows what the game last took |
| Conflict | a row marked `conflict` | amber; Send in Pending tries again, Reload map starts from the file |

## Texture editing (`bitmap-edit`)

Status: built (`crates/tools/bitmap-edit`, `crates/platform/assets/src/{encode,write}.rs`,
`tags::bitmap_grow`, `app/textures.rs`, `ui/screens/picture/`, `api/bitmaps.rs`).
Edits live in the
editor until a save, which encodes what changed and writes it with the map.
The canvas shows every edit as it is made; the 3D viewport and
`view.snapshot` draw a painted base map again ("Preview" below). P8
pages open read-only.

- **Decode.** `assets::bitmap::decode_image` gives every level, face and
  slice of an image as RGBA8. The canvas keeps the source's stored bytes
  beside it. `P8` lightmap pages decode through their group's palette
  (`tags::lighting::palette_rgba`); `V8U8` and `G8B8` open as data no tool
  paints. A `P8Bump` image opens as the directions its numbers stand for in
  the game's table of 256, and is painted as any other bumps are. Without
  the game's executable, which has the table, it opens as its numbers and
  is not edited.
- **Canvas.** One RGBA8 layer per face or slice at mip 0, in tiles of
  256, each an `Arc`, so an undo snapshot shares every tile a stroke did
  not touch. Every tool writes only the ticked channels (alpha is often a
  mask, so channels paint apart). Tools:
  - Brush and eraser (size, hardness, opacity, spacing; round stamp,
    linear-light blend). A stroke through points stamps at every point
    and at most the spacing apart between them, the last on the next
    point, so two points are a line; in the window **Shift+click** draws
    that line from the last point painted (`BitmapAction::Line`).
  - Clone. A source point on the layer (in the window a click of the
    clone tool, Alt+click to move it; a cross marks it). Each stamp
    copies the pixels under it at the offset from the source to the
    stroke's first point, in whole pixels, read from the layer as it was
    when the stroke began, so a stroke never copies what it has painted;
    past the source's edge nothing is painted. `bitmap.paint` takes the
    source as `source` and reads another image, face or slice with
    `from`. A clone stroke copies: it never erases.
  - Fill (flood by tolerance, or the whole selection), rectangle
    selection (its pixels moved or copied, `BitmapOp::Move`, and copied,
    cut and pasted unresampled), eyedropper.
  - Levels (black, white, gamma), hue, saturation and value,
    brightness and contrast, tint, blur and sharpen (each with a live
    preview on the canvas before it is applied, `Bitmap::preview`;
    [texture-editor.md](../../apps/studio/texture-editor.md#adjustments)), invert;
    **Copy channel** (`bitmap.channel_copy`) writes a channel, or the
    Rec. 601 luma of the colour (what an `L8` image stores), into the
    ticked channels; **flip** and the **quarter turns** (`bitmap.turn`)
    move the pixels of the selection or the whole layer without
    resampling, and a quarter turn needs a square.

  A stroke, a turn or a copy that changes no pixel is no undo step and
  marks no tile edited. **Import** replaces an image, a face or a
  selection from a PNG, resampled (box down, bilinear up) when sizes
  differ; **Export** writes a PNG outside any Git checkout, as every
  render does ([agent-api.md](../../apps/studio/agent-api/agent-api.md), "Documents").
  **Generate...** makes a new picture for the image from a prompt and
  references the user picks, fitted to its size and format, and
  imports it as one undo step
  ([picture.md](../../apps/studio/design/picture.md)).
- **Encode** (`assets::encode`). Texels invert `gfx::convert` for
  `A8`, `Y8`, `AY8`, `A8Y8`, `R5G6B5`, `A1R5G5B5`, `A4R4G4B4`,
  `X8R8G8B8` and `A8R8G8B8`, each channel quantised with rounding, so
  decode, encode, decode is the identity; `Y8` and `AY8` take the
  Rec. 601 luma, `A8` the alpha. Swizzled levels go through
  `gfx::swizzle`, linear rows are padded to the descriptor's pitch,
  DXT1, DXT3 and DXT5 are range fitted blocks (the inset bounding box of
  the block's colours along the diagonal their covariance picks, 5:6:5
  endpoints, nearest palette entry; DXT1 uses the three colour mode and
  a transparent index for texels under half alpha; DXT3 alpha is 4 bits,
  DXT5 alpha the interpolated set). Mips are a box filter from mip 0 in
  the stored encoding, so a region encoded alone equals the same region
  of a whole chain. Chains are laid out as the decoder reads them (DXT
  chains stop at one block, cube faces `face_stride` apart, a LOD rounded
  up to 128). `P8Bump` is written in place, each direction as the number
  nearest it in the game's table (`Planes::palette`); at another size, or in
  a package, it is `A8R8G8B8` (`write::made_as`). `P8`, `V8U8`, `G8B8` and
  the float formats are not written.
  `encode_lod(image, lod, planes)` writes a whole LOD chain.
  `encode_tiles(image, planes, dirty)` writes only the units (a texel, or
  a 4x4 block) that dirty rectangles of mip 0 touch, in every LOD the
  image stores and every level of each (the rectangle maps to the texels
  that read it at each mip), and returns byte `Span`s (LOD, offset,
  bytes), adjacent units joined. A block is re-encoded whole from its
  pixels, so an untouched block keeps its stored bytes and painting one
  corner of a DXT image changes only the blocks under it and their mips.
  The live push of docs/apps/studio/realtime-edits.md sends these spans
  (`App::bitmap_tile_spans`, `bitmap.spans`).
- **Write** (`assets::write::plan_image`; the Textures tool's
  `App::push_bitmap_changes`, which every map save runs first, hands the
  plan to the scenario session as `Session::set_bitmap_changes`, which
  saves with the map and counts toward its dirty mark). Same size and
  format, pixels in this map: `RawWrite`s, `MapEditor::patch_raw` over the
  spans, in each LOD chain the image stores (each is a whole chain from
  mip 0, 1 or 2). Pixels in a shared cache (`shared`, `mainmenu`,
  `single_player_shared`), which the editor never writes: the LOD's
  stored bytes are read, the spans patched in the copy, the copy appended
  with `MapEditor::append_raw` and the image's LOD pointer word pointed at
  it. A new size or format (`bitmap.reshape`, `bitmap.image.resize`; one
  undo step): every LOD the image stores is encoded whole from the
  layers resampled to the new size (a pixel's colour weighed by its alpha
  only where that says how clear it is, `App::alpha_apart`) and appended,
  and the `0x74` image
  record's width, height, format, flags and mip count are patched, with
  each LOD's pointer and size (a LOD the new size cannot hold gets no
  pointer, `0xffffffff`, and size 0; the cache handles stay
  `0xffffffff`, [multiplayer.md](../../games/h1/multiplayer/multiplayer.md) "Bitmap images
  say not cached"). The mip count stays a full chain when the image had
  mips and is 0 otherwise; DXT needs power of two sides; a side that is
  not a power of two is linear with no mips; a cube stays square; DXT
  volumes are refused as the decoder refuses them. The old blocks stay as
  dead data. The changes are recomputed from the source map at every save
  (the session never rebases onto a saved file), so a second save carries
  the first edit too, and undoing every edit saves the source again. A
  plan that fails (a locked image, a format not written, a LOD shorter
  than the edit) is the session's `bitmap_refusal`: the save fails by
  name before it writes. A map that cannot take a new raw block
  (`raw_append_refusal`) refuses a shared-cache copy or a reshape.
- **Format choice** (`assets::write::suggest_format`). The format a picture
  saves in is the one it has when that holds the painted alpha (DXT1 and
  A1R5G5B5 hold opaque and cut-out pictures, the colour-only formats opaque
  ones, the rest anything), else DXT1 for an opaque or cut-out picture and
  DXT5 for a blended one, or X8R8G8B8 and A8R8G8B8 when a side is not a power
  of two (no DXT, no mips). `A8`, `Y8`, `AY8` and `A8Y8` are masks and greys
  on purpose and are kept. The answer is always a format the encoder writes
  and `reshaped` takes at that size. Resize's **Auto** button and `"auto"` as
  `bitmap.reshape`'s or `bitmap.image.resize`'s `format` ask for it
  (`App::suggest_bitmap_format`, looking at the layers resampled to the
  size asked for). Leaving a dimension or format out keeps the current
  value, including any pending reshape.
- **Adding images and sequences.** `bitmap.image.add` (the inspector's
  **Add image**) appends an image after the bitmap's last: its `0x74`
  record copied from an existing 2D image (`from`, default 0) at a size
  and format asked for or the source's, its registration point the
  centre, its texture cache handles `0xffffffff`, no low-detail
  picture, and a transparent black canvas until something is painted,
  imported or generated into it (`image.generate` with
  `image: "new"` adds the slot first). `bitmap.sequence.add` appends a
  sequence entry (label, first image, count) after the bitmap's last,
  shaped like its first sequence, with one sprite per image copied from
  its first sprite when that one has sprites. Both are one undo step
  each, with the pixels' steps, on the `bitmaps` document.
- **The sprite editor.** The inspector's **Sequences** tab folds each
  sequence (the tag's own or an added one): its label, its first image
  and count as bars, and its sprites as tiles. A picked sprite's box
  (left, right, top and bottom, fractions of the image, `left <= right`,
  `top <= bottom`) is dragged on the canvas, moved whole or by a corner,
  on whole pixels; its image and registration point are bars in its
  card, with **Remove**, and a plus adds a sprite. A change is
  committed, as one undo step, when it is let go (`BitmapAction::SetSequence`,
  `SetSprite`, `RemoveSprite`; `bitmap.sequence.set`, `bitmap.sprites`,
  `bitmap.sprite.add`, `.set`, `.remove`). The canvas outlines every sprite
  cut from the image on show
  ([texture-editor.md](../../apps/studio/texture-editor.md#sequences-and-sprites)).
  The fields are the sprite record's image
  index (`+0x0`), bounds (`+0x8` to `+0x14`) and registration (`+0x18`,
  `+0x1c`; `tags::bitmap_grow::SpriteView`). A stored sequence that is
  edited makes the bitmap grown: the save moves the tag as an added
  image does, and undoing back to the stored sequences makes it clean.
- **The save of a grown bitmap.** A bitmap that gained images or
  sequences no longer fits where it is stored:
  `tags::bitmap_grow::Parts::split` takes the tag apart into its
  header, image records, sequence records and sprites (refused, and the
  bitmap then cannot gain anything - `bitmap.read`'s `movable` says
  why - when a block lies outside the tag, records share bytes, or a
  byte no record holds is nonzero, so an unknown payload is never
  rewritten), `Parts::layout` writes them again as one payload with the
  new records, and the save writes that whole copy at the end of the
  metadata (`MapEditor::append_metadata`) and points the tag's index
  entry at it (`MapEditor::move_tag`; the old bytes stay as dead data,
  and a patch to them from another tool refuses the save by name). The
  copy's block pointers are rebased to where it lands; every image's
  record writes and new pixel blocks (a reshape, an added image's LODs)
  are made into the copy, their raw blocks appended before it; the
  stored images' in-place pixel patches still patch their own raw
  blocks, and every other tag keeps its bytes. References to the tag
  are by datum and do not move.
- **Preview.** The canvas shows each edit as it is made, from the
  bitmap's dirty rectangles. The 3D viewport and `view.snapshot` draw a
  painted base map again: an open bitmap whose pixels changed is
  uploaded as the base map of every material of the level that took it
  ([realtime-edits.md](../../apps/studio/realtime-edits.md), R15;
  `crates/apps/studio/src/viewport/paint.rs`). The placed objects'
  models and textures, a shader's other stage images and a material's
  constants do not follow in the viewport yet. **Paint in the viewport**
  (casting the cursor's ray, `Session::surface_hit` or the edit mesh, and
  stamping at the hit's texture coordinate through the same canvas) is
  design, not built.
- **The canvas's views** (a channel, a mip, the 3 x 3 tiled preview,
  the pixel grid) are in [texture-editor.md](../../apps/studio/texture-editor.md#the-canvas).
- **The low-detail copy** (header `+0x158`), which the game draws from
  far away, is made again of the changed picture, in the place the
  source's has ([low-detail-region.md](../../formats/tags/low-detail-region.md)).
- **Deferred.** Text, packing sprites onto a sheet, a
  LOD 1 or 2 where the map stored no LOD 0, and the outliner
  listing bitmaps by the selected object's shaders.

## The tools in the window

The tools are icons; a tool's name and key are its tooltip. No tool has a
settings form: an operation is applied, then adjusted by dragging
([design-standards.md](../../apps/studio/design-standards.md#visual-tools)).

```
 Viewport strip        [•|/|▣] [👁 Visual + collision] │ (┃)(↥)(◰)(◣)
 Modeling inspector    [•|/|▣] [👁 Visual + collision]
 (ui/modeling/tools.rs) (●)(○)(◐) │ (∞)(+)(−)                 select
                       (↥)(◰)(◣)(┃)(▦) │ (→←)(⊙)(▨)(⧉) │ (🗑)(⌫)
                       (◇)(△)(⇅)(↑) │ (▦)(◁)(✚)(≡)            faces, clean up
                       (▧)(↑)                                   overlays
                       ┌ ↥ Extrude ───────────────┐
                       │ Also rebuilds collision  │  last operation
                       │ [Distance ▓▓▓▓░░░░░]     │
                       └──────────────────────────┘
```

| Part | What it is | Code |
|---|---|---|
| Mode | Vertex, edge, face as one icon switch (1, 2, 3) | `tools::mode_switch` |
| Kind | The geometry's kind as a badge: Visual, Collision, or Visual + collision | `tools::kind_badge`, `Desk::geometry_kind` |
| Toolbars | Every key of the keymap as an icon, grouped: select, reach, build, join, remove, faces, clean up. A tool that needs a selection is greyed with the reason | `tools::edit_groups`, `tools::item`, `tools::run` |
| Overlays | Wire and normals as icon toggles; the normals' length as a bar while they show | `MeshTool::overlays` |
| Last operation | A card with the operation's glyph and name and its values as bars, dials, toggles and segments. A change applies the operation again in its place (`ModelAction::RedoLast`): at once, or when the drag ends for Retopo, Simplify and Unwrap (`mesh_tool::applies_on_release`). It shows only while the mesh is as the operation left it | `tools::last_op_body` |
| Next time | An adjusted operation's values are where its tool starts the next time | `ToolParams::learn` |
| Sculpt | A switch; on, the brush as segments, radius, strength and detail as bars, the falloff as tiles of its curve | `ui::modeling::sculpt` |

In the level viewport an extrude or a copy hands the new geometry to the
move gizmo. On the Model screen the operation follows the pointer
([model-editor.md](../../apps/studio/model-editor.md)).

### Picking an area

Which cluster or instanced geometry to edit is one choice with one
picture of it. The state is `app/bsp_areas.rs` (`App::areas`); the names,
the list, the hover pick and the outline are
`geometry_edit::areas`.

| What | How |
|---|---|
| Mode | **Select** picks placements and shows their gizmo. Double-click a BSP surface to open its geometry. **More > Edit area geometry** uses a single click to pick an area for editing. `geometry.open` does the same for a cluster or instanced definition. |
| Hover | Geometry mode, nothing open: the one area under the cursor (the nearest cluster triangle, either side) gets one thin outline, the convex hull of its projected vertices, and a one-line chip at the cursor: `Cluster 12 · BSP foundation_a` |
| Selected | A solid outline, and `Cluster 12 · BSP foundation_a` with its kind on the World's chip, at the bottom left. Nothing else is boxed |
| Picker | The viewport's **BSPs** menu groups clusters and instances under each BSP as a grid of cells (`ui/areas.rs`, `controls::size_cell`): the area's number over a bar of its face count against the BSP's biggest. **Switch BSP** frames another section. A click on a cell flies the camera to the area, a double-click opens it for editing, and the cell under the pointer is outlined in the World (`BspAreas::list_hover`). The Inspector's Modeling section and the Geometry tool show the same grid. |
| Leaving | **Objects** closes the open area (edits stay) and keeps the pick; Tab does the same in edit mode |

The cluster triangles that hover picks are read once a map, the first time
the geometry mode hovers (`geometry_edit::areas::read_areas`); the list is
the Modeling targets' (`geometry_edit::list`) grouped by BSP. Cluster
bounds and portals are not drawn in the viewport; nothing there is
boxed but the hovered and the selected area.

In the level view's BSP tab a click in the World opens the cluster under
it and picks its face, edge or vertex in one go, with the structure's
level collision rebuilt with every edit
([bsp-editing.md](../../apps/studio/bsp-editing.md)).

The agent API answers `area.list` (the picker's rows, mode, selection,
hover and chip), `area.select {target?}` (none clears), `area.mode
{mode?, collision_view?}` (`objects`, `geometry`; `off`, `over`, `alone`)
and `area.hover {origin, dir}` (the hover a ray makes, with its chip,
label and distance), in `api/areas.rs`. Each answer names the geometry's
kind in `geometry` (`render`, `collision`, `both`); select
and mode are `Action::Area` (`app/bsp_areas.rs`), as the window's clicks
are. Tests: `api/tests/areas_tests.rs`, and the naming, grouping, hover and
outline in `geometry-edit/src/areas.rs`.

- **Modeling** (`ToolKind::Modeling`). The outliner lists the map's
  targets: the structure BSPs with their clusters and instanced
  geometry, then models by object (object, `hlmt`, `mode`, `coll`,
  `phmo`, through `tags::object`), each with its write class and stale
  marks. The viewport is the scenario's, with the level drawn.
  **Object mode** selects targets and moves instances and markers with
  the existing gizmo (design). **Edit mode** opens the picked target's
  mesh (**Edit mode** in the inspector's Modeling section; Tab leaves
  it); the scene draws it from the edit mesh's own export, so the
  viewport shows what a save writes. While a target is in edit mode the
  pointer and the keys below are the mesh's, on the viewport and on the
  Game panel's picture alike (`viewport/tools.rs`, `tool_input`).
- **Tool panel** (`ui/modeling/tools.rs`). In edit mode the section
  shows the mode (vertex, edge, face), the selection commands, and each
  op with its parameters and its key: Extrude (distance along the
  selection's normal), Inset (thickness, depth, each face alone), Bevel
  (width), Loop cut (cuts, and where one cut sits), Subdivide (cuts),
  Merge (a picker: centre, first, last), Weld (distance), Delete (a
  picker: the mode's kind, or faces, edges, vertices, only faces),
  Dissolve, Fill or bridge, Duplicate, Triangles to quads (angle),
  Triangulate, Flip and Recalculate normals. A button applies what its
  key does (`app/mesh_tool.rs`, `key_ops`), as one `ModelAction::Apply`:
  one undo step, one entry of the op log, and the mesh the live raw sync
  sends (`play/raw_sync.rs`). **Last operation** shows the last op with
  its parameters while nothing has changed the mesh since; a change
  takes that step back and applies the op with the new values
  (`ModelAction::RedoLast`), one step again. **Clean up** has Retopo
  (a face budget and the sharp angle), Simplify (the fraction kept),
  Unwrap UVs (the chart angle and margin), each on the selected faces or
  every face when none is, and the redo panel takes their values too;
  on a model section, **Fill lower LODs** is
  `ModelAction::AutoLowerLods` with the default ratios. Its **Sculpt** part sets
  the brush (a picker), radius, strength, falloff (a picker), flatten's
  height and the detail, and turns **Brush in the viewport** on.
- **Brush** (`viewport/sculpt.rs`). On, over a structure cluster in edit
  mode, the cursor's hit on the edit mesh (`Mesh::raycast`) carries the
  brush ring, falloff rings where the weight is 0.75, 0.5 and 0.25
  (`Falloff::radius_at`), and a dot at the centre. A left drag collects
  the path, a point each quarter radius, drawn as it goes; the release
  applies one `Sculpt` op as one undo step. Alt+drag still orbits.
- **Selection** (`viewport/mesh_tool.rs`). A click selects the element
  of the mode's kind under the cursor: the face the ray meets first
  (`Mesh::raycast`), or that face's vertex or edge nearest the point it
  is met at. Cmd/Ctrl+click adds it or takes it out; a click off the
  mesh clears. A drag is a box: a vertex is in it by where the picture
  draws it, an edge with both ends in it, a face with every corner
  (Cmd/Ctrl adds). A double-click selects the loop through the edge
  under the cursor: the edge loop in edge mode, its vertices in vertex
  mode, the faces its ring crosses in face mode. The viewport turns a
  pick into ids and dispatches `MeshOp::Select` (or `SelectLoop`); the
  kernel never sees a ray. Picking and the overlay take the mesh's
  coordinates as the level's, which holds for a cluster. Circle (C),
  lasso and through-mesh selection are design.
- **Gizmo.** The viewport's `dear-imguizmo` gizmo (`gizmo_at` in
  `viewport.rs`, the one placements use, on either picture) stands at
  the centre of the selected vertices. G, R and S choose move, rotate
  and scale; a drag is `MeshOp::Transform`s merged into one undo step,
  each the change of the gizmo's matrix that frame
  (`mesh_tool::gizmo_delta`), sealed on release. Grid and angle snapping
  are the toolbar's. Other pivots, the active face's axes and vertex
  snapping are design.
- **Overlays.** Drawn over the picture, not depth tested: the mesh's
  wire with its vertices (vertex mode) or face centres (face mode) while
  it has at most 6,000 edges, the selected vertices, edges and faces
  always, and with **Normals** on a line from each face's centre along
  its normal (**Normal length**). Boundary and three-face edges, part
  and cluster colours, the collision mesh, portals, lightmap-stale and
  out-of-cluster tints, texel density and the status bar's budget line
  are design.
- **Pictures** (`ToolKind::Textures` holds their edits and their undo). A
  bitmap opens on the [Picture](../../apps/studio/design/picture.md)
  screen; `bitmap.*` makes the same edits
  ([texture-editor.md](../../apps/studio/texture-editor.md)).
- **Keys.** The Blender preset, `mesh_tool::KEYMAP`, has the keyboard
  while a target is in edit mode and no text field has it (Ctrl is Cmd
  on a Mac); the scenario's W, E, R, X, F and Delete stand down.

  | Key | Does |
  |---|---|
  | Tab | leaves edit mode |
  | 1, 2, 3 | vertex, edge, face mode (`Mode`, converting the selection) |
  | G, R, S | the gizmo moves, rotates, scales |
  | E | `ExtrudeFaces` in face mode, else `ExtrudeEdges`, by the panel's distance along the selection's normal; the gizmo then moves the result |
  | I | `Inset` |
  | Ctrl+B | `Bevel` |
  | Ctrl+R | `LoopCut` through the edge under the cursor, else the lowest selected edge |
  | X, Delete | `Delete`: the mode's kind, or the panel's choice |
  | Ctrl+X | `Dissolve` |
  | M | `Merge` at the panel's choice |
  | F | `Bridge` when the selected edges are two boundary chains, else `Fill` |
  | Shift+D | `Duplicate` |
  | Ctrl+T, Alt+J | `Triangulate`, `TrisToQuads` |
  | A, Alt+A, Ctrl+I | all, none, invert |
  | L, Ctrl+L | linked |
  | Ctrl+=, Ctrl+- | more, less |
  | Shift+N, Alt+N | `RecalcNormals`, `Flip` |

  Subdivide and Weld are panel buttons. In the level viewport G, R and S
  pick the gizmo's operation; the Model screen's Shape bench runs them
  modal (`mesh_edit::Modal`: X, Y, Z to constrain, a typed amount;
  [design/model.md](../../apps/studio/design/model.md), "Keyboard"). The
  delete and normals menus, H and Alt+H, Z shading, the ring select and
  the *Editor* preset are design. The camera is unchanged (right button to fly; Alt+left
  drag orbits). Textures: B brush, E eraser, S
  clone, G fill, I eyedropper, `[` and `]` size, X swap colours;
  Shift+click a line from the last point, Alt+click moves the clone
  source, the middle button pans.

## Interfaces

What is built (Code): every Modeling command is
`Action::Model(ModelAction)` (`app/modeling.rs`): open, close, apply a
list of `MeshOp`s as one undo step (or one merged step per `merge` key),
seal, undo and redo, **Use for lower LODs** on a model section (and
`AutoLowerLods`, which fills the lower levels' sections), and a collision box added to a structure's level
collision or the structure's boxes cleared.

The provider `api/geometry.rs`
answers `geometry.list {model?}`, `geometry.open`, `geometry.close`,
`geometry.read`, `geometry.check`, `geometry.lower_lods {target?, on?, auto?}`, `geometry.collision.add_box
{structure, lo, hi, material?}`, `geometry.collision.clear {structure}`,
`mesh.mode`, `mesh.select {ids, op |
all | none | invert}`, `mesh.transform {translate | matrix, pivot?,
merge?}`, `mesh.retopo {faces | edge_length, sharp?, iterations?}`,
`mesh.uv.unwrap {angle?, margin?}`, `mesh.ops`, `mesh.apply` and `mesh.sculpt {brush, centre |
points, radius, strength?, falloff?, height?, axis?, detail?}`, each with a target id
`kind:tag:index` (`cluster:e1000004:0`) or the target in edit mode.

There is no `geometry` document: while a target is in edit mode the
map's undo (`doc.undo {"doc":"map"}`, Cmd+Z) is the geometry session's,
and the edits save with the map, counted in its dirty mark. After every
command the session's writes go to the save
(`scenario_edit::GeometryChanges`): tag patches, raw patches and, for a
grown section, a `RawAppend` (the new block, and the block info word that
takes its raw pointer), which the save inserts with
`MapEditor::append_raw`, and each level collision edit's patches and
grown blocks (`LevelEdit::writes`).

Each added box and each clear is one geometry undo step. Undo the last
addition to remove just that box. Clear removes all boxes in the structure.

With **Allow unverified geometry writes** off, or
an edit the format cannot hold (a bucket-lit structure section or a sky
model's strips grown, a part or material the section does not have, a map
whose metadata does not end the file), the save is refused with the reason
(`geometry.check`'s `save_refusal`) and writes nothing.

`geometry_edit::RawAppend` keeps a grown section's bytes, alignment,
pointer word and dependent writes together, and `Patches::raw` the
changed spans of an in-place edit, so the live path sends the same bytes
([realtime-edits.md](../../apps/studio/realtime-edits.md), "Geometry"). Studio
draws no copy of the edited mesh: the World can show an edit only once
the paired game has taken it ("In the World").

The design the rest of this section describes: every edit is an `Action` (`Action::Mesh(MeshOp)`,
`Action::Geometry(..)`, `Action::Bitmap(BitmapOp)`), dispatched by the
window and performed by the API, so both make the same document
([agent-api.md](../../apps/studio/agent-api/agent-api.md), "The command layer"). Two providers
(`api/geometry.rs`, `api/bitmaps.rs`) register in `api::seams`. Two
documents join `doc.*`: `geometry` and `bitmaps`, each with its own undo
stack, saved and diffed with the map as `tags` is. The `model.*`
namespace (player models and looks) is separate and unchanged.

| Method | Does |
|---|---|
| `geometry.lower_lods {target?, on?, auto?}` | **Use for lower LODs** on an open model section: its permutations' lower levels point at it (`on`, default true) or are left as the file has them; one undo step; `changed` says whether anything did. With `auto` (`true`, or a list of ratios nearest level first) the sections the lower levels name are opened and filled with the section simplified ("Retopology, unwrap and LODs"), one undo step, and `auto` lists each `{target, ratio, faces}`; a section whose lower levels name no other section is refused |
| `mesh.retopo {faces \| edge_length, sharp?, iterations?}` | `Remesh` on the selected faces, or every face when none is selected; one undo step; answers class, moved and faces |
| `mesh.uv.unwrap {angle?, margin?}` | `UvUnwrap` on the selected faces, or every face when none is selected; one undo step; answers class, moved and faces |
| `geometry.list {kind?}` | targets with kind (`cluster`, `instance_def`, `instance`, `structure_collision`, `mode_section`, `marker`, `coll_bsp`, `phmo_shape`), counts, write class, stale marks |
| `geometry.open {target}`, `geometry.close {target}` | enter or leave Edit mode on a target; `open` returns the mesh's element counts |
| `geometry.read {target, verts?, faces?, range?}` | positions, faces as vert ids, materials, groups; bounded by `range` |
| `geometry.check {target?}` | the invariants, limits, write class, `OUT_OF_CLUSTER`, portal seal, stale counts |
| `geometry.move {target, position?, ypr?, scale?}` | an instance or a marker, one undo step |
| `geometry.collision_from_render {target}` | the collision mesh from a render section |
| `geometry.relight {target?}` | run the `Relighter` on stale faces |
| `mesh.mode {mode}` | `vert`, `edge` or `face` |
| `mesh.select {ids? \| all \| none \| invert \| more \| less \| linked \| material \| group \| box, op?}` | `box` is a world box; `op` is `set`, `add`, `remove`, `toggle` |
| `mesh.select_loop {edge, ring?}` | loop, or ring with `ring: true` |
| `mesh.transform {translate?, rotate?, scale?, pivot?, matrix?, merge?}` | `merge` joins a drag into one step |
| `mesh.extrude {offset?, distance?, edges?}` | faces, or edges with `edges: true`; returns the new ids |
| `mesh.duplicate {offset?}`, `mesh.delete {what}`, `mesh.dissolve` | as the table above |
| `mesh.merge {at}`, `mesh.weld {distance}` | |
| `mesh.loop_cut {edge, cuts?, factor?}` | returns the new verts |
| `mesh.fill`, `mesh.flip`, `mesh.recalc_normals`, `mesh.triangulate`, `mesh.tris_to_quads {angle?}` | |
| `mesh.set_material {material}`, `mesh.uv {matrix \| project}` | |
| `mesh.sculpt {brush, centre \| points, radius, strength?, falloff?, height?, axis?, detail?}` | one brush stroke, one undo step, one `sculpt` op; answers class, moved, verts and faces; a stroke the kernel or the level rebuild refuses is `REFUSED` with the reason |
| `mesh.ops {target}` | the op log |
| `mesh.apply {ops}` | a list of `MeshOp`s as one undo step: how a recorded log is replayed, and the way to run any op above (`{"op": "bevel", "width": 0.1}`, `{"op": "inset", "thickness": 0.1}`, `{"op": "tris_to_quads"}`) |
| `bitmap.list {name?}`, `bitmap.read {bitmap, image?}` | images with size, format, mips, where the pixels are, write class (`in_place`, `appended`, `new`, `none`), any reshape, and the sequences; `grown` and `movable` say whether a save moves the tag |
| `bitmap.reshape {bitmap, image?, width?, height?, format?}`, `bitmap.image.resize {bitmap, image?, size? \| width?, height?, format?}` | asks for a new size or format; a save writes the image whole |
| `bitmap.image.add {bitmap, from?, size?, format?}` | appends an image copied from `from`; answers its index; a save moves the tag |
| `bitmap.sequence.add {bitmap, first, count?, label?}` | appends a sequence entry over those images; a save moves the tag |
| `bitmap.sequence.set {bitmap, sequence, label?, first?, count?}` | changes a sequence, keeping its sprites |
| `bitmap.sprites {bitmap, sequence?}`, `bitmap.sprite.add`, `.set`, `.remove` | a sequence's sprites (image, bounds, registration) and their edits, one undo step each |
| `bitmap.spans {bitmap, image?, face?, slice?, rect?}` | the stored bytes the edits change, by LOD and offset; nothing is written |
| `bitmap.export {bitmap, image?, mip?, out}`, `bitmap.import {bitmap, image?, path, rect?}` | PNG out and in |
| `bitmap.paint {bitmap, image?, points, color, size, hardness?, opacity?, spacing?, erase?, source?, from?}` | one stroke through pixel points, a stamp at each and at most the spacing apart between them, so two points are a line; with `source` a clone stroke that reads the layer `from` (the one painted without it). One undo step |
| `bitmap.fill {bitmap, image?, at \| rect, color, tolerance?}` | |
| `bitmap.adjust {bitmap, image?, levels? \| hsv? \| invert? \| brightness_contrast? \| tint? \| blur? \| sharpen?, rect?, channels?}` | one adjustment ([texture-editor.md](../../apps/studio/texture-editor.md#adjustments)) |
| `bitmap.adjust.preview {...bitmap.adjust's \| clear}` | shows an adjustment on the window's canvas without editing |
| `bitmap.move {bitmap, image?, rect, by \| to, copy?, fill?}` | the pixels of `rect` moved or copied, one undo step |
| `bitmap.save {bitmap, image?, package?}` | the image as a PNG and a `raw` patch in a package |
| `bitmap.recolour {set?}` | the open level's pictures in other colours, by recipes its package keeps ([level-colours.md](../workspace/level-colours.md)) |
| `bitmap.channel_copy {bitmap, image?, from, to, rect?}` | a channel (`r`, `g`, `b`, `a`, `luma`) into the channels `to` (letters of rgba) over `rect`, the whole layer by default |
| `bitmap.turn {bitmap, image?, by, rect?}` | `flip_horizontal`, `flip_vertical`, `quarter`, `half` or `three_quarters` of `rect`, the whole layer by default, in place |
| `bitmap.pixels {bitmap, image?, rect}` | RGBA of a small rectangle, for tests |

Each op answers with the element counts after it, the ids it made and
the selection's size, so a script can check its own work. Refusals use
`REFUSED` with the reason and, in `data`, the limit and the value (a
section at 65,535 vertices; a grown write with its switch off; a sky's
strips). `view.snapshot` draws the edit mesh and the painted texture as
the window does.

## Rules and limits

- The source is read-only; a save never writes over it or into a Git
  checkout. No game data enters the repository: every fixture is
  invented.
- An unedited target contributes no change. An in-place edit changes
  only bytes of the vertices, bounds and pixels it touched, and the
  header checksum.
- A save that an op's write class does not allow is refused whole,
  before anything is written, naming the target and the switch.
- The map's bounds are the writer's: `map::writer::cache_size_limit`
  for the file, `max_metadata_size` for grown blocks (an empirical
  bound: the largest retail map of the type). A map's metadata sits
  straight after its largest BSP region, so an `sbsp` block of a map
  with one BSP cannot grow inside the BSP space; a grown `sbsp` block lives in the
  ordinary metadata (**S** that the engine accepts the pointer).
- The shared caches (`shared.map`, `single_player_shared.map`,
  `mainmenu.map`) are never written. What they hold is copied into the
  open map when edited.
- Geometry and textures are not sent to a paired game: Play and pair's
  `edit.set` carries placements only. A geometry or bitmap edit reaches
  the game through a saved package and a map load.
- Multiplayer peers must load the same bytes
  ([scenario-editor.md](../scenario-edit/scenario-editor.md) §5).

Out of scope: modifiers, boolean operations, subdivision
surfaces, animation ([its own page](../anim-edit/animation-documents.md)),
adding bones to a model, new tags (a new model, bitmap or shader; tags are made by the converters and
`map::build`), shader editing beyond the Tags tool's fields, decorators,
water and fog planes, portal and cluster authoring, a lightmap bake that
matches retail, import and export of mesh files (OBJ or glTF; a later
page), and editing more than one map at once.

## Converted Halo 1 maps

A converted map is built from scratch by `h1-convert`
(`Prepared::build_fresh`, [multiplayer.md](../../games/h1/multiplayer/multiplayer.md)):
its `sbsp` is a built tree whose every field the converter writes, its
BSP space is sized to its own regions, and a new conversion replaces it.
So such a map takes edits at the source, not as patches (**Design**):

- The package keeps a **geometry overlay** beside its manifest: per
  Halo 1 source mesh (a lightmap material's surfaces, a model's
  geometry, a collision BSP), the hash of the source's bytes and the op
  log made in the editor.
- `h1-convert` applies the overlay where it already has plain meshes:
  after `structure::meshes` and before `clusters::pack_clusters` for the
  level, in `h1_assets::models::mode::convert_model` for a model, and
  before `Bsp::encode_blocks` for collision (recompiled by
  `collision-build`, with clusters, portals, the MOPP and pathfinding
  then written from the edited data as for any conversion). An overlay
  whose source hash differs is a named error, never applied or dropped
  silently.
- In the editor a converted map opens like any map; saving a mesh edit
  writes the overlay and the level is imported again
  (`h2 import halo1 --only`), so no write class or growth
  limit applies and the structure's collision can be rebuilt
  (modeling-targets.md, "Structure collision", step 3) with every dependent table regenerated.
- Lightmaps follow the same three policies; a Halo 1 page is R5G6B5,
  one per cluster (`h1_convert::clusters::lightmap_pages`), so the
  relighter's new charts go into the cluster's own page.
- Texture edits are ordinary: the converted bitmap is local raw data and
  the edit is kept as a PNG in the overlay, applied after
  `h1bitmaps::convert_bitmap`.

## Slices

In build order. Sizes: S under 800 lines with tests, M under 2,500, L
more. Every acceptance test is on invented data; a disc test is
`#[ignore]`d and extra.

| # | Slice | Size | Needs | Acceptance |
|---|---|---|---|---|
| 1 | **Mesh kernel**: arenas, `validate`, selection, `Transform`, `ExtrudeFaces`, `ExtrudeEdges`, `Duplicate`, `Delete`, `Merge`, `Weld`, `Fill`, `Flip`, `RecalcNormals`, `Triangulate`, `MeshOp`, import and stable export | L | nothing | every op's count row on a cube, a plane grid, an open shell and a three-face edge; `validate` after every op of a seeded random op sequence; an unedited import exports the source; replaying the op log reproduces the mesh; an op that fails changes nothing |
| 2 | **Preview, no write**: `geometry-edit` targets for a `mode` section and a cluster; `tags::geometry_write::encode_section`; the Modeling tool (edit mode: click, box and loop selection, the component gizmo, the wire, selection and normals overlays, the Blender keymap, the tool panel and its redo panel); `geometry.*` and `mesh.*`; `doc` `geometry` with undo | L | 1 | built; in `app/mesh_tool_tests.rs` on invented grids: each key's `MeshOp` with the panel's parameters, loop select by mode, box select by projected verts, the mode switch keeping the selection, the gizmo's frame as a `Transform`; in `api/tests/mesh_tool_tests.rs`: a key as one undo step, the redo panel, the pointer on the viewport and the picture; `decode(encode(x)) == x` and `encode(decode(block)) == block` on invented sections of both layouts; every method's example runs (`every_method_in_methods_has_a_test`); the window's path and the API's make the same mesh; undo and redo through `doc.*`; a save with geometry edits is refused with a named reason; headless snapshot differs after an extrude |
| 3 | **Write, in place**: `MapEditor::patch_raw`; moved vertices for clusters, instance definitions and `mode` sections; compression box growth; part and cluster bounds; instance placements and markers; stale marks | M | 2 | the saved map differs from the source only in the moved vertices' bytes, the bounds and the checksum; it reads back to the edited positions within quantisation; a box growth rewrites every section at its own size; a count change is refused; package round trip (PPF3) |
| 4 | **Loop tools**: `SelectLoop`, `SelectRing`, `LoopCut`, `TrisToQuads`, `Dissolve`; then `Bevel` and `Inset` | M | 1 | built in `crates/tools/mesh-edit` with synthetic fixtures: counts on a quad cylinder and open strip; loops stop at poles and three-face edges; cut attributes interpolate, including weights normalised to 255; joining and triangulating restores an untouched pair |
| 5 | **Textures, paint and export**: `bitmap-edit` canvas, tools, PNG in and out, the Textures tool, live preview, `bitmap.*` without write | M | nothing | built in `crates/tools/bitmap-edit` and Studio on invented bitmaps: stamp, line, clone, fill, channel copy and turn pixel tests (`tests/stamp_fill.rs`); an undo snapshot shares untouched tiles and an edit that changed nothing is no step (`tests/history.rs`); import resample (`tests/import.rs`); `bitmap.pixels` after `bitmap.paint` with a line and a clone stroke, and the window's own line and clone drag (`api/tests/bitmaps_tests.rs`); export refused in a Git checkout |
| 6 | **Textures, write**: `assets::encode` (linear, swizzled, DXT1/3/5, mips, cube faces), same-size in place; then new size or format and shared-cache copies through `MapEditor::append_raw` | M | 5; 3 for `patch_raw` | built in `assets::{encode, write}` and Studio (`encode_tests.rs`, `api/tests/bitmaps_tests.rs`): the encode tests above, every colour format reshaped and read back at every level, the last mip the picture's mean, sizes a format refuses named, a cube reshaped, `suggest_format`; a painted corner changes only its blocks and their mips in the saved map; a resized image reads back through `assets::bitmap::decode_image` with every level |
| 7 | **Write, grown raw**: `MapEditor::append_raw`; topology changes for clusters and `mode` sections; section counts, visibility MOPP and table, frames; LOD repointing; behind Allow unverified geometry writes | L | 3 | the saved map validates and reads back to the exported mesh; `check_visibility` passes on every written cluster; the old block is unreferenced; a bucket-lit section and a sky strip are refused; the metadata still ends the file and a scenario block can still grow; package round trip (BPS) with a changed geometry hash |
| 8 | **Collision compiler and `coll`**: `collision-build`; `coll` BSPs as meshes; BSP physics slots; **From render** | L | 1 | `Bsp::validate`; centroid and reference-side walks; random segments against brute force on a box, a concave room, a ramp and a two-sided sheet; limits refused; a saved `coll` reads back and its slot code emits each surface once; From render joins a synthetic floor into one quad, refuses an invalid material without editing, and survives undo, redo, op replay and save |
| 9 | **`phmo` primitives** in place | S | 2 | Modeling’s **Physics shapes** and `model.physics.*` edit fixed-size fields through the tag document. Synthetic sphere, pill and box edits check the changed words. Hull edits refit the affected planes and bounds in inline and external storage. The editor refuses a vertex move that breaks convexity and a shape edit under a MOPP. |
| 10 | **Converted maps**: the overlay, its application in `h1-convert` and `h1-assets`, the editor's save through conversion | M | 2, 8 | an overlay with a stale hash is an error; a converted fixture with an extrude overlay has the extruded faces in its cluster and passes the converter's own checks (`check_visibility`, portal and cluster tests) |
| 11 | **Level collision, adding solids**: compile, `merge`, the leaf block, MOPP, checksum; grown blocks in ordinary metadata | L | 7, 8 | merged level validates; every old segment query gives its old answer away from the solid, and hits the solid inside it; added leaves have their stand-in's cluster; the MOPP returns every touching surface on sampled boxes |
| 12 | **Lightmaps**: stale marks are in slice 3; here the `Relighter` trait, chart packing and the sun-plus-ambient implementation | M | 6, 7 | new charts do not overlap used texels (a coverage mask from the page's `1f` triangles); a lit quad facing the sun is brighter than one facing away; the page's other texels are unchanged |
| 13 | **Level collision, rebuild**: a sculpted cluster's collision, per-leaf block, MOPP, portals and pathfinding rebuilt and saved with the stroke | L | 10, 11, 14 | in `geometry-edit/src/level_rebuild_tests.rs` on `fixture_with_textured_level`: a stroke on the cluster saved and read back with `verify::check`, solid under the bump and open over it, the portal on its kept plane with its ground edge on the new floor; undo drops the rebuild; a cut under the portal refused by name. For retail, the disc survey of index holders still comes before a wall moved or deleted |
| 15 | **Retopology, unwrap and LODs**: `Remesh`, `Simplify`, `UvUnwrap`, `mesh.retopo`, `mesh.uv.unwrap`, `geometry.lower_lods auto=`, the tool panel's Clean up | M | 1, 7 | in `crates/tools/mesh-edit/tests/retopo.rs`: a sphere remeshed to 200 and 1,200 faces within 10%, still closed with Euler characteristic 2 and on its surface; even edge lengths; a grid's boundary and corners and a cube's sharp edges and materials kept; a part remeshed leaving the rest; refusals changing nothing; simplify to 1/2, 1/4 and 1/8 within 2%, closed, on the sphere; coordinates, skins and the boundary kept on a grid; a cube and capped and open cylinders unwrapped with no triangle flipped or overlapping another, in 0 to 1, at one scale per side; `with_geometry_of` over another source with nodes remapped. In `geometry-edit/src/lod_auto.rs`: the lower sections nearest first, the ratios past the list, the node maps |
| 14 | **Sculpt brushes**: `Sculpt` with refine, raise, lower, smooth, flatten and cut; the collision rewrite per stroke; the viewport brush; `mesh.sculpt` | M | 1, 2, 8 | in `crates/tools/mesh-edit/tests/sculpt.rs`: each brush's shape on a grid against its falloff, a path swept not summed, refinement to the detail with interpolated corners, a cut whose rim is on the circle and one through a closed slab, the op's JSON replaying to the same mesh, every refusal changing nothing; in `geometry-edit`: a sculpted `coll` BSP saved and read back with `verify::check`, a stroke the compiler refuses not kept, a cluster stroke on a structure with no level collision refused; `mesh.sculpt` through the API with `doc.undo` |

Slices 4 and 5 need nothing from 2 and 3 and can run beside them.

## Evidence

- **Code**: `editor_core::UndoStack` is a snapshot stack with coalescing
  keys; every tool's undo is one. The mesh document follows it.
- **Code**: `assets::encode` is the editor's encoder; the converters'
  are `h1_assets::bitmaps::mask::encode_dxt5` (one mask) and
  `tags::rgba_bitmap` (linear ARGB). `gfx::swizzle` has both directions.
- **Design**: which LODs a new size stores (the ones the image had that
  the new chain still holds) and how the mips of a reshaped image are
  filtered (box, in the stored encoding) are choices, not measured
  against the engine's own tools.
- **Design**: a stroke through points stamps at every point and at most
  the spacing apart between them, so two points are a line that reaches
  its second point; a clone stroke reads its source as it was when the
  stroke began (so it never smears) at a whole-pixel offset; a flip or a
  turn moves pixels without resampling, so a quarter turn needs a square;
  an edit that changes no pixel is no undo step.
- **V** ([bitmaps.md](../../platform/assets/bitmaps.md)): each of an image's three
  LOD pointers is a whole chain; DXT chains stop at one block; LOD sizes
  round up to 128 bytes; linear rows pad to 64.
- **Design**: radial-edge mesh, snapshot undo with an op log, stable
  export, the write classes, converted maps edited at the source.
- **Design**: the collision compiler's splitter choice, its solid rule
  for an empty side and its 2D trees over unsplit surfaces; they are
  accepted by the engine's walks as `collision_build::query` models them
  (E, [collision.md](../../formats/tags/collision.md), "What the engine does with
  a BSP") on invented shapes.
- **S**: surface flag bit 0 is "two-sided". It is Halo 1's bit, which
  `h1_convert::collision` copies unchanged, and retail sets leaf flag bit
  0 exactly where a reference reaches a surface so flagged
  (collision.md); no engine read of the surface bit is cited.
- The evidence for each target's layout and write is in
  [modeling-targets.md](modeling-targets.md), "Evidence".

## Not verified

- Everything under "Not verified" in
  [modeling-targets.md](modeling-targets.md): that the game loads and
  plays each class of geometry write.
- How a re-encoded DXT texture looks beside its neighbours in game, and
  the texture cache's behaviour with a resized image.
- That a compiled collision BSP plays as retail's does (modeling-targets.md,
  "Not verified"), and that Havok's surface shape, which copies a ring as
  one polygon, takes rings in the compiler's winding (counter-clockwise
  about the open side, as the converted Halo 1 rings run).
- That a level with an added solid loads and plays: its collision blocks,
  per-leaf block and MOPP pointed from a BSP region into the ordinary
  metadata (modeling-targets.md, "Not verified": an `sbsp` block in
  ordinary metadata), and Havok's structure shape built over the
  rebuilt MOPP. No game run has loaded one.
- That the Blender preset's keys do not collide with Dear ImGui's own
  on every platform's keyboard.

## Related

- [modeling-targets.md](modeling-targets.md): the round trip for each
  target.
- [editor.md](../../apps/studio/editor.md), [scenario-editor.md](../scenario-edit/scenario-editor.md),
  [agent-api.md](../../apps/studio/agent-api/agent-api.md): the app, the save and the API this
  extends.
- [structure-bsp.md](../../formats/tags/structure-bsp.md),
  [map-format.md](../../formats/map/map-format.md) ("Render-model geometry"),
  [collision.md](../../formats/tags/collision.md), [mopp.md](../../formats/mopp/mopp.md),
  [pathfinding.md](../../formats/tags/pathfinding.md),
  [lighting.md](../../formats/tags/lighting.md),
  [bitmaps.md](../../platform/assets/bitmaps.md),
  [map-builder.md](../../formats/map/map-builder.md): the formats.
- [multiplayer.md](../../games/h1/multiplayer/multiplayer.md),
  [models.md](../../games/h1/objects/models.md), [bitmaps.md](../../games/h1/assets/bitmaps.md):
  what the Halo 1 converter writes, field by field.
- [dynamic-lighting.md](../../engine/native-render/lighting/dynamic-lighting.md),
  [live-gi.md](../../engine/native-render/lighting/live-gi.md): the lighting work the rebake
  hook meets.
