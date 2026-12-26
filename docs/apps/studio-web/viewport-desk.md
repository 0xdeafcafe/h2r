# The viewport without the native `App`

Status: Partly built. The steps marked built under "Order" are; the rest of the viewport's modules take `&App` or `&mut App`.
Code: `crates/apps/studio/src/viewport.rs` (`ViewportView::draw`), `crates/apps/studio/src/viewport/`, `crates/apps/studio/src/app.rs` (`App`, `Action`).
Switch: none.

`viewport.rs` and the modules under `viewport/` build only with Studio's `native` feature because they name `App`, which owns the running game, the sources, the jobs and every tool. This page lists the fields and calls of `App` they use outside tests, and the type and trait that stand in for it so the same modules build under `web`. It is step 3 of [studio-crates.md](studio-crates.md), "The viewport".

The rule: one copy of each tool. The viewport's code does not fork into a native and a browser version.

## Shape

One trait with a method for each call would have some 80 methods, nearly all with one body. Most calls are tool code that reads the level and its own state, so they move with the state. A trait covers only what differs between the two builds.

```mermaid
flowchart LR
  app["App (native)"] -->|"impl Stage"| stage["trait Stage"]
  shell["web::shell (browser)"] -->|"impl Stage"| stage
  stage -->|"desk()"| desk["Desk: the level, the tools' state, the log"]
  stage -->|"dispatch, drop_check"| own["each build's own"]
  stage -->|"live(): None in the browser"| live["the running game"]
  stage -->|"files()"| files["the open source's maps"]
  desk --> vp["the viewport's modules"]
```

| Type | What | Built by |
|---|---|---|
| `Desk<'a>` (built, `viewport/desk.rs`) | a `Copy` struct of shared borrows, one for each field below that is only read, under the field's own name | `App::desk(&self)` (`app/desk.rs`), and the browser shell from its own fields |
| `DeskMut<'a>` (built, `viewport/desk.rs`) | the same with `&'a mut` borrows of what the tools change; `read(&self) -> Desk<'_>` lends the shared one | `App::desk_mut(&mut self)` (`app/desk.rs`), and the browser shell |
| `Stage` | what each build does its own way | `App`, `web::shell` |
| `ToolStore` (built, `viewport/desk.rs`) | where a tool keeps its document: the package an edit goes to, the files beside the map | `HostStore` (`app/desk.rs`) over the packages and the data folder; in the browser, one that answers that there is nothing |
| `Sky` | the time of day, the sun and the clouds, which edit tags and the running game | the native environment; the browser has none |
| `Live` | the running game's picture and picks | `play::pair::Bridge`; the browser has none |
| `MapFiles` | other maps of the open source | the native source; the browser's sent files |

There are two because drawing starts from `&App` in many places (`world_marks::collect`, `PictureMarks::refresh`, `Placements::sync`, `draw_framed`), where a struct of `&mut` borrows cannot be made.

`DeskMut` keeps separate borrows, which accessors on a trait cannot: `&mut desk.path_tool` and `&desk.session` hold at once, as `&mut app.path_tool` and `&app.session` do. The lines that read or write `app.water.drag` stay as they are; only the parameter's type changes. A whole field that is copied or assigned takes a `*` (`*desk.lighting`). `App`'s fields stay where they are, so the panels in `ui/` do not change.

```rust
pub(crate) trait Stage {
    fn desk(&self) -> Desk<'_>;
    fn desk_mut(&mut self) -> DeskMut<'_>;
    /// Runs at once: a drag shows in the frame that made it.
    fn dispatch(&mut self, action: StageAction);
    /// The same, answering why it did nothing.
    fn perform(&mut self, action: StageAction) -> Result<(), Refused>;
    fn drop_check(&self, payload: &Payload, target: &Target) -> Result<String, String>;
    /// A placement's drag ended: the native build tells the running game.
    fn world_drag_ended(&mut self) {}
    /// The open camera track's drag ended: it is written and followed.
    fn camera_track_end_gesture(&mut self) {}
    /// The light `id`: its place in the level and its position.
    fn light(&mut self, _id: &str) -> Option<(usize, [f32; 3])> { None }
    fn move_light(&mut self, _id: &str, _to: [f32; 3]) -> Result<(), String> { Err("lights are not edited here".into()) }
    /// The sun, the clouds and the Lighting look the level draws with.
    fn inputs(&mut self, _now: Instant) -> Inputs { Inputs::default() }
    fn sky(&mut self) -> Option<&mut dyn Sky> { None }
    fn live(&mut self) -> Option<&mut dyn Live> { None }
    fn files(&self) -> Option<&dyn MapFiles> { None }
}
```

