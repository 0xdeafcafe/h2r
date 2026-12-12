# The Environment tool: time, weather, sky, lighting and bake

Status: Built. Every value is Studio's own state; tested with no game.
Code: `crates/engine/level-light/src/` (the level lighting Studio reads with no game: `relight`, `lightmap_state`, `sky_light_package`, `material_look_package`, `rebake_job`, `dynamic_prep`, `sky_tag_store`), `crates/apps/studio/src/ui/light.rs` (`draw`), `crates/apps/studio/src/play/look.rs` (`dials`, `control_of`, `plan_save_light`, `plan_save_all`, `write`, `write_files`), `crates/apps/studio/src/play/engine.rs` (`Engine::set_param`, `Play::engine_pump`, `params_pump`), `crates/apps/studio/src/api/world.rs` (`light.params`, `light.set`, `clouds.save`, `sky_light.save`); the Bake and Recipe groups: `crates/apps/studio/src/ui/light_bake.rs`, `crates/apps/studio/src/ui/light_dialog.rs` (the Generate lightmaps dialog), `crates/apps/studio/src/app/light_queue.rs` (`Queue`, `Plan`, `Dialog`, `App::light_queue_start`, `light_queue_tick`, `light_queue_cancel`), `crates/apps/studio/src/app/light_bake.rs` (`parse_log`, `App::light_bake_start`, `light_bake_status`, `light_bake_settle`), `crates/apps/studio/src/app/light_recipe.rs` (`RecipeStore`, `PackageStore`), `crates/apps/studio/src/play/light_reload.rs`, `crates/apps/studio/src/api/light_bake.rs`, the game's `crates/extensions/game-render/src/lightmap_state.rs` (`reload`); the power tools in `crates/apps/studio/src/ui/light_ab.rs`, `ui/light_inspect.rs`, `app/light_sets.rs` (`quick`, `Term`, `capture`, `plan_apply`, `SetStore`, `store`), `app/light_inspect.rs` (`lights_of`, `match_pick`, `Inspector`), `play/light_tools.rs` (`Play::light_tools_pump`, `frame_light`) and `api/light_tools.rs` (`light.sets`, `light.view`, `light.inspect`). Tests: `ui::light_env::tests`, `ui::light::tests`, `play::look::tests`, `play::engine::tests`, `api::tests::world_tests`, `app::light_bake::tests`, `app::light_queue::tests`, `app::jobs::catalog::tests`, `game_render::lightmap_state::tests`, `app::light_sets::tests`, `app::light_inspect::tests`, `api::tests::light_tools_tests`.
Code (Environment): the viewport's bar and sun handle `crates/apps/studio/src/viewport/daylight.rs` (`Daylight::run`), `crates/apps/studio/src/ui/light_env.rs` (`day`, `cloud_presets`, `sun`, `save_tools`, `foot`), `crates/apps/studio/src/app/environment.rs` (`EnvironmentStore`, `store`, `apply`, `set_hour`, `set_kind`, `set_sun`, `reset_sun`, `set_playing`, `set_speed`, `world_of_map`, `hour_on_path`, `preview`), `crates/apps/studio/src/app/environment.rs` (`speeds`, `world`), `crates/apps/studio/src/api/environment.rs` (`env.get`, `env.set`, `env.sun`), the saved doc `crates/platform/sky-light/src/environment.rs` (`EnvDoc`, `Start`), the game's load-time read `crates/engine/level-light/src/sky_light_package.rs` (`start_environment`), Studio's preview pass `crates/tools/scenario-edit/src/render/day_light.rs` (`DayLight`, `DayPass`). Tests: `app::environment::tests`, `api::tests::env_tests`, `sky_light::environment::tests`, `level_light::sky_light_package::tests` (`a_map_load_reads_its_saved_environment`), `scenario_edit::render::day_light::tests`, `native_render::sun_cycle::tests`.
Switch: none.

