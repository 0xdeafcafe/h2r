# The texture camera

A cinematic's video screen (Delta Halo's radio and bridge screens) shows a second camera's view. Retail's `0x00025820` draws that view before each game record and copies it into render target `0x12`; the screen's layer-3 pass samples the target as engine texture 18.

Status: built. Not checked on a running cinematic (no game run in the lane that wrote it).

## The flow

```mermaid
flowchart LR
    S["script: texture_camera_set_object_marker<br/>0x00025600 -> block 0x004b9970"] --> W["wanted<br/>0x000256f0 gate"]
    W --> F["frame: marker 0x000b8d30,<br/>else object's first node"]
    F --> R["build_record<br/>copy at 0x0055eed8"]
    R --> V["game_view (key: VIEW_BIT, player -1)"]
    V --> C["Host::take_scene:<br/>Copy SceneColour -> Game(0x12), Clear"]
    C --> M["main game view"]
    C -. samples .-> O["layer 3 screen pass:<br/>engine texture 18"]
```

| Step | Retail | Here |
|---|---|---|
| Request | block `0x004b9970`: object (`+0`, -1 none), marker id `[0x004b9994]`, field of view degrees `[0x004b9998]`; `0x00025600` fills it | `game::texture_camera::wanted`: a scenario, an object set and alive, a model word at body `+0xac` not -1 |
| Camera frame | `0x000256f0`: `0x000b8d30(object, marker, 2)` first frame at out `+0x38`; none found, `0x000b8c00`'s first node; none either, `0x000255e0` switches the camera off | `texture_camera::frame` (a guest call for the marker, `read_object` for the node) |
| Record | `0x00025820` copies the game record to `0x0055eed8` once (bit 0 of `[0x0055eff0]`), then sets player -1, camera position `+0xc`, forward `+0x18`, up `+0x24`, field of view `+0x34` (degrees times `[0x0045dc54]`, kept when 0) and the camera into `+0x80` | `texture_camera::build_record` |
| View | `0x0002b790(record, 1)` | `one_frame::game_view(.., texture = true)`: the game record's own steps (environment, scene, HUD and UI widgets); `open_view` gives the view index `VIEW_BIT` (`0x80`) so `frame_graph::Cameras` (keyed by index) keeps it apart from the record it copies. The guest's `VIEW_INDEX` stays the record's; what files into the open view by it (late layers, post effects, stages in a slot) reads it through `texture_camera::scene_view`, which adds `VIEW_BIT` while the view draws |
| Copy | unless `[0x005093fc]`: `0x00025960` picks target `0x14` or `0x12`, `0x000352e0(target, 1)` | `Host::take_scene` (`native_targets_glue`): `FrameOp::Copy { SceneColour, Game(0x12) }`, then a `FrameOp::Clear` with `FRAME_CLEAR` so the main view opens on a fresh frame (retail's view begin clears) |
| Exit | camera cleared unless `[[0x00510c50] + 5]` | `texture_camera::end` |

The frame graph opens a frame with one clear, so the copy op is followed by a clear op; the first-person and sorted stages of the camera view run before it.

## The screen

Engine texture 18 is `0x000198bf`: target `0x00025960` finds live while `[0x00485607]` is clear, else the rasterizer default. Object passes bind target `0x12` for it (`object_program::CAMERA_TEXTURE`, `CAMERA_TARGET`, `object_look_stages_with`), read in texels of `CAMERA_SIZE` (640 by 480) as the texture accumulation target is:

| Piece | Where |
|---|---|
| Pass flag | `ObjectPass::camera`, `PlannedDraw::camera` |
| Bind | `LitObjects::draws_with_view`'s `camera` view; `ObjectsPass::samples` names `Game(0x12)` after the accumulation target |
| Allowed in | layer 3 only (`EngineStages::camera`); layers 18, 21 and the ocean refuse it by name |

A Halo 3 object's screen has no layer 3. `h3_render::objects::ObjectStage::filmed` names the same target in `Stage::samples`, and the stage's draws bind it in the maps the material says ([material-inputs.md](../../../games/h3/material-inputs.md#screens)). `native_objects_glue::frame::screens_are_on` asks `one_frame::texture_camera_live` once a view. The screens keep the last picture for two frames without one, since a frame that ran no tick has no camera outside a cinematic, and they show none in the camera's own view.

BSP passes sampling 18 (`look::look_with_engine`, `world_accumulation`) and engine texture 27 still bind the rasterizer default.

## Not built

- With no camera drawn this frame the screen samples target `0x12` as it is (cleared black, or the last frame's picture), where retail binds the rasterizer default. `one_frame::texture_camera_live` says whether this frame has a picture; only a Halo 3 screen's draw asks.
- The copy's four-stage filter (`0x000352e0`'s flag): the copy is a plain texture copy.
- Target `0x14` (`[0x004b57c0]`): no code makes it.
- The frame tail's freeze frame also uses `0x12` (`frame_tail`); it is an overlay hold here and does not touch the graph's target.
