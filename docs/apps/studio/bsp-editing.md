# Editing the level's geometry in the Geometry tool

Status: Partly built (the whole BSP: selection, soft shaping, the strip, the viewport gizmo, retexturing, painting and a shader dropped on the surface are built; re-clustering and face-only paint are not, see the [plan](notes/2026-12-07-whole-bsp-editing.md)). Tested on the invented level map only; no game run has loaded a saved geometry patch.
Code: `crates/apps/studio/src/app/bsp_edit.rs` (`BspAction`, `App::bsp_status`, `App::save_bsp`, `geometry_map`), `crates/apps/studio/src/ui/bsp_edit.rs` (`rows`, `closed`), `crates/apps/studio/src/viewport/bsp_area.rs` (`area_input`, `bsp_tab`), `crates/apps/studio/src/app/geometry_kind.rs` (`GeometryKind`, `CollisionView`), `crates/apps/studio/src/api/bsp_mesh.rs` (`bsp.mesh.*`), `crates/apps/studio/src/app/package_doc.rs` (`put_map_patch`, `mesh_patch_files`), `crates/tools/geometry-edit/src/bsp_step.rs` (`keep_collision`, `rebuild_collision`, `CollisionState`, `lightmap_stale`), `crates/tools/mesh-edit/src/coplanar.rs` (`coplanar_faces`), the whole BSP: `crates/apps/studio/src/app/bsp_whole.rs` (`WholeAction`), `crates/apps/studio/src/app/bsp_build.rs` (`BuildOp`, `BuildTools`), `crates/tools/geometry-edit/src/{whole_build,health}.rs`, `crates/apps/studio/src/app/bsp_surface.rs` (`surface_plan`, `surface_apply`), `crates/apps/studio/src/api/bsp_whole.rs` (`bsp.whole.*`), `crates/tools/geometry-edit/src/whole.rs` (`Whole`), `GeometrySession::{open_structure, apply_many}`. The rendered BSP: `crates/apps/studio/src/app/rendered_bsp.rs` (`RenderedBsp`, `camera_bsp`), `crates/apps/studio/src/play/rendered_bsp.rs` (`Play::pump_rendered_bsp`), `crates/apps/studio/src/ui/areas.rs` (`bsp_picker`, `rendered_note`, `level_details_row`), `crates/apps/studio/src/api/areas.rs` (`area.rendered`, `area.render`). Tests: `app::rendered_bsp::tests`, `ui::areas::tests`, `geometry_edit::whole::tests`, `api::tests::bsp_whole_tests`, `geometry_edit::session::bsp_step::tests`, `mesh_edit::coplanar::tests`, `app::bsp_edit::tests`, `app::geometry_kind::tests`, `ui::bsp_edit::tests`, `api::tests::bsp_mesh_tests`, `api::tests::areas_tests`, `agent::sim::tests` (`a_queued_bsp_switch_answers_at_once_and_sim_bsps_reads_it_pending_until_the_switch`).
Switch: none (Edit > Allow unverified geometry writes gates the save).

The Scenario home's Geometry tool edits the structure BSP's own render geometry in
the World, like Blender's edit mode: click a cluster to open it and pick
its face, edge or vertex, then move, extrude, delete or merge. Each edit
is one Modeling op (`MeshOp`, [modeling.md](../../tools/mesh-edit/modeling.md)),
one undo step, with the structure's level collision rebuilt with it. The
rule: an edit the collision cannot follow is refused whole, with the
reason, and changes nothing.

## How it works

```
click in World ──► BspAction::Pick ─► hit on open mesh, or a nearer cluster
                                       (opened: AreaMode::Geometry, keep_collision)
                                     ─► mesh_tool::pick ─► MeshOp::Select
panel / bsp.mesh.op ─► ModelAction::Seal + Apply ─► GeometrySession::apply
                                     ─► follows(t)? ─► stroke_collision(t)
                                         (StructureLevel::rebuild, portals, paths)
                                     ─► push_geometry_changes ─► the save
                                     ─► play/raw_sync, collision_sync ─► the
                                         paired game, the World's picture
Save ─► App::save_bsp ─► file / map package: Action::Save
                       └► edit target: geometry_map ─► content::patch::diff
                                         ─► put_map_patch (map-patch item)
```

## The Geometry tool

