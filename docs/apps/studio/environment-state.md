# The day's and the light's state and undo

Status: Built. Tested with no game.
Code: `crates/apps/studio/src/play/local.rs` (`hub`, `rows`, `set`, `layer`), `crates/apps/studio/src/play/engine.rs` (`Engine::set_param`, `refresh`, `pump_sun`, `Play::engine_pump`), `crates/apps/studio/src/play/engine/light.rs` (`Lighting`, `lighting_params`, `sun_params`), `crates/apps/studio/src/play/engine/page.rs` (the browser's `Engine`, which keeps the values with no game), `crates/engine/native-render/src/hot_params.rs` (`declare`), `crates/apps/studio/src/app/environment.rs` (`seed`, `put`, `apply`, `world`, `sync_world`), `crates/apps/studio/src/app/environment_undo.rs` (`History`, `Step`, `set_dial`, `note_draft`, `note_world`, `note_clouds`, `App::environment_undo_redo`). Tests: `play::engine::tests`, `app::environment_undo::tests`, `app::environment::tests`, `api::tests::env_tests`.
Switch: none.

The World's [Sky and Light tools](light-lens.md) need no game. This page says where
its values live and how Cmd+Z takes them back.

## Where the values live

Studio holds the values itself, with no game paired
(`play::local`, `play::engine::Engine`). The renderer's tunable values
are process-global state its passes read each frame; they are declared
once as parameters on the `hot_render` hub
(`native_render::hot_params::declare`, the same declarations the game's
`render.param` lists) and Studio writes them there, in its own process.
`local::rows` lists them in the shape of a `render.param` answer, so the
dials read them as they always did. A value the renderer leaves to the
map (`sky.*`, `atmo.*`, `fog.aerial`, `moon.strength`) shows the value in
force.

| Value | Seeded from | Written to |
|---|---|---|
| The atmosphere (`sky.*`, `atmo.*`, `fog.aerial`) | the map's `sky-light` item (`level_light::sky_light_package::ensure_in`, once a map opens in the tool) | `native_render::atmosphere` |
| The time of day, the cycle, the sun | the map's saved environment (the draft, `environment::seed`, `put`) | `sun_live` (`sun.time`, `sun.time.speed`, `Engine::pump_sun`) |
| The world | the map's `wrld` tag (`environment::world`) | `day_cycle::set_world` (`environment::sync_world`) |
| The lightmap knobs | their defaults | `options` |
| Night (`moon.*`, `night.*`), per map | the map's saved environment (`EnvDoc::night`); a dial it does not set is at its preset | `day_cycle::set_night` (`environment::night::put`) |
| Dynamic's adaptive exposure, per map | the map's saved environment (`EnvDoc::exposure`) | the paired game (`play/env_sync.rs`), and the game at map load; Retail bypasses it |
| The cloud layer | the map's `clds` tag | `sky_clouds` (`clouds.*`, [Clouds and the world as tags](light-lens.md#clouds-and-the-world-as-tags)) |

An edit of the world moves the sun, the moon and the stars in Studio's own
picture at once: `world_tag::set` puts the world in force, and
`Play::engine_pump` checks it once a frame, so an undo, a revert and a
tag edit from the Tags tool reach the sky too.

## Undo

Cmd+Z in the Sky tool takes back the last of these edits, whatever kind
(`App::environment_step`): a dial, the time of day or sun, the map's world or
the clouds. Many colours
[changed together](design/colour.md#change-many) are a step of the map's own
Cmd+Z, and of this list too. The edits are listed in the order they
were made; a drag is one step (changes of one control within half a second
join), and a typed value is one step of its own the moment it commits, so
Cmd+Z right after typing takes it back. While a field is still being typed
in, Cmd+Z is the text's own.

Each edit is one step of one list:

| Edit | Its step is in |
|---|---|
| Clouds or world, on an open map that holds the `clds` or `wrld` tag | the tag document's steps. They are in the map's timeline whatever tool is in hand, and the Sky tool takes them in their turn |
| Clouds or world, on a map with no such tag | the Sky tool's list (`app::environment_undo`), which keeps the draft before it |
| Every other edit of the sky | the Sky tool's list |

A new change in the Sky tool drops what was undone of its list and of those
tags (`App::sky_made`). The map's own Redo, which follows the tool's when that
has none, leaves the dropped ones out too (`App::tags_undone`).

A cloud drag that is put back is no step (`clouds::take_back`). The unsaved
clouds, which are what differs from the source, follow the tag's Undo and Redo
(`clouds::sync`).

Some tools change more than one document:

| Tool | Changes |
|---|---|
| Fog | the air of a map made here, which is an edit of its sky; the mist, which is the level's |
| Light | the dials; the level's lights |
| Water | the level's own water, which is an edit of this list; the rectangles of water ([water.md](water.md)); the ground ([ground.md](ground.md)) |

Each history numbers its steps on the counter the map's other steps are
numbered on ([click-to-edit.md](click-to-edit.md#undo-save-and-live-apply)),
and with one of these tools in hand those of its documents are in the map's
timeline (`app/map_undo.rs`, `Stack`). Undo and Redo go in the order the changes
were made. A new change in one document drops what was undone in all of them
(`App::map_made`). The ground's file keeps its steps: those it had when the
level was opened come before every change made since.

A tool with a document of its own keeps the document's steps in `Steps`
(`app/step_order.rs`), which has the numbers and that rule, and adds a `Stack`
for it.

**Test** `undo_with_the_fog_tool_takes_the_air_and_the_mist_in_the_order_they_were_changed`,
`a_change_of_the_air_or_the_mist_drops_what_was_undone_of_both`,
`undo_with_the_light_tool_takes_a_dial_in_its_turn`,
`undo_with_the_water_tool_takes_the_three_documents_in_the_order_they_were_changed`,
`a_change_of_one_of_the_three_drops_what_was_undone_of_all`,
`the_steps_the_ground_s_file_has_are_before_all_that_are_made`,
`each_undo_takes_one_change_of_the_clouds_back_whatever_tool_is_in_hand`,
`the_clouds_and_the_level_s_own_steps_are_taken_in_the_order_they_were_made`,
`a_dial_and_the_clouds_are_taken_in_turn_and_a_new_change_drops_what_was_undone`,
`a_drag_that_is_put_back_leaves_no_step_and_takes_no_other`,
`the_unsaved_clouds_go_with_undo_and_redo`,
`a_change_of_the_world_is_one_step_whatever_tool_is_in_hand`.

## Time of day

The map's time of day is a property of the map: saved with it, and the map
loads at it, in game too. The first place to change it is the bar along the
foot of the level viewport, shown while the Light or the Sky tool
is open (`daylight::wanted`), as the sun's handle is:

```text
 ┌ viewport ─────────────────────────────────────────────────────────────────────┐
 │                         ☀  <- the sun's handle: drag it over the dome           │
 │                                                                                 │
 │ [▶] |▓▓▓▒▒░░░░░░░░☀░░░░░▒▒▓▓▓| 14:20  Dawn Noon Dusk Night  Day = 24 min ▾  Static ▾  ☁ ──●── 40% │
 └─────────────────────────────────────────────────────────────────────────────────┘
```

| Part | Does |
|---|---|
| Track | the 24-hour day, night dark, dusk warm, day light, the sun (by day) or the moon (by night) riding it at the hour. Click or drag: the hour follows the pointer to the minute, and the viewport and a paired game follow each frame it changes (`environment::set_hour`, one send a frame) |
| Clock | the hour shown; `Sky's sun` when the map keeps the sky tag's own sun; `Custom sun` with **Reset** when the sun was dragged off the day's path |
| Dawn, Noon, Dusk, Night | 06:30, 12:00, 17:30, 00:00 (`environment::PRESETS`); dropped when the viewport is narrow |
| ▶ / ❚❚ | Play runs the day from the hour shown (cycle); Pause holds it there (static at that hour) (`set_playing`) |
| Speed ▾ | how long a day takes: 1 min, 6 min, 24 min, 2 h or Real time, the map's world's day (`wrld` `day_length_hours`, else its kind's: a planet's 24 h, a ring's 1.25 h), at most 24 h (`environment::speeds`, `set_speed`); a running day carries on from where it is |
| Cycle type ▾ | Static, Cycle, Scripted (below); its tooltip says what each does |
| ☁ and slider | on a level whose clouds are its sky's own, the cover of the nearest Clouds layer of that sky (`App::sky_set_cover`). On any other the `clds` tag's cover, clear to overcast (`app::clouds::set_cover`, a tag edit, live while it drags); once changed the icon puts the saved tag's back; `None` on a map with no `clds` tag. In the browser the cover is of the clouds the page keeps ([clouds-editor.md](clouds-editor.md#in-the-browser)) |

**The sun's handle.** The sun is drawn in the sky where it stands, the moon
instead at night. Grab either and drag: the sun follows the pointer over
the dome (`environment::set_sun`; the moon drags the sun to its opposite).
Where the map's world puts the sun at some hour within 3 degrees
(`hour_on_path` over the world's day, `PATH_SNAP_DEGREES`), the bar takes
that hour; elsewhere the sun stands where it was dropped as a custom sun
(static, a running cycle paused; saved as `sun {yaw, pitch}`) until
**Reset** or a new hour. A click on the handle also selects the sun.

On a scripted map the track is dimmed and names the script that moves the
sun, when the map's scripts call `time_of_day_*`, `sun_*` or
`cloud_cover_*` (`environment::scripted_by`, [haloscript.md](../../formats/hs/haloscript.md),
"Host builtins"), so a campaign mission can change the time mid-mission.
