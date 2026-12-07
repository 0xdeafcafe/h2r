# The Environment tool: time, weather, sky, lighting and bake

Status: Built. Tested on a fake game; not yet tuned against a running one.
Code: `crates/apps/studio/src/ui/light.rs` (`draw`), `crates/apps/studio/src/play/look.rs` (`dials`, `control_of`, `plan_save_light`, `plan_save_all`, `write`, `write_files`), `crates/apps/studio/src/play/engine.rs` (`Engine::set_param`, `Play::engine_pump`, `params_pump`), `crates/apps/studio/src/api/world.rs` (`light.params`, `light.set`, `clouds.save`, `sky_light.save`); the Bake and Recipe groups: `crates/apps/studio/src/ui/light_bake.rs`, `crates/apps/studio/src/app/light_bake.rs` (`parse_log`, `App::light_bake_start`, `light_bake_status`, `light_bake_settle`), `crates/apps/studio/src/app/light_recipe.rs` (`RecipeStore`, `PackageStore`), `crates/apps/studio/src/play/light_reload.rs`, `crates/apps/studio/src/api/light_bake.rs`, the game's `crates/extensions/game-render/src/lightmap_state.rs` (`reload`); the power tools in `crates/apps/studio/src/ui/light_ab.rs`, `ui/light_inspect.rs`, `app/light_sets.rs` (`quick`, `Term`, `capture`, `plan_apply`, `SetStore`, `store`), `app/light_inspect.rs` (`lights_of`, `match_pick`, `Inspector`), `play/light_tools.rs` (`Play::light_tools_pump`, `frame_light`) and `api/light_tools.rs` (`light.sets`, `light.view`, `light.inspect`). Tests: `play::look::tests`, `play::engine::tests`, `api::tests::world_tests`, `app::light_bake::tests`, `app::jobs::catalog::tests`, `game_render::lightmap_state::tests`, `app::light_sets::tests`, `app::light_inspect::tests`, `api::tests::light_tools_tests`.
Code (Environment): the viewport's bar and sun handle `crates/apps/studio/src/viewport/daylight.rs` (`Daylight::run`), `crates/apps/studio/src/ui/light_env.rs` (`time`, `sun_path`), `crates/apps/studio/src/app/environment.rs` (`EnvironmentStore`, `store`, `apply`, `set_hour`, `set_kind`, `set_sun`, `reset_sun`, `set_playing`, `set_speed`, `world_of_map`, `hour_on_path`, `preview`), `crates/apps/studio/src/app/environment.rs` (`speeds`, `world`), `crates/apps/studio/src/api/environment.rs` (`env.get`, `env.set`, `env.sun`), the saved doc `crates/platform/sky-light/src/environment.rs` (`EnvDoc`, `Start`), the game's load-time read `crates/extensions/game-render/src/sky_light_package.rs` (`start_environment`), Studio's preview pass `crates/tools/scenario-edit/src/render/day_light.rs` (`DayLight`, `DayPass`). Tests: `app::environment::tests`, `api::tests::env_tests`, `sky_light::environment::tests`, `game_render::sky_light_package::tests` (`a_map_load_reads_its_saved_environment`), `scenario_edit::render::day_light::tests`, `native_render::sun_cycle::tests`.
Switch: none.

