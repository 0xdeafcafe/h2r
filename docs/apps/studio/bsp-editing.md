# Editing the level's geometry in the Geometry tool

Status: Partly built (the whole BSP: the tool with its bar, pane and keys, the operations, selection, soft shaping, the viewport gizmo, retexturing, painting and a shader dropped on the surface are built; re-clustering and face-only paint are not, see the [plan](notes/2026-12-07-whole-bsp-editing.md)). The [proof walk](proof-walks.md) targets a base wall on Coagulation. A game run with a saved geometry patch remains unverified.
Code: `crates/apps/studio/src/app/bsp_edit.rs` (`BspAction`, `App::bsp_status`, `App::save_bsp`, `geometry_map`), `crates/apps/studio/src/ui/screens/world/geometry/` (`Geometry`, `Form`), `crates/apps/studio/src/viewport/bsp_area.rs` (`area_input`, `bsp_tab`), `crates/apps/studio/src/app/geometry_kind.rs` (`GeometryKind`, `CollisionView`), `crates/apps/studio/src/api/bsp_mesh.rs` (`bsp.mesh.*`), `crates/apps/studio/src/app/package_doc/map_patch.rs` (`put_map_patch`, `mesh_patch_files`), `crates/tools/geometry-edit/src/bsp_step.rs` (`keep_collision`, `rebuild_collision`, `CollisionState`, `lightmap_stale`), `crates/tools/mesh-edit/src/coplanar.rs` (`coplanar_faces`), the whole BSP: `crates/apps/studio/src/app/bsp_whole.rs` (`WholeAction`), `crates/apps/studio/src/app/bsp_build.rs` (`BuildOp`, `BuildTools`), `crates/tools/geometry-edit/src/{whole_build,health}.rs`, `crates/apps/studio/src/app/bsp_surface.rs` (`surface_plan`, `surface_apply`), `crates/apps/studio/src/api/bsp_whole.rs` (`bsp.whole.*`), `crates/tools/geometry-edit/src/whole.rs` (`Whole`), `GeometrySession::{open_structure, apply_many}`. The rendered BSP: `crates/apps/studio/src/app/rendered_bsp.rs` (`RenderedBsp`, `App::update_bsp`), `crates/apps/studio/src/play/rendered_bsp.rs` (`Play::pump_rendered_bsp`), `crates/apps/studio/src/ui/areas/cells.rs` (`bsp_menu`, `picker`), `crates/apps/studio/src/ui/areas.rs` (`bsp_picker`, `rendered_note`, `level_details_row`), `crates/apps/studio/src/api/areas.rs` (`area.rendered`, `area.render`, `area.map`). Tests: `app::rendered_bsp::tests`, `ui::areas::tests`, `ui::screens::world::geometry::stage_tests`, `ui::uv::tests`, `geometry_edit::whole::tests`, `api::tests::bsp_whole_tests`, `geometry_edit::session::bsp_step::tests`, `mesh_edit::coplanar::tests`, `app::bsp_edit::tests`, `app::geometry_kind::tests`, `ui::screens::world::geometry::tests`, `app::bsp_build::tests`, `viewport::bsp_build::tests`, `geometry_edit::session::health::tests`, `api::tests::bsp_mesh_tests`, `api::tests::areas_tests`, `agent::sim::tests` (`a_queued_bsp_switch_answers_at_once_and_sim_bsps_reads_it_pending_until_the_switch`).
Switch: **Allow unverified geometry writes** gates the save. Find it under Tools > Write rules in the desktop app and Tools > Settings > General in the browser. It is off at every start and only a person turns it on: `command.run` and `shell.menu` refuse a program that asks (`Api::persons_switch`), and `bsp.whole.state`, `bsp.mesh.state`, `mesh.stats` and `geometry.check` answer which way it stands (`allow_unverified`).

