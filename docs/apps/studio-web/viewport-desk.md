# The viewport without the native `App`

Status: Partly built. The steps marked built under "Order" are. The viewport takes a `Stage`; only `viewport/action.rs` (`App::stage_dispatch`, `App::stage_perform`) and tests name `App`.
Code: `crates/apps/studio/src/viewport.rs` (`ViewportView::draw`), `crates/apps/studio/src/viewport/`, `crates/apps/studio/src/app.rs` (`App`, `Action`).
Switch: none.

`App` owns the running game, the sources, the jobs and every tool, and builds only with Studio's `native` feature. The viewport takes a `Stage` in its place, so the same modules can build under `web`. This page lists the fields and calls of `App` the viewport uses, and the type and traits that stand in for them. It is step 3 of [studio-crates.md](studio-crates.md), "The viewport".

The rule: one copy of each tool. The viewport's code does not fork into a native and a browser version.

## Shape

One trait with a method for each call would have some 80 methods, nearly all with one body. Most calls are tool code that reads the level and its own state, so they move with the state. A trait covers only what differs between the two builds.

```mermaid
flowchart LR
  app["App (native)"] -->|"impl Stage"| stage["trait Stage"]
  shell["App (browser)"] -->|"impl Stage"| stage
  stage -->|"desk()"| desk["Desk: the level, the tools' state, the log"]
  stage -->|"dispatch, drop_check"| own["each build's own"]
  stage -->|"live(): None in the browser"| live["the running game"]
  stage -->|"sky()"| sky["the time of day and the clouds"]
  desk --> vp["the viewport's modules"]
```

