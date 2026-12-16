# The model editor

Status: Partly built. One render model section at a time; Textured shades each face with its material's diffuse picture only; the game has not loaded a saved patch yet.
Code: `crates/apps/studio/src/ui/model_edit.rs` (`page`, `sync`), `crates/apps/studio/src/app/model_edit.rs` (`App::find_model`, `App::model_section`, `App::save_mesh_edits`), `crates/apps/studio/src/app/package_doc.rs` (`put_map_patch`), `crates/apps/studio/src/api/geometry/model_edit.rs` (`mesh.open`, `mesh.op`, `mesh.stats`, `mesh.save`, `mesh.select`), `crates/tools/mesh-edit/src/modal.rs` (`Modal`), `crates/tools/mesh-edit/src/inspect.rs` (`Mesh::stats`, `Mesh::ids_in_box`).
Tests: `crates/apps/studio/src/api/tests/model_edit_tests.rs`, the unit tests in `crates/tools/mesh-edit/src/{modal,inspect}.rs`.
Switch: none. The save obeys Edit's **Allow unverified geometry writes**.

The model editor edits a render model (`mode`) of the open map face by face, with Blender's selection, keys and modal G, R and S. It is a page of the strip ([frame.md](frame.md#tool-pages)) over the Modeling tool's session ([modeling.md](../../tools/mesh-edit/modeling.md)): the section opens in edit mode, every edit is a `MeshOp` applied as one undo step of the map document, and the bytes saved are the ones the map's own save writes for that section. Save puts those bytes in the edit target as a `map-patch` item. An edit the format cannot hold yet is refused at save with the reason; nothing is written.

## Layout