A function takes the least it needs:

| Takes | Which |
|---|---|
| `&Desk<'_>` | every `world`, `overlay`, `shown` and `sync` that only draws |
| `&mut DeskMut<'_>` | the tools' `input` that changes state and does not dispatch: `path_tool`, `water_tool`, `place_tools`, `blockout`, `bsp_area` |
| `&mut dyn Stage` | `ViewportView::draw`, the six files that dispatch (`viewport.rs`, `area.rs`, `bsp_whole.rs`, `cinematics.rs`, `encounters.rs`, `sculpt.rs`), `lighting.rs`, `camera_track.rs` and `world_pick.rs` |
| `&mut dyn Sky` | `daylight.rs` |

## Fields of the desk

"Written" marks a field the viewport assigns or borrows mutably itself; the calls below write more of them.

| Field | Used by (`viewport/`) | Written | Before it builds for wasm32 |
|---|---|---|---|
| `session` | most files | `camera_mut`, `select` | nothing: `scenario_edit::Session` does |
| `layers` | `viewport.rs`, `area`, `encounters`, `mirror`, `nav`, `path_tool`, `picture_marks`, `place_tools`, `placements`, `playtest`, `spots_overlay`, `tools`, `water_tool` | `set` | nothing: `Layers` is in `theme.rs` |
| `tool_options` | `viewport.rs`, `tools` | `pointer` | nothing: it is `viewport::placing`'s |
| `water` | `water_tool`, `bsp_area` | yes | host calls in `app/water.rs` |
| `path_tool` | `path_tool`, `bsp_area` | yes | host calls in `app/path_tool.rs` |
| `place_tools` | `place_tools`, `viewport.rs` | yes | nothing |
| `blockout`, `plan` | `blockout`, `bsp_area` | yes | `app/blockout.rs`, `blockout_plan.rs`, `plan_marks.rs`, `plan_draft.rs` name `crate::api` and read files |
| `modeling` | `viewport.rs`, `mesh_tool`, `bsp_whole`, `sculpt` | no | host calls in `app/modeling.rs` |
| `areas` | `viewport.rs`, `bsp_area`, `mesh_tool`, `tools`, `world_pick` | `hover` | nothing |
| `bsp` | `viewport.rs`, `bsp_whole` | `whole_tools` | `app/bsp_whole.rs` names `crate::api` |
| `surgery` | `mesh_tool` | no | nothing |
| `textures` (`fg`, `brush`, the painted pictures) | `bsp_whole`, `paint` | no | host calls in `app/textures.rs`; the paint state alone is enough |
| `lighting_tool` (`moving`, `selected`, `drag`, `said`) | `lighting` | `drag`, `said` | those four apart from `app/lighting.rs`, which edits tags and level patches |
| `lighting` | `level` | no | nothing: `scenario_edit::native_view::Lighting` |
| `encounters` | `viewport.rs`, `encounters` | no | nothing |
| `cinematics` | `viewport.rs`, `cinematics` | no | `app/cinematics.rs` names `crate::api` and `crate::play` |
| `game_setup` (`siege`, `firefight`) | `game_setup` | no | host calls in `app/game_setup.rs`, `crate::play` in `firefight.rs` |
| `forge_variants` | `tools`, and `ui::forge_palette::{armed, armed_block, place_at_hit}` | `armed` | `app/forge_variants.rs` names `crate::play` |
| `playtest`, `readiness` | `placements`, `playtest`, `readiness` | no | host calls in `app/playtest_static.rs` |
| `map_text` | `picture_marks`, `placements` | by `sync_map_text` | reads its file through `hostfs` |
| `tags` (`rev`, `map_palette`, `fx::level_decals`) | `decals`, `picture_marks`, `placements` | no | `app/tag_doc.rs` has host calls; the browser keeps its tags in `WebDoc` ("Open points") |
| `physics_lab` | `world_marks` | no | `app/physics_lab.rs` names `crate::play` |
| `filter`, `highlighted` | `gameplay`, `placements`, `viewport.rs` | no | nothing: std types |
| `fly_speed` | `viewport.rs` | through its setter's clamp | nothing |
| `frame` (`picture_aspect`, `gameplay`, the hill's facts) | `viewport.rs`, `placements` | `picture_aspect` | those apart from the native frame's state |
| `level_tab`, `browsing`, `forge_mode`, `loaded_map` (on `DeskMut`), `nav` (read through `location()`) | `bsp_area`, `daylight`, `decals`, `encounters`, `game_setup`, `lighting`, `placements`, `readiness`, `forge_palette::armed` | no | plain values filled when the desk is made; `NavHistory` is std types |
| `store` (`Box<dyn ToolStore>`) | the calls of `water`, `path_tool` and `blockout` below | no | the browser's own answers `None`: the document stays in memory |
| `log` | everything that calls `info` or `error` | through both | nothing: `app::log::Log`, on the host clock; the desk's maker sets its `front` tab |

"Host calls" are `std::fs`, `std::thread`, `std::time` and the like; [studio-crates.md](studio-crates.md) says what replaces each.

## Calls that move to `impl DeskMut`

Followed through the `App` methods they call, these reach only the desk's fields. They move whole, with those helpers: one that only reads goes to `impl Desk`, the rest to `impl DeskMut`. Callers outside the viewport write `app.desk_mut().water_set(..)`.

| From (`app/`) | Calls |
|---|---|
| `app.rs` | `info`, `error`, `fly_speed`, `set_fly_speed` |
| `water.rs` (built) | all but `water_target` and `water_off`. What needs the tool's state alone is on `Water`: `style_of`, `selected_key`, `select_placed`, `deselect`. `App` keeps `water_take_state` and `water_select_builtin` for `play::water` |
| `path_tool.rs` (built) | all but the save's (`paths_now`, `paths_saved`, `paths_landed`, `paths_unsaved`, `paths_file_in`) and `path_bake`. On `PathTool`: `touch`, `cancel_drag`, `push_point`, `set_closed`, `remove_point` |
| `place_tools.rs` (built) | `scatter_preview`; on `Desk`, `scatter_points` and `launcher_plan`; on `ScatterTool`, `preview_made`. The writes stay on `App` |
| `blockout.rs`, `blockout_tools.rs` (built) | none: each needs the mode's state alone, so it is on `Blockout`: `edit`, `place`, `group`, `move_by`, `picked`, `apply_brush`, `remove_selected`, `turn_off`. Turning the mode on (`blockout_set_mode`) stays on `App` |
| `plan_marks.rs`, `plan_draft.rs` (built) | `plan_gesture`, `plan_gesture_shown`, `plan_draw_rect`, `plan_draw_path`, `plan_draw_point`, `plan_drop_handle`, `plan_end_path`. On `Plans`: `draft`, `draft_of`, `draft_index`, `draft_set`, `draft_step`, `mark` |
| `bsp_areas.rs`, `geometry_kind.rs` (built) | on `Desk`, `geometry_kind`. What needs the picker's state and the open level is on `BspAreas` and takes the `Session`: `groups`, `geoms`, `hover_at` |
| `bsp_surgery.rs` (built) | none: `seal_status` is on `Modeling` |
| `bsp_whole.rs` (built) | none: `whole_targets`, `whole_meshes`, `whole_frame` and `whole_hit` only read, so they are on `Desk` |
| `encounters.rs` (built) | none: `encounters_open`, `encounter_selected` and `encounter_findings_current` only read, so they are on `Desk`; on `EncountersTool`, `in_gesture`. The document is `session.encounters()` |
| `cinematics.rs`, `cinematics/authored.rs` (built) | none: on `CinematicsTool`, `shown_authored`, `author_dragging` and `in_gesture` |
| `assets/camera_track.rs` | `camera_track_opened`, `camera_track_gesture` (their state is a thread local, not a field) |
| `game_setup/siege.rs`, `game_setup/firefight.rs` (built) | none: `siege::position` and `firefight::places` take the `Session` |
| `frame/gameplay.rs` | `record_gameplay_frame`, `record_hill_look`, `record_hill_vertices` |

Three groups reach past the level to where their document is kept. `ToolStore` answers what the desk cannot hold:

| Group | Reads through `App` |
|---|---|
| `water` | `loaded_map` (a field); `ToolStore::{package, read_water, write_water}` |
| `path_tool` | `forge_mode` for its refusal (a field); `ToolStore::read_paths`. The recipe file's place comes from the `Session` |
| `blockout` | `ToolStore::{write_blockout, read_file, put_file}`: the document, and the files a step writes with it (a plan's receipt, a look). Each call of `Blockout` that makes a step takes the store: `App::tool_store` natively, `desk.store` in the viewport |

No viewport code turns block-out mode on, so `opened_package`, `api::blockout_load` and `api::blockout_default_gauges` stay behind `App::blockout_set_mode`.

Free functions that take the whole `App` change their parameter the same way:

| Function | Takes |
|---|---|
| `app::sky_pick::{has_clouds, lights}`, `app::clouds::{sync, cover, set_cover}`, `app::environment::{ensure, tag_sun, speeds, scripted_by, set_hour, set_kind, set_sun, reset_sun, set_playing, set_speed}` | methods of `Sky`, with its state (`EnvState`): they read the scripts, the tags, the packages and the running game's dials |
| `app::clouds::open_editor` | `Sky`: no `Action` opens it |
| `app::camera_keys::CameraKeys` (`drag`, `dragging`, `end`) | `&mut dyn Stage` |
| `app::lighting::{find, edit}` | `Stage::light`, `Stage::move_light` |
| `ui::forge_palette::{armed, armed_block, place_at_hit}` | `Desk`, and `DeskMut` for `place_at_hit` |
| `ui::path_tool::{panel, pieces_dialog}`, `ui::camera_track::point_menu`, `ui::cinematics::authored::world_menu` | the interface lane's: `&mut DeskMut` or `&mut dyn Stage` |

## Calls each build answers itself

| Call of `App` | Used in | Becomes | In the browser |
|---|---|---|---|
| `stage_dispatch` | the six files above | `Stage::dispatch` | applied to the shell's `Session` and tools |
| `stage_perform` | `bsp_whole` (a drag's step, a paint's step) | `Stage::perform`: both uses read only the refusal | as above |
| `drop_check` | `ViewportView::draw` | `Stage::drop_check` | refuses a payload it has no document for |
| `world_drag_ended` | `ViewportView::draw`'s gizmo | `Stage::world_drag_ended` | nothing |
| `camera_track_end_gesture` | `camera_track` | `Stage::camera_track_end_gesture`: it writes a package | nothing: no track is open |
| `sync_map_text` | `ViewportView::draw` | called by the native frame before it draws | the shell has no saved map text |
| `browsing`, `nav_location`, `level_tab` | `decals`, `placements`, and the tools that ask which tab is up | `Desk::browsing`, `Desk::location`, `Desk::level_tab` | the tag form's open tag |
| `shown_map_name`, `open_shown_map`, `shown_raw_files` | `placements` (the hill's look) | `MapFiles` | the files the worker sent |
| `source` | `blockout_textured` (the starter's texture maps) | `MapFiles` | none: the block-out draws plain |
| `compare` | `upload_overlays` (a Halo 1 overlay) | an argument, the overlay's `MapSource`; `app::library_tris` and `library_markers` stay native | none |

```rust
pub(crate) trait MapFiles {
    fn shown_name(&self) -> Option<&str>;
    fn open_shown(&self) -> Result<AnyMap, String>;
    fn shown_raw(&self) -> Result<ResourceFiles, String>;
    /// The map named `name` in the open source, ignoring case.
    fn map(&self, name: &str) -> Option<MapSource>;
}
```

### `StageAction`

`Action` names every document Studio has, so it stays native. `StageAction` (`viewport/action.rs`) holds what the viewport makes, and `Action` has `From<StageAction>`. The viewport's queues are `Vec<StageAction>`; native callers add them to the window's through `action::queued`. `App::stage_dispatch` and `App::stage_perform` run one at once, and become `Stage`'s.

| Group | Variants |
|---|---|
| picking | `Select`, `ToggleSelect`, `SelectVolume`, `SelectSurface`, `SelectNav`, `SelectLive`, `FocusSelected` |
| moving | `GestureSet`, `GestureSlide`, `GestureScale`, `VolumeGesture`, `EndGesture`, `SetArea`, `SealEdit`, `Undo` |
| adding | `AddVolume`, `PlaceAt`, `PlaceLabelAt`, `PlaceMapTextAt`, `Drop` |
| geometry | `Model` (`Apply`, `Seal`, `Close`), `Bsp` (`Pick`, `Surgery`, `Whole`, `WholeTools`), `Area` (`Edit`, `Mode`, `Select`), `LeaveGeometry` |
| tools | `Encounter` (`AddPosition`, `AddStart`, `Arm`, `Select`, `Gesture`, `EndGesture`), `Cinematic` (`Gesture`, `EndGesture`, `Scrub`, `ScrubEnd`, `AuthorPick`, `AuthorDrag`, `AuthorEnd`) |

`Drop` carries `interact::Payload` and `interact::Target`, which move with it.

## The running game

`app.pairing` is `play::pair::Bridge`. In the browser there is no second game to pair with, so every use answers as an unpaired native Studio does.

| Use | File | On `Live` | With no game |
|---|---|---|---|
| `flight` | `viewport.rs` | `fly(&mut self, camera, dt) -> bool` | no flight |
| `camera.mode` | `viewport.rs`, `mirror` | `camera_mode(&self)` | the editor's camera |
| `camera.cursor` | `viewport.rs` | `point_at(ray, world_rev)` | not sent |
| `placements.show`, `.drawn_by_game` | `viewport.rs` | `show_marks`; `World::marks_by_game` | Studio draws them |
| `gizmo.show`, `.drawn_by_game` | `viewport.rs` | `show_gizmo`; `World::gizmo_by_game` | Studio draws it |
| `world_pick.{seen_at, hover_at, point, pointer, click}` | `viewport.rs`, `world_pick` | the same five | nothing under the pointer |
| `hover_source`, `select_world_pick`, `world_picked`, `drop_world_pick` | `world_pick` | the same four, given the `DeskMut` | nothing picked |
| `play::select::{viewport_pick, selected_object, matching, placement_action, apply, apply_loose}` | `viewport.rs`, `mirror` | the same, given the `Desk`. `placement_action`, `apply` and `apply_loose` answer the `StageAction` a click makes and change nothing; `SelectLive` is a live object no placement stands for | the level's own picks only |
| `shown`, `display`, `selection.bounds`, `path.points` | `mirror` | `scene(&self) -> Option<LiveScene<'_>>` | an empty `Scene` |
| `engine.lighting_shown()`, `engine.sun` | `app::environment::level_inputs` (the level's `Inputs`) | `lighting(&self) -> (Lighting, LiveSun)` | Dynamic, untouched |

Plain data the viewport takes from `play` moves out with no trait: `presence::CameraMode`, `presence::gizmo::{Frame, GizmoMark, build}`, `presence::placements::Placed`, `display::same_records`, `sun::time_to_hours`. `crate::camera` names only `CameraMode`, so it follows.

`Live`'s calls that change the desk take it as an argument, because `live()` and `desk_mut()` both borrow the stage. `App` splits its fields once, in a helper that returns the desk and the bridge together.

## The picture

`ViewportView::draw` does not draw the level. Natively the running game or the [renderer's process](../studio/level-view.md) does: `ui/game_view.rs` shows its frame and hands over a `World` (the picture's place and the camera it was drawn from), and the viewport puts marks, gizmos and tools over it. `LevelView`, `Placements`, `follow_paint` and `upload_overlays` run only for `view.snapshot` (`draw_framed` in `crates/apps/studio/src/api/view.rs`).

The browser has no running game, so its picture comes from the snapshot's path, kept between frames:

| Need | Today | In the browser |
|---|---|---|
| the picture | `draw_framed`: a new `scenario_edit::render::Viewport`, `LevelView` and `Placements` for each picture | the shell keeps the three and draws them each frame into a texture Dear ImGui samples |
| the first frames | up to `WARM_FRAMES` draws with a 20 ms sleep between | one draw a frame; what is not loaded yet is missing from it |
| `World` | the game's camera | `camera: *session.camera()`, `steer: true`, as `ui/level_editors.rs` does for `Stage::Studio` |
| the marks | the game's, or `picture_marks` over its frame | `picture_marks` alone, which holds the tools' marks too. `Placements::sync` still uploads the collision and navigation layers, and takes an argument that leaves out its own glyphs, so no placement is drawn twice. `set_overlays(false)` is no use here: it drops the layers with the glyphs |
| `Inputs` | `app::environment::level_inputs(app, now)` | `Stage::inputs`, which answers `Inputs::default()` until there is a `Sky` |

`draw_framed`'s part that makes and fills the three moves out of `api/` as a function over `&Desk`, and both builds call it.

### Shared with the renderer's process

`level-view` draws a level with no game, as the browser does, so the two share the drawing and `Stage` holds no picture. `World` is the seam: the game, the process and the page each make one.

| Piece | Today | Shared as |
|---|---|---|
| the level's stages | `level_view::layers`, used by `viewport/level.rs`, `app/pose_level.rs` and the process | a crate with no socket and no process, which wasm32 builds |
| one frame of a level | `level_view::level::Level::draw`, and `viewport::level::LevelView::draw` beside it with the sky model and the lit objects | one function in that crate: worlds, objects, collision, look and camera in, a `HostedFrame` out. The sky model and the lit objects are scene layers the caller adds, since `HostSky` and `HostObjects` are in a game crate |
| how it looks | `Inputs` with `Layers` in Studio, `LookParams` on the wire; `play::level_view::look_of` turns one into the other | one struct of those ten values, made from the `Desk` and `Stage::inputs` |
| the placements | `Session::markers` at a `placement_rev`; `level.place` sends the whole list | nothing on `Stage`: both read the `Desk`'s `Session` |
| what the picture lacks | `level_view::level::GAPS`, `viewport::level::Drawn::gaps` | the crate's list, shown in the page as in Studio |
| who draws the marks and the gizmo | `ui/game_view.rs` (`draw_level`) sets `drawn_by_game` to false on the `Bridge` around `ViewportView::draw`, then puts it back | two fields of `World`, false for the process's picture and the page's, so `Live` has neither call |

The process keeps what is its own: the socket, `OpenParams` with its paths, the reader thread, the picture's transports and `render.capture`.

## Callers outside the viewport

Callers that hold only `&App` pass the piece a function reads.

| Function | Called from | Takes |
|---|---|---|
| `mesh_tool::mesh_target` | `ui.rs`, `ui/modeling.rs`, `ui/model_edit.rs` | `&Modeling` |
| `nav::label` | `api/nav_mesh.rs`, `ui/inspector.rs` | `&Session` |
| `mirror::edited_game_type` | `ui/inspector/placement.rs` | nothing |
| `playtest::{count_shown, refused_shown}` | `app/library.rs`, `api/view.rs` | `&playtest_shown::Shown` |

`api/view.rs` (`draw_framed`) holds `&mut App` and makes a desk.

## Dear ImGui and the rest

| Need | Where | Change |
|---|---|---|
| the gizmo | `viewport.rs`, `lighting`, `camera_keys`, `gizmo_look` | `dear-imguizmo` with its `wasm` feature under Studio's `web`; the provider's build (dear-imgui-rs 0.23.0, `xtask`) compiles ImGuizmo in and exports it |
| `ui::controls::{begin_popup_below, open_popup_from, popup_anchor, fit_text, card_keep_out, record_overlay, CHEVRON}`, `ui::interact::{viewport, drop_target}`, `ui::outliner::placement_matches` | several | built under both features by the component kit's lane |
| the clock | `viewport.rs`, `daylight` | `timeline::host_clock::Instant`, which `play::presence` takes too (`placements.show`, `gizmo.show`); `app/environment.rs` takes std's |
| the level's load | `level` (`Loading::start`) | `background::spawn_load` |
| the features | `Cargo.toml`, `lib.rs` | `scenario-edit` with `native-preview`, `level-frame`, `native-render`, `game-render` and `geometry-edit` for both; `viewport` and the moved modules under `any(native, web)` |

## Order

Steps 1 to 6 change nothing on screen: they are native refactors the host's tests cover.

| Step | What | Shown by |
|---|---|---|
| 1 (built) | `viewport/level.rs` takes its `Inputs` and names no `App`; `app::environment::level_inputs` makes them; the host clock | `api/tests/env_tests.rs` |
| 2 (built) | the outside callers above; `Log` as a struct | `app::log::tests` |
| 3 (built) | `StageAction` with `From`, and the viewport's action lists on it | `viewport::action::tests`, the pick and picture tests |
| 4 (built) | `Desk` and `App::desk`; the files that only read it (`nav`, `gameplay`, `spots_overlay`, `playtest`, `readiness`, `decals`, `paint`, `picture_marks`), and `mirror::label_sources` | `app::desk::tests`, and their own with `app.desk()` |
| 5 (built) | `DeskMut`, then one tool a commit: its calls to `impl DeskMut`, its file to `&mut DeskMut`, its `world` and `overlay` to `&Desk`. `water` with `path_tool`, then `place_tools`, `blockout` with `plan`, the BSP tools, `encounters`, `cinematics`, `game_setup`, `lighting`. What dispatches, or edits a tag, keeps the `App` until step 6: `bsp_whole`'s `run`, `encounters::input`, the gizmos of `encounters`, `cinematics` and `lighting`, `sculpt` | each tool's tests |
| 6 | `Stage`, `Live` and `MapFiles`; `ViewportView::draw` and the dispatching files on them; `App` implements `Stage` | a native Studio, paired and not, and with the renderer's process on show beside a paired game |
| 7 | the level's stages and frame in a crate the renderer's process shares; the modules build under `web`; the browser shell implements `Stage` with `session`, `layers` and `tool_options`, the tools off and no `Sky`, and draws the picture itself | the wasm32 check, then a level in the page |
| 8 | tools turned on in the browser one at a time, as their host calls go | each tool in the page |

Steps 2 to 6 touch files the component kit changes, so they wait for it. Step 1 touches `viewport/level.rs`, `app/environment.rs` and `api/view.rs` only.

## Open points

- `tags` in the browser: `WebDoc` is not `TagDoc`. The palette and the revision can come from the `Session`'s own map; the decals need `fx` over a shared tag trait, or stay off.
- Whether a tool that is off in the browser is a field with its default value or an `Option`. A default value keeps the viewport's code unchanged and is the smaller step.
- The size of the browser module with these crates in it.

## Not verified

- The lists come from reading the source with test modules left out; no build has been made against `DeskMut` or `Stage`, so a helper may use a field not listed. The calls through `App`'s own methods are followed; those through free functions are followed one level.
- `dear-imguizmo` has not been linked against Studio's provider build.

## Related

- [studio-crates.md](studio-crates.md): the crates below the viewport, the device, threads and memory.
- [web-editor.md](web-editor.md): Studio's browser build.