The Scenario home's **Environment** tool holds everything that sets how the
open map is lit: the time of day, the weather, the sky, the lighting and
the bake. Each live dial is one of the renderer's own parameters, held by
Studio itself ([Where the values live](#where-the-values-live)), changed
live; the rule is that the tool lists every parameter the renderer
declares and no others. The clouds and the world are not dials: they
are the map's `clds` and `wrld` tags, edited as tag data and saved into
their `content/sky` sources ([Clouds and the world as
tags](#clouds-and-the-world-as-tags)).

## How it works

Open a level, then pick **Environment** in the Scenario home's tool row
([studio-redesign.md](studio-redesign.md#two-homes)), or **View >
Environment** (Shift+Cmd+L, also in the command bar). The sky is the
page's subject; every value is dragged, none is typed into a box
([design-standards.md](design-standards.md), "Visual tools"):

```text
 [Retail|Evolved|Dynamic] │ (save) (revert)             lighting segments; Save environment and Revert icons
 ┌──────────────────────────────────────────────────┐
 │ night ░▒▓ dawn ▓▓ day ───☀─── day ▓▓ dusk ▓▒░ night │  the day's sky: drag the sun for the hour
 └──────────────────────────────────────────────────┘
 [Dawn] [Noon] [Dusk] [Night] [Sky's own]               tiles, each a picture of that sky
 (☀ Sun) (◠) (☁) (◎) (≋) (↘↗) (⚡) (≡)                       section tabs: Sun Sky Clouds World Fog Bounce Bake More (the one shown has its name beside its icon)
 ┌ Sun ───────────────────────────────────────────────┐
 │  ◉ ball   (Yaw) (Pitch)  ↺                         │
 │           [Strength ▓▓▓░░]                         │
 │           (⟳) [1 min|6 min|24 min|2 h|Real]        │
 │  ╱‾‾‾╲___  the sun's height over the day           │
 └────────────────────────────────────────────────────┘
 ┌ Clouds ────────────────────────────────────────────┐
 │  [Clear] [Scattered] [Broken] [Overcast]           │
 │  ┌ the sky now under its clouds ┐                  │
 │  └────── Clouds editor ─────────┘                  │
 │  clds sky\clouds · tags/ascension.clds.yaml        │  or [Add clouds]
 │  Coverage [▓▓░░░]  Altitude [▓▓▓░░]  Lit tone ■ …  │
 │  [Save clouds]                                     │
 └────────────────────────────────────────────────────┘
 ┌ World ─────────────────────────────────────────────┐
 │  wrld sky\world · tags/delta.wrld.yaml             │  or [Add world]
 │  Kind [Planet|Ring|Fixed]                          │
 │  Tilt [▓▓░░░]  Day length [▓▓▓░░]  …               │
 │  [Save world]                                      │
 └────────────────────────────────────────────────────┘
 Saved · <where the map's environment is kept>
```

| Part | Holds |
|---|---|
| Head | the lighting mode as segments, each lighting's line in the tooltip (`ui::light::head`; the World's Lighting menu, `ui::play::lighting_menu`, sets the same choice; Studio's game starts under the game's own lighting), then **Save environment**, **Revert** and **Reset to game** as icons, greyed with the reason while nothing has changed (`ui::light_env::save_tools`) |
| The day | [The day](#the-day): the sky bar and the time tiles (`ui::light_env::day`) |
| Sun | the ball, the yaw and pitch dials, the strength, the sweep and its speed, the sun's height over the day (`ui::light_env::sun`) |
| Sky | the sky and atmosphere dials and their **Save to scenario…** |
| Clouds | [Clouds](#clouds): where the `clds` tag lives with **Add clouds** or **Remove clouds**, the cover tiles, the Clouds editor inline and **Save clouds** ([Clouds and the world as tags](#clouds-and-the-world-as-tags)) |
| World | the `wrld` tag's kind and fields, **Add world** or **Remove world**, and **Save world** ([Clouds and the world as tags](#clouds-and-the-world-as-tags)) |
| Fog | the haze and shafts (`vol.*`) |
| Bounce | the lightmap and live bounce dials |
| Bake | [Bake](#bake) and [Recipe](#recipe) |
| More | the [Quick row](#quick-row), [A/B](#ab), the [Term views](#term-views), any parameter no group takes, and the [per-light inspector](#per-light-inspector) |
| Foot | one quiet line: what the last change said, else whether the environment is saved and where it is kept (`ui::light_env::foot`) |

A dial with no value is not drawn; a section with none to draw says
**Nothing to tune here** once, as one quiet line.

Under the head row the tool carries Dynamic's one status line: the
game's bake of the live bounce with its progress, or why Dynamic is not
live ([game-view.md](game-view.md), "Lighting").

### The day

| Control | Drag or click | Calls |
|---|---|---|
| Sky bar | the day from midnight to midnight as its sky, the sun (the moon by night) on its arc. Drag along it for the hour; the clock shows beside the pointer; a double-click types the hour | `environment::set_hour` |
| Dawn, Noon, Dusk, Night | a tile showing that sky under the map's cloud cover; the tile at the hour is outlined | `set_hour` with `environment::PRESETS` |
| Sky's own | the sky tag's own sun, as retail draws it | the draft's hour and sun cleared, `environment::apply` |

On a scripted map the bar and tiles are greyed and one line says the
map's script moves the sun.

### Sun

| Control | Drag | Calls |
|---|---|---|
| Ball | the sky seen from above, straight up at its centre and the horizon on its rim. Drag the sun round it; past the rim is below the horizon | `environment::set_sun` |
| Yaw | a compass: the needle points at the pointer | `set_sun` |
| Pitch | a knob, -90 to 90 | `set_sun` |
| Reset (shown for a custom sun) | click | `environment::reset_sun` |
| Strength | a bar, 0 to 2 | `environment::set_strength` |
| Sweep | an icon switch: the day runs | `environment::set_playing` |
| Speed | segments: 1 min, 6 min, 24 min, 2 h, Real | `environment::set_speed` with `SPEEDS` |
| Height over the day | the sun's elevation from midnight to midnight with the hour marked. Drag along it to scrub the hour | `set_hour` |

### Clouds

The section edits the map's `clds` tag
([Clouds and the world as tags](#clouds-and-the-world-as-tags)). Past the
tag's line it draws only for a map with a cloud layer. Its body is the
[Clouds editor](clouds-editor.md) itself, stacked for the column
(`ui::clouds_editor::inline`): no row of channels or vector parts, each
value a tile, a bar, a dial or a swatch
([design-standards.md](design-standards.md), "Visual tools"). Every edit
shows in the World viewport's clouds the same frame
([clouds-editor.md](clouds-editor.md), "In the viewport").

| Control | Does | Calls |
|---|---|---|
| The tag's line | where the `clds` tag lives, the maps sharing it, **Add clouds** for a map with none, **Remove clouds** for one an item gives it, and **Clear** for render overrides (`ui::light_sky::clouds_head`) | `clouds::add`, `clouds::remove`, `clouds::clear_overrides` |
| Clear, Scattered, Broken, Overcast | a tile showing the sky now under that cover | `app::clouds::set_cover` (`ui::light_env::cloud_presets`) |
| The style tiles | each style drawn small under the map's light, wrapping to the column | `clouds_style::apply` |
| The picture | the layer in 3D with its handles: drag the layer, its top, base, reach, stretch or the wind's arrow; right-drag turns, the wheel zooms | `clouds::set_fields` |
| Play wind, Reset view, Undo, Open in a window | the drift, the camera, the last edit (a whole drag), the same editor in its own window | `clouds::undo`, `clouds::open_editor` |
| Body | bars: cover, density or opacity, Flat to Towering, Billows to Wisps, Towers to Decks, softness, detail, fraying, curl, cirrus | `clouds::set_field` |
| Wind | a compass for where the clouds drift to and a dial for how fast, both parts at once | `clouds::set_fields` (`wind.x`, `wind.y`) |
| Light, Painted tones | a swatch a colour (sun, sky, the three tones), bars for sunlight, silver lining, shafts and the painted grade | `clouds::set_fields` |
| Save clouds | greyed with the reason while nothing has changed; shows the change first | `clouds::plan_save`, `sky_tags::write` |

### Original sky or 3D sky

The bodies are named **Ring**, **Planet** and **Moon**; the level's sky part each was read from (`coag_ring`) is in the heading's tooltip.

**Content > Sky** (also the command bar; `Action::OpenSky`) brings the open level's Environment tool forward on its Sky section (`env.tab {tab:"sky"}` does the same). The Sky section leads with **Original sky | 3D sky** (`ui::light_sky3d`, `app::sky3d`, agents `env.sky`). The original, the default, is the level's sky untouched. The 3D sky is that same skybox rebuilt as 3D bodies to scale, its ring, one planet and one moon where and as large as it paints them at the level's authored hour, in place of the painted parts (not drawn under the 3D sky) and wearing their pictures, lit by the live sun, which passes behind them; the day turns them with the ring ([notes/2026-12-07-3d-sky.md](../../engine/native-render/notes/2026-12-07-3d-sky.md)); nothing is invented.

| Control | Does | Calls |
|---|---|---|
| Original sky \| 3D sky | the map's choice, in Studio's renderer at once (`day_cycle::set_sky_3d`, `sky_bodies::set_bodies`). The first 3D choice reads the bodies from the level's sky model; a sky with no ring, planet or moon refuses it and says why. Back to the original keeps the bodies | `sky3d::choose` |
| Preset line; **Choose preset...** | the preset the sky is on (the pick, else the level's own, marked) and a button that opens the picker: a dialog of every `sky-preset` item of the `content/sky` package, grouped Halo 1, Halo 2, Halo 3, Earth, Space (then Other), a search over label, name, about, seed sky, family, bodies and layers, a row a preset (its label, the bodies and layers it holds, the sky it is read from; **This level's** marks the level's own; the one in force is selected). A pick sets the 3D sky on that preset, one undo step, saved as `"sky": {"preset": name}`. No thumbnails: the package holds no picture (its art is the retail sky's parts) | `sky_presets::grouped`, `sky3d::choose_preset` |
| **Reset to preset** | every dial of every body back to what the preset gives this level, over the edits; off with no preset | `sky3d::reset_to_preset` |
| The ball (planet, moon); Axis (ring) | where a sphere's centre stands (round: the orbit angle; out and in: its height); a compass for the ring's spin axis | `sky3d::set_body` (`yaw`, `pitch`) |
| Lean; the swatch (the ring only) | a knob: the ring's axis off the level; its colour, which tints the light the ring shines. A sphere has neither: its band lean turns an axis its frame does not use, and its colour is its picture's | `tilt`, `colour` |
| Size, Width; Distance, Radius | bars: a sphere's angular radius or the ring band's width overhead (degrees); how far a sphere is or the ring's radius, dragged over powers of ten and written in km (`384,400 km`, `2.5 million km`). A sphere's distance follows from its true radius and its size: moving it out keeps its size on screen and makes it larger (`radius_km`). The bar runs over the radius limits at the sphere's size (`Body::ranges`), and a moon's stops short of the planet's radius (`sky3d::distance_range`): the renderer takes the larger sphere for the planet, so a moon the size of the planet is refused, not drawn swapped. Its shadows, its eclipses and how far it swings over the day read it | `size`, `distance_km`, `radius_km` |
| Read again (a button, not an undo icon) | the bodies from the level's sky over the edited ones | `sky3d::resurvey` |

The dials are overrides on the picked preset. The choice, the pick and the bodies are the environment draft's (`EnvDoc::sky`, `EnvDoc::preset`, `EnvDoc::bodies`): **Save environment** keeps them in the map's environment file, which the game reads at each map load; a saved width stays as saved (nothing refits it; **Read again** is the one way to re-read it); a 3D sky with no body and no preset to resolve is not saved (`sky3d::check_draft`). Cmd+Z takes back an edit, a drag one step.

The preset's rows are `env.sky`'s `sky.presets` too (`name`, `label`, `about`, `seed`, `family`, `own`, `bodies`, `layers`, `picked`). Tests: `api::tests::env_tests` (`a_preset_pick_round_trips_and_reset_takes_the_dials_back`, `tuned_bodies_keep_their_widths_and_roles_and_an_empty_sky_does_not_save`), `app::sky_presets::tests`, `sky_light::sky3d::tests`.

### Dials

`ui::light::dial_or_colour` draws each of the game's parameters by its
control (`look::Control`):

| Control | Drawn as |
|---|---|
| Slider | a bar whose fill is the value, its name inside. Drag along it; the number shows on hover or drag; a double-click types one. It is the one slider of the tool: the Bake recipe's and the sky inspector's are this bar too. A sentence of the tool wraps at the panel's edge (`controls::note`) |
| Switch | a switch |
| Choice of up to four | a row of segments, its name after it |
| Choice of more | a menu |
| Three channels of one colour (names ending `r`, `g`, `b` after `.`, `_` or a space) | one swatch at the red channel; a click opens the picker. A tint past 1 keeps its strength (`ui::light::swatch_scale`). A colour with a channel the game has not said is not drawn |

A dial set this session has a Reset icon beside it.

| Group | Parameters | Control |
|---|---|---|
| Sun | `sun.*`, the Sun strip of the viewport's Lighting menu (`world.sun`, [game-view.md](game-view.md), "Sun"); the tool draws none of them as dials | the sky bar for the time of day (midnight to midnight, noon in the middle: sent as `render.sun`'s `time` in clock hours, so the game moves the sun, and the moon at night, the way the map's world turns, [dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night"), the ball for yaw and pitch (-90 to 90; either stops the time), the sweep, the strength bar; under Lighting Dynamic |
| Lightmaps | `lightmap.scale`, `lightmap.source`, `lightmap.view` | a bar; segments of the sets (the Lighting row's, Retail, Rebaked); a menu of the view's terms |
| Live bounce | every `gi.*` and `nobake.*` ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Dials") | `gi.bounce`, `gi.bounce.view`, `gi.exposure.auto` switches; `gi.view` a menu of the terms; the others bars (`gi.sky`, `gi.lamps`, `gi.glow`, `gi.exposure` 0 to 4; `gi.fill`, `gi.bounce.gain`, `gi.water` 0 to 2; `gi.floor` 0 to 0.2; `gi.bounces` 0 to 8; `gi.shoulder` 0 to 1.5; `nobake.sun`, `nobake.sky` 0 to 4) |
| Clouds | not drawn as dials: the `clouds.*` params are render overrides over the `clds` tag (`clouds.set`); the Clouds section says how many are set and **Clear** resets them | |
| Other values | any other parameter, the `moon.*` and `night.floor` dials among them | a bar, under **More** (`moon.on` a switch); `shadows.source` and `ao.source` segments or a menu of their values |

```text
tool drawn ──> params_wanted ──> Play::engine_pump: Engine::refresh reads the hub, 10 a second
dial moved ──> environment_undo::set_dial ──> Engine::set_param ──> local::set ──> hub.set_param
hub setter ──> sun_live / day_cycle / atmosphere / sky_clouds / live_bounce / volumes
the renderer reads that state at its next frame
```

### Defaults are the game's

A Studio with nothing changed shows, and a game it starts draws, exactly
what the game draws on its own. The rule:

- Every sun, sky, cloud and lighting default shown is the game's answer
  (`render.param` rows' `default`, the tag's sun, the authored hour,
  `Lighting::game_default`), never a number Studio holds. The frame is the
  new pipeline set so that it is the original look: the sun is the tag's
  at the authored hour (the sky bodies' paint light is exactly 1 there, so
  the 3D ring, planet and moon show their retail paint), the level's own
  lightmaps, the game's exposure and clouds. There is no separate
  "original" mode beside it.
- The live (Dynamic) sun relights only once the time or the sun is moved
  away from the authored values.
- Only what the user changed is sent to the game: a dial put back at its
  default, a map's open with nothing saved, and an untouched sun send no
  `render.param` or `render.sun` (`Engine::set_param`, `Sun::reset`). A new game
  takes what is set (`live_params`, `Sun::resend`), nothing else.
- **Reset to game** (`app::environment::reset_to_game`, `Engine::reset_to_game`)
  clears every set dial, the cloud overrides, the live sun and the lighting
  choice, and the draft's time, sun and strength, and sends each reset
  (`render.param` with a null value, `render.sun` with `reset`). It is greyed
  while nothing is set (`app::environment::overridden`).

### Where the values live

Every value is Studio's own state, with no game paired: the renderer's
process-global parameters, written in Studio's process
([environment-state.md](environment-state.md)). Cmd+Z takes back the
tool's own last edit ([Undo](environment-state.md#undo)).

## Time of day

### Studio's preview

Under the game's Lighting with a native world the viewport draws the time of
day through the game's frame graph (`viewport/level.rs`, [frame.md](frame.md),
"One World"): the sun at the hour or angles, the moon, the atmosphere, the
clouds and the volumes are the game's passes, with the Lighting the Environment
chose. The one-pass preview below remains the picture of a map with no
native world and of a window with no device context.

Studio's older preview draws the time of day on the level, with no game:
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

| | Studio's preview | The game |
|---|---|---|
| Sun direction, rise and set | the map's world, as the game; a direction is always towards the sun, one conversion ([day-night.md](../../engine/native-render/lighting/day-night.md), "The convention") | the map's world |
| Moon | casts at 0.3 of the sun (`PREVIEW_MOON`) so its direction reads | `moon.strength` (1/70) over the night floor and exposure |
| Shadows | none: a facing term only | cascades |
| Sky and fog | a tint ratio (night 0.14, `PREVIEW_NIGHT`; warm twilight) | the atmosphere model, `SkyTint`, fog tint |
| Clouds | the cover's weather over the light and the sky | the volumetric layer, lit by the tag's fields |
| Bounce | none | the live solve |

The game is the real look.

### The cycle and the save

The tool shows the same state: the sky bar and its tiles (**Sky's own**
for a static map), the Sun section's strength, sweep and speed, **Save
environment** and **Revert** in the head, and whether it is saved in the
foot. The Sun section draws the sun's elevation over the day with the
hour marked.

| Cycle type | Saved | In Studio's renderer state, live; the game's at every map load |
|---|---|---|
| Static (retail) | `hour`, a dragged `sun {yaw, pitch}`, or neither: the sky's own sun | `sun.time` at the hour on the map's world, `sun.time.speed` 0; a dragged sun as the Sun strip's yaw and pitch, which stop the clock; neither: `sun.time` NaN and `reset` |
| Cycle | `period_minutes`, `start_hour` | `sun.time` at the start hour, then `sun.time.speed` = 24 / (minutes × 60) clock hours a game second (`sky_light::environment::speed_of`); the game walks the day on its world ([agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md)) |
| Scripted | the type alone | `sun.time.speed` back to 0; the sun is the map's script's (`time_of_day_set`, `time_of_day_fade`, `sun_set`, `sun_sweep`, [haloscript.md](../../formats/hs/haloscript.md)) |

`strength` multiplies the day's light (the Sun strip's scale). A change
goes into the renderer's state at once, under Lighting Dynamic, which a
change chooses. Under Cycle the bar and the tool's line run with Studio's
clock from when the cycle was put on the draft; the renderer's own hour is
`render.sun`'s `cycle.hour`.

`env.get` groups the dials by name as `panels`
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
(`level_light::sky_light_package::start_environment`, from the map load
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
| The sun's or the moon's handle (within 14 points, `sky_pick::REACH`) | ring and "Sun · drag to move the sun, click to select" | picks the **Sun** (a drag moves it, above) |
| A live object, placement, volume, navigation pick or collision surface that no shown structure hides | the placement's hover | selects the tightest of them as ever (below), and lets go of any sky pick |
| A shown surface with nothing on it | none | clears the selection and the sky pick |
| Open sky, at least 12 degrees up (`sky_pick::CLOUDS_ABOVE`) while the map has a cloud layer | a thin rule along the picture's edge and "Clouds · double-click to edit" | picks the **Clouds** quietly (no tool, tab or editor changes) and clears the selection; a double-click opens the [Clouds editor](clouds-editor.md) |
| Open sky lower down, or any open sky with no cloud layer | the rule and "Sky · click to select" | picks the **Sky** and clears the selection |

What a click picks, and Alt-click cycling, is in [editor-scenario.md](editor-scenario.md), "Picking in the viewport".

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
         [Play]  Day = 24 min ▾      Altitude ──●────── 1800           Pitch  °  ────●─────
  Cycle     [Static|Cycle|Scripted]  Wind x   ─●─────── 7.5            Strength  ───●──────
         [Save time of day]          …every cloud field                       [Reset]
 Sky tag  ascension_sky  Open tag    [Undo] [Save clouds]              + Time of day
  model, rotation, lights, fog_a, fog_b, block_58, clear/fallback/indoor colours
```

| Panel | Shows | Writes through |
|---|---|---|
| Sky | the time of day (hour, Play or Pause, speed, cycle type, Save) and the sky tag's fields that matter up front (`SKY_FIELDS`: the dome model and turn, the sky lights' direction, flare, colour and power, the fogs, the atmosphere and fallback colours), found from the open scenario's skies (`ui::sky::sky_tag`); **Open tag** shows every field | `environment::set_hour`, `set_playing`, `set_speed`, `set_kind`, `save`; the field panel (`fields::panel_only`), so an edit, its undo and its scope are any tag field's |
| Clouds | where the `clds` tag lives, **Add clouds** for a map with none, every cloud field, coverage first (`clouds::fields`: every `sky_clouds::FIELDS` name valued from the tag now); the range is `play::look::control_of`'s. A field changed since the source has the reset mark | each bar or switch is a tag edit (`clouds::set_field`), a colour's swatch one of its three channels (`clouds::set_fields`; the drag's first frame begins one undo step); **Undo** (`clouds::undo`), **Save clouds** (`clouds::save`, into the source) |
| Sun | yaw and pitch (the sun's or the path's now), strength, **Reset** for a custom sun, then the time of day | `environment::set_sun`, `set_strength`, `reset_sun` |

The panel's rows are the Environment tool's (`ui::light_sky`); both edit
the `clds` tag ([Clouds and the world as tags](#clouds-and-the-world-as-tags)).

`view.pick {uv, select?, size?}` answers what a click at `uv` (0 to 1 over
the picture) would pick, with the same tests in the same order, and with
`select: true` does what the click does
([agent-api-workspace.md](agent-api/agent-api-workspace.md)).

## Clouds and the world as tags

Code: `crates/apps/studio/src/app/clouds.rs` (`find`, `CloudTag`, `now`, `set_field`, `set_cover`, `weather`, `Weather`, `mirror`, `reset_live`, `undo`, `pending`, `plan_save`, `save`, `plan_add`, `add`, `plan_remove`, `remove`, `fields`, `json`), `crates/apps/studio/src/app/world_tag.rs` (`find`, `WorldTag`, `now`, `set`, `with_kind`, `apply_json`, `plan_save`, `save`, `plan_add`, `add`, `plan_remove`, `remove`), `crates/apps/studio/src/app/sky_tags.rs` (`item_of`, `doc_tag`, `write_root`, `set_field`, `plan_add`, `plan_remove`), `crates/apps/studio/src/ui/light_sky.rs`, `crates/apps/studio/src/api/world.rs` (`clouds.save`), `crates/apps/studio/src/api/environment.rs` (`env.set` `cloud_cover`, `world`, `world_tag`). Tests: `app::clouds::tests`, `app::world_tag::tests`, `app::sky_tags::tests`, `api::tests::env_tests`, `api::tests::world_tests`.

A map's cloud layer is its `clds` tag and its world its `wrld` tag
([clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag",
has the fields; [day-night.md](../../engine/native-render/lighting/day-night.md)
the world). Studio reads and writes them as tag data, in two places:

| Where | Found as | An edit |
|---|---|---|
| The open map's tag document | the first tag of the group, while the document is the map's (`sky_tags::doc_tag`) | writes the tag's root (`sky_tags::write_root`): an ordinary tag edit, one undo step a drag, and on a paired game an `edit.batch` the game puts in force at its next frame (`game_core::sky_tag_store::written`) |
| The `content/sky` source | the last `tag` item whose `maps` take the map and whose source ends `.clds.yaml` or `.wrld.yaml` (`sky_tags::item_of`), in the package the game read, else the checkout's | kept over the source in the draft (`EnvState::draft.clouds`, `world_draft`) while the open map holds no such tag (a map not built with the item yet) |

```text
 bar / env.set    / time bar ──> clouds::set_field ──┬─> tag document's clds root
   (the cover: set_cover,                            │     │  undo step, Pending
    coverage + its weather)                          │     └─> edit.batch ──> game, next frame
                                                     └─> no tag in the open map: the draft
                                                           └─> clouds.<field> render.param ──> game
 Save clouds  ──> clouds::plan_save: the fields that differ from the source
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
| **Save clouds**, **Save world**, `clouds.save`, `env.set {save}` | the fields changed since the source, written into it after the review; off with the reason when nothing changed or no item takes the map. A source shared with other maps changes theirs too, and the head line says which |
| The Environment tool's Clouds section, **Open the Clouds editor**, a click on the clouds in the viewport | the [Clouds editor](clouds-editor.md): the layer in 3D, its style tiles (`clouds.style`) and its handles, each edit a `clouds::set_fields` tag edit by the same rules |
| **Add clouds**, **Add world**, `clouds.save {add}`, `env.set {world_tag: "add"}` | a map no item takes gets `tags/<map>.clds.yaml` (or `.wrld.yaml`) from the open map's tag, else the defaults, and an item naming it alone, last in `package.toml`; a source of that name no item names (one a Remove left) is taken back as it is. The map takes it from its next build; Add clouds takes back the cover a Remove put on a paired game |
| **Remove clouds**, **Remove world**, `clouds.save {remove}`, `env.set {world_tag: "remove"}` | the item that gives the map its tag names it no more (`sky_tags::plan_remove`): a shared item keeps its other maps, an item of the map alone leaves `package.toml` with its comment and its source stays on disc. From its next build the map draws no clouds (no `wrld`: a planet whose noon sun is the sky's). Remove clouds takes the layer out of the viewport at once: the renderer's cloud state is cleared, every `clouds.*` override over it is reset and the open map's tag, which stays until the next build, is not drawn (`EnvState::cloud_removed`); [clouds-sun-fog.md](../../engine/native-render/lighting/clouds-sun-fog.md) says what the viewport draws. Refused for an item whose `maps` is a scope |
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
| **Bake** `<map>` | asks first in a dialog (what bakes, **Bake**, **Not now**; `lighting.bake {ask, confirm}`), then starts the bake (when it ends Edit's views and a paired game take the new bake at once, with no button: the status line reads `Baked in N s · live in the game` once the game has it; a failure is one line and opens the console on its log); off while one runs. Its progress (the BSP baking, the BSPs done, the seconds) and **Cancel** show under it |
| Last result | `Baked <map> in N s`, `Failed: <why>` or `Cancelled`, then a line per BSP (`BSP 0 standard: baked in 6.3 s, 52.4 MB`); a BSP's tooltip is its steps |
| **Generate lightmaps...** | opens the [Generate lightmaps](#generate-lightmaps) dialog; **Bake** is off while its queue runs |
| **Lightmaps...** | opens the [Lightmaps](#lightmaps) window |

```text
Bake ──> console job bake-lightmaps: h2 lighting lightmaps <map> [--bsp N | --all] --tier T --data <data root>
           │ stdout and stderr lines (the job's log, job.log)
           └─> parse_log: "baking at" (a BSP starts), "phases, memory M: ..." (its steps),
               the .h2lm line, "<status> in S s, B bytes" (it ends), "failed in S s: why"
success ──> light_bake_settle ──> reload outbox ──> play: lighting.reload on the paired game
                                                     └─> the active BSP swaps in the bundle, map stays
                                                         answered: the bake's `applied`
```

The bake is the console's `bake-lightmaps` job ([studio-console.md](studio-console.md)),
so its output, log file and Problems rows are the Console's. It writes
`<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` and the live bounce
`.h2lb` beside it, under the data root the paired game reads. The game
never bakes: Studio runs the bake as its own process, then sends the game
`lighting.reload` ([agent-api.md](../../extensions/agent/agent-api.md#lighting-where-each-bsps-lightmaps-come-from)),
which swaps the active BSP's world: the game keeps running and keeps drawing the old world and its lightmaps until the new world is complete, then draws the new one in one frame (never a flat or missing ground in the picture); the world's load takes the BSP's state hash again and the
newest bundle of it. The swap needs no click: every finished bake, from **Bake**, the lens, **Generate lightmaps...** or the background, sends it. With no game paired nothing is sent; the game's next
start reads the bundle. `lighting.reload` also takes `pages` for a page-at-a-time swap once the baker writes pages as they finish.

## Generate lightmaps

A modal that bakes several maps one after another. It opens from the
Bake section's **Generate lightmaps...** and the Lightmaps window's
**Several maps...**; its state is the app's (`light_queue::Dialog`,
`light_queue::Queue`), shared with `lighting.bake {maps}` and
`lighting.bake.queue`.

| Control | Does |
|---|---|
| Current map, Maps..., All maps | which maps. Current map: **All BSPs** or **One BSP** (a BSP index). Maps...: a searchable multi-select grouped as the level picker groups its levels (Halo 2 campaign and multiplayer, Halo 1, Shared, per source), each group with **Select all** (**Clear** when all of it is ticked); search narrows what Select all takes. All maps: every map of the host game that holds a scenario, as `h2 lighting lightmaps --all` picks them (not `shared` or `single_player_shared`, nor a Shared group's map) |
| Draft, Standard, Final | the tier, as for **Bake** |
| Skip maps already up to date | on (default): `--resume`, so a BSP whose bundle of this state has this tier or a higher one is kept. Off: no `--resume`; a BSP of the same tier bakes again, and a bundle of a higher tier is still kept (the verb has no force switch) |
| Low, Balanced, High | the memory profile (`--memory`) |
| Summary line | `12 maps, 31 BSPs, about 4 min`: the BSPs counted at 6 s each. A BSP count is read only for the open map; another map counts `ASSUMED_BSPS` (2), so the line is "about" |
| **Generate**, **Cancel** | start the queue, or close the dialog |

```text
Generate ──> Queue [map, map, ...] ──> one console job bake-lightmaps per map, in order
   frame ──> light_queue_tick: the running map's log ──> state, percent
                            └─> the next map starts when that job ended (a failed map does not stop the rest)
```

Once started the dialog shows the queue: a bar per map (`queued`, a
percent while it runs, `baked`, `up to date` when every BSP was kept,
`failed` with its error as the tooltip, `cancelled`) and one for the whole
queue, weighted by each map's BSPs. A map's percent is the BSPs ended of
those expected, or the verb's own `progress` line when it prints one.
**Cancel queue** stops the running map's job and drops the maps waiting. **Cancel** on a running bake of a queue does the same, and every Cancel holds the background bake: nothing starts again until a bake is asked for or `lighting.bake.auto {enabled: true}`.
**Close** leaves the queue running: the Console's jobs list shows each
`bake-lightmaps` job. **New bake** returns to the form once the queue ended.

One queue and one bake run at a time. Each map that bakes sends the
paired game `lighting.reload` as **Bake** does. The background bake
([light-bake-background.md](light-bake-background.md)) takes no scan and
starts no piece while the queue has work, and a queue waits for a
background piece that is running.

## Lightmaps

**Content > Lightmaps** (also the Bake section's **Lightmaps...**, and
`lighting.view {open: true}`) opens the window where the level's lightmaps
are read at a glance (`ui/lightmaps_window.rs`, `app/lightmaps_view.rs`,
`app/lightmap_status.rs`). There is no one-click bake in the menu: Bake is
behind a confirm in this window.

```text
+-- Lightmaps of ascension --------------------------------+
| Shading  [Game|Flat|Lightmap only|Texel density|Collision]|
| Texel density: a colour ramp from 1/4 to 16 lightmap ...  |
| BSPs                                                      |
| [atlas]  BSP 0 . 12.3 MB                                  |
| [thumb]  Baked 2026-12-11 14:03 . 5 min ago               |
|          Out of date: the recipe changed since            |
| -------------------------------------------------------- |
| [Bake]  [Several maps...]  [Close]                        |
+-----------------------------------------------------------+
```

| Row | Shows |
|---|---|
| Shading | the World's look, one segmented row: Game, Flat, Lightmap only, Texel density, Collision (the View menu's Shading; `view.lighting`). While Texel density is chosen a legend line says what the ramp is: the renderer's `lightmap_density` ramp, 1/4 to 16 lightmap texels a world unit |
| BSP rows | each BSP with a bundle on disk: its atlas as a thumbnail (the first page's ambient light, tone-mapped, read on a thread so the window never waits; Halo 3 bundles show none), its size, when it was baked in the machine's local time (the bundle file's time, so an earlier session's or the CLI's bake shows) with its age, and `Live bounce beside it` when the `.h2lb` sits there; the tooltip of a thumbnail says whether it is still being read |
| Out of date | marked on each BSP row (`App::lightmaps_stale`, `lighting.lightmaps`' `stale`): a recipe save since the last bake (`rebake_needed`), or edits to the level's geometry or lights the background bake has not baked (`bake_dirty`) |
| **Bake** | asks first: `Bake every BSP of <map>? About 6 seconds a BSP at Standard.`, a Draft, Standard or Final choice, **Bake** and **Not now**. Off while a bake or the queue runs. It is `lighting.bake` for every BSP (`App::lightmaps_bake`) |
| **Several maps...** | the [Generate lightmaps](#generate-lightmaps) dialog |

The bake's progress, the background bake's phase and the last result show in
the Bake section of the Environment tool; `lighting.lightmaps` answers all of
them and the shadings in one call, `lighting.view` drives the window.

The shading reaches the game's picture through `play::shading`: once a frame,
while a game is paired and offers `render.mode`, the choice is sent as
`render.mode {name}` (`lightmap`, `lightmap_density`, `flat`, `lit`). With no
game paired there is nothing to send. `lighting.view`
answers `game.told` (the shading sent to the game) and `game.mode` (the mode
it draws) so an agent can see that the game took it; both are null while no
game takes a mode.

The game draws Flat, Lightmap only and Texel density in its own picture. The
first time a debug view is asked, its world is loaded again with each batch's
base map and lightmap page bound for the fixed pass those views draw
(`debug_mode::take_world_reload`; [inspect.md](inspect.md#views));
the picture keeps the lit world until that load is done. Content > Lightmaps (and `lighting.view {open: true}`) brings
the World forward with the window, which opens centred.

## Bake in the background

The level's lighting bakes as edits settle, and the foot line says where it
stands (`Lighting up to date`, `Updating lighting for 3 areas…`); see
[light-bake-background.md](light-bake-background.md).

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
`lighting.bake.status`, `lighting.bake.auto`, `lighting.recipe` and `lighting.recipe.set` in
[agent-api-workspace.md](agent-api/agent-api-workspace.md); the game's
`render.param`, `render.clouds` and `lighting.reload`
([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live").
## Quick row

The dials the owner turns most, first under **More** in this order, each
under its parameter's name: `gi.sky`, `gi.lamps`, `gi.glow`, `gi.water`,
`gi.exposure`, `gi.shoulder`, `gi.floor`; `vol.density`, `vol.g`,
`vol.sun`, `vol.lamps`; `clouds.coverage`, `clouds.opacity`,
`clouds.height`, `clouds.altitude`; `sky.authored`, `sky.cloud`,
`atmo.rayleigh`, `atmo.mie`; then the sun's yaw, pitch and time of day
(`light_sets::QUICK`, `quick`). A dial shows only when the game lists it,
read by name, so a renamed or missing dial drops out. The sun's three
show when the game declares `sun.yaw` and `sun.pitch`, and move the Sun
strip (`render.sun`, sent under Lighting Dynamic): the yaw a compass dial,
the pitch a knob, the time a narrow sky bar. The same dials stay in their
sections.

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
`light.inspect`, `env.get`, `env.set` and `env.sky` in
[agent-api-workspace.md](agent-api/agent-api-workspace.md). The game's
`render.param` and `render.clouds`
([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live"),
`sim.lights` ([agent-api-checks.md](../../extensions/agent/agent-api-checks.md))
and `render.pick {lights: true}`
([agent-api-render-checks.md](../../extensions/agent/agent-api-render-checks.md)).

## Rules and limits

| Rule | |
|---|---|
| Live | a set is written to the renderer's state in Studio's process: no package, tag or sim change until Save. It holds across map loads until reset |
| Range | Studio's table (`look::control_of`), from `SkyClouds::check` for the clouds and `SkyLight::check` for the sky and atmosphere dials; a row's own `min` and `max` win when it gives them; it widens to take a value outside it |
| Reset | shown once a dial is set; a sky-and-atmosphere field goes back to its item's, the others to the renderer's default; a cloud or world row goes back to its tag source's value |
| No game | none is needed: every row, live dials included, is Studio's own state ([Where the values live](#where-the-values-live)) |
| Save to scenario… | off with no sky or atmosphere field set (and before a map is open in the tool). It plans the sky light's save (`look::plan_save_all`) and shows the files, new or changed, and a line per field; **Write** writes it (`look::write`), refused when a file changed since. The cloud layer is not saved here: `clouds.save` is refused with a pointer to the `clds` tag (`look::CLOUDS_IN_TAG`) |
| Which sky-light item | the last `sky-light` item whose `maps` take the map. One naming the map alone is edited in place: only the set fields' lines change, comments stay. A map sharing an item, or with none, gets a file of its own and an item naming it alone added last to `package.toml`, so the other maps keep theirs (`sky_light.save` writes it alone): the set dials `sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`, `atmo.albedo`, `atmo.scale` and `fog.aerial` go to the item's `authored`, `cloud`, `repaint`, `rayleigh`, `mie`, `albedo`, `scale` and `aerial`; a new file is `<map>.light.yaml`, copied from the item in force (the defaults when no item takes the map). |
| Which package | the one the map's sky light was read from (`local::layer`'s `package`), else `content/sky` above Studio's working directory |
| When it shows | at once, from the renderer's state; the game reads the item at the map's next load |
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