World → Geometry opens the level as one mesh. Pick a point, edge, face
or connected piece on the stage. Level structure can focus editing on
one cluster or instance definition. Both scopes use the same tools and
save destination. Each edit is one undo step. With collision in step,
a surface edit that collision cannot follow is refused in full.
See [modeling.md](../../tools/mesh-edit/modeling.md) for the mesh operations.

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

Tab takes it, and the whole level opens as one mesh with it
(`App::take_world_tool`). It is a hand of the World
([screens.md](screens.md#the-worlds-tools)):
`ui/screens/world/geometry/mod.rs` (`Geometry`) has the options bar, the
chip and the status bar, `geometry/form.rs` (`Form`) the pane, `geometry/looks.rs` its material cards.

The arrow at the end of the bar holds tools that do not fit. With Soft
on, focus Reach or Falloff and use Up and Down to change it. During a
move, the wheel or Page Up and Page Down change Reach.

```text
 [Points | Edges | Faces | Pieces] [Box  Lasso  Paint] [Move  Turn  Size] [Soft]
 Level structure      World stage                Rail    Geometry
   BSP name             Selected faces            Pull     Distance
     Clusters                                     Inset    Taper
     Instances                                    Bevel    Keep it
   Structure tags       Sealed                    More     Selection
                        Collision in step         Wrap     Surface
 Wrap (when open)
   Move  Turn  Size   Island  Pin  Unpin   Flat  Box  Cylinder  Lay flat
   Selected corners on the material picture
```

| Part of the pane | What it has | Action | API |
|---|---|---|---|
| Stage rail | the twelve [operations](#the-operations). One that cannot be done is grey, and its tooltip says why | `WholeAction::Try`, `Build` | `bsp.whole.build` |
| The operation in hand | its numbers; while it is tried, **Keep it** and **Put it back** | `BspAction::BuildTools`, `WholeAction::DragEnd` | `bsp.whole.build` |
| Selection | everything, nothing, the rest, more, less, joined, facing the same way | `WholeAction::Select` | `bsp.whole.select` |
| Move, turn and size | the three typed, done as one step | `WholeAction::Shape` | `bsp.whole.shape` |
| Shape the ground | raise, flatten, smooth, round off; how far a soft edit reaches | `WholeAction::Shape` | `bsp.whole.shape` |
| Surface | the selected faces' material, texture size and turn, and [painting](#retexture-and-paint). The row of four swatches starts with the selected material, followed by the most used materials. Hover for the full path. Each shows a ball in the level's light or the base texture (`looks.rs`). Water uses an icon because its reflections depend on the scene. | `MeshOp::SetMaterial`, `MeshOp::UvTransform` | `bsp.whole.op`, `bsp.whole.paint` |
| Level structure | structure, cluster or instance definition, with face counts and access to the raw tags | `WholeAction::Open`, `WholeSelect::Room`, `AreaAction::Edit` | `area.list`, `area.select`, `bsp.whole.select {room}` |
| Room | include placed pieces, keep collision in step and choose what the stage shows | `WholeAction::Open`, `BspAction::KeepCollision`, `CollisionView`, `RebuildCollision` | `bsp.whole.open`, `area.mode`, `bsp.mesh.rebuild_collision` |
| Pieces | take the rest of a piece, move it, copy it, make it a placed piece, set placed pieces into their rooms, as a save does ([bsp-surgery.md](bsp-surgery.md)) | `BspAction::Surgery` | `bsp.mesh.snip`, `bsp.mesh.transform`, `bsp.mesh.settle` |
| Limits and saving | sealed or not, whether collision follows the edit, how full the level is, why a room would be refused, where the edits have got to in the paired game, **Save the geometry** | `BspAction::Save` | `bsp.whole.check`, `bsp.mesh.save` |

- **More tools** (… on **Limits**) opens selection, transforms, ground,
  pieces, room settings and paint. **Pieces** on the toolbar puts the
  cutting controls first.
- **Why the game would refuse it** stands in the picture beside what it is
  about: the opened edges, and the middle of each room or placed piece a
  save would refuse (`viewport/bsp_build.rs`, `draw_notes`). The status bar
  has it too, and a press there goes to Limits.
- `Now::read` checks the level once per revision and when write permission
  changes. During a drag it checks for opened edges each time the pointer
  stops, so a cut that opens the level says so before it is kept
  (`GeometrySession::opened_edges`).
- With the whole level open, Undo, Redo and their history lists use the
  geometry session's steps while it has one to take
  (`App::geometry_takes_undo`), then the map's.
- **Light** the edits left behind is said only for a custom map
  ([light-bake-background.md](light-bake-background.md#which-maps-bake)):
  a disc map keeps the light it shipped with.
- Another tool puts it away. What was changed stays changed, and saves.
  Undo has it still, in the order things were done to the level
  (`App::mesh_away`); what was only selected takes no press.

### Working on a part

**Level structure** groups rows by BSP on desktop and in the browser
(`ui/areas/cells.rs`). A click frames a cluster and selects its faces in
the open structure. Double-click, Return or the edit icon focuses the
part on the stage. An instance definition is shared by its placements.
**Open the whole level** returns to work across rooms. The disclosure
**Structure tags** opens Tag data. Raw Halo 1 lists its tags and counts
read-only.

The focused part has the same selection switch, handles, operation rail,
selection commands and transform fields. **More mesh tools** includes
merge, duplicate, dissolve, triangulation, quads, normals, Retopo and
Simplify. The last adjustable operation has its own property rows.
**Show** controls wire and normals. Sculpt works on a cluster. The
**Sculpt brush** band, collision box and Save are in Geometry
(`ui/modeling.rs`, `ui/modeling/tools.rs`). Hover or focus Add to preview
the box. **Checks** opens below the picture with the part's mesh checks
and any receipt from the paired game.

**Wrap** opens a resizable sheet beneath the stage (`ui/uv.rs`).
It follows the selection across rooms. A single material shows its
picture. A mixed selection keeps the corners editable without choosing
a picture for them. The sheet uses the model's pixel coordinates, zoom,
pan, selection outlines and pins. Drag to move, turn or size unpinned
corners. Island extends the pick. Pin, Unpin, the flat, box and cylinder
projections and Lay flat edit the same mesh session. A drag commits one
step on release. Escape discards its preview.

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
| Level structure and Geometry | the row tooltip explains what editing changes and the stage names the kind of the focused part |

The **Shows** row in Geometry chooses the collision view. It switches the
Layers list's own rows, so the two never disagree
(`App::set_collision_view`, `App::collision_view`):

| View | Structure | Level collision, Instance collision |
|---|---|---|
| Off (eye) | shown | hidden |
| Over (two squares) | shown | shown, over the render mesh |
| Alone (brackets) | hidden | shown |

A solid that is added shows in it at once, before it is saved
(`App::show_added_collision`).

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
tool says "Needs rebake: N faces" with **Go to Bake**, which takes the World's
Light tool on its baked light ([light-lens.md](light-lens.md#bake)).

### Saving

| Map's home | Save does |
|---|---|
| A file Save As wrote (`doc.save_as`; Export map writes a copy and leaves Save where it was) | `Action::Save`, the whole map |
| A map package | `Action::Save` into it. One New map made keeps what Fill and Bridge made for its next build too ([whole-levels.md](whole-levels.md#joining-by-hand)) |
| The disc (edit target) | a `map-patch` item in the edit target (else `scratch`) |

For the edit target, `geometry_map` writes the geometry changes alone
over the disc map, `content::patch::diff` makes the PPF or BPS against
the disc bytes. One that gives the disc's own geometry is made a BPS that
copies it from the player's map
([modeling-targets.md](../../tools/mesh-edit/modeling-targets.md), "The
disc's shape in a save"). It is marked when it gives some even so, and
always with the level's collision compiled again
([built from your disc](structure-pack.md#built-from-your-disc)),
and `put_map_patch` (a render model's save too, over
the same geometry changes) writes `maps/<map>/geometry.bps` and
`maps/<map>/geometry.base.toml` (`map`, `sha256`, `title`) and keeps the
map's one item. The map's other edits stay the
package's edit lines. File > Save on an edit target also saves the
geometry this way. While **Allow unverified geometry writes** is off, Save
writes the rest and says the geometry waits for it; the level stays
unsaved.

A level opens with the geometry a package keeps of it
(`App::kept_geometry` in `crates/apps/studio/src/app/kept_geometry.rs`). The
package a save goes to comes first, then the others that are on, the last
in load order before the rest; one is shown, and the Log names the others.
The worker that reads the level checks the map's SHA-256 against
`geometry.base.toml` and lays the patch over the map in memory
(`save::carry::lay_patch`), so the disc is not written.

| The map | What opens |
|---|---|
| the disc's, as the patch names it | the saved shape. It is no unsaved edit. A save makes a patch from the disc's map again, with the earlier edits in it |
| one with the patch in it (a built or exported copy) | the map as it is, with "this copy of the map has it already" in the Log |
| another copy | the map as it is, and why in the Log |
| a map package, or a new map | the package's own map: nothing is laid over it |

**Open the disc's own shape** in the Geometry pane opens the level without
it (`Action::OpenOwnShape`); the package keeps the patch. A game Studio
starts plays the level as it is shown, from the play copy. The laid shape
is not among the edits sent to a running game, which shows it once it is
started again.

In a browser the disc's worker makes the patch and Unsorted keeps it
([web-editor.md](../studio-web/web-editor.md#saving)). How much of a
level opens there, and what is left out, is in
[viewport-desk.md](../studio-web/viewport-desk.md#geometry-in-a-page).

## Which BSP a placement uses

Offsets are within one scenario row. See `map::scenario_layout`,
`scenario_core::encounters`, `content::level_doc::encounters` and
`native_render::level_world::clusters::in_bsp`.

| Placement | Field | Game use | Studio write |
|---|---|---|---|
| Squad | Initial zone +0x38 | Names a zone, no independent BSP | Keeps a matching zone or chooses the nearest in the structure, -1 if absent. A squad with members and no zone keeps none when they move |
| AI starting location | Position +4, reference frame +0x10 | Spawns relative to the frame or in world space | Copies the last start or uses frame -1, sets position and facing |
| Zone | Manual BSP +0x24 | Fixes the zone to a structure, -1 leaves it open | Uses current for an empty new zone, follows its positions when they agree |
| Area | Parent zone, mean +0x24 | Groups firing positions in the zone | Recomputes mean and range |
| Firing position | Frame +0xc, cluster +0x12, sector +0x14 | Cluster and pathfinding belong to the zone's structure | Writes the leaf cluster and binds only a sector in the same structure |
| Placed object | Origin +0x2c, policy +0x30, mask +0x26 | Policy 0 uses origin (-1 allows all), 1 allows all, 2 uses mask | Sets default origin on add and move, preserves all-structure objects and manual policies |
| Light fixture | Same header | Can light across structures | Origin -1 |
| Player start | BSP +0x12 | Structure of the start | Sets the resolved structure on add and move |
| Trigger, decal, netgame flag and item spawner | World position or volume | No placement BSP in the editor layout | Writes geometry, leaves switch links separate |
| Flock | Structure index | Places the flock in that structure | Resolves at creation, defaults to 0 |

## The rendered BSP

On a level with several structures, **Shift+L** or the name in the
World bar opens the BSP picker. The World keeps the current structure
in colour and fades the others to grey at a third of their brightness.
**Only this BSP** in Level hides the others and filters placements,
triggers in world space, squads and the structure tree. **Here** marks
squads in this structure. A single structure and play keep their usual
picture.

The plan at the left looks north (+Y) up. It fits the current BSP and
the floors touching or overlapping it. Scroll to zoom at the pointer,
drag to pan and double-click empty space to fit the whole level. The
camera arrow appears only inside the frame. The current structure has
a thin blue outer edge. Other structures keep their colours at lower
brightness. Names sit beside the visible floors and match the rows and
the World bar. A dot marks the current structure in the list. **Follow me**
stays above the list as it scrolls.

Hover a row or use the arrow keys to frame its BSP. Each row shows a
wide crop of its own layer. Hover either side to preview the structure
on both sides and outline its visible surfaces in the World. Click a
name or floor to enter at a standing point and hold there. Repeat a
click on overlapping floors to cycle the structures at that point.
Enter picks and Escape cancels the preview. Hover a squad or a structure
warning in Problems for a larger crop.

`level_view::atlas::Atlas` fits the pathfinding floors, using visible
collision or opaque mesh faces where a structure lacks sectors. It
rejects large closing faces and detached roofs. Each floor has its own
hit mask and height field. A player start, squad start or the largest
floor gives the standing eye. Horizontal rays find an open view along
the ground. The first picture cuts walls at 0.6 world units above the
local floor, including on slopes. The browser keeps this wall plan.

Native Studio prepares the plan, neighbouring views and textured layers
on a worker for the open level, once for each World it opens
(`play/level_view/bsp_cache.rs`, `Cache`). It waits for the level's
collision, which arrives after the level. `atlas::Survey::of` takes the
level's triangles, collision and pathfinding in common with the session
(`Session::share_level`) and copies none of them. The worker reads them
(`Survey::build`), gathers the walls of one structure at a time and lets
go of the level when the plan is made. Solids that a geometry edit adds
to the collision show after that. Leaving the level stops the worker at
the next polygon or picture. Each BSP fills a separate 720 × 720
texture for the 360-point panel at 2× scale. The picker places these
layers in the current view without redrawing the geometry.
`level_view::atlas_picture::Renderer` projects the BSP's opaque triangles
and clips above the local walking height. It filters the level's base
maps between mip levels and lights them evenly so materials stay
readable in shadow. It needs neither a live World frame nor an open menu.
`play/level_view/bsp_cache.rs` keeps complete layers under
`studio/bsp-pictures/v3/<map SHA-256>/` in the local cache. The layer
contains no labels, selection or camera. Packages carry no pictures.
A failure leaves the wall plan in place with a warning and a log entry.
`Plans` in the same file draws the disc's levels before one is opened
([home.md](home.md#in-the-background)).

**Follow me** is on by default. It gives priority
to the playing game, the shot at the playhead, the latest selection and
finally the camera. Moving the camera releases a selection's hold. A
manual pick lasts until Follow me resumes. Play always owns the game.

`LevelCollision::locate` walks each structure's collision tree to its
leaf and cluster. At overlaps the nearest floor below wins, then the
current structure. Outside all leaves it tries every structure's floor.
The camera keeps a 0.1 unit margin at seams. Bounds are for framing.

`Play::pump_rendered_bsp` sends `sim.bsp.switch {bsp, queue: true}`
only to a held game. While editing a multi-structure level, Studio
keeps the renderer's picture even when the game confirms the switch. After a
refusal or 60 seconds without confirmation, **Try again** retries the
current target. Only one request goes out at a time.

`area.rendered` separates Studio's `current` from the game's `rendered`.
`area.render` accepts a name or index in `bsp`, or `follow: true`.
`area.rendered` includes each row's `picture` and overhead `map` state
(`plan`, `ready` or `failed`) and `picture_error` when a draw fails.
`area.map {"out":"…/plan.png"}` writes the 720 × 720 picture with the
camera and preview outside Git. The menu adds the clickable names.
**Draw BSP switch volume** in Level structure still takes the Volume
tool. Draw the trigger, then set **Change structure here** in Properties.

### Problems

Check again in Problems lists misplaced default-policy objects, fixed
zones and squads assigned to a zone in another structure. A squad's only
structure record is its initial zone, so there is one squad check.
A row requires a unique leaf for every point, agreement across all
members and no relative reference frame. Unchanged source assignments,
manual object masks and all-structure objects are left alone.

**Fix** and **Fix all** change the references in one undo step. A zone
repair also rebinds its clusters and sectors. A squad takes a matching
zone or drops the wrong initial zone if there is no match. Its orders
stay intact. The ignored `headless::bsp_disc` tests count raw mismatches
and source exclusions per campaign level.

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

The Structure tab (`ui/bsp_summary.rs`) puts its actions above the
cluster count, instanced geometry, faces and bounds. **Frame level**
fits the whole level in the World. **Edit geometry** opens the structure
whose full path matches in the open level. If the path has no unique
match, **Show level structures** opens Geometry to choose one. If all
clusters live in `shared.map` or another map's cache, **Show in Geometry**
opens the structure for inspection.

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
| Left drag | by the bar's tool: **Box** (Shift+B), **Lasso** or **Paint** (C, a circle that follows the pointer on the surface); Shift adds, Ctrl takes away. Box and lasso take only what faces the eye |
| 1, 2, 3, 4 | vertex, edge, face, a whole piece |
| A, Alt+A, Ctrl+I, L, Ctrl+=, Ctrl+- | all, none, invert, linked, grow, shrink (over seams) |
| G, R, S | a live drag about the whole selection's centre: X, Y, Z keep it to an axis (Shift: the plane without it), a typed number sets it, Enter or a click keeps it, Esc or a right click takes it back |
| O | proportional editing; during a drag the wheel (or Page Up, Page Down) grows and shrinks its radius, drawn as a circle round the pivot |
| E, I, B, K | try Pull out, Inset, Round or Cut (through the edge under the pointer). The number follows the pointer or is typed (a cut's in hundredths). X, Y and Z set the direction or plane. In Pull, the arrows do the same, and choosing the same direction again goes straight out. Return or a click away from the arrows keeps the edit. Esc or right click puts it back (`viewport/bsp_build.rs`). |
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
top of a plateau: click one face of it, **Facing the same way** (the
joined faces within 30 degrees), O, G, Z, and drag; the wheel sets how far
down the sides the bend reaches.

### Reaching the paired game

The pane says how far the edits have reached the paired game, whose
picture the World is: the furthest-behind state of the open areas, with
what to do while some of it waits (no game, View mode, a grown portal
block, after reload, a conflict;
[modeling.md](../../tools/mesh-edit/modeling.md), "In the World").

### Retexture and paint

In **Surface**, **Browse** on the Material row searches the level's
materials. **Open** adds the shader's tab beside the World. **Clear**
leaves the selected faces with no material. Browse and Clear each take
one Undo step. With the field focused, use Return to browse, Cmd+Return
to open and Delete to clear.

**Sounds like** picks the physical material when the selected faces
meet collision that uses one material slot. Every face using that
slot shares the edit.
**Ambience** in **Room** picks or clears the background sound index of
the selected room. Both write the level's tag fields and take one step
on the Geometry undo timeline. Walking uses the collision slope and
pathfinding. Reassigning faces and changing their climb flags require a
room or collision edit that follows the render faces through rebuilds.

In **Pieces**, choose a **Pivot** before turning a cut. The World shows
the offset along the dashed line from the cut to its placement. Pick a
placed piece to copy it as a linked placement. See
[Cutting and moving pieces](bsp-surgery.md) for the controls and save behaviour.

The BSP's materials are read when it opens: element 0x20 bytes at
`sbsp +0xa4`, the shader's id at `+0xc`, and each shader's base map
(`native_render::load::base_map`). Retexturing is `MeshOp::SetMaterial`
with an index of that list, one undo step of the map. A shader the list
lacks is added to the structure's materials block (`App::add_slot`) in the same call, by `bsp.whole.op` `set_material` with `shader`, and by a drop on the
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
its slot is one more element of the materials block. A list that fills the room
its map gave it has no more there, so the shader is kept with the geometry
(`GeometrySession::add_material`) and goes on the list when the geometry is
saved (`geometry_edit::material_list`). The longer list stays inside the
structure, where the game and every reader look for it: it takes the old place
of one of the level collision's blocks, which is written again in the ordinary
metadata, as a block of collision that grew is. Only what a face wears is
added, and every material keeps its number. A running game shows it once it
reads the level again. A save with no such place is refused, saying how many
materials the level lists. The check says the refusal the apply would meet
(`App::slot_refusal`). A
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
| Cut (Ctrl+R) | from the edge under the pointer on through each face it comes to: round the ring where the faces are four-sided, else a plane across the edge, as on the triangles of a disc level. The plane goes on over a seam into the area next door | loops, where one sits along the edge |
| Divide | edges | cuts |
| Slice | faces | the plane, which half stays, capped or open |
| Bridge, Fill (F) | two openings of one area, joined by four-sided faces, or by triangles where one has more corners than the other; the edges round one or more openings. Edges beside them that are selected too are passed over | |
| Mirror | the selection, or a copy of it | the plane |
| Copy half | the half in front of the plane, in place of the other | the plane |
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
- **Pieces.** `WholeAction::PickPiece` takes every face joined to the one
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
| Select | all, none, invert, grow and shrink one ring over seams, linked, one room, by normal (faces within an angle of a direction, or of the selection's mean normal; `linked` keeps those joined to the selection), sphere (a paint dab), world box, screen box or lasso |
| Op, key | any `MeshOp` on every cluster that has a selection, as one step; a transform without a pivot turns about the whole selection's centre |
| Soft, transform | the selection moved, turned or scaled, and every vertex within `radius` following by the falloff (`smooth`, `linear`, `sphere`, `constant`), as Blender's proportional edit |
| Raise | soft along the selection's mean normal |
| Flatten | the selection laid on one plane through its centre, facing as its faces do; level when no face is selected |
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
| `bsp.whole.select` | `all, none, invert, linked, grow, shrink, room, normal, sphere, box` or `screen` | selection, one step |
| `bsp.whole.op` | `op` or `ops`, `merge?`; `set_material` by `material` or `shader` (a shader the BSP lacks gains a slot) | one step on every selected cluster |
| `bsp.whole.key` | `key, origin?, dir?` | a command of the keymap |
| `bsp.whole.build` | `op`, its numbers, `try?`, `origin?, dir?` | an operation of the Geometry tool, or one frame of a try |
| `bsp.whole.check` | | whether the game takes the level: open edges, limits, refusals |
| `bsp.whole.shape` | `kind` (soft, raise, flatten, smooth, round_off, dab, transform), `radius?, falloff?, ...` | the surface-reading edits |
| `bsp.whole.drag` | as `shape` | one frame of a live drag |
| `bsp.whole.drag_end` | `cancel?` | keep the drag or the try (level rebuilt) or take it back |
| `bsp.whole.materials` | | the shaders, their base maps, faces each, the selection's |
| `bsp.whole.paint` | `origin, dir`, `end`, or both for one dab; `size?, color?, opacity?, hardness?` | paint the base map under the ray |

Undo and save are `bsp.mesh.undo` and `bsp.mesh.save`; a painted bitmap
is saved by `bitmap.save`. Lightmaps: an edited face is counted in
`lightmap_stale` (**Needs rebake**); the bake runs in the Light
tool. Tests: `api/tests/bsp_whole_tests.rs`,
`geometry-edit/src/whole_tests.rs`, `session_tests.rs`,
`bsp_step_tests.rs`. Plan and what is not built:
[notes/2026-12-07-whole-bsp-editing.md](notes/2026-12-07-whole-bsp-editing.md).

## Rules and limits

- Instanced geometry in step is refused (`INSTANCE_REFUSAL`): its own
  collision is not rebuilt. Turn Keep collision in step off to edit it.
- An edit the collision compiler or a portal refuses (deleting the floor
  under a portal, a merge that opens it) is REFUSED with the reason, and the
  level and the selection stay as they were.
- The tool closes with its level. With none open every call says so.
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