The panel follows the visual tools standard
([design-standards.md](design-standards.md#visual-tools)): the areas are
a grid, every command is an icon whose name and key are its tooltip, no
value has a number box, and what is not in use is not drawn. Code:
`ui/level_assets.rs` (the pane), `ui/areas.rs` (`picker`),
`ui/bsp_edit.rs` (`rows`, `closed`), `ui/modeling.rs` (`edit_body`,
`collision_box`), `ui/modeling/tools.rs` (`panel`), `ui/uv.rs`.

```
 BSP areas
 [Visual + collision]  Cluster 12 · BSP foundation_a
 ┌────┬────┬────┬────┬────┬────┬────┐   one cell an area: its number over a
 │ 0  │ 1  │ 2  │ 3  │ 4  │ 5  │ 6  │   bar of its faces against the biggest.
 │▓▓░░│▓▓▓▓│▓░░░│▓▓▓░│▓░░░│▓▓░░│▓▓▓░│   click: fly there   double-click: edit
 ├────┼────┼────┼────┼────┼────┼────┤   hover: outlined in the World
 │ 7  │ 8  │ 9  │ 10 │ 11 │[12]│ 13 │
 │▓░░░│▓▓░░│▓▓▓░│▓░░░│▓▓░░│▓▓▓▓│▓░░░│
 └────┴────┴────┴────┴────┴────┴────┘
 Cluster 12 · 340 faces
 (✓) │ (↶)(↷)(💾) │ (⇊)(▱) │ [👁|⧉|⌖]         done; undo, redo, save; in step,
 [! Collision behind] [☀ Needs rebake](⚡)       coplanar; the collision view
 [• | / | ▣] [Visual + collision]              select mode, kind
 (◉)(○)(◐) │ (⛓)(+)(−)                         select: all, none, invert; reach
 (↥)(◰)(◣)(┃)(▦) │ (→←)(⊙)(▨)(⧉) │ (🗑)(⌫) │ …   build, join, remove, faces, clean
 (▦ wire)(↑ normals)                           overlays
 ┌ ↥ Extrude ─────────────────┐               the last operation's card, only
 │ [Distance ▓▓▓▓░░░░░]        │               while there is one to adjust
 └────────────────────────────┘
 (◫ collision box)(🗑)                          the box round the selection
 ▸ UV layout        ( ) Sculpt brush           closed until used
```

| Part | What it is |
|---|---|
| Area grid | `ui::areas::picker`. It has the pane until an area is picked, half of it while one is picked, and a few rows of cells while one is edited |
| Strip | `ui::bsp_edit::rows`: one `icon_toolbar` and the collision view. Save's tooltip names the target; a greyed tool's tooltip is the reason |
| Badges | Shown only when true. **Collision behind** (its tooltip is the collision line) and **Needs rebake** (the count), with the Bake icon that opens Environment |
| Tools | `ui::modeling::tools::panel`, the same panel the Inspector's Modeling section and the model editor draw. The select mode, the kind badge, Undo and Redo are each drawn once |
| Last operation | The card's bars and dials adjust Extrude, Inset, Bevel and the rest after they are applied ([modeling.md](../../tools/mesh-edit/modeling.md)) |
| Collision box | An icon tool. The box wraps the selection; pointing at the tool draws it in the World in collision's colour (`BspAreas::box_preview`). Undo removes the last box. The bin clears all added boxes in one undo step |
| UV layout | A fold, closed at first: a well of what a drag does (move, turn, scale), then island, pin, unpin and the three projections as icons, over the layout |

| Control (Geometry tool) | Action | API |
|---|---|---|
| Click in the World | `BspAction::Pick` | `bsp.mesh.pick` |
| A cell of the area grid | `AreaAction::Select`, `AreaAction::Edit` | `area.select`, `geometry.open` |
| Vertex / Edge / Face (the mode well) | `MeshOp::Mode` | `bsp.mesh.select {mode}` |
| Box drag (viewport) | `mesh_tool::box_ops` | `bsp.mesh.select {box}` |
| Select coplanar | `BspAction::SelectCoplanar` | `bsp.mesh.select {coplanar}` |
| Modeling keys, gizmo, tool icons | Modeling ops | `bsp.mesh.op` |
| Keep collision in step | `BspAction::KeepCollision` | state `keep_collision` |
| Rebuild now / Retry rebuild | `BspAction::RebuildCollision` | `bsp.mesh.rebuild_collision` |
| Collision view (three icons) | `BspAction::CollisionView` | `area.mode {collision_view}` |
| Collision box | `ModelAction::AddCollisionBox` | `geometry.collision.add_box` |
| Bake in Environment | opens the Environment tool; a custom map's only ([light-bake-background.md](light-bake-background.md#which-maps-bake)) | `lighting.bake` |
| Undo / Redo | `UndoDoc(Doc::Map)` | `bsp.mesh.undo` |
| Done editing (Tab) | `ModelAction::Close` | `geometry.close` |
| Save to *target* | `BspAction::Save` | `bsp.mesh.save` |
| Surgery rows: Sealed, Select connected, Snip, Move, Copy | `BspAction::Surgery` | `bsp.mesh.snip`, `transform`, `sealed` ([bsp-surgery.md](bsp-surgery.md)) |

An area picked in the grid but not open shows its kind badge, the
collision view and **Edit geometry** (`ui::bsp_edit::closed`).

### Visual or collision

Every piece of geometry that is hovered, selected or edited says which
kind it is (`app::geometry_kind::GeometryKind`, the colours in
`theme::geo`), the same way everywhere:

| Kind | API `geometry` | What it is | Glyph | Outline |
|---|---|---|---|---|
| Visual | `render` | a model's section; a BSP section edited with collision left alone; instanced geometry | eye | orange |
| Collision | `collision` | a `coll` tag's BSP; a level collision surface | brackets | purple |
| Visual + collision | `both` | a cluster in step: its edit rebuilds the level collision; every sculpt stroke | layers | orange, purple round it |

| Where | What shows the kind |
|---|---|
| World, an area hovered | thin outline in the kind's colour; chip at the cursor: kind dots, `Visual + collision · Cluster 12 · BSP foundation_a` |
| World, an area selected | solid outline (a wider purple one under it for both); the line along the bottom leads with the kind |
| World, edit mode (`mesh_overlay`) | selected faces, edges and vertices in the kind's colour (purple under orange for both); a label at the top left |
| World, sculpt brush | orange rim with a purple ring round it; `Visual + collision · Sculpt` at the cursor |
| World, a collision surface selected | its edges purple |
| Geometry tool, area picker, surface inspector | the kind badge (glyph and word); its tooltip says what an edit changes |

The collision view is three icons beside the badge. It switches the
Layers list's own rows, so the two never disagree
(`App::set_collision_view`, `App::collision_view`):

| View | Structure | Level collision, Instance collision |
|---|---|---|
| Off (eye) | shown | hidden |
| Over (two squares) | shown | shown, over the render mesh |
| Alone (brackets) | hidden | shown |

### Select coplanar

`mesh_edit::coplanar::coplanar_faces` walks from the selected faces over
shared edges to every face whose normal is within `angle` (1 degree by
default) and whose corners lie within `distance` (0.01) of the seed's
plane. The result is added as one `MeshOp::Select`, so the op log replays
it.

### Collision in step

`GeometrySession::keep_collision(structure, on)` puts a structure in
step; the Geometry tool turns it on for every area it opens (on by default).
For a cluster in step, every op that changes the surface
(`changes_surface`: not selection, mode, normals or UVs) runs
`stroke_collision`, the sculpt's rebuild
([realtime-edits.md](realtime-edits.md)): the level BSP is rebuilt from
the before and after triangles, the portals follow, and pathfinding is
rebuilt. The rebuilt level reaches the live view on the existing path
(`play/collision_sync`).

| `CollisionState` | Line in the tab |
|---|---|
| `file` | as the file holds it |
| `in_step {removed, added}` | rebuilt with the edit |
| `pending` | a drag (merge key) not yet sealed: rebuilt at the seal |
| `stale` | edits made with keep off: players collide with the old surface |

**Rebuild now** appears beside **Stale collision** in either the area
or whole BSP. It compiles all edited clusters of this structure, including
portals and pathfinding, without changing the selection, mesh or Keep
setting. A successful rebuild takes one undo step. Later edits update
that rebuilt level just as they do after a sculpt stroke.

If the compiler refuses the surface, its reason appears beside **Retry
rebuild**. Geometry, collision and undo history stay intact.

Finish a drag before a manual rebuild. Separate collision boxes cannot
share a rebuild of the same level. Instance definitions have their own
collision and cannot be rebuilt from the surrounding clusters.

A drag rebuilds once, when it is sealed (`settle_level`); a seal the
compiler refuses undoes the drag and the reason is the error line.

### Lightmaps

`lightmap_stale` counts faces with the `LIGHTMAP_STALE` flag, faces with
no source face (new) and faces with a corner whose position changed. The
tool says "Needs rebake: N faces" with **Bake in Environment**, which opens the
Scenario home's Environment tool ([light-lens.md](light-lens.md)).

### Saving

| Map's home | Save does |
|---|---|
| A file Save As wrote (`doc.save_as`; Export map writes a copy and leaves Save where it was) | `Action::Save`, the whole map |
| A map package | `Action::Save` into it |
| The disc (edit target) | a `map-patch` item in the edit target (else `scratch`) |

For the edit target, `geometry_map` writes the geometry changes alone
over the disc map, `content::patch::diff` makes the PPF or BPS against
the disc bytes, and `put_map_patch` (the model editor's save too, over
the same geometry changes) writes `maps/<map>/geometry.bps` and
`maps/<map>/geometry.base.toml` (`map`, `sha256`, `title`) and keeps the
map's one item. The map's other edits stay the
package's edit lines. File > Save on an edit target also saves the
geometry this way.

## The rendered BSP

A campaign level is several structure BSPs; the game holds one at a
time, its active BSP (in retail switched by switch volumes and the
scripts' `switch_bsp`). Studio's own drawing holds them all. Which one
the live World shows is the game's, read back from it; picking an area
(`area.select`) never changes it.

```
 World toolbar  [Rendered BSP: bsp_02 ▾]   read back: the status's at.bsp
   RENDERED BSP
   The game renders bsp_02 (its active BSP, read back)
   ▣ bsp_00   41 clusters, 9,120 faces · the game loads it, then the camera frames it
   ▣ bsp_02 ✓ 37 clusters, 8,804 faces · the game renders it
   ◉ Follow the camera                     (switch; a held game only)
   ─────────
   ▢ Draw BSP switch volume…
   BSP areas  (the grid: selection and editing, as before)
```

| Step | What happens | Code |
|---|---|---|
| Pick a BSP (toolbar, Level details, palette `Switch BSP… bsp_03`, `area.render`) | `AreaAction::Render(index)`: the switch is queued | `App::render_bsp` |
| Send | `sim.bsp.switch {bsp, queue: true}`: the game's own `switch_bsp` body stores the request, so the sim, lighting and objects follow at its switch point; answered at once, so the link is not held through the load | `Play::pump_rendered_bsp` |
| Wait | the toolbar and the World's top-left read `Loading bsp_03…` until the game's status (`at.bsp`) reads 3; 60 s without it is an error line | `App::rendered_bsp_tick`, `ui::areas::rendered_note` |
| Done | the camera frames the BSP's bounds (its areas' union); the line says `The game renders bsp_03` | `App::frame_bsp` |
| Refused | a co-op or lab game, a build without `sim.bsp.switch`, a map load: the error line; with no game on the level the camera frames the BSP and says why nothing switched | `App::rendered_bsp_refused` |

The camera's own switch. In a game held at rest (`--editor-hold`), the
editor camera's eye (the pose the game draws from) leaving the rendered
BSP's bounds and entering another's switches the game to it, without
framing; the rendered BSP keeps the camera where the bounds overlap, and
two switches are at least 2 s apart. It is automatic in a held game
because nothing else switches it there: no player crosses a switch
volume. While the game plays, its volumes and scripts own the switch, so
the World offers a **Render bsp_03** button instead. **Follow the camera**
turns the automatic switch off (`area.render {follow: false}`).

| Control | Action | API |
|---|---|---|
| Toolbar `Rendered BSP: …` rows, Level details' Rendered BSP | `AreaAction::Render` | `area.render {bsp}` |
| Follow the camera | `AreaAction::Follow` | `area.render {follow}` |
| The label, the status line, the BSP list | `RenderedBsp::label`, `status_line` | `area.rendered` |

## Interfaces

`bsp.mesh.*` ([agent-api-extensions.md](agent-api/agent-api-extensions.md)):

| Method | Params | Does |
|---|---|---|
| `bsp.mesh.state` | | the open area's status |
| `bsp.mesh.pick` | `origin, dir, mode?, extend?` | a World click |
| `bsp.mesh.select` | `mode?` and `ids`/`all`/`none`/`invert`/`coplanar`/`box` | selection, one step |
| `bsp.mesh.op` | `op` (move, extrude, delete, merge, dissolve, flip) or `ops` | one step, collision in step |
| `bsp.mesh.rebuild_collision` | | retry the open area or whole BSP, returning `bsp` (hex) and `collision {state, removed, added}` |
| `bsp.mesh.undo` | `redo?` | the map's undo |
| `bsp.mesh.save` | `package?` | as Save |

Area status, picks, selection, edits and undo return `target, geometry, area, mode, selected, verts,
faces, ops, collision, keep_collision, lightmap_stale, needs_rebake,
class, save_refusal`. `geometry` is `both` while Keep collision in step
is on for a cluster, else `render`, and null with no area open.

| Answer | `geometry` |
|---|---|
| `area.list`, `area.select`, `area.mode` | the selected area's; `hover_geometry` the hovered one's; each row of `area.list` its own; `collision_view` |
| `area.hover` | the hit area's, with `label`, the World's hover label |
| `geometry.list` rows, `geometry.open`, `mesh.open`, `mesh.stats`, `mesh.select`, and every answer with `class` and `moved` | the target's |
| `collision.surfaces`, `collision.at`, `collision.select` | `collision` on each surface row; top level `collision` while a surface is selected, else null |

`area.mode {collision_view: off | over | alone}` sets the collision
view; without it the call reads it.

## The whole BSP

The BSP summary (`ui/bsp_summary.rs`) is a page header with **Edit
geometry** and **Frame scenario**, then the clusters, instanced
geometry, faces and bounds in one label column. **Edit geometry** requires
a unique match for the full BSP path in the open scenario. A missing or
ambiguous match, or a structure whose clusters are all in `shared.map` or
another map's cache, turns it off and shows a state that says why, with
**Show this scenario's BSPs** or **Show in Geometry**. **Frame scenario**
frames the whole level.

**Edit whole BSP** (beside **Edit geometry** on a picked area) opens every
cluster of the structure together as one editable mesh
(`GeometrySession::open_structure`, which reads the structure's data once).
The cluster split stays internal: each cluster is still its own mesh,
section and write, so the save, the write classes and the collision in
step are the ones above. Instanced definitions open only with
`instances`.

```
viewport / strip / bsp.whole.* ─► WholeAction ─► geometry_edit::whole::Whole (reads all clusters)
                                                     │ MeshOps per cluster
                                                     ▼
                                  GeometrySession::apply_many ─► one undo step
                                                     ▼
                                level rebuilt once over every changed cluster
```

### In the World

`viewport/bsp_whole.rs` reads the mouse and keys as Blender's edit mode;
every edit is a `WholeAction` (`app/bsp_whole.rs`).

| Input | Does |
|---|---|
| Click | the element under the pointer on whichever cluster it meets; Shift or Ctrl toggles it |
| Left drag | by the strip's tool: **Box** (B), **Lasso** or **Paint** (C, a circle that follows the pointer on the surface); Shift adds, Ctrl takes away. Box and lasso take only what faces the eye |
| 1, 2, 3 | vertex, edge, face |
| A, Alt+A, Ctrl+I, L, Ctrl+=, Ctrl+- | all, none, invert, linked, grow, shrink (over seams) |
| G, R, S | a live drag about the whole selection's centre: X, Y, Z keep it to an axis (Shift: the plane without it), a typed number sets it, Enter or a click keeps it, Esc or a right click takes it back |
| O | proportional editing; during a drag the wheel (or Page Up, Page Down) grows and shrinks its radius, drawn as a circle round the pivot |
| E, I, Ctrl+B, Ctrl+R | try Pull out, Inset, Bevel or Cut (through the edge under the pointer). The number follows the pointer or is typed (a cut's in hundredths); X, Y, Z set a pull's way or the plane; Return or a click keeps it, Esc or a right click puts it back (`viewport/bsp_build.rs`) |
| M, X, Ctrl+X, F, Shift+D, ... | merge (at the whole selection's centre), delete, dissolve, fill, duplicate: the keymap of [modeling.md](../../tools/mesh-edit/modeling.md#the-tools-in-the-window) on every cluster with a selection |
| The gizmo | the same live drag as G, R and S |
| P | paint the texture: a left drag paints the base map under the pointer |
| Esc | puts back what is being tried, then lets the selection go, then leaves the tool (`App::step_out`) |
| Tab | takes the Geometry tool, and leaves it |

Edges the edits opened are drawn red until they are closed again. A try
across a plane draws the plane as a square round the selection.

A live drag (`WholeAction::Drag`) takes its last frame back
(`GeometrySession::take_back`) and makes the next from the surface the
drag began on, so a proportional edit reads the ground as it was, and the
drag is one undo step whose level is rebuilt when it ends. To curve the
top of a plateau: click one face of it, **Select facing** (the joined
faces within 30 degrees), O, G, Z, and drag; the wheel sets how far down
the sides the bend reaches.

### The strip

Done; Undo, Redo, Save, Keep collision in step; select all, none, grow,
shrink, linked, facing; extrude, inset, bevel, loop cut, subdivide, merge;
raise, smooth, round off. Under them: the drag's selection tool,
**Proportional editing** with its radius and falloff tiles, the
selected faces' **material** (a picker of the BSP's shaders with a
search: picking one retextures the selection), and **Paint the texture**
with the Textures tool's size, opacity and colour and Save for the bitmap
painted last. The badges say **Needs rebake** (with Bake in Environment)
and **Collision behind**. One line says how far the edit has reached the
paired game, whose picture the World is: the furthest-behind state of
the whole BSP's own targets, with what to do while some of it waits (no
game, View mode, a grown portal block, after reload, a conflict;
[modeling.md](../../tools/mesh-edit/modeling.md), "In the World"). The
single cluster's line is the Modeling panel's, under its check line.

### Retexture and paint

The BSP's materials are read when it opens: element 0x20 bytes at
`sbsp +0xa4`, the shader's id at `+0xc`, and each shader's base map
(`native_render::load::base_map`). Retexturing is `MeshOp::SetMaterial`
with an index of that list, one undo step of the map. A shader the list
lacks is added to the structure's materials block (`App::add_slot`, a block add on `materials` of the structure's tag) in the same call, by the
strip, by `bsp.whole.op` `set_material` with `shader`, and by a drop on the
surface. The geometry and the tag document keep separate histories: one
undo of the geometry takes the faces back and leaves the added slot, which
no face uses.

Painting (`WholeAction::Paint`) finds the face under the ray
(`Mesh::raycast_hit`: the fan triangle and its corner weights), its
texture coordinate (wrapped into 0..1, times the image's size), and
paints its material's base map there with the Textures tool's brush
(`BitmapAction::StrokeBegin`, `StrokeTo`, `StrokeEnd`): one undo step of
the bitmap per stroke; a jump to another bitmap, or across a texture
seam (four brush widths), starts a new stroke. The viewport shows it
live (`viewport/paint.rs`). The bitmap is the shader's, so every face
that uses it shows the paint. **Save** puts it in the edit target's
package as a `raw` patch (`App::save_bitmap_to_package`), never into a
shared map.

### Drop a shader on the surface

A shader dragged from the Browser over the World drops on the level's
surface (`Target::Surface { origin, dir, narrow }`: the pointer's ray, `narrow`
when Alt is held; `drop.check` and `drop.apply` take `{surface: {origin, dir, narrow?}}`).
`App::surface_plan` answers what the drop does, `App::surface_apply` does it
(`app/bsp_surface.rs`). Faces are reached through the whole-BSP edit, so the
steps, the collision rebuild and the save are the retexture's own.

| Drop | Faces changed | `drop.check` says |
|---|---|---|
| On a face that is not selected | every face of the hit face's material, over every cluster | `<old> → <new>, N faces` |
| With `narrow` (Alt) | the faces joined to the hit face within the coplanar defaults (`BspEdit::coplanar`), in its cluster | `<old> → <new>, N faces of this flat area` |
| On a selected face | the selected faces of every cluster | `<old> → <new>, the N selected faces` |
| The whole BSP is not open | none yet: the drop opens the default structure's whole BSP, then plans again | `open the whole BSP, then change the material of the faces under the pointer to <new>` |

A shader the BSP's list lacks adds ` (the shader is added to the BSP's materials)` to the line:
its slot is one more element of the materials block. A full block grows
only with **Edit > Allow growing full blocks** on, so with it off the check
says the refusal the apply would meet (`App::slot_refusal`, the block
Add's `TagDoc::block_refusal`). A
refusal is a sentence with its reason: no level is open, the pointer meets
no surface, the tag is not a shader, the faces already use the shader, the
shader's slot cannot be added, or
the whole BSP cannot be opened (a shared cache).

The drop is one undo step of the geometry and leaves each cluster's
selection and select mode as they were: it selects the faces, sets the
material and puts the selection back inside the same step. A material-only
step counts as a surface change (`changes_surface`), so with Keep collision in
step every cluster it touches has its level collision, portals and pathfinding
rebuilt. `bsp.whole.materials` lists each material's index, shader (`name`), the
shader's base map (`base_name`) and its face count.

### The operations

`app/bsp_build.rs`. Each one is planned over every open area at once
(`geometry_edit::whole`), lands as one undo step, and is what
`bsp.whole.build` sends.

| Operation | Works on | Numbers |
|---|---|---|
| Pull out (E) | faces as one region, or each alone; open edges | distance (below 0 pushes in), taper, the way it goes |
| Inset (I) | faces as one region, or each alone | thickness, depth |
| Bevel (Ctrl+B) | edges | width |
| Cut (Ctrl+R) | the ring through the edge under the pointer, in its area | loops, where one sits along the edge |
| Divide | edges | cuts |
| Slice | faces | the plane, which half stays, capped or open |
| Bridge, Fill (F) | two open loops of one area; a closed chain of edges | |
| Mirror | the selection, or a copy of it | the plane |
| Copy a half over | the half in front of the plane, in place of the other | the plane |
| Weld | corners nearer than a distance | distance |
| Delete (X) | what the select mode picks | |

- The plane stands across an axis, through the middle of the selection or
  the level's own, moved along the axis by the offset.
- The ones with a number to drag are **tried** first
  (`WholeAction::Try`): each frame takes the last back and starts from the
  level as it was. `DragEnd` keeps the last or puts it back. Numbers that
  cannot be done leave the level as it was and say why, and the next ones
  go on. Any other edit keeps what is being tried.
- **Seams.** Areas do not share corners, so a pull that goes over a seam
  makes no wall there (`MeshOp::ExtrudeAcross`), and corners an operation
  puts on one side of a seam are put on the other in the same step
  (`App::whole_stitched`, `Whole::stitch`, `MeshOp::SplitEdge`).
- **Piece.** `WholeAction::PickPiece` takes every face joined to the one
  under the pointer, over seams, as far as Select connected's settings go
  ([bsp-surgery.md](bsp-surgery.md)).

### Whether the game takes it

`GeometrySession::health` (`geometry-edit/src/health.rs`), kept until the
surface changes (`surface_key`), and `bsp.whole.check`:

| It says | From |
|---|---|
| Sealed, or the edges that are open or have three faces | the areas together against the file's own (`mesh_edit::seal`): only what the edits opened counts |
| Faces | the level's collision faces, of the 32,767 a surface index holds |
| Rooms, openings | clusters and portals, of 512 each |
| The fullest room | its drawn corners or indices, whichever is more, of the 65,535 a section holds |
| Why a save is refused | `GeometrySession::check`, one line an area |

### The shaping edits

| Command | Does |
|---|---|
| Click (`bsp.whole.pick`) | the element under the ray on whichever cluster it meets first; a click elsewhere takes the selection off the others |
| Select | all, none, invert, grow and shrink one ring over seams, linked, by normal (faces within an angle of a direction, or of the selection's mean normal; `linked` keeps those joined to the selection), sphere (a paint dab), world box, screen box or lasso |
| Op, key | any `MeshOp` on every cluster that has a selection, as one step; a transform without a pivot turns about the whole selection's centre |
| Soft, transform | the selection moved, turned or scaled, and every vertex within `radius` following by the falloff (`smooth`, `linear`, `sphere`, `constant`), as Blender's proportional edit |
| Raise | soft along the selection's mean normal |
| Smooth, Round off | Laplacian smoothing of the selection; with a radius the surround too, which bevels a plateau's edge into a dome |
| Dab | a brush (raise, lower, smooth, flatten, pinch) on the existing vertices |

Clusters do not share vertices, so a seam has a copy on each side. The
shaping edits key vertices by position (1 mm) and decide a new place from
position and selection alone, or once per welded group, so both copies
move together and no crack opens. They reach each cluster as
`MeshOp::MoveVerts`, which the op log replays.

Speed: only clusters with a selection or a moved vertex are touched, and
the rest keep their mesh. The class of a mesh (`classify`, the export a
preview and a save need) is cached against the mesh it came from, so a
redraw re-exports only changed clusters. A selection-only step does not
rebuild the level; a rebuild reads only clusters whose log holds a surface
op, and compiles the level once per step (once per drag). The rebuild's
time on a full map is not measured.

| Limit | Why |
|---|---|
| A cut, and an inset or a bevel of a region, stops at a seam | a ring and a region are one area's; the seam stays closed, and the next area is cut on its own |
| Bridge joins loops of one area | an area's faces use its own corners |
| A face stays in its cluster | no re-clustering; the cluster's bounds grow |
| No sculpt stroke across clusters | `MeshOp::Sculpt` refines one mesh; use Dab, or a soft drag |
| Painting writes the shader's bitmap | a face-only paint would need a copied bitmap and a new shader; not built |
| A shader the BSP lacks | is added as a new slot; the add and the retexture are rolled back together when the retexture is refused, but undoing the retexture leaves the slot |
| Box and lasso test faces facing the eye, not occlusion | a face behind a nearer hill but turned toward the eye is taken |

| Method | Params | Does |
|---|---|---|
| `bsp.whole.open` | `bsp?, instances?` | open every cluster |
| `bsp.whole.close` | | leave; edits stay |
| `bsp.whole.state` | | counts, selection, edited clusters, collision, rebake |
| `bsp.whole.pick` | `origin, dir, mode?, extend?` (`mode` vert, edge, face or piece) | a click across clusters |
| `bsp.whole.select` | `all, none, invert, linked, grow, shrink, normal, sphere, box` or `screen` | selection, one step |
| `bsp.whole.op` | `op` or `ops`, `merge?`; `set_material` by `material` or `shader` (a shader the BSP lacks gains a slot) | one step on every selected cluster |
| `bsp.whole.key` | `key, origin?, dir?` | a command of the keymap |
| `bsp.whole.build` | `op`, its numbers, `try?`, `origin?, dir?` | an operation of the Geometry tool, or one frame of a try |
| `bsp.whole.check` | | whether the game takes the level: open edges, limits, refusals |
| `bsp.whole.shape` | `kind` (soft, raise, smooth, round_off, dab, transform), `radius?, falloff?, ...` | the surface-reading edits |
| `bsp.whole.drag` | as `shape` | one frame of a live drag |
| `bsp.whole.drag_end` | `cancel?` | keep the drag or the try (level rebuilt) or take it back |
| `bsp.whole.materials` | | the shaders, their base maps, faces each, the selection's |
| `bsp.whole.paint` | `origin, dir` or `end`; `size?, color?, opacity?, hardness?` | paint the base map under the ray |

Undo and save are `bsp.mesh.undo` and `bsp.mesh.save`; a painted bitmap
is saved by `bitmap.save`. Lightmaps: an edited face is counted in
`lightmap_stale` (**Needs rebake**); the bake runs in the Environment
tool. Tests: `api/tests/bsp_whole_tests.rs`,
`geometry-edit/src/whole_tests.rs`, `session_tests.rs`,
`bsp_step_tests.rs`. Plan and what is not built:
[notes/2026-12-07-whole-bsp-editing.md](notes/2026-12-07-whole-bsp-editing.md).

## Rules and limits

- Instanced geometry in step is refused (`INSTANCE_REFUSAL`): its own
  collision is not rebuilt. Turn Keep collision in step off to edit it.
- An edit the collision compiler or a portal refuses (deleting the floor
  under a portal, a merge that opens it) is REFUSED with the reason.
- Save is refused with the reason: no edits, Allow unverified geometry
  writes off, an edit the format cannot hold, a shared cache, a texture
  edit that moved a tag, a map opened from a package's own map.
- Hover and the first click use the file's triangles; once a cluster is
  open, its edited mesh is picked.

## Not verified

- The rendered BSP on a running game: that a held (unmounted) game
  reaches its switch point, and what the live picture does through the
  load on 05b_deltatowers. Both are read from the code, not a run.
- The game building a package's `map-patch` together with its edit lines.
- The live view after an in-step edit on a real map (the collision sync
  path is the sculpt's, tested there).

## Related

[modeling.md](../../tools/mesh-edit/modeling.md),
[realtime-edits.md](realtime-edits.md), [light-lens.md](light-lens.md),
[bsp-surgery.md](bsp-surgery.md).
