# Editing a render model's mesh

Status: Partly built. One render model section at a time; the game has not loaded a saved patch yet.
Code: `crates/apps/studio/src/app/model_edit.rs` (`App::find_model`, `App::model_section`, `App::save_mesh_edits`), `crates/apps/studio/src/app/model_view/shape.rs` (`App::sync_shape`), `crates/apps/studio/src/app/package_doc/map_patch.rs` (`put_map_patch`), `crates/apps/studio/src/api/geometry/model_edit.rs` (`mesh.open`, `mesh.op`, `mesh.stats`, `mesh.save`, `mesh.select`), `crates/tools/mesh-edit/src/modal.rs` (`Modal`), `crates/tools/mesh-edit/src/inspect.rs` (`Mesh::stats`, `Mesh::ids_in_box`).
Tests: `crates/apps/studio/src/api/tests/model_edit_tests.rs`, the unit tests in `crates/tools/mesh-edit/src/{modal,inspect}.rs` and `app/model_view/shape.rs`.
Switch: none. The save obeys **Allow unverified geometry writes** in desktop Tools or browser Tools > Settings > General.

A render model (`mode`) of the open map is edited face by face on the Model screen's [Shape bench](design/model.md#shape), or over the agent API. Both work on the Modeling tool's session ([modeling.md](../../tools/mesh-edit/modeling.md)): the section opens in edit mode, every edit is a `MeshOp` applied as one undo step of the map document, and the bytes saved are the ones the map's own save writes for that section. Save puts those bytes in the edit target as a `map-patch` item. An edit the format cannot hold yet is refused at save with the reason; nothing is written.

## How it works

```
mesh.open {tag} / the Shape bench on a part
        |
        v
GeometrySession (geometry_edit): the section as a mesh_edit::Mesh
        |                     ^
        | one MeshOp a step   | ModelAction::Apply (the bench, mesh.op, mesh.select)
        v                     |
Model screen (ui/screens/model/shape): the model as the game draws it,
the part's mesh over it, its Wrap beside it
        |
        v  Save / mesh.save
App::geometry_changes -> fresh Scenario + set_geometry_changes -> edited_bytes
        -> BPS (disc map -> edited) -> package_doc::put_map_patch -> edit target
```

1. **Open.** `App::find_model` finds the `mode` by tag id, path or a unique part of the path in the open map's index. `App::model_section` lists its sections (`geometry_edit::list_model`) and picks one: the one asked for, else the one with the most triangles, the main region's highest level of detail. `ModelAction::Open` reads it as a mesh, coincident vertices welded. The bench opens the section that draws the picked version of the part from the distance in **Seen from**.
2. **Which is in front.** A model section that enters edit mode from anywhere else (`mesh.open`, the Modeling section) brings its model forward on the Shape bench, with that part picked. Edit mode ends when the bench is no longer shown; the edits stay (`App::sync_shape`).
3. **Moving.** A drag or G, R and S is a `mesh_edit::Modal` about the point in **Turn about**: in the view's plane, round it, or toward and away from it. X, Y and Z keep it to that axis, Shift with the key to the plane without it, the same key again frees it. A typed number sets the amount: units for move, degrees for rotate, a factor for scale. What it moves is drawn where it goes; the end applies one `MeshOp::Transform`.
4. **Operations.** Each has its numbers in Properties. They change what was just done, in its place (`ModelAction::RedoLast`), until something else is done; after that they are what the next one starts with. After its key an operation's first number follows the pointer until a click.
5. **Counts.** `Mesh::stats`: vertices, edges, faces, triangles (each n-gon is n - 2) and the selection by kind, then the write class. The picture draws the same mesh, unsaved ([model-tab.md](model-tab.md#unsaved-geometry)).
6. **Save.** Save and `mesh.save` take the session's writes as the map's save would (`App::geometry_changes`: sections re-encoded, bounds, raw blocks grown and appended). `App::save_mesh_edits` lays them alone on a fresh read of the disc map (`Scenario::read`, `set_geometry_changes`, `scenario_edit::package::edited_bytes`), so no other tool's edit rides along, and writes a BPS patch from the disc map to that. `put_map_patch` files the patch as `maps/<map>/geometry.bps` and its base file `maps/<map>/geometry.base.toml` (`map`, `sha256`, `title`) as one `map-patch` item, and the lock follows. A second save replaces the two files and keeps the item.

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

- One section is in edit mode at a time; the model's other sections are listed by `mesh.open` and opened by `section`, or by **Seen from** in the **Part** section on the Shape bench. The copies for further away keep their old geometry until **Further away** or **Make the plainer copies** on the bench ([modeling-targets.md](../../tools/mesh-edit/modeling-targets.md), "Render models").
- The save writes what the map's save writes and refuses what it refuses: a strip part of a sky model, a face in a new material, more than 65,535 vertices, a map that cannot take raw data, and any edit while **Allow unverified geometry writes** is off. A section in `shared.map` or another cache is saved as a copy of the level's own. The package has the game's shape in it then, as it has after an edit that reaches past the model's box, so it has the mark of what is [built from your disc](structure-pack.md#built-from-your-disc) and can't be shared. Studio reads the finished patch to tell, and the Log says what it found.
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
- [design/model.md](design/model.md): the Model screen.