| Type | What | Built by |
|---|---|---|
| `Desk<'a>` (built, `viewport/desk.rs`) | a `Copy` struct of shared borrows, one for each field below that is only read, under the field's own name | `App::desk(&self)` (`app/desk.rs`, `app/browser.rs`) |
| `DeskMut<'a>` (built, `viewport/desk.rs`) | the same with `&'a mut` borrows of what the tools change; `read(&self) -> Desk<'_>` lends the shared one | `App::desk_mut(&mut self)` (`app/desk.rs`, `app/browser.rs`) |
| `Stage` (built, `viewport/stage.rs`) | what each build does its own way | the native `App` (`app/stage.rs`) and the browser's (`app/browser.rs`) |
| `ToolStore` (built, `viewport/desk.rs`) | where a tool keeps its document: the package an edit goes to, the files beside the map | `HostStore` (`app/desk.rs`) over the packages and the data folder, which are the page's own files in the browser |
| `Sky` (built, `viewport/stage.rs`) | the time of day, the sun and the clouds, which edit tags and the running game | `App`, by the one file both builds have (`app/stage/sky.rs`). In the browser no script moves the sun, and the clouds are the page's own document (`app/environment/level_clouds.rs`) |
| `Live` (built, `viewport/stage.rs`) | the running game's picture and picks | `App`, over `play::pair::Bridge`; the browser has none |
| `MapFiles` (built, `viewport/stage.rs`) | other maps of the open source | `App`; the browser's sent files |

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
    fn fly_speed(&self) -> f32;
    fn set_fly_speed(&mut self, speed: f32);
    // Every call below has a body that does nothing or answers `None`.
    fn begin_world(&mut self, _aspect: f32) {}
    fn live(&self) -> Option<&dyn Live> { None }
    fn live_mut(&mut self) -> Option<&mut dyn Live> { None }
    fn sky(&self) -> Option<&dyn Sky> { None }
    fn sky_mut(&mut self) -> Option<&mut dyn Sky> { None }
    // The light's place, the Forge palette's armed item, the open camera
    // track and the panels over the picture: "Calls each build answers itself".
}
```

`App` implements `Live` and `Sky` itself and answers `Some(self)`, so their calls reach the whole `App` and none of them takes the desk. `live_mut()` borrows the stage: read what the call needs from the desk first.

A function takes the least it needs:

| Takes | Which |
|---|---|
| `&Desk<'_>` | every `world`, `overlay`, `shown` and `sync` that only draws; with an `Option<&dyn Live>`, the picks (`open_sky`, `pick_click`) and `mirror::SceneCache::shown` |
| `&mut DeskMut<'_>` | the tools' `input` that changes state and does not dispatch: `path_tool`, `water_tool`, `place_tools`, `blockout`, `bsp_area` |
| `&mut dyn Stage` | `ViewportView::draw`, the six files that dispatch (`viewport.rs`, `area.rs`, `bsp_whole.rs`, `cinematics.rs`, `encounters.rs`, `sculpt.rs`), `lighting.rs`, `camera_track.rs`, `camera_keys.rs`, `modal.rs`, `tools.rs` and `world_pick.rs` |
| `&mut dyn Sky` | `daylight.rs`'s handle and bar |
| `&dyn MapFiles` | `Placements::sync` (the hill's look), `blockout_textured::Sources` |

### The tools

A tool with a document of its own builds under `native`: the paint of a mesh, the marks of the shown decal (`viewport/decals.rs`). Forge, block-out, the sculpt brush, the cinematics, the ground, the water, the sky, the lights, the squads, the creatures, the events, the paths and the level's geometry build in both. `ViewportView::draw` calls them through one module with two files, and `viewport.rs` names neither.

| File | Built | What it answers |
|---|---|---|
| `viewport/level_tools.rs` | `native` | each tool's marks, input and keys |
| `viewport/no_tools.rs` | `web` | the same for the ground (`viewport/terrain_tool.rs`) and water (`viewport/water_tool.rs`, `pool_tool.rs`), the lights (`viewport/light_tool.rs`, `lighting.rs`), the squads (`viewport/encounters.rs`), the creatures (`viewport/creatures.rs`), the events (`viewport/event_tool.rs`), the paths (`viewport/path_tool.rs`), fog and mist (`viewport/fog_tool.rs`, `mist_tool.rs`), the level's geometry (`viewport/geometry_tool.rs`, over `bsp_area.rs`, `bsp_whole.rs` and `mesh_tool.rs`), the cinematics (`viewport/cinematics.rs`, `ghost.rs`), a camera track (`viewport/camera_track.rs`), the block-out without its plan (`viewport/blockout.rs`), and the sun and moon handles (`viewport/daylight.rs`); of the rest, that none is in hand |

`Desk`, `DeskMut`, `Stage` and `StageAction` leave out the same tools' fields, calls and variants under `web`. A tool turned on in the browser gets its lines in the second file, in the first one's order, and loses its `cfg`s. A tool's document goes through `ToolStore`: `app::desk::HostStore` answers it in both builds, over the page's own packages in the browser ([web-editor.md](web-editor.md#what-is-kept)).

### The shell

The browser build has an `app` and a `ui` of the same names, so the viewport, the kit, the shell and a screen say `crate::app::App` and `crate::ui::Studio` in both builds.

| Module | Native | Browser |
|---|---|---|
| `app` | `app.rs` | `app/browser.rs`: the native files of the level's edits, the tags (`tag_doc`, `tag_api`, `tag_run`), the log, the panes and the chain, and an `App` of one `Session` and one `TagDoc`. It is the `Stage`. `app/browser/` has what differs: the open map (`documents.rs`), the tabs and pages (`pages.rs`), the script's files (`game_type.rs`) |
| `app::Action` | every command | the level's, the tags', the script's and the tabs' |
| `ui` | `ui.rs` | `ui/browser.rs`: the native `kit`, `shell`, `screens`, `tags`, `library`, `interact` and what they use, and a `Studio` of the viewport, the picture, the Library, the tag form and the shell |
| Home | `ui/screens/home/mod.rs` | `ui/screens/home/browser.rs`: what to open, where to return, Getting started and the disc's maps |
| Games | `ui/screens/games/mod.rs` | `ui/screens/games/browser.rs`: the disc that is open, its maps, and what is only in the app |
| the foot panes | `ui/shell/window_panes.rs`: Problems, Output, Changes, Limits, Review, Console, Chat | `ui/shell/browser_panes.rs`: Log, Changes, Not in the browser. Changes counts unsaved edits. Limits, Agent Review and Chat are available in the desktop editor |
| the status bar | `ui/shell/foot.rs` | `ui/shell/browser_chrome.rs`: the screen's line and cells, what is being read, the error nobody has seen |
| the window | `ui/frame.rs`, `ui/shell/chrome.rs` | `crates/apps/studio/src/web/shell.rs`: the menu bar and the page's events, over `crates/apps/studio/src/web/editor.rs`, which holds the `App` and the `Studio` |

A screen builds in the browser when it names only what these two files have. The compiler lists the rest. It uses `cx.studio.viewport`, not a `ViewportView` of its own, so the camera and the tool in hand outlive a change of page.

`ui/screens/mod.rs` `all()` has the screens of each build:

| Screen | Browser |
|---|---|
| Keyboard shortcuts | the native one |
| Settings | the native one, with the kinds of job the page has ([notices.md](../studio/notices.md)) |
| The guide | the native one ([guide.md](../studio/design/guide.md#in-the-browser)), where a try is on the level that is open |
| World | the native one, with every tool of `world::hand::all`. A part of one that needs the game, a bake or a package says "Not in the browser" where it would show. `World::picture` draws the page's own picture ("The picture") |
| the Level pane | the native tree: every kind of placement, the trigger volumes and the bots' goals, with its search, its folds, its eyes and its menus |
| Properties | the native ones of the level, with its name, its words and its picture as the game lists them, of placements (one or many) and of a volume, a flag's area among them. A mission's objectives are read when they are shown (`App::follow_facts`) |
| Home | `home/browser` |
| Games | `games/browser` ([games.md](../studio/design/games.md#narrow-and-in-the-browser)) |
| Tag | the native one: the form, Bytes, Changes, History and Links, with its Preview pane and the hover card over a disc's pictures, models and sounds (`ui::tags::preview`, `app::model_view`, `app::audition`). A part that needs the running game or a package says "Not in the browser" where it would show |
| Material | the native one: a material of the disc as its form, its nodes, its curves and its code, and one of our own (`app::shader_edit`) as nodes or a form, with its problems. The page's own device draws its preview, its pictures and the object it stands on (`app::graph_picture`, `app::object_picture`). Code has no Override |
| Model | the native one: the picture with its parts picked in it, Looks, Damage, Shape, Bumps, Wrap, the clips it plays, Bring clips and a model made of a file, from the disc's own files, the saved meshes and the page's package (`app::model_view`, `app::anim::port`, `app::mesh_model`) |
| Clip | the native one: a clip of a graph on the body that wears it, its keys, its bones, its moments and its check, and a GLB or glTF brought in (`app::anim`). The game's renderer draws him on the page's own device (`app/browser/object_picture.rs`). Its packages' clips come back when the graph opens (`app/anim/kept.rs`) |
| Effect | the native one: an effect on its timeline or as its fields, and a particle, a decal, a flare or a light alone (`app::effect_edit`, `app::fx`). The page's own device draws its particles as the game's draw does (`app::fx::render`, over `level_objects::particle_templates`). **Play it there** says "Not in the browser" |
| Wave | the native tab, drawn by the Tag screen (`ui::sound::page`). The sound is read whole before it is shown, sixteen takes at a time (`App::sound_read_all` in `crates/apps/studio/src/app/browser/audition_read.rs`). A file for a take or a mouth comes from the page's picker (`app/browser/level_sound.rs`) |
| Lips | the native one, on the page's own device. A save reads nothing of the disc: the mouths a sound shares with other levels are read before one of them is drawn (`App::sound_mouths_copied`) |
| Sound | the native one: a take of the disc or a file of the visitor's own as tracks, heard through the page's own output (`app::mixes`, `app/browser/{mix_files,audition_output}.rs`). Save puts it in the package with its tracks, as natively, once the takes it copies are read from the disc (`App::sound_whole`). **Download it** gives the finished WAV. Hear it in the game says "Not in the browser" |
| Game type | the native one: the script with its check, its options, its problems and its scenarios, its presets as forms, and Firefight's and Siege's Map setup, which the level has beside it too (`ui::screens::world::aside`). Open in, Reload into the game, Play it and Test my waves say "Not in the browser" ([game-types.md](../studio/design/game-types.md#in-a-browser)) |
| Skybox | the native one, a tab of the level after its own: all of it but bringing a mesh in ([skybox.md](../studio/design/skybox.md#in-the-browser)). `page_picture` in `ui/screens/world/mod.rs` draws the level for it, for the Cinematic and for the World |
| Cinematic | the native one: the level's cinematics and the package's, their timeline, people and sounds, over the page's picture (`app::cinematics`). What needs a game is `ui/screens/cinematic/game.rs`, with `no_game.rs` in its place ([cinematic.md](../studio/design/cinematic.md#in-the-browser)) |
| Scripts | the native one: the level's scripts read, compiled and undone by the native build's code (`app::{scripts, script_edit}`), and a file each way for an editor on the computer (`app/browser/scripts.rs`; [scripts.md](../studio/design/scripts.md#in-the-browser)) |
| Playlists | the native one ([playlists.md](../studio/design/playlists.md#in-the-browser)). What each build has of its own is `ui/screens/playlists/{native,web}.rs`: h2studio's has Live and the file dialogs, and the browser's the page's files |
| Changes | the native one: the packages in the page's own files, what each changes, its history and the levels it reaches, with the dialogs that make and open one (`app::changes_view`, `app::package_stack`, `ui::package_dialogs`, `app/browser/{packages,pending_edits}.rs`; [web-editor.md](web-editor.md#packages)). **Show its folder** says that a page has none |
| Package | the native one: what is in a package as cards, its words and its picture (`ui/screens/package/`). Send to a game, Sharing and Build every level say "Not in the browser" (`ui/screens/package/browser.rs`) |
| the Library pane | the native one, over the open map's tags, every level's and the changed ones |

What each waits for:

| Part | Waits for |
|---|---|
| the shell's rows | `crates/apps/studio/src/web/shell.rs` groups browser commands under File, Edit, View, Level, Tag, Game, Animate, Tools, Window and Help. A narrow window puts the middle headings under More. The command strip shares the kit and the New, Open, Save, Undo and Redo actions with the menus and shortcuts. Document tabs, docks and the foot use the shared shell |
| keys | the browser's `Studio::keys` runs the rows of `shortcuts::TABLE` for the tabs, the chain, search, the clipboard and the level; the nudge keys and the number keys of the lenses are in `ui.rs` |
| the pie and the add menu | `ui::viewport_menus` over the native `App`'s catalogues |
| Path: a piece's own length | the model of the piece: each starts as 1 unit long, and the pane's **Length** sets it |
| World: a block-out's cards of the visual bible, and Play here | the bible's files and a running game. Block-out itself and its plan are [the native mode](../studio/blockout.md#in-the-browser) |
| Geometry: "In the game", new light | a running game, and a bake ([Limits](web-editor.md#limits)) |
| Event: **Try this event** | a running game |
| Squad: "In the game", **Ask Agent** | a running game, and an agent |
| Ground: its build into a level of the disc | only [a map made here](web-editor.md#a-map-made-here) is built again. **Download the ground** hands over its file, which goes in a package at `sources/<map>/terrain.json` |
| Creature: one of another level, its picture | a package brings the first in; the second is the model's own picture. Each stands as a mark ([creatures.md](../studio/creatures.md#in-a-browser)) |
| Sky: the planet and the light settings | tags of the map's sky and a running game's dials |
| Paint: the pictures of the materials | the disc's textures |
| Water: the list of what the level came with, looks beyond the plain one | a running game lists the first, and its materials make the second. What is placed or drawn keeps its look, and a build uses it |
| World: Scatter, Lean and Turn in Place, the pieces in the Library | the level palettes, which are read off every map of the disc. Place puts down a new entry of a kind; a tag is dragged out of the Library |
| World: the structure, a structure of the player's pack | what a press picks of the structure is the running game's answer; the pack is a package |
| Skybox: **Add a mesh** | the check a mesh is brought in by |
| Skybox and Sky: other clouds for a level the game gives some | a level has one `clds` tag, which `h2studio` writes ([clouds-editor.md](../studio/clouds-editor.md#in-the-browser)) |
| Light: the baked light and how it is drawn, two looks compared, the light of a room, one light alone, the surfaces that glow | a bake blocks on the GPU ([Limits](web-editor.md#limits)); the rest are numbers of the game's picture or answers of a running game, and each band says so. **Same as** puts down any light the level has. No light shines in the page's picture: each is a dot, and the picked one shows its reach |
| World: frames a second, "In the game", what the game says of a field | the running game. The light button shows the level in its light or in its plain colours, and the choice beside it Retail or Evolve ([below](#the-levels-live-light)) |
| Cinematic: played in the game, a look through a shot there, a take | a running game |
| Lips: a new line, and the mouth drawn from one | a voice, which is a program on the computer |
| Preview: Drive, Fire and live Damage | The browser has no running game. The controls are disabled with an explanation beside the still (`ui/screens/tag/browser.rs`) |

### Geometry in a page

| Step | Native | Browser |
|---|---|---|
| the level's parts, a part's mesh, the whole surface | a thread of its own (`app/side_reads.rs`) | `App::poll_reads` tries each read once a frame until its bytes are here ([web-editor.md](web-editor.md#bytes-read-on-demand)), and then the action that needed it runs again (`app/browser/side_reads.rs`). A long one is read a batch a frame, 48 parts of the level or 24 meshes (`Part` there), and the pane says how far it is |
| how much opens | the whole level | up to 200,000 faces together (`WHOLE_FACES` in `app/browser/geometry.rs`, some 650 bytes a face). Of a larger level one part opens at a time, with the cells of the others (`ui/areas/cells.rs`) and its own tools (`ui/modeling.rs`, drawn by `ui/browser/part_tools.rs`) |
| the picture | the game's renderer | the level's triangles, without those of a part that has edits, and that part's mesh in their place (`viewport/edited_surface.rs`) |
| Save | a `map-patch` item in the open package, or the map itself | the worker makes the patch, the page keeps it in the package saves go to, and the level opens with it the next time ([web-editor.md](web-editor.md#saving)) |

### What the page is sent

The page never has the whole map. A read of anything else is an error that names its offset (`hostfs`).

| Bytes | Sent | So |
|---|---|---|
| the header, the tag index, the strings, the metadata | with the map | every tag in it opens, with its form, its bytes and its links |
| what the scenario document reads of the map and its shared maps | with the level | the level's shape, placements and lists |
| a structure's own bytes | only what the level read | `TagDoc::load` leaves the region out, and its tags say why they do not open (`tag_doc::BSP_NOT_SENT`) |
| textures, models, animation, sound, the executable | when a screen reads them ([web-editor.md](web-editor.md#bytes-read-on-demand)) | the first picture of one comes some frames later |

### In a screen

The viewport is one item of a screen's document ([screens.md](../studio/screens.md)). The screen draws the level's picture as an ImGui item, and `ViewportView::draw` puts the marks, gizmos and tools over that item and runs its input. In `Screen::document`, after the picture:

```rust
let world = World::of_item(cx.ui, *cx.app.session.camera());
let mut asked = Vec::new();
self.viewport.draw(cx.ui, cx.app, cx.gpu, &world, &mut asked);
cx.actions.extend(viewport::action::queued(asked));
```

| The screen gives | Which is |
|---|---|
| `stage: &mut dyn Stage` | natively the `App` as it is: `&mut App` coerces |
| `gpu: &mut Gpu<'_>` | the frame's device and texture registry |
| `world: &World` | the item's place and the camera its picture was drawn from. `World::of_item` is Studio's own picture; over the game's, the screen sets `steer`, `cancel`, `marks_by_game` and `gizmo_by_game` |

It keeps one `ViewportView` for as long as the screen lives, and draws nothing between the picture and `draw`: the hover test reads the last item.

## Fields of the desk

"Written" marks a field the viewport assigns or borrows mutably itself; the calls below write more of them.

| Field | Used by (`viewport/`) | Written | Before it builds for wasm32 |
|---|---|---|---|
| `session` | most files | `camera_mut`, `select` | nothing: `scenario_edit::Session` does |
| `layers` | `viewport.rs`, `area`, `encounters`, `mirror`, `nav`, `path_tool`, `picture_marks`, `place_tools`, `placements`, `playtest`, `spots_overlay`, `tools`, `water_tool` | `set` | nothing: `Layers` is in `theme.rs` |
| `tool_options` | `viewport.rs`, `tools` | `pointer` | nothing: it is `viewport::placing`'s |
| `water` | `water_tool`, `bsp_area` | yes | nothing: the files go through `ToolStore` and `hostfs` |
| `terrain` | `terrain_tool` | yes | nothing: the file goes through `ToolStore` |
| `path_tool` | `path_tool`, `bsp_area` | yes | host calls in `app/path_tool.rs` |
| `place_tools` | `place_tools`, `viewport.rs` | yes | nothing |
| `blockout` | `blockout` | yes | nothing: the files go through `ToolStore` and `hostfs`. `app/browser/blockout_live.rs` has the page's `load`, `default_gauges` and `Live` |
| `plan` | `blockout` | yes | `app/blockout_plan.rs`, `plan_marks.rs`, `plan_draft.rs` name `crate::api` and read files |
| `modeling` | `viewport.rs`, `mesh_tool`, `bsp_whole`, `sculpt` | no | host calls in `app/modeling.rs` |
| `areas` | `viewport.rs`, `bsp_area`, `mesh_tool`, `tools`, `world_pick` | `hover` | nothing |
| `bsp` | `viewport.rs`, `bsp_whole` | `whole_tools` | `app/bsp_whole.rs` names `crate::api` |
| `surgery` | `mesh_tool` | no | nothing |
| `textures` (`fg`, `brush`, the painted pictures) | `bsp_whole`, `paint` | no | host calls in `app/textures.rs`; the paint state alone is enough |
| `lighting_tool` | `lighting`, `light_tool` | `drag`, `grab`, `said` | nothing: `app/lighting.rs` edits the level and its tags in both builds. `app/new_light.rs` writes a package only natively |
| `lighting` | `level` | no | nothing: `scenario_edit::native_view::Lighting` |
| `encounters` | `viewport.rs`, `encounters` | no | nothing |
| `cinematics` | `viewport.rs`, `cinematics` | no | nothing: what names `crate::play` is in `app/cinematics/{game,seek}.rs`, with `no_game.rs` in their place |
| `game_setup` (`siege`, `firefight`) | `game_setup` | no | nothing: what starts the game is refused by `firefight_playtest` in the browser |
| `playtest`, `readiness` | `placements`, `playtest`, `readiness` | no | host calls in `app/playtest_static.rs` |
| `map_text` | `picture_marks`, `placements` | by `sync_map_text` | reads its file through `hostfs` |
| `tags` (`rev`, `map_palette`, `fx::level_decals`) | `decals`, `picture_marks`, `placements` | no | `crates/tools/tag-document/src/tag_doc.rs` has host calls; the browser build gates them, and its `App` has the same `TagDoc` |
| `physics_lab` | `world_marks` | no | `app/physics_lab.rs` names `crate::play` |
| `filter`, `highlighted` | `gameplay`, `placements`, `viewport.rs` | no | nothing: std types |
| `level_tab`, `browsing`, `forge_mode`, `loaded_map` (on `DeskMut`), `nav` (read through `location()`) | `bsp_area`, `daylight`, `decals`, `encounters`, `game_setup`, `lighting`, `placements`, `readiness`, `forge_palette::armed` | no | plain values filled when the desk is made, `level_tab` by the tool in hand in the browser; `NavHistory` is std types |
| `store` (`Box<dyn ToolStore>`) | the calls of `water`, `path_tool` and `blockout` below | no | the browser's own answers `None`: the document stays in memory |
| `log` | everything that calls `info` or `error` | through both | nothing: `app::log::Log`, on the host clock; the desk's maker sets its `front` tab |

"Host calls" are `std::fs`, `std::thread`, `std::time` and the like; [studio-crates.md](studio-crates.md) says what replaces each.

## Calls that move to `impl DeskMut`

Followed through the `App` methods they call, these reach only the desk's fields. They move whole, with those helpers: one that only reads goes to `impl Desk`, the rest to `impl DeskMut`. Callers outside the viewport write `app.desk_mut().water_set(..)`.

| From (`app/`) | Calls |
|---|---|
| `app.rs` (built) | `info`, `error` |
| `water.rs` (built) | all but `water_target` and `water_off`. What needs the tool's state alone is on `Water`: `style_of`, `selected_key`, `select_placed`, `deselect`. `App` keeps `water_take_state` and `water_select_builtin` for `play::water` |
| `path_tool.rs` (built) | all but the save's (`paths_now`, `paths_saved`, `paths_landed`, `paths_unsaved`, `paths_file_in`) and `path_bake`. On `PathTool`: `touch`, `cancel_drag`, `push_point`, `set_closed`, `remove_point` |
| `place_tools.rs`, `brush_tool.rs` (built) | `scatter_preview`, `brush_commit`, `brush_keeps`, `brush_water` and the brush's strokes; on `Desk`, `scatter_points`, `scatter_item_refusal`, `brush_points`, `brush_radius`, `item_tag` and `launcher_plan`; on `ScatterTool`, `preview_made`. The launcher's write stays on `App`, and so does `brush_laid`, which keeps what was laid in the palettes' last placed |
| `blockout.rs`, `blockout_tools.rs` (built) | none: each needs the mode's state alone, so it is on `Blockout`: `edit`, `place`, `group`, `move_by`, `picked`, `apply_brush`, `remove_selected`, `turn_off`. Turning the mode on (`blockout_set_mode`) stays on `App` |
| `plan_marks.rs`, `plan_draft.rs` (built) | `plan_gesture`, `plan_gesture_shown`, `plan_draw_rect`, `plan_draw_path`, `plan_draw_point`, `plan_drop_handle`, `plan_end_path`. On `Plans`: `draft`, `draft_of`, `draft_index`, `draft_set`, `draft_step`, `mark` |
| `bsp_areas.rs`, `geometry_kind.rs` (built) | on `Desk`, `geometry_kind`. What needs the picker's state and the open level is on `BspAreas` and takes the `Session`: `groups`, `geoms`, `hover_at` |
| `bsp_surgery.rs` (built) | none: `seal_status` is on `Modeling` |
| `bsp_whole.rs` (built) | none: `whole_targets`, `whole_meshes`, `whole_frame` and `whole_hit` only read, so they are on `Desk` |
| `encounters.rs` (built) | none: `encounters_open`, `encounter_selected` and `encounter_findings_current` only read, so they are on `Desk`; on `EncountersTool`, `in_gesture`. The document is `session.encounters()` |
| `cinematics.rs`, `cinematics/authored.rs` (built) | none: on `CinematicsTool`, `shown_authored`, `author_dragging` and `in_gesture` |
| `game_setup/siege.rs`, `game_setup/firefight.rs` (built) | none: `siege::position` and `firefight::places` take the `Session` |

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
| `app::sky_pick::{has_clouds, lights}`, `app::clouds::{sync, cover, set_cover}`, `app::environment::{ensure, tag_sun, speeds, scripted_by, set_hour, set_kind, set_sun, reset_sun, set_playing, set_speed}` | methods of `Sky` (built), with its state (`EnvState`): they read the scripts, the tags, the packages and the running game's dials |
| `app::clouds::open_editor` | `Sky::open_clouds` (built): no `Action` opens it |
| `app::camera_keys::CameraKeys` (`drag`, `dragging`, `end`) | the `Stage` (built) |

## Calls each build answers itself

| Call of `App` | Used in | Becomes | In the browser |
|---|---|---|---|
| `stage_dispatch` | the files that dispatch | `Stage::dispatch` | applied to the shell's `Session` and tools |
| `stage_perform` | `bsp_whole` (a drag's step, a paint's step) | `Stage::perform`: both uses read only the refusal | as above |
| `drop_check` | `ViewportView::draw` | `Stage::drop_check` | refuses a payload it has no document for |
| `fly_speed`, `set_fly_speed` | the camera | `Stage`'s two of the same names | a field of the shell |
| `sync_map_text`, `clouds::sync`, `frame.picture_aspect` | `ViewportView::draw` | `Stage::begin_world`, the first call of a frame | nothing |
| `lighting::{find, edit}` | `lighting` | `Stage::light_position`, `Stage::move_light` | the same, of the level and its tags |
| `ui::forge_palette::{armed, armed_block, place_at_hit}`, `forge_variants.armed` | `viewport.rs`, `tools` | `Stage::{forge_armed, forge_block, forge_place, forge_disarm}` | nothing armed |
| `camera_track_opened`, `camera_track_gesture`, `camera_track_end_gesture`, `assets::camera_track::look` | `camera_track` | `Stage::{camera_track_opened, camera_track_gesture, camera_track_end_gesture, camera_track_scrub}`: the end writes a package | the same, into the page's packages |
| `ui::camera_track::point_menu`, `ui::screens::cinematic::world_menu` | `camera_track`, `cinematics` | `Stage::camera_track_menu`, `Stage::authored_menu` | the same |
| `browsing`, `nav_location`, `level_tab` | `decals`, `placements`, and the tools that ask which tab is up | `Desk::browsing`, `Desk::location`, `Desk::level_tab` | the tag form's open tag |
| `shown_map_name`, `open_shown_map`, `shown_raw_files` | `placements` (the hill's look) | `MapFiles` | the files the worker sent |
| `source` | `blockout_textured` (the starter's texture maps) | `MapFiles` | none: the block-out draws plain |
| `compare` | `upload_overlays` (a Halo 1 overlay) | an argument, the overlay's `MapSource`; `app::library_tris` and `library_markers` stay native | none |

```rust
pub(crate) trait MapFiles {
    fn shown_name(&self) -> Option<&str>;
    fn open_shown(&self) -> Result<AnyMap, String>;
    fn shown_raw(&self) -> Result<ResourceFiles, String>;
    /// The map named `name`, ignoring case, under the name the source has.
    fn map(&self, name: &str) -> Option<(String, MapSource)>;
}
```

### `StageAction`

`Action` names every document Studio has, so it stays native. `StageAction` (`viewport/action.rs`) holds what the viewport makes, and `Action` has `From<StageAction>`. The viewport's queues are `Vec<StageAction>`; native callers add them to the window's through `action::queued`. `App::stage_dispatch` and `App::stage_perform` run one at once; `Stage::dispatch` and `Stage::perform` are these.

| Group | Variants |
|---|---|
| picking | `Select`, `ToggleSelect`, `SelectVolume`, `SelectSurface`, `SelectNav`, `SelectLive`, `FocusSelected` |
| moving | `GestureSet`, `GestureSlide`, `GestureScale`, `VolumeGesture`, `EndGesture`, `SetArea`, `SealEdit`, `Undo` |
| adding | `AddVolume`, `PlaceAt`, `PlaceLabelAt`, `PlaceMapTextAt`, `Drop` |
| geometry | `Model` (`Apply`, `Seal`, `Close`), `Bsp` (`Pick`, `Surgery`, `Whole`, `WholeTools`), `Area` (`Edit`, `Mode`, `Select`), `LeaveGeometry` |
| tools | `Encounter` (`AddPosition`, `AddStart`, `Arm`, `Select`, `Gesture`, `EndGesture`), `Cinematic` (`Gesture`, `EndGesture`, `Scrub`, `ScrubEnd`, `AuthorPick`, `AuthorDrag`, `AuthorEnd`) |

`Drop` carries `interact::Payload` and `interact::Target`, which move with it.

## The running game

`app.pairing` is `play::pair::Bridge`. In the browser there is no second game to pair with, so every use answers as an unpaired native Studio does. The game that plays in the page is `app.pairing.game` ([web-play.md](web-play.md)), which none of these uses reads.

| Use | File | On `Live` | With no game |
|---|---|---|---|
| `flight` | `viewport.rs` | `in_flight`, `leave_flight() -> Option<Camera>` | no flight |
| `camera.mode` | `viewport.rs` | `camera_mode()` | the editor's camera |
| `camera.cursor` | `viewport.rs` | `point_ray(Option<(Ray, u64)>)` | not sent |
| `placements.show`, `.drawn_by_game` | `viewport.rs` | `show_marks`; `World::marks_by_game` | Studio draws them |
| `gizmo.show`, `.drawn_by_game` | `viewport.rs` | `show_gizmo`; `World::gizmo_by_game` | Studio draws it |
| `world_pick.{seen_at, hover_at, point, pointer, click}` | `viewport.rs`, `world_pick` | `seen_at`, `answer_at`, `hover`, `hovering`, `click_at` | nothing under the pointer |
| `hover_source`, `world_picked`, `select_world_pick`, `drop_world_pick` | `world_pick` | `source_of`, `picked`, `pick_record`, `drop_pick` | nothing picked |
| `play::select::{viewport_pick, apply}` | `viewport.rs` | `pick(ray)`, `pick_action(hit, extend)`: the action selects the placement a live object stands for, or the object itself (`SelectLive`) | the level's own picks only |
| `shown`, `select::{matching, selected_object}`, `placement_matches`, `display`, `selection.bounds`, `path.points` | `mirror` | `scene() -> Option<LiveScene<'_>>`, `None` when the game runs another map | an empty `Scene` |

What needs the simulation ([level-view.md](../studio/level-view.md#what-needs-the-game)) is refused in a page with its reason. The renderer is the page's own and draws in it, so nothing starts, warms up or ends, `game.need` and `game.cost` are not among its calls, and the only memory to let go of is the page's.

Plain data the game and the viewport share needs no trait and sits with the viewport: `viewport/{gizmo_mark,placed,live_records}.rs`, and `CameraMode` in `camera.rs`. `play/` keeps when each is sent.

## The picture

`viewport/edit_picture.rs` (`EditPicture`) is the browser's. It keeps a `scenario_edit::render::Viewport` and a `LevelPicture` for the open level, draws them once a frame into one texture and answers its id; `World::picture` (`ui/screens/world/mod.rs`) puts it on screen as the item the viewport reads. It uploads again when the session's `markers_rev` or `placement_rev`, or the layers, change.

| Part | Drawn |
|---|---|
| the level's surfaces | yes, by their materials ([below](#the-levels-materials)), and by their base maps and their lightmap where those are not read or do not fit; the level's shape in grey until then |
| an area Geometry has edited | yes, in grey, in place of the art or the shape it was (`viewport/edited_surface.rs`) |
| collision, navigation, volumes | yes, by `scenario_edit::render::Viewport` |
| the light of the hour | yes, on the level and the ground (`app::environment::picture_light`): that of the level's own sky, else the time of day over the map's sun. No shadows |
| the ground's sheet | yes, in the colours of its layers (`viewport/ground_picture.rs`), over the level's shape; the blocks a stroke changed are uploaded again. In a map made here the sheet stands in for the ground that is built (`Viewport::leave_native_out`), and is not drawn while it is as built |
| the level's own sky, fog and mist | yes, by `level_picture::dress` and `level_picture::air`: the dome at 64 rows while a control is dragged and 512 at rest (a build's has more). A view with no perspective has none of them |
| the clouds with depth | by the game's own pass (`level_picture::clouds`), with their shade on the level, where the sky paints none; else the painted ones, whole. Their light is that of the level's own sky, else the hour's (`clouds_render::over_level`). While there is wind on them the picture is drawn every frame |
| water | yes, by `level_picture::dress`, in the colour of its look, with its ripples and what it mirrors of the level's own sky. Placed water is a flat pool in one colour (`viewport/water_picture.rs`) |
| placements | their models ([below](#the-levels-objects)); a mark where there is none |
| the sky model, the screen fog, the level's decals and plants | yes, by `level-view`'s layers ([below](#the-levels-sky-decals-and-plants)) |

`Viewport::render_worn` draws them in this order: the level and the ground, what the level wears, then every mark. What it wears reads the depth of the first and is hidden by it.

### The level's art

`h2_web::scenario::open_shape` reads the shape and [opening view](../studio/loading.md#opening-camera).
After the first frame, `crates/apps/studio/src/web/editor.rs` advances `ReadDetails` once per
frame, adding glass to the grid, decoding one structure or classifying
up to 512 collision surfaces. Another level number discards the read.
The page handles art separately (`Session::build_scenes` off).

`app/browser/level_art.rs` reads it afterwards out of the open map and the disc ([bytes read on demand](web-editor.md#bytes-read-on-demand)), a part a frame while the World is on show, and hands `EditPicture` a picture three times:

```text
 structures ─> lightmap pages ─> 1  grey, in the baked light
                                    └─> base maps, 64 texels ─> 2  its colours
                                          └─> as large as fit ─> 3  the last
```

Then the [materials](#the-levels-materials) take its place, some at a time. Each of the three is a sketch, as the [first pictures](../studio/level-view.md) of the renderer's process are (`native_view::sketch`, `Shape::plain_sketch`): base map times lightmap by the renderer's fixed pass, which needs none of the game's material programs. The pages are doubled for it (`sketch::as_bright`), as the game's programs double what they multiply, so what stays a sketch is as bright as its materials would be. What lights an object is read from the pages as they are stored (`LevelLights::of_shapes`).

| What | Most | Past it |
|---|---|---|
| structures (vertices and indices) | 96 MiB | the level stays its grey shape, and the log and the light button say why |
| lightmap pages, decoded | 48 MiB | all of them no wider than 512, 256 or 128 texels |
| base maps, decoded | 64 MiB | the same |

The module's memory does not grow, hence the limits. Before each step, and before each model, the page asks whether 128 MiB, and twice what the structures take, are still free (`shell::room_for`). When they are not, it reads no more: what is drawn stays, and the log and the light button say why. The decoded copies go once they are uploaded.

What a level of the disc takes of each, and how far apart the ground is that two of its structures have, is printed by `cargo run -p scenario-edit --example level_light -- DISC.iso 03a_oldmombasa`. It only reads.

- **The hour.** The lightmap holds the light the level came with. With a sky of its own or another time of day, the art is drawn in its plain colours, and `Viewport::set_based_surface` lays the light of the hour over it.
- **Edits.** An area with edits is left out of the art (`Viewport::leave_native_sections`) and drawn in grey as it is. Edits of tags made after the art was read do not show in it.
- **Paint.** Paint in Geometry (P) paints the texture under the pointer, as natively, into the same document the [Picture page](../studio/design/picture.md) has: it is undone there, and Save into the package writes it. The first drag on a texture waits for it to be read. When a stroke ends, or is undone, the art is read again with the paint laid over the disc's pictures (`ShownMap::with_painting`), so it goes through the materials too. The picture there is stays until the base maps are in, then the materials come back some at a time. A stroke made meanwhile shows after that. While the pointer is down the level does not change.
- **The light button**, and Z with nothing to keep to an axis: the light, or the plain colours (`LevelLook::view`, Game or Flat).

### The level's materials

After the third picture the page draws the level by its materials' own passes: bump and detail maps, glow, reflections from a cube, the holes in fences and leaves, glass and water. They are the renderer's process's layers (`scenario_edit::native_view::NativeLayers`), with their own layer 3 in their baked light, which Studio's shader preview draws by too. `native_view::materials` cuts a structure up by material, and `level_art.rs` reads some of them at a time:

```text
 Shape::whole ─> needs ─> decode ─> Shape::dressed ─> Viewport::dress_native
                 see-through first    ^── the next ──┘  the rest stays a sketch
```

| What | Most | Past it |
|---|---|---|
| the level's structures | 32 MiB | the level stays a sketch, and the log says so |
| bitmaps decoded at once | 32 MiB, 24 materials | the next ones wait |
| the materials' images on the device | 128 MiB | the rest stays a sketch, and the log says so |

- **A pass that does not draw.** A part whose layer 3 is refused stays a sketch, without its other layers, so there is no hole. The log counts the refused passes and names one.
- **See-through surfaces** are drawn back to front within the materials read together. They are read first, so that they are nearly always together.

### The level's live light

The renderer's process draws layer 3 by the game's world, `native_render::level_world::GameWorld`, in Retail or in Evolve's live light with its sun, its shadows and the light of its rooms. `GameWorld::read` compiles every material in one call. `native_view::live::Live` makes the same world of the same pieces in steps, beside the materials that are read:

```text
 Shape::whole ─> Live::new ─> Live::programs ─> take ─> Live::light ─> Live::finish ─> Viewport::light_native
                               ^── some materials ──┘    sun, rooms, holes
```

| What | Most | Past it |
|---|---|---|
| a structure's images in memory, as the blocks they came in | 48 MiB | the structure stays in its baked light |
| structures with a world of their own, each with its shadows | 3 | the same |

- **The fall-back is the materials in their baked light**, which stay on the device. After each frame `Viewport::settle_live` has them leave out the parts the game's world drew, and draw those it did not: a material whose program the device refuses keeps its baked light, and so does all of the structure when its world is refused.
- **What is said.** Beside the lamp is the choice of Retail or Evolve (`ui/screens/world/view.rs`). With no live light it is off and says why (`App::live_light_off`). When a part of the level goes without, the log says why, and a world the device refuses is among the picture's gaps.
- **Not in it.** The probe volume (`gi_volume`) is traced on a thread, so surfaces throw no light on each other. At another hour of the day the level is in its plain colours under that light, as without it.

Missing beside the level as the game draws it:

| Missing | Because |
|---|---|
| holes, in plain colours and at another hour of the day | those are the fixed pass's, and `native_render::gpu::GpuWorld::new` takes no alpha tests |
| moving textures in glass, decals and glow | those layers are planned at one moment (`plan_without_game`), in the process too |
| water and floors that mirror the level | the mirror is the frame graph's |

### The level's objects

The page draws placed objects by the layer the renderer's process draws them by: `level_view::scene::Lit` over `level_objects::host::HostObjects`, a `Level::scene` layer of the frame. Their programs, change colours, glow, reflections and what they carry are the desktop's code. `level-view`'s feature `process` holds what a page cannot run: the reader's threads, the draw loop and the socket. Without it the crate is the layers alone (`scene`, `carried`, `decals`, `plants`, `fog`).

`app/browser/level_objects.rs` loads them with `HostLoader` ([one by one](../../engine/native-render/objects/native-objects-host.md#one-by-one)), after the level's own surfaces: one definition at a time, those the most stand of first.

| What | Most | Past it |
|---|---|---|
| models: vertices, indices and the images they sample, on the device | 96 MiB | that kind and those after it that do not fit stay marks |
| the level's floors, whose lightmap lights what stands on them | 64 MiB | the objects are lit by the sky's sun alone |
| the ground their shadows fall on (`Lit::stand_on`) | 32 MiB | they cast none |

- **Once a kind.** A definition is uploaded once, however many stand of it, and an image once however many models sample it. Each placement is a draw of its own, as in the game.
- **Marks.** A placement with no model keeps its mark whatever Show says (`ViewportView::unseen`): one still to be read, one that does not fit, one that did not load. Properties says which (`App::mark_why`), and the log says how many kinds there are when the last is tried.
- **Edits.** A placement that moves, comes or goes is drawn where it is. Edits of the tags of its model made after it was read do not show.
- **Plain colours.** With the light off, and at another hour of the day, the objects are grey, by the renderer's own debug view: the sketch has no light for them there.
- **Halo 1 models** from another map are read at upload, outside a disc read, so they stay marks.

### The level's sky, decals and plants

`app/browser/level_scenery.rs` reads the rest of what the process draws, one thing at a time, and makes the same layers of it (`Sky::of`, `Fog::load`, `Decals::of`, `Plants::of`):

| Layer | Read | Drawn in |
|---|---|---|
| the fog of the first sky: the haze over the picture, and what the materials take of it | with the level's first colours | the baked light, unless the level has an air of its own |
| the sky model | after the fog | every look with a perspective, unless the level wears a sky of its own |
| the decals its structures place | after the materials, whose images do not fit beside a structure | the baked light |
| the plants it ships with | after the decals | the baked light |

- **What does not load** is a line in the log and one of the picture's gaps, with its reason. A read of more than the page keeps of the disc is one: the decals and the plants read every structure.
- **Decals are laid on the level's collision**, which is walked. `DiscBytes::lacks` stops a run that would walk zeroes.
- **Edits.** Decals and plants stay where the level has them, on an area that Geometry has edited too. A decal put down with World's Decal tool has its mark, and is drawn once the level is saved and opened again. The sets of `level.plants` are not drawn: their tool is native.

`ViewportView::draw` does not draw the level. Natively the running game or the [renderer's process](../studio/level-view.md) does: `ui/game_view.rs` shows its frame and hands over a `World` (the picture's place and the camera it was drawn from), and the viewport puts marks, gizmos and tools over it. `LevelView`, `Placements`, `follow_paint` and `upload_overlays` run only for `view.snapshot` (`draw_framed` in `crates/apps/studio/src/api/view.rs`).

The browser's picture follows the snapshot's path, kept between frames:

| Need | Today | In the browser |
|---|---|---|
| the picture | `draw_framed`: a new `scenario_edit::render::Viewport`, `LevelView` and `Placements` for each picture | the shell keeps the three and draws them each frame into a texture Dear ImGui samples |
| the first frames | up to `WARM_FRAMES` draws with a 20 ms sleep between | one draw a frame; what is not loaded yet is missing from it |
| `World` | the game's camera | `camera: *session.camera()`, `steer: true`, as `ui/level_editors.rs` does for `Stage::Studio` |
| the marks | the game's, or `picture_marks` over its frame | `picture_marks` alone, which holds the tools' marks too. `Placements::sync` still uploads the collision and navigation layers, and takes an argument that leaves out its own glyphs, so no placement is drawn twice. `set_overlays(false)` is no use here: it drops the layers with the glyphs |
| `Inputs` | `app::environment::level_inputs(app, now)` | `Land` (`viewport/edit_picture.rs`): the light of the hour, and what the level wears |

`draw_framed`'s part that makes and fills the three moves out of `api/` as a function over `&Desk`, and both builds call it.

### Shared with the renderer's process

`level-view` draws a level with no game, as the browser does, so the two share `level-picture`, and `Stage` holds no picture. `World` is the seam: the game, the process and the page each make one.

| Piece | Today | Shared as |
|---|---|---|
| the level's stages (built) | `level_picture::layers`, from `viewport/level.rs`, `app/pose_level.rs` and the process | `crates/tools/level-picture`: no socket and no process, and wasm32 builds it |
| one frame of a level (built) | `level_picture::LevelPicture::draw`, from `viewport::level::LevelView::draw` and the process | worlds, objects, collision, look and camera in, a `HostedFrame` out. The sky model and the lit objects are `Level::scene` layers the caller adds, since they are `level-objects`' and a tool crate may not depend on an extension; `level-view` and the page add the same ones (`level_view::scene`) |
| how it looks (built) | `level_picture::LevelLook`, whose fields are also `level.look`'s params | `viewport::level::Inputs::with_layers` makes it from the `Inputs` and the `Desk`'s layers |
| the placements | `Session::markers` at a `placement_rev`; `level.place` sends the whole list | nothing on `Stage`: both read the `Desk`'s `Session` |
| what the picture lacks | `level_picture::GAPS`, `viewport::level::Drawn::gaps` | the crate's list, shown in the page as in Studio |
| who draws the marks and the gizmo | `World::marks_by_game` and `World::gizmo_by_game` (built): the `Bridge`'s answer over the game's picture, false over the process's | the same two fields, false over the page's |

The process keeps what is its own: the socket, `OpenParams` with its paths, the reader thread, the picture's transports and `render.capture`.

## Callers outside the viewport

Callers that hold only `&App` pass the piece a function reads.

| Function | Called from | Takes |
|---|---|---|
| `mesh_tool::mesh_target` | `ui.rs`, `ui/modeling.rs` | `&Modeling` |
| `nav::label` | `api/nav_mesh.rs` | `&Session` |
| `playtest::{count_shown, refused_shown}` | `app/library.rs`, `api/view.rs` | `&playtest_shown::Shown` |

`api/view.rs` (`draw_framed`) holds `&mut App` and makes a desk.

## Dear ImGui and the rest

| Need | Where | Change |
|---|---|---|
| the gizmo (built) | `viewport.rs`, `lighting`, `camera_keys`, `gizmo_look` | `dear-imguizmo` with its `wasm` feature under Studio's `web`; the provider's build (dear-imgui-rs 0.23.0, `xtask`) compiles ImGuizmo in and exports it |
| `ui::controls::{begin_popup_below, open_popup_from, popup_anchor, fit_text, card_keep_out, record_overlay, CHEVRON}`, `ui::interact::{viewport, drop_target}`, `ui::outliner::placement_matches` (`ui/outliner/rows.rs`) | several | built under both features |
| the clock (built) | `viewport.rs`, `daylight`, `app/environment.rs`, `app/sky_pick.rs` | `timeline::host_clock::Instant`, which `play::presence` takes too (`placements.show`, `gizmo.show`) |
| the level's load | `level` (`Loading::start`) | `background::spawn_load` |
| the features (built) | `Cargo.toml`, `lib.rs` | `scenario-edit` with `native-preview`, `level-picture`, `gfx`, `editor-core` and `geometry-edit` for both; `viewport`, `camera`, `perf` and `theme` under `any(native, web)`, `app` and `ui` from the browser's files. A test of the web build alone leaves them out: their tests draw through the native headless frame |

## Order

Steps 1 to 6 change nothing on screen: they are native refactors the host's tests cover.

| Step | What | Shown by |
|---|---|---|
| 1 (built) | `viewport/level.rs` takes its `Inputs` and names no `App`; `app::environment::level_inputs` makes them; the host clock | `api/tests/env_tests.rs` |
| 2 (built) | the outside callers above; `Log` as a struct | `app::log::tests` |
| 3 (built) | `StageAction` with `From`, and the viewport's action lists on it | `viewport::action::tests`, the pick and picture tests |
| 4 (built) | `Desk` and `App::desk`; the files that only read it (`nav`, `gameplay`, `spots_overlay`, `playtest`, `readiness`, `decals`, `paint`, `picture_marks`), and `mirror::label_sources` | `app::desk::tests`, and their own with `app.desk()` |
| 5 (built) | `DeskMut`, then one tool a commit: its calls to `impl DeskMut`, its file to `&mut DeskMut`, its `world` and `overlay` to `&Desk`. `water` with `path_tool`, then `place_tools`, `blockout` with `plan`, the BSP tools, `encounters`, `cinematics`, `game_setup`, `lighting`. What dispatches, or edits a tag, is step 6's | each tool's tests |
| 6 (built) | `Stage`, `Live`, `Sky` and `MapFiles`; `ViewportView::draw` and the dispatching files on them; `App` implements them (`app/stage.rs`) | the viewport's tests, which pass an `App` as the stage; a native Studio, paired and not, and with the renderer's process on show beside a paired game |
| 7 (written, not yet run) | the modules build under `web`; the browser's `App` implements `Stage` with `session`, `layers` and `tool_options`, the tools off; `EditPicture` draws the picture | the wasm32 check, then a level in the page |
| 8 | tools turned on in the browser one at a time, as their host calls go | each tool in the page |

Steps 2 to 6 touch files the component kit changes, so they wait for it. Step 1 touches `viewport/level.rs`, `app/environment.rs` and `api/view.rs` only.

## Open points

- `tags` in the browser: `TagDoc` is there; the desk's decals still need `fx` to build, or stay off.
- The size of the browser module with these crates in it.

## Not verified

- The lists come from reading the source with test modules left out, so a helper may use a field not listed. The calls through `App`'s own methods are followed; those through free functions are followed one level.
- `dear-imguizmo` has not been linked against Studio's provider build. The provider's exports have its functions (dear-imgui-rs 0.23.0, `xtask`, `build-cimgui-provider`).
- A level has not been drawn in the page.

## Related

- [studio-crates.md](studio-crates.md): the crates below the viewport, the device, threads and memory.
- [web-editor.md](web-editor.md): Studio's browser build.