The mesh is the page; the tools sit round it
([design-standards.md](design-standards.md#custom-editors)).

```
┌ Model editor: masterchief ──────────────────────────────────────────────┐
│ [•|/|▣] │ [■|▧|▨] │ (⌖)(↶)(↷)(💾) │ [👁 Visual]   1,204 verts · 2,380 faces │
│┌────┐┌─────────────────────────────────────────────────────────────────┐│
││✥ ⟳ ││ Extrude 0.750                                                   ││
││⤢   ││ Drag right for more, click or Enter to apply ...                ││
││────││                                                                 ││
││↥ ◰ ││                        the section                              ││
││◣ ┃ ││                                                                 ││
││▦   ││                                                                 ││
││────││  ┌ ◣ Bevel ──────────────┐                                      ││
││→← ⊙││  │ [Width ▓▓▓░░░░░░░]    │      Click to select · drag a box …  ││
││ …  ││  └───────────────────────┘                                      ││
│└────┘└─────────────────────────────────────────────────────────────────┘│
└──────────────────────────────────────────────────────────────────────────┘
```

| Part | What it is | Code (`ui/model_edit.rs`) |
|---|---|---|
| Header | Select mode and shading as icon switches; frame, undo, redo and save as icons, greyed with the reason; the geometry's kind; the counts, faint, at the end | `header` |
| Rail | Every tool as an icon, two across, group under group: transform, build, join, remove, faces, clean up | `rail`, `rail_command` |
| Canvas | The section, the selection in its kind's colour, the edge under the pointer in edge mode, the box being dragged | `draw` |
| Last operation | A card at the canvas's lower left with the operation's values as bars, dials, toggles and segments | `controls::last_op`, `tools::last_op_body` |
| Following the pointer | After a key the operation's value follows the pointer: the line and the value show at the top left | `adjusting`, `adjust_label` |
| Empty states | A section with no faces says so in the middle; with nothing selected the foot says how to select | `draw` |

## How it works

```
mesh.open {tag} / Edit mode on a model section
        |
        v
GeometrySession (geometry_edit): the section as a mesh_edit::Mesh
        |                     ^
        | one MeshOp a step   | ModelAction::Apply (page keys, panel, mesh.op, mesh.select)
        v                     |
Model editor page (ui/model_edit.rs): orbit camera, solid | wire | textured,
selection overlay, modal G R S preview
        |
        v  Save to package / mesh.save
App::geometry_changes -> fresh Scenario + set_geometry_changes -> edited_bytes
        -> BPS (disc map -> edited) -> package_doc::put_map_patch -> edit target
```

1. **Open.** `App::find_model` finds the `mode` by tag id, path or a unique part of the path in the open map's index. `App::model_section` lists its sections (`geometry_edit::list_model`) and picks one: the one asked for, else the one with the most triangles, the main region's highest level of detail. `ModelAction::Open` reads it as a mesh, coincident vertices welded.
2. **The page.** `ui::model_edit::page` draws the target in edit mode; a model section entering edit mode brings the page forward and edit mode ending closes it (`ui::model_edit::sync`). The faces are painted far to near with their outlines, so nearer faces hide the edges behind them. Solid shades each face by how squarely it faces the eye; Wire draws edges only; Textured maps each face's corner texture coordinates onto its material's diffuse picture (`ui::uv::picture`), and a face without one is shaded solid. The selection draws over everything by mode. The camera frames the section when it opens and on **Frame** or Home.
3. **Selecting.** A click picks the element under the pointer (`app::mesh_tool::click_ops`), a drag boxes (`box_ops`); Shift adds (a click toggles), Ctrl or Cmd takes a box away. L and Ctrl+L select linked, Ctrl+= and Ctrl+- grow and shrink, A, Alt+A and Ctrl+I select all, none and the inverse.
4. **Modal transforms.** G, R and S start a `mesh_edit::Modal` about the selection's centre. The pointer drives it in the view's plane (move), round the pivot (rotate) or toward and away from it (scale). X, Y and Z keep it to that axis, Shift with the key to the plane without it, the same key again frees it. A typed number sets the amount: units for move, degrees for rotate, a factor for scale. The selected vertices are drawn where it puts them. Enter or a left click applies it as one `MeshOp::Transform`; Esc or a right click drops it. After Shift+D (duplicate) a move starts at once, as in Blender.
5. **Ops.** The rest of the edit-mode keymap (`app::mesh_tool::KEYMAP`) applies its op with the values its tool last ended on: E extrude, X or Delete delete, M merge, Shift+N recalculate normals outward, Alt+N flip, I inset, Ctrl+B bevel, Ctrl+R loop cut (through the edge under the pointer), F fill, Ctrl+T triangulate. Tab leaves edit mode. The rail's icons apply the same ops.
6. **Following the pointer.** After a key, an op with a value to drag follows the pointer (`app::mesh_tool::adjusting`): an extrude's distance along its normal, an inset's thickness, a bevel's width, where a loop cut sits, a subdivide's cuts, a weld's distance. Moving right grows it (`adjust_drag`: world units at the selection's depth, the whole range over 240 points for a slide, one more every 24 points for a count), each change applied in the op's place (`ModelAction::RedoLast`). A click or Enter keeps it; Esc or a right click undoes it. Afterwards the card holds the same values.
7. **Counts.** The header shows `Mesh::stats` live: vertices, edges, faces, triangles (each n-gon is n - 2) and the selection by kind, then the write class. The Model tab draws the same mesh, unsaved ([model-tab.md](model-tab.md#unsaved-geometry)).
8. **Save.** **Save to package** and `mesh.save` run `App::save_mesh_edits`. It takes the session's writes as the map's save would (`App::geometry_changes`: sections re-encoded, bounds, raw blocks grown and appended), lays them alone on a fresh read of the disc map (`Scenario::read`, `set_geometry_changes`, `scenario_edit::package::edited_bytes`), so no other tool's edit rides along, and writes a BPS patch from the disc map to that. `put_map_patch` files the patch as `maps/<map>/geometry.bps` and its base file `maps/<map>/geometry.base.toml` (`map`, `sha256`, `title`) as one `map-patch` item, and the lock follows. A second save replaces the two files and keeps the item.

## Keys

The page has the keys while the pointer is over its canvas or a modal transform runs; the level viewport's edit-mode keys stand down then (`ui.rs`, `ModelEditor::has_keys`).

| Key | Does |
|---|---|
| 1, 2, 3 | vertex, edge, face mode |
| click, Shift+click, drag, Shift+drag, Ctrl+drag | select, toggle, box, add box, take box away |
| A, Alt+A, Ctrl+I | all, none, invert |
| L, Ctrl+L, Ctrl+=, Ctrl+- | linked, linked, grow, shrink |
| G, R, S, then X Y Z (Shift: plane), digits, Enter, Esc | modal move, rotate, scale |
| E, Shift+D | extrude, duplicate, then a modal move |
| X or Delete, M, Shift+N, Alt+N | delete, merge, recalculate normals, flip |
| Middle drag, Alt+left drag, Shift+middle drag, wheel, Home | orbit, orbit, pan, zoom, frame |
| Cmd/Ctrl+Z, Shift+Cmd/Ctrl+Z | undo, redo (the map document) |
| Tab | leave edit mode |

## Agent API

`api/geometry/model_edit.rs`, beside `geometry.*` ([agent-api-extensions.md](agent-api/agent-api-extensions.md), "Modeling").

| Method | Params | Answers |
|---|---|---|
| `mesh.open` | `tag` (id, path or a unique part: `warthog`), `section?` | `target`, `model`, `name`, `sections` (`target`, `index`, `vertices`, `triangles`, `local`, `open`), `stats` |
| `mesh.select` | `mode?` (vert, edge, face), then `ids` or `box` (`{min, max}` in world units) with `op` (set, add, remove, toggle), or `grow` (more, less, linked), or `all`, `none`, `invert` | `target`, `mode`, `selected`, `stats` |
| `mesh.op` | `op`: `move {by}`, `rotate {axis, degrees, pivot?}`, `scale {by, pivot?}`, `extrude {distance? \| offset?}`, `delete {what?}`, `merge {at?, cursor?}`, `flip`, `normals` | `target`, `class`, `moved`, `stats` |
| `mesh.stats` | `target?` | the counts, `mode`, `class`, `moved`, `save_refusal` |
| `mesh.save` | `package?` (default the edit target) | `package`, `map`, `item`, `patch`, `base`, `bytes`, `base_len`, `edited_len`, `changed` |

Each `mesh.select` and `mesh.op` call is one undo step (`doc.undo {doc: "map"}` takes it back). `mesh.save` answers `NO_DOCUMENT` with no map or nothing edited, saves to Unsorted (`scratch`) with no edit target, and answers `REFUSED` with the save's reason.

```sh
h2 studio mesh.open '{"tag":"warthog"}'
h2 studio mesh.select '{"mode":"face","box":{"min":[-1,-1,0.5],"max":[1,1,2]}}'
h2 studio mesh.op '{"op":"extrude","distance":0.25}'
h2 studio mesh.stats '{}'
h2 studio mesh.save '{}'
```

## Rules and limits

- One section is in edit mode at a time; the model's other sections are listed by `mesh.open` and opened by `section` (or the Modeling section's target picker). Other levels of detail keep their old geometry until **Use for lower LODs** ([modeling-targets.md](../../tools/mesh-edit/modeling-targets.md), "Render models").
- The save writes what the map's save writes and refuses what it refuses: a section in `shared.map` or another cache, a strip part of a sky model, a face in a new material, more than 65,535 vertices, a map that cannot take raw data, and any edit while **Allow unverified geometry writes** is off.
- The patch is of the open level only: the same model in another level is unchanged. It is refused for a map opened from a map package, whose edits save as that package's layer.
- The patch holds the geometry edits alone. Tag field edits stay lines in the edit target's patches, as the tag editor writes them.
- Skinning follows the kernel: copies and cuts copy or blend a vertex's nodes and weights; there is no weight painting.

## Not verified

- That the game serves the `map-patch` item's map package for the level and draws the edited model.
- A Warthog section's positions are drawn as the section stores them, in the bind pose; whether a rigid section stores them in its node's space and so draws away from the body is not checked.

## Related

- [modeling.md](../../tools/mesh-edit/modeling.md): the kernel, the ops, the level viewport's edit mode.
- [modeling-targets.md](../../tools/mesh-edit/modeling-targets.md): the `mode` section round trip and its write classes.
- [studio-redesign.md](studio-redesign.md), "Contents": the `map-patch` item.
- [design-standards.md](design-standards.md): the page's controls.