The Map home's **Environment** tool holds everything that sets how the
open map is lit: the time of day, the weather, the sky, the lighting and
the bake. Each live dial is one of the paired game's own `render.param`
parameters, changed live; the rule is that the tool lists every parameter
the game lists and no others. The clouds and the world are not dials: they
are the map's `clds` and `wrld` tags, edited as tag data and saved into
their `content/sky` sources ([Clouds and the world as
tags](#clouds-and-the-world-as-tags)).

## How it works

Open a level, then pick **Environment** in the Map home's tool row
([studio-redesign.md](studio-redesign.md#two-homes)), or **View >
Environment** (Shift+Cmd+L, also in the command bar). The tool reads top
to bottom in the order a user reaches for it:

```text
 Lighting · Dynamic ▾                                always: Retail, Evolved or Dynamic
 Time and weather                                    always
   14:20 · the sun stands still · saved              read-out of the viewport's time bar
   Sun strength ──●── 1.00     [Sky's own sun]       Static only
   [Save environment]  Revert
   Clouds                                            the map's clds tag
     clds sky\clouds · tags/ascension.clds.yaml     or [Add clouds]
     Coverage ──●──   Altitude ──●──   …   [Save clouds…]
   World                                             the map's wrld tag
     wrld sky\world · tags/delta.wrld.yaml          or [Add world]
     Kind [Planet|Ring|Fixed]  Tilt ──●──  Day length ──●──  …  [Save world…]
 Sky
   sky.* atmo.* fog.aerial dials   [Save to map…]
   Volumetrics                vol.* dials
   ▸ Sun path                 elevation over the day
 Lighting and bake
   Lighting · Dynamic         or [Use Dynamic lighting]
   Lightmaps                  lightmap.* dials
   Live bounce                gi.* dials
   Bake                       BSP, tier, [Bake], result, [Reload game]
   Recipe                     the map's lightmap recipe
 ▸ Power tools                folded
     Quick row · A/B · Term view · Other values · Lights
```

| Part | Shows without a game | Holds |
|---|---|---|
| Lighting | yes | the game's lighting mode (`ui::play::lighting_menu`, the World's Lighting menu too); Studio's game starts under Dynamic |
| Time and weather | yes | [Time of day](#time-of-day): the hour and cycle as the viewport's time bar has them, the sun's strength, **Sky's own sun**, **Save environment** and **Revert**; the `clds` tag's fields and **Save clouds…**, the `wrld` tag's and **Save world…** ([Clouds and the world as tags](#clouds-and-the-world-as-tags)) |
| Sky | the sun's path | the sky and atmosphere dials and their **Save to map…**, the haze and shafts, the sun's path over the day |
| Lighting and bake | Bake and Recipe | the lighting choice, the lightmap and live bounce dials, [Bake](#bake) and [Recipe](#recipe) |
| Power tools | no | the [Quick row](#quick-row), [A/B](#ab), the [Term views](#term-views), any parameter no group takes, and the [per-light inspector](#per-light-inspector) |

Under the Lighting menu the tool carries Dynamic's one status line: the
game's bake of the live bounce with its progress, or why Dynamic is not
live ([game-view.md](game-view.md), "Lighting").

The hour, the presets, the day's length and the cycle type have one set
of controls, the viewport's time bar. The tool reads them back in one
line and does not repeat them. The sun's yaw and pitch by hand are the
sun handle in the viewport's sky and the Sun strip of the viewport's
Lighting menu ([game-view.md](game-view.md), "Sun").

| Group | Parameters | Control |
|---|---|---|
| Sun | `sun.*`, the Sun strip of the viewport's Lighting menu (`world.sun`, [game-view.md](game-view.md), "Sun"); the tool draws none of them | time of day (midnight to midnight, noon in the middle: sent as `render.sun`'s `time` in clock hours, so the game moves the sun, and the moon at night, the way the map's world turns, [dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night"), sweep, yaw, pitch (-90 to 90; either stops the time), strength; under Lighting Dynamic, else **Use Dynamic lighting** |
| Lightmaps | `lightmap.scale`, `lightmap.source`, `lightmap.view` | a slider; a menu of the sets (the Lighting row's, Retail, Rebaked); a menu of the view's terms |
| Live bounce | every `gi.*` ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Dials") | `gi.bounce`, `gi.bounce.view`, `gi.exposure.auto` switches; `gi.view` a menu of the terms; the others sliders (`gi.sky`, `gi.lamps`, `gi.glow`, `gi.exposure` 0 to 4; `gi.fill`, `gi.bounce.gain`, `gi.water` 0 to 2; `gi.floor` 0 to 0.2; `gi.bounces` 0 to 8; `gi.shoulder` 0 to 1.5) |
| Clouds | not drawn as dials: the `clouds.*` params are render overrides over the `clds` tag (`clouds.set`); the Clouds group says how many are set and **Clear** resets them | |
| Other values | any other parameter, the `moon.*` and `night.floor` dials among them | a slider, folded (`moon.on` a switch); `shadows.source` and `ao.source` a menu of their values |

```text
tool drawn ──> params_wanted ──> pump: render.param (list) + render.clouds, every 2 s
dial moved ──> Engine::set_param: row shows it, one Ask::Param (a later move replaces it)
pump ──> render.param {name, value} ──> game draws it next frame
atmosphere set sent ──> render.clouds again 250 ms later (Save to map waits for it)
```

A list answer that was sent before a set keeps the set's row until the set's
own answer arrives (`Engine::param_answered`).

## Time of day

The map's time of day is a property of the map: saved with it, and the map
loads at it, in game too. The first place to change it is the bar along the
foot of the level viewport, shown whenever a level is open:

```text
 ┌ viewport ─────────────────────────────────────────────────────────────────────┐
 │                         ☀  <- the sun's handle: drag it over the dome           │
 │                                                                                 │
 │ [▶] |▓▓▓▒▒░░░░░░░░☀░░░░░▒▒▓▓▓| 14:20  Dawn Noon Dusk Night  24 min a day ▾  Static ▾  ☁ ──●── 40% │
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
| ☁ and slider | the `clds` tag's cover, clear to overcast (`app::clouds::set_cover`, a tag edit, live while it drags); once changed the icon puts the saved tag's back; `None` on a map with no `clds` tag |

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

### Studio's preview

Studio's own viewport draws the time of day on the level, with no game:
the sun on the map's world (`day_cycle::World::sun_at`, the world from the
map's `wrld` tag as Studio edits it, `environment::world`), the
moon after sunset (`day_cycle::light_of`), the open sky's light and the
painted sky darkening and warming through dusk to a cool night, and the
cloud cover, once changed from the one the map was built with, dimming
and greying the sun, cooling the sky's light and greying the sky
(`environment::preview`, [The cover's weather](#the-covers-weather)).
One full-screen pass (`render/day_light.rs`) relights the native world's
lightmapped picture by the light now over the light the bake holds: the
surface normal from the depth buffer, `(0.45 ambient + 0.55 light n.l) /
(0.45 + 0.55 n.l_tag)`, sky pixels by the sky's ratio, fogged ones leaning
to the ambient by the map's fog. At the sky tag's own sun with no cloud
set every ratio is 1 and the picture is the map's.

| | Studio's preview | The paired game |
|---|---|---|
| Sun direction, rise and set | the map's world, as the game | the map's world |
| Moon | casts at 0.3 of the sun (`PREVIEW_MOON`) so its direction reads | `moon.strength` (1/70) over the night floor and exposure |
| Shadows | none: a facing term only | cascades |
| Sky and fog | a tint ratio (night 0.14, `PREVIEW_NIGHT`; warm twilight) | the atmosphere model, `SkyTint`, fog tint |
| Clouds | the cover's weather over the light and the sky | the volumetric layer, lit by the tag's fields |
| Bounce | none | the live solve |

The paired game is the real look.

### The cycle and the save

The tool's **Time and weather** rows show the same state in one line
(the hour and what the cycle does, and whether it is saved), with the
sun's strength, **Sky's own sun** for a static map, Save and Revert. Its
**Sun path** fold draws the sun's elevation over the day with the hour
marked.

| Cycle type | Saved | On the game, live and at every map load |
|---|---|---|
| Static (retail) | `hour`, a dragged `sun {yaw, pitch}`, or neither: the sky's own sun | `sun.time` at the hour on the map's world, `sun.time.speed` 0; a dragged sun as the Sun strip's yaw and pitch, which stop the clock; on a game without `sun.time`, the Sun strip's `render.sun` pose of the hour (`sun_cycle::pose`); neither: `sun.time` NaN and `reset` |
| Cycle | `period_minutes`, `start_hour` | `sun.time` at the start hour, then `sun.time.speed` = 24 / (minutes × 60) clock hours a game second (`sky_light::environment::speed_of`); the game walks the day on its world ([agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md)) |
| Scripted | the type alone | `sun.time.speed` back to 0; the sun is the map's script's (`time_of_day_set`, `time_of_day_fade`, `sun_set`, `sun_sweep`, [haloscript.md](../../formats/hs/haloscript.md)) |

`strength` multiplies the day's light (the Sun strip's scale). A change
goes on the game at once, under Lighting Dynamic, which a change chooses.
Under Cycle the bar and the tool's line run with Studio's clock from when the
cycle was put on the draft; the game's own hour is `render.sun`'s
`cycle.hour`. **Cycle** is off, with the reason, on a game that lists no
`sun.time.speed`.

`env.get` groups the game's dials by name as `panels`
(`environment::PANELS`): Sky & atmosphere (`sky.*`, `atmo.*`, `haze.*`),
Clouds (`clouds.*`), Fog & volumetrics (`vol.*`, `fog.*`, `rays.*`,
`shafts.*`) and Lightmaps (`lightmap.*`).

**Save environment** keeps the draft's time of day for the map through
one trait, `environment::EnvironmentStore`, which one function picks
(`environment::store`). The store in use is one JSON file a map,
`<data root>/environment/<map>.json` (`sky_light::environment::EnvDoc`:
`cycle`, `hour`, `sun`, `period_minutes`, `start_hour`, `strength`); the
`atmosphere` tag takes its place by a new store and that one function.
The file holds no cloud fields: a save writes none and a read drops any,
since the clouds are the `clds` tag's. **Revert** puts the saved time
back.

**At a map load** the game reads the same file
(`game_render::sky_light_package::start_environment`, from the map load
that installs the `content/sky` items) and puts its `Start` in force:
`sun.time` and `sun.time.speed`, a dragged sun's angles and the strength. A map
with no file keeps its own sky; a file that does not read is logged once
and changes nothing. `render.clouds`' `sky_light` answer carries the doc
in force as `environment`.

## Sky, clouds and sun in the viewport

Code: `crates/apps/studio/src/app/sky_pick.rs` (`open_sky_pick`, `has_clouds`, `lights`, `handles`, `light_at`), `crates/apps/studio/src/viewport.rs` (`open_sky`, the sky hover in `ViewportView::draw`), `crates/apps/studio/src/viewport/tools.rs` (`tool_input`), `crates/apps/studio/src/ui/inspector/sky.rs` (`draw`, `SKY_FIELDS`), `crates/apps/studio/src/ui/light_sky.rs` (`clouds_head`, `cloud_rows`), `crates/apps/studio/src/app/clouds.rs` (`fields`), `crates/apps/studio/src/fields.rs` (`panel_only`), `crates/apps/studio/src/api/view.rs` (`pick`). Tests: `app::sky_pick::tests`, `app::clouds::tests`, `api::tests::view_pick_tests`.

Everything in the level viewport's sky is clickable. What a plain left
click (no Alt, no tool armed, the objects mode) picks, in order:

| Under the pointer | Hover | Click |
|---|---|---|
| The time bar | its controls' own | the bar's control |
| The sun's or the moon's handle (within 14 points, `sky_pick::REACH`) | ring and "Sun · drag to move the sun, click to edit" | picks the **Sun** (a drag moves it, above) |
| A live object, placement, volume, navigation pick or collision surface | the placement's hover | selects it as ever, and lets go of any sky pick |
| A shown surface with nothing on it | none | clears the selection and the sky pick |
| Open sky, at least 12 degrees up (`sky_pick::CLOUDS_ABOVE`) while the map has a cloud layer | a thin rule along the picture's edge and "Clouds · click to edit" | picks the **Clouds** and clears the selection |
| Open sky lower down, or any open sky with no cloud layer | the rule and "Sky · click to edit" | picks the **Sky** and clears the selection |

Open sky is a ray no pick takes and no shown surface meets
(`viewport::open_sky`). Studio's viewport draws no volumetric clouds, so
the clouds are the high band of the open sky, not a shape: a map has a
cloud layer when it has a `clds` tag (as `clouds::find` last read it), its
draft sets a cloud field or a paired game lists `clouds.*` params
(`sky_pick::has_clouds`).

The handles stand where `sky_pick::handles` projects the sun and the
moon; the viewport and `view.pick` use the same functions. A scripted
map's handle takes no click: the sky behind it does. Selecting a
placement, volume, surface or navigation pick lets go of the sky pick
(`EnvState::picked`).

While something of the sky is picked the inspector shows its panel, with
**Sky | Clouds | Sun** above so each is one click away:

```text
 [ Sky | Clouds | Sun ]
 Time of day                        Clouds                           Sun
  Hour   h  ───●──────── 14:20       Coverage ─────●─── 0.55           Yaw    °  ──●───────
         [Play]  24 min a day ▾      Altitude ──●────── 1800           Pitch  °  ────●─────
  Cycle     [Static|Cycle|Scripted]  Wind x   ─●─────── 7.5            Strength  ───●──────
         [Save time of day]          …every cloud field                       [Reset]
 Sky tag  ascension_sky  Open tag    [Undo] [Save clouds]              + Time of day
  model, rotation, lights, fog_a, fog_b, block_58, clear/fallback/indoor colours
```

| Panel | Shows | Writes through |
|---|---|---|
| Sky | the time of day (hour, Play or Pause, speed, cycle type, Save) and the sky tag's fields that matter up front (`SKY_FIELDS`: the dome model and turn, the sky lights' direction, flare, colour and power, the fogs, the atmosphere and fallback colours), found from the open scenario's skies (`ui::sky::sky_tag`); **Open tag** shows every field | `environment::set_hour`, `set_playing`, `set_speed`, `set_kind`, `save`; the field panel (`fields::panel_only`), so an edit, its undo and its scope are any tag field's |
| Clouds | where the `clds` tag lives, **Add clouds** for a map with none, every cloud field, coverage first (`clouds::fields`: every `sky_clouds::FIELDS` name valued from the tag now); the range is `play::look::control_of`'s. A field changed since the source has the reset mark | each slider is a tag edit (`clouds::set_field`; the drag's first frame begins one undo step); **Undo** (`clouds::undo`), **Save clouds** (`clouds::save`, into the source) |
| Sun | yaw and pitch (the sun's or the path's now), strength, **Reset** for a custom sun, then the time of day | `environment::set_sun`, `set_strength`, `reset_sun` |

The panel's rows are the Environment tool's (`ui::light_sky`); both edit
the `clds` tag ([Clouds and the world as tags](#clouds-and-the-world-as-tags)).

`view.pick {uv, select?, size?}` answers what a click at `uv` (0 to 1 over
the picture) would pick, with the same tests in the same order, and with
`select: true` does what the click does
([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

## Clouds and the world as tags

Code: `crates/apps/studio/src/app/clouds.rs` (`find`, `CloudTag`, `now`, `set_field`, `set_cover`, `weather`, `Weather`, `mirror`, `reset_live`, `undo`, `pending`, `plan_save`, `save`, `plan_add`, `add`, `fields`, `json`), `crates/apps/studio/src/app/world_tag.rs` (`find`, `WorldTag`, `now`, `set`, `with_kind`, `apply_json`, `plan_save`, `save`, `plan_add`, `add`), `crates/apps/studio/src/app/sky_tags.rs` (`item_of`, `doc_tag`, `write_root`, `set_field`, `plan_add`), `crates/apps/studio/src/ui/light_sky.rs`, `crates/apps/studio/src/api/world.rs` (`clouds.save`), `crates/apps/studio/src/api/environment.rs` (`env.set` `cloud_cover`, `world`). Tests: `app::clouds::tests`, `app::world_tag::tests`, `app::sky_tags::tests`, `api::tests::env_tests`, `api::tests::world_tests`.

A map's cloud layer is its `clds` tag and its world its `wrld` tag
([clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag",
has the fields; [day-night.md](../../engine/native-render/lighting/day-night.md)
the world). Studio reads and writes them as tag data, in two places:

| Where | Found as | An edit |
|---|---|---|
| The open map's tag document | the first tag of the group, while the document is the map's (`sky_tags::doc_tag`) | writes the tag's root (`sky_tags::write_root`): an ordinary tag edit, one undo step a drag, and on a paired game an `edit.batch` the game puts in force at its next frame (`game_core::sky_tag_store::written`) |
| The `content/sky` source | the last `tag` item whose `maps` take the map and whose source ends `.clds.yaml` or `.wrld.yaml` (`sky_tags::item_of`), in the package the game read, else the checkout's | kept over the source in the draft (`EnvState::draft.clouds`, `world_draft`) while the open map holds no such tag (a map not built with the item yet) |

```text
 slider / env.set / time bar ──> clouds::set_field ──┬─> tag document's clds root
   (the cover: set_cover,                            │     │  undo step, Pending
    coverage + its weather)                          │     └─> edit.batch ──> game, next frame
                                                     └─> no tag in the open map: the draft
                                                           └─> clouds.<field> render.param ──> game
 Save clouds… ──> clouds::plan_save: the fields that differ from the source
              ──> each `fields:` line rewritten in place, comments kept
              ──> read back (sky_clouds::tag::read_source) == the layer, else refused
              ──> review, Write ──> tags/<name>.clds.yaml
```

| Action | What it does |
|---|---|
| A cloud row | `clouds::set_field`: the value checked (`SkyClouds::check`, refused out of range), then the tag (or the draft) |
| The time bar's cover, `env.set {cloud_cover}` | `clouds::set_cover`: `coverage` and the light fields its weather moves ([The cover's weather](#the-covers-weather)), as one edit by the same rules |
| A world row, `env.set {world}` | `world_tag::set`: the whole root, checked (`SkyWorld::check`); a kind change drops the values that mean nothing on it (`with_kind`); a value cleared clears its `own_` bit |
| Reset on a row | the source's value back (a world value: its `own_` bit cleared) |
| **Save clouds…**, **Save world…**, `clouds.save`, `env.set {save}` | the fields changed since the source, written into it after the review; off with the reason when nothing changed or no item takes the map. A source shared with other maps changes theirs too, and the head line says which |
| **Open the Clouds editor**, a click on the clouds in the viewport | the [Clouds editor](clouds-editor.md): the layer in 3D, its style tiles (`clouds.style`) and its handles, each edit a `clouds::set_fields` tag edit by the same rules |
| **Add clouds**, **Add world**, `clouds.save {add}` | a map no item takes gets `tags/<map>.clds.yaml` (or `.wrld.yaml`) from the open map's tag, else the defaults, and an item naming it alone, last in `package.toml`; the map takes it from its next build |
| The time bar's Real time | the world's day length (`environment::speeds`) |

### On the game

How a cloud edit reaches a paired game depends on where it went
(`clouds::mirror`):

| The edit went to | On the game |
|---|---|
| The tag document (the open map holds the tag) | the `edit.batch` above; a `clouds.<field>` override on the moved fields (Studio's or one `clouds.set` set) is reset, since it would hide the edit |
| The draft (the open map holds no `clds` tag) | each moved field as its `clouds.<field>` `render.param`, over the game's own tag, noted in `EnvState::cloud_live`; a field back at the source's value is reset. The overrides Studio sent are reset when the environment moves to another map (`environment::ensure`), as the game keeps them across map loads |

With no game paired nothing is sent. Studio's own pictures (the Clouds
editor's march and the viewport's [preview](#studios-preview)) read the
layer now (`clouds::now`), the tag document's or the draft's, so they
follow an edit with or without a game.

A `clds` tag built before the root's last field (`offset`, a root shorter
than `sky_clouds::tag::SIZE`) is not read, by Studio (`clouds::find`
names it in `problem`) or the game (`sky_tag_store::read_clouds`): the map
is built again.

### The cover's weather

The cover is weather, not only a share of cloud. `clouds::set_cover`
writes `coverage` and moves the layer's light fields with it, all as one
edit, by `clouds::weather` (factors over a clear sky's):

| Field | At cover c (full cover, c = 1) |
|---|---|
| `sun_strength` | × (1 − 0.8 c): a dimmer sun |
| `sun_tint` | towards × (0.82, 0.86, 0.92): a greyer, cooler sun |
| `ambient` | towards × (0.72, 0.8, 0.95): a cooler, dimmer sky light |

The fields move by the change from an anchor's cover to the new one
(`Weather::change`): the source's layer, else the layer when the drag
began, so a drag back to where it started gives the same light. Reset
puts the source's coverage and light back. The Clouds editor's own
Coverage bar moves `coverage` alone.

The viewport's preview takes the same factors over the cover the map's
lighting was baked under (the open map's tag as built, else the source's;
`clouds::cover_over_built`), and greys the sky as the cover grows. The
game draws the tag's fields with no shader of its own changed.

### Overrides

The game's `clouds.<field>` `render.param` overrides (`clouds.set`) stay
over the tag's values until reset; the Clouds group counts them and
**Clear** resets them. The Tags home lists both groups under "Sky, fog,
clouds and world" (`app::kinds`), each field with its label from the
definitions (`tag-defs-data/defs/clds.txt`, `wrld.txt`), so `edit.set` on
`clds:sky\clouds` or `wrld:sky\world` is the same edit.

## Bake

The Bake group shows with a level open (or a game paired), game or no game.

| Control | Does |
|---|---|
| All BSPs, BSP | every BSP of the map, or the one named (default 0) |
| Draft, Standard, Final | the tier (`--tier`); Standard by default, about 6 s a BSP, about 30 s the first time after a trace change |
| **Bake** `<map>` | starts the bake; off while one runs. Its progress (the BSP baking, the BSPs done, the seconds) and **Cancel** show under it |
| Last result | `Baked <map> in N s`, `Failed: <why>` or `Cancelled`, then a line per BSP (`BSP 0 standard: baked in 6.3 s, 52.4 MB`); a BSP's tooltip is its steps |
| **Reload game** | the paired game rereads its lightmaps now; off with no game paired |

```text
Bake ──> console job bake-lightmaps: h2 lighting lightmaps <map> [--bsp N | --all] --tier T --data <data root>
           │ stdout and stderr lines (the job's log, job.log)
           └─> parse_log: "baking at" (a BSP starts), "phases, memory M: ..." (its steps),
               the .h2lm line, "<status> in S s, B bytes" (it ends), "failed in S s: why"
success ──> light_bake_settle ──> reload outbox ──> play: lighting.reload on the paired game
                                                     └─> the active BSP's world reloads, map stays
```

The bake is the console's `bake-lightmaps` job ([studio-console.md](studio-console.md)),
so its output, log file and Problems rows are the Console's. It writes
`<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` and the live bounce
`.h2lb` beside it, under the data root the paired game reads. The game
never bakes: Studio runs the bake as its own process, then sends the game
`lighting.reload` ([agent-api.md](../../extensions/agent/agent-api.md#lighting-where-each-bsps-lightmaps-come-from)),
which reloads the active BSP's world as a BSP switch does: the game keeps
running and the world's load takes the BSP's state hash again and the
newest bundle of it. With no game paired nothing is sent; the game's next
load of the map reads the bundle.

## Recipe

The map's lightmap recipe ([gpu-lightmaps.md](../../engine/native-render/lighting/gpu-lightmaps.md),
"Install"): the four fields a look is tuned by, read as the bake resolves
them over `content/lighting` and the packages under the data root.

| Field | Control | Range (`RecipeDoc::check`) |
|---|---|---|
| `sun_radius_deg` | slider | above 0, at most 10 |
| `shade_density` | 1x, 2x, 4x, 8x | 1, 2, 4 or 8 |
| `sky_gain` | slider | 0 or more |
| `fill` | slider | 0 or more |

**Save recipe** writes the changed fields into the file of the last
`lightmap` item that takes the map: only those lines change, comments stay,
a field the file lacks is added, and a file changed since it was read is
refused. A file whose item takes other maps too (`maps = "all"`) is marked
**Shared**: a save changes their recipe as well. An edit marks
"rebake needed once saved"; a save marks **Rebake needed** until a bake
started after it succeeds, since the bundles on disk are of the old
recipe's state hash. **Revert** puts the values back.

The tool, `lighting.recipe` and `lighting.recipe.set` read and write
through one trait, `light_recipe::RecipeStore`; `PackageStore` is the one
in use, and another store repoints where a save lands.

## Interfaces

`light.params`, `light.set`, `clouds.save`, `sky_light.save`, `lighting.bake`,
`lighting.bake.result`, `lighting.bake.cancel`, `lighting.bake.reload`,
`lighting.recipe` and `lighting.recipe.set` in
[agent-api-workspace.md](agent-api/agent-api-workspace.md); the game's
`render.param`, `render.clouds` and `lighting.reload`
([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live").
## Quick row

The dials the owner turns most, first under **Power tools** in this order, each
under its parameter's name: `gi.sky`, `gi.lamps`, `gi.glow`, `gi.water`,
`gi.exposure`, `gi.shoulder`, `gi.floor`; `vol.density`, `vol.g`,
`vol.sun`, `vol.lamps`; `clouds.coverage`, `clouds.opacity`,
`clouds.height`, `clouds.altitude`; `sky.authored`, `sky.cloud`,
`atmo.rayleigh`, `atmo.mie`; then the sun's yaw, pitch and time of day
(`light_sets::QUICK`, `quick`). A dial shows only when the game lists it,
read by name, so a renamed or missing dial drops out. The sun's three
show when the game declares `sun.yaw` and `sun.pitch`, and move the Sun
strip (`render.sun`, sent under Lighting Dynamic). The same dials stay in
their groups below.

## A/B

| Control | Does |
|---|---|
| **A \| B** | turns a slot on and applies it; the `\` key flips while no text field has focus |
| **A: …▾**, **B: …▾** | what the slot flips to: Retail, Evolved or Dynamic (`graphics.lighting`, the dials left as they are), or one of the map's sets |
| **Save set** | keeps every dial set now, the lighting chosen and the Sun strip's pose (once set) as a named set of this map's; a set of the same name is replaced |
| **Apply set▾**, **Delete set▾** | a set on the game, or gone (a slot naming it goes back to Retail or Dynamic) |

A set is the whole look: applying it sets its dials, puts every other set
dial back to the game's default, and chooses its lighting and sun
(`light_sets::plan_apply`). Dials are matched by name; one the game no
longer lists is named under the row. Sets are kept per map: the paired
game's, else the level Here.

Every read and write of sets goes through one trait, `SetStore`, and one
function picks the store in use (`light_sets::store`). The store is a
JSON file a map, `<data root>/light-sets/<map>.json`; an `atmosphere` tag
takes its place by a new `SetStore` and that one function.

## Term views

**All terms | Ambient term | Sky term | Bounce term**: Dynamic's light whole,
or one term alone. Each sets the two view dials (the other back to its
default) and chooses Lighting Dynamic (`light_sets::Term::sets`):

| View | `lightmap.view` | `gi.view` |
|---|---|---|
| All terms (`dynamic`) | default | default |
| Ambient term (`ambient`) | 5 | default |
| Sky term (`sky`) | default | 1 |
| Bounce term (`bounce`) | default | 2 |

The view the dials show now is underlined; a term whose dial the game
does not list is greyed with the reason.

## Per-light inspector

The **Lights** section lists the game's live lights (`sim.lights`: its
lights in slot order, then its glow lights), read every 2 s while the tool
is drawn. **Pick in World** arms the Inspect tool: its next click in the
World is also a `render.pick {lights: true}`, and the strongest light that
lit that point is shown, matched to the list by position (within 0.25 wu;
`light_inspect::match_pick`). **Pick at centre** picks under the
crosshair. The **Light: …▾** menu chooses from the list.

The light shown: source (`placed`, `object`, `effect`, `glow`), handle,
definition, colour (`colour_a`, or a glow light's `colour`) with a swatch,
the second colour, radius, intensity, cone, position and whether the main
view's ranking drew it. `sim.lights` gives no cone angle: the cone reads
"not given" with the axis the light points along (`forward`). **Frame**
brings the World's camera round to the light, from a span of half its
radius (0.5 to 6 wu).

```text
Pick in World ──> armed ──> Inspect click: inspect.asks Pick{at}
light_tools_pump (before inspect_pump) ──> render.pick {x, y, lights: true}
answer ──> strongest light ──> sim.lights again ──> match by position ──> shown, framed
```

## Interfaces

`light.params`, `light.set`, `clouds.save`, `light.sets`, `light.view`,
`light.inspect`, `env.get` and `env.set` in
[agent-api-workspace.md](agent-api/agent-api-workspace.md). The game's
`render.param` and `render.clouds`
([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live"),
`sim.lights` ([agent-api-checks.md](../../extensions/agent/agent-api-checks.md))
and `render.pick {lights: true}`
([agent-api-render-checks.md](../../extensions/agent/agent-api-render-checks.md)).

## Rules and limits

| Rule | |
|---|---|
| Live | a set is a private render override: no package, tag or sim change until Save. The game keeps it across map loads until reset |
| Range | Studio's table (`look::control_of`), from `SkyClouds::check` for the clouds and `SkyLight::check` for the sky and atmosphere dials; a row's own `min` and `max` win when the game gives them; it widens to take a value outside it |
| Reset | shown once a dial is set; a sky-and-atmosphere field goes back to its item's, the others to the game's default; a cloud or world row goes back to its tag source's value |
| No game | the map's own rows show (time, clouds, world, Sun path, Bake, Recipe); the tool says the live dials need a game and offers the scenario's run action (**Start round**, **Run mission**), which starts the level in the World |
| Save to map… | off until the game's sky light has every set in it, and with no sky or atmosphere field set. It plans the sky light's save (`look::plan_save_all`) and shows the files, new or changed, and a line per field; **Write** writes it (`look::write`), refused when a file changed since. The cloud layer is not saved here: `clouds.save` is refused with a pointer to the `clds` tag (`look::CLOUDS_IN_TAG`) |
| Which sky-light item | the last `sky-light` item whose `maps` take the map. One naming the map alone is edited in place: only the set fields' lines change, comments stay. A map sharing an item, or with none, gets a file of its own and an item naming it alone added last to `package.toml`, so the other maps keep theirs (`sky_light.save` writes it alone): the set dials `sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`, `atmo.albedo`, `atmo.scale` and `fog.aerial` go to the item's `authored`, `cloud`, `repaint`, `rayleigh`, `mie`, `albedo`, `scale` and `aerial`; a new file is `<map>.light.yaml`, copied from the item in force (the defaults when no item takes the map). |
| Which package | the one the game read (`render.clouds` `package`), else `content/sky` above Studio's working directory |
| When it shows | the game reads the item at the map's next load; until then the session's sets keep the picture |
| Not saved | the sun, lightmap and bounce values: no package holds them yet |
| One bake | a second Bake or `lighting.bake` is refused while one runs |
| Reload | the active BSP only: a BSP the game is not drawing reads its bundle at its own next load |
| Not saved to a package | the sun, lightmap and bounce values; a named dial set keeps them per map in Studio's data root (A/B); the time of day and cycle type are the Environment store's |

## Not verified

The tool has not been driven against a running game: the dials' feel (the
ranges, one set a frame while dragging) and a save followed by a reload.
The Bake group is tested on a fake `h2` (a script printing the bake's
lines); a real bake followed by `lighting.reload` on a running game is not
yet checked.
ranges, one set a frame while dragging), a save followed by a reload, the
A/B flip's speed with many dials, and a light picked in the World.

## Related

[benches.md](benches.md), "7. Light"; [clouds.md](../../engine/native-render/post/clouds.md);
[inspect.md](inspect.md), "Live values".
