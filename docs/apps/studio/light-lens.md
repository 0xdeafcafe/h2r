# The Environment tool: time, weather, sky, lighting and bake

Status: Built. Every value is Studio's own state; tested with no game.
Code: `crates/engine/level-light/src/` (the level lighting Studio reads with no game: `relight`, `lightmap_state`, `sky_light_package`, `material_look_package`, `rebake_job`, `sky_tag_store`), `crates/apps/studio/src/ui/light.rs` (`draw`), `crates/apps/studio/src/play/look.rs` (`dials`, `control_of`, `plan_save_light`, `plan_save_all`, `write`, `write_files`), `crates/apps/studio/src/play/engine.rs` (`Engine::set_param`, `Play::engine_pump`, `params_pump`), `crates/apps/studio/src/api/world.rs` (`light.params`, `light.set`, `clouds.save`, `sky_light.save`); the Bake and Recipe groups: `crates/apps/studio/src/ui/light_bake.rs`, `crates/apps/studio/src/ui/light_dialog.rs` (the Generate lightmaps page), `crates/apps/studio/src/app/light_queue.rs` (`Queue`, `Plan`, `Dialog`, `App::light_queue_start`, `light_queue_tick`, `light_queue_cancel`), `crates/apps/studio/src/app/light_bake.rs` (`parse_log`, `App::light_bake_start`, `light_bake_status`, `light_bake_settle`), `crates/apps/studio/src/app/light_recipe.rs` (`RecipeStore`, `PackageStore`), `crates/apps/studio/src/play/light_reload.rs`, `crates/apps/studio/src/api/light_bake.rs`, the game's `crates/extensions/game-render/src/lightmap_state.rs` (`reload`); the power tools in `crates/apps/studio/src/ui/light_ab.rs`, `ui/light_inspect.rs`, `app/light_sets.rs` (`quick`, `Term`, `capture`, `plan_apply`, `SetStore`, `store`), `app/light_inspect.rs` (`lights_of`, `match_pick`, `Inspector`), `play/light_tools.rs` (`Play::light_tools_pump`, `frame_light`) and `api/light_tools.rs` (`light.sets`, `light.view`, `light.inspect`). Tests: `ui::light_env::tests`, `ui::light::tests`, `play::look::tests`, `play::engine::tests`, `api::tests::world_tests`, `app::light_bake::tests`, `app::light_queue::tests`, `app::jobs::catalog::tests`, `game_render::lightmap_state::tests`, `app::light_sets::tests`, `app::light_inspect::tests`, `api::tests::light_tools_tests`.
Code (Environment): the viewport's bar and sun handle `crates/apps/studio/src/viewport/daylight.rs` (`Daylight::run`), `crates/apps/studio/src/ui/light_env.rs` (`day`, `cloud_presets`, `sun`, `header`, `unsaved`, `foot`), `crates/apps/studio/src/app/environment.rs` (`EnvironmentStore`, `store`, `apply`, `set_hour`, `set_kind`, `set_sun`, `reset_sun`, `set_playing`, `set_speed`, `world_of_map`, `hour_on_path`, `preview`), `crates/apps/studio/src/app/environment.rs` (`speeds`, `world`), `crates/apps/studio/src/api/environment.rs` (`env.get`, `env.set`, `env.sun`), the saved doc `crates/platform/sky-light/src/environment.rs` (`EnvDoc`, `Start`), the game's load-time read `crates/engine/level-light/src/sky_light_package.rs` (`start_environment`), Studio's preview pass `crates/tools/scenario-edit/src/render/day_light.rs` (`DayLight`, `DayPass`). Tests: `app::environment::tests`, `api::tests::env_tests`, `sky_light::environment::tests`, `level_light::sky_light_package::tests` (`a_map_load_reads_its_saved_environment`), `scenario_edit::render::day_light::tests`, `native_render::sun_cycle::tests`.
Switch: none.

Studio's **Environment** tool controls time, weather, sky, lighting and
offline baking for the open map. Studio holds each live renderer parameter
([Where the values live](#where-the-values-live)). The map's `clds` and
`wrld` tags are edited in [Clouds and the world as tags](#clouds-and-the-world-as-tags)
and saved in `content/sky`.

## How it works

Open a level, then pick **Environment** in the Scenario home's tool row
([studio-redesign.md](studio-redesign.md#two-homes)), or **View >
Environment** (Shift+Cmd+L, also in the command pane). The sky is the
page's subject; every value is dragged, none is typed into a box
([design-standards.md](design-standards.md), "Visual tools"):

```text
 ◎ Environment                                                  the dock's head names the tool
 [Time, sky and light]                                              the kit's header, untitled: the kind,
 [● environment/<map>.json · This map  2 unsaved] [Save] [Revert] [Reset to game]   then the write chip and the commands, which wrap as one group under the chip
 [Retail|Evolve]  Lighting                                          the lighting, then a line: what it draws, what it is compared against
 ┌──────────────────────────────────────────────────┐
 │ night ░▒▓ dawn ▓▓ day ───☀─── day ▓▓ dusk ▓▒░ night │  the day's sky: drag the sun for the hour
 └──────────────────────────────────────────────────┘
 [Dawn] [Noon] [Dusk] [Night] [Sky's own]               tiles, each a picture of that sky; one tile width with the covers, even rows
 (☀ Sun) (◠) (☁) (◎) (↘↗) (⚡) (≡)                           section tabs: Sun Sky Clouds World Lightmaps Bake More (the one shown has its name beside its icon)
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
 │  Cloud tag sky\clouds · tags/ascension.clds.yaml   │  or [Add clouds]
 │  Coverage [▓▓░░░]  Altitude [▓▓▓░░]  Lit tone ■ …  │
 │  [Save clouds]                                     │  Saved to sky/… until the next edit, or a Failed band
 └────────────────────────────────────────────────────┘
 ┌ World ─────────────────────────────────────────────┐
 │  World tag sky\world · tags/delta.wrld.yaml        │  or [Add world]
 │  Kind [Planet|Ring|Fixed]                          │
 │  Tilt [▓▓░░░]  Day length [▓▓▓░░]  …               │
 │  [Save world]                                      │
 │  Water: what Place water does, where it is kept    │
 │  [Place water]   Off: <why>, when it is off        │
 └────────────────────────────────────────────────────┘
 <what the last change said>                         the foot; whether it is saved is the chip's alone
```

| Part | Holds |
|---|---|
| Header | the data-view kit's page header ([design-standards.md](design-standards.md), "Data views"; `ui::light_env::header`) with no title of its own, since the dock's head over the panel names **Environment**: the kind, and the write chip, the one place the file is named: `environment/<map>.json · This map` with a dot and the count of what is unsaved: the draft's values its file lacks (`ui::light_env::unsaved`, from the docs themselves as `EnvState::dirty` compares them, the clouds left out), plus the fields of a cloud or world draft over its `content/sky` source (`ui::light_env::env_write`), each named under the header with the file it saves into; a faint ring when none are. Then **Save** (the time of day, then each cloud or world draft into its source: `environment::save_all`), **Revert** (all of them back: `environment::revert_all`) and **Reset to game**, greyed with the reason while there is nothing to do. When the chip and the three commands do not share a row, the chip takes the row and the commands wrap together under it. A failed save is a Failed band under it with the reason and **Save again**, kept until a save goes through or nothing is unsaved. No other line of the tool says the environment is saved |
| Lighting | **Retail \| Evolve** as segments named **Lighting**, and under them one visible line: the lighting shown, what it draws, and the one it is compared against with what that draws (`ui::light::mode_line`; the World's Lighting menu, `ui::play::lighting_menu`, sets the same choice; Studio's game starts under the game's own lighting) |
| The day | [The day](#the-day): the sky bar and the time tiles (`ui::light_env::day`) |
| Sun | the ball with the yaw and pitch dials and the strength beside it; under them the sweep and its speed, then the sun's height over the day, both rows as wide as the panel (`ui::light_env::sun`) |
| Sky | the sky and atmosphere dials and their **Save to scenario…** |
| Clouds | [Clouds](#clouds): where the `clds` tag (the cloud tag) lives with **Add clouds** or **Remove clouds**, the cover tiles, the Clouds editor inline and **Save clouds** ([Clouds and the world as tags](#clouds-and-the-world-as-tags)) |
| World | the `wrld` tag's (the world tag's) kind and fields, **Add world** or **Remove world**, **Save world** ([Clouds and the world as tags](#clouds-and-the-world-as-tags)), then the map's [Night and Adaptive exposure](#time-of-day), then [Water](#water) |
| Lightmaps | the lightmap dials: how bright the baked light is, which set and which term shows (tab id `bounce`) |
| Bake | [Bake](#bake) and [Recipe](#recipe) |
| More | the [Quick row](#quick-row), [A/B](#ab), the [Term views](#term-views), any parameter no group takes, and the [per-light inspector](#per-light-inspector) |
| Foot | what the last change said, when it said something, cut to the line and whole on hover, and the background bake's line (`ui::light_env::foot`). Whether the environment is saved is the header's write chip alone. The time bar's clock says **Preview · unsaved** at once (`viewport::daylight`). Quit, Restart and a map change ask before the change is lost ([studio-flow.md](studio-flow.md), "Unsaved edits at every exit") |

A dial with no value is not drawn; a section with none to draw says
**Nothing to tune here** once, as one quiet line.

### The day

| Control | Drag or click | Calls |
|---|---|---|
| Sky bar | the day from midnight to midnight as its sky, the sun (the moon by night) on its arc. Drag along it for the hour; the clock shows beside the pointer; a double-click types the hour | `environment::set_hour` |
| Dawn, Noon, Dusk, Night | a tile showing that sky under the map's cloud cover; the tile at the hour is outlined | `set_hour` with `environment::PRESETS` |
| Sky's own | the sky tag's own sun, as retail draws it | the draft's hour and sun cleared, `environment::apply` |

The time tiles and the cover tiles share one tile width: the five time
tiles spread over the sky bar's width, 64 to 96 points. Each row wraps
evenly, so five tiles are 3 and 2 and the four covers 2 and 2 where four
fit, never a row of one (`ui::light_env::tile_width`, `even_columns`).

On a scripted map the bar and tiles are greyed and one line says the
map's script moves the sun.

### Sun

| Control | Drag | Calls |
|---|---|---|
| Ball | the sky seen from above, straight up at its centre and the horizon on its rim. Drag the sun round it; past the rim is below the horizon | `environment::set_sun` |
| Yaw | a compass: the needle points at the pointer | `set_sun` |
| Pitch | a knob, -90 to 90 | `set_sun` |
| Reset (shown for a custom sun) | click | `environment::reset_sun` |
| Strength | a bar, 0 to 2, its number a multiplier (×) of the sky's sun | `environment::set_strength` |
| Sweep | an icon switch: the day runs | `environment::set_playing` |
| Speed | segments: 1 min, 6 min, 24 min, 2 h, Real; a **Speed: …** menu of the same when the segments do not fit beside the sweep (`controls::choice`) | `environment::set_speed` with `SPEEDS` |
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

Under **Save clouds**, **Save world** and the sky light's save, the last
Write says **Saved to <package>/<file>** only while nothing has changed
since (the clouds' and the world's `pending`, the sky light's set dials),
so a draft never reads as saved; a failed Write is the kit's Failed band
with the reason and **Review again** (`ui::light::wrote_line`). The
review cuts a long file path in the middle, whole on hover. The sky
inspector's **Save time of day** and **Save clouds** do the same, with
**Save again** (`ui::inspector::sky::wrote_line`).

### Water

The World section ends with **Water** ([water.md](water.md)). One line
says what **Place water** does (the water tool in hand: drag a rectangle
on the ground in the World, drag its height, pick its look; the game draws
it at once) and the package file the level's water is kept in
(`<package>/water/<map>.water.yaml`, `App::water_target`). While the
level cannot take water the button is greyed with the reason as its
tooltip and an **Off:** line says it (`ui::light::water_about`).

### Original sky or 3D sky

The bodies are named **Ring**, **Planet** and **Moon**; the level's sky part each was read from (`coag_ring`) is in the heading's tooltip.

**Content > Sky** (also the command pane; `Action::OpenSky`) brings the open level's Environment tool forward on its Sky section (`env.tab {tab:"sky"}` does the same). The Sky section leads with **Original sky | 3D sky** (`ui::light_sky3d`, `app::sky3d`, agents `env.sky`). The original, the default, is the level's sky untouched. The 3D sky is that same skybox rebuilt as 3D bodies to scale, its ring, one planet and one moon where and as large as it paints them at the level's authored hour, in place of the painted parts (not drawn under the 3D sky) and wearing their pictures, lit by the live sun, which passes behind them; the day turns them with the ring ([notes/2026-12-07-3d-sky.md](../../engine/native-render/notes/2026-12-07-3d-sky.md)); nothing is invented.

| Control | Does | Calls |
|---|---|---|
| Original sky \| 3D sky | the map's choice, in Studio's renderer at once (`day_cycle::set_sky_3d`, `sky_bodies::set_bodies`). The first 3D choice reads the bodies from the level's sky model; a sky with no ring, planet or moon refuses it and says why. Back to the original keeps the bodies | `sky3d::choose` |
| Sky preset (`env.sky {preset}`) | a preset's art and far models are part of the level: Studio copies what the map lacks (the donor `sky ` tag its `seed` names, far models' object tags) from the user's installed maps into the map's package as `3D sky:` take patches, or refuses the pick with the reason and writes nothing; the picker needs no local survey and greys a row whose source is missing (`refused`). Play and map reload apply the patches to the play copy | `sky3d::choose_preset`, `patch_store::sky_acquire`, `App::sky_takes_into` |
| Preset line; **Choose preset...** | the preset the sky is on (the pick, else the level's own, marked) and a button that opens the picker: a dialog of every `sky-preset` item of the `content/sky` package, grouped Halo 1, Halo 2, Halo 3, Earth, Space (then Other), a search over label, name, about, seed sky, family, bodies and layers, a row a preset (its label, the bodies and layers it holds, the sky it is read from; **This level's** marks the level's own; the one in force is selected). A row that cannot be drawn (`unavailable`: flat mattes alone, an eye above the air alone, nothing to draw) or needs a far source Studio cannot find is greyed with the reason; a pick the level's sky cannot satisfy (a part the preset requires is missing) keeps the dialog open with its query and says what is missing. A pick sets the 3D sky on that preset and clears the edits, one undo step, saved as `"sky": {"choice", "preset"}`. The search words `own` and `unavailable` are exact filters; others match label, name, about, seed, family, bodies and layers, ignoring case and spaces (`halo2` is `Halo 2`); a package that did not read lists its problems in the dialog. No thumbnails: the package holds no picture (its art is the retail sky's parts) | `sky_presets::grouped`, `sky3d::choose_preset` |
| **Reset to preset** | every dial of every body back to what the preset gives this level, over the edits; off with no preset | `sky3d::reset_to_preset` |
| The ball (planet, moon); Axis (ring) | where a sphere's centre stands (round: the orbit angle; out and in: its height); a compass for the ring's spin axis | `sky3d::set_body` (`yaw`, `pitch`) |
| Lean; the swatch (the ring only) | a knob: the ring's axis off the level; its colour, which tints the light the ring shines. A sphere has neither: its band lean turns an axis its frame does not use, and its colour is its picture's | `tilt`, `colour` |
| Size, Width; Distance, Radius | bars: a sphere's angular radius or the ring band's width overhead (degrees); how far a sphere is or the ring's radius, dragged over powers of ten and written in km (`384,400 km`, `2.5 million km`). A sphere's distance follows from its true radius and its size: moving it out keeps its size on screen and makes it larger (`radius_km`). The bar runs over the radius limits at the sphere's size (`Body::ranges`), and a moon's stops short of the planet's radius (`sky3d::distance_range`): the renderer takes the larger sphere for the planet, so a moon the size of the planet is refused, not drawn swapped. Its shadows, its eclipses and how far it swings over the day read it | `size`, `distance_km`, `radius_km` |
| Read again (a button, not an undo icon) | the bodies from the level's sky; clears the pick and the edits (the sky is the level's own reading again) | `sky3d::resurvey` |

The dials are **edits** over the picked preset, apart from the pick (`EnvDoc::edits`, each keyed by the part its body wears, `sky_light::selection`). The choice, the pick, the edits and the bodies are the environment draft's (`EnvDoc::sky`, `preset`, `edits`, `resolved`, `bodies`): a resolved sky's bodies are a view of the pick and edits, so **Save environment** keeps `"sky": {"choice", "preset"}` and `"edits"` in the map's environment file and the game resolves them at each map load with the same resolution; a sky of bodies of its own (read from the level, **Read again**) saves them; an old file with a pick and a body snapshot is read as edits, and a bad sky is set aside while the rest of the file is kept; a 3D sky with no body and no preset to resolve is not saved (`sky3d::check_draft`). Cmd+Z takes back an edit, a drag one step.

The preset's rows are `env.sky`'s `sky.presets` too (`name`, `label`, `about`, `seed`, `family`, `own`, `bodies`, `layers`, `picked`). Tests: `api::tests::env_tests` (`a_preset_pick_round_trips_and_reset_takes_the_dials_back`, `tuned_bodies_keep_their_widths_and_roles_and_an_empty_sky_does_not_save`), `app::sky_presets::tests`, `sky_light::sky3d::tests`.

### Dials

`ui::light::dial_or_colour` draws each of the game's parameters by its
control (`look::Control`):

| Control | Drawn as |
|---|---|
| Slider | a bar whose fill is the value, its name inside. Drag along it; the number sits in its own well at the right; a double-click types one. It is the one slider of the tool: the Bake recipe's and the sky inspector's are this bar too. A sentence of the tool wraps at the panel's edge (`controls::note`) |
| Switch | a switch |
| Choice of up to four | a row of segments, its name after it |
| Choice of more | a menu |
| Three channels of one colour (names ending `r`, `g`, `b` after `.`, `_` or a space) | one swatch at the red channel; a click opens the picker. A tint past 1 keeps its strength (`ui::light::swatch_scale`). A colour with a channel the game has not said is not drawn |

A dial shows its plain name and, where the game's own line for it gives
one, its unit after the number: × for a multiplier or a gain, km,
frames, stops, ° (`play::look::PLAIN`, `label_of`, `unit_of`). No unit
is guessed: a share or a 0 to 1 mix shows none, and a parameter the
table lacks shows its name spaced. The game's line stays the tooltip; a
drag, the number on hover and a double-click for an exact value are
unchanged. The sources' first choice reads **As Lighting**.

A dial set this session has a Reset icon beside it.

| Group | Parameters | Control |
|---|---|---|
| Sun | `sun.*`, the Sun strip of the viewport's Lighting menu (`world.sun`, [game-view.md](game-view.md), "Sun"); the tool draws none of them as dials | the sky bar for the time of day (midnight to midnight, noon in the middle: sent as `render.sun`'s `time` in clock hours, so the game moves the sun, and the moon at night, the way the map's world turns, [dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night"), the ball for yaw and pitch (-90 to 90; either stops the time), the sweep, the strength bar; under Lighting Dynamic |
| Lightmaps | `lightmap.scale`, `lightmap.source`, `lightmap.view` | a bar; segments of the sets (As Lighting, Retail, Rebaked); a menu of the view's terms |
| No-bake light | every `nobake.*` ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Dials") | bars |
| Clouds | not drawn as dials: the `clouds.*` params are render overrides over the `clds` tag (`clouds.set`); the Clouds section says how many are set and **Clear** resets them | |
| Other values | any other parameter, the `moon.*` and `night.*` dials among them | a bar, under **More** (`moon.on` a switch); `shadows.source` segments or a menu of their values |

```text
tool drawn ──> params_wanted ──> Play::engine_pump: Engine::refresh reads the hub, 10 a second
dial moved ──> environment_undo::set_dial ──> Engine::set_param ──> local::set ──> hub.set_param
hub setter ──> sun_live / day_cycle / atmosphere / sky_clouds / options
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
  choice, and the draft's time, sun, strength, night and exposure, and sends each reset
  (`render.param` with a null value, `render.sun` with `reset`). It is greyed
  while nothing is set (`app::environment::overridden`).

### Where the values live

Every value is Studio's own state, with no game paired: the renderer's
process-global parameters, written in Studio's process
([environment-state.md](environment-state.md)). Cmd+Z takes back the
tool's own last edit ([Undo](environment-state.md#undo)).

## Time of day

[Set the time of day](time-of-day.md) to keep a fixed hour, run a day-night
cycle or let a script control the sun. The map's saved environment supplies
the default. A game type can start the clock for a match.

World groups Night and Adaptive exposure. Night controls the upper and lower
sky, moon, floor, fog, ring and twilight. The night stop range contains the
day range. The adaptation rate is the fraction per tick at 30 Hz.

`env.set` accepts partial `night` and `exposure` objects. Null resets a
single field or a whole section. Save keeps both in the map environment.
Retail bypasses Dynamic exposure.

The Sun panel requests shadow coverage from the paired game. The
level's shadow map and the moving objects' map each show how many world
units across they reach, world units a texel and where they are centred.
The panel also shows the direction towards the sun at capture, the fade
from the camera in world units and a redraw's progress in bands, each a
line that wraps at the panel's edge.

`env.get` returns the last observation under
`shadows`, with its age and request state. The first call schedules a read.
A null coverage has a reason when there is no usable shadow map.

The Environment clock accepts an exact time and steps in 15-minute
intervals across midnight. Beside it **Compare with Evolve** (or **with
Retail**) shows the same camera under the other lighting without
resetting the draft or the cycle; its tooltip says what that lighting
draws. The agent equivalent is
`env.set {compare: "retail"}` or `env.set {compare: "dynamic"}` alone.

## Sky, clouds and sun in the viewport

[Pick the sky, clouds or sun](time-of-day.md#sky-clouds-and-sun-in-the-viewport)
in World to open the corresponding inspector. The Environment tool and
the viewport share the same controls.

## Clouds and the world as tags

Code: `crates/apps/studio/src/app/clouds.rs` (`find`, `CloudTag`, `now`, `set_field`, `set_cover`, `weather`, `Weather`, `mirror`, `reset_live`, `undo`, `pending`, `plan_save`, `save`, `plan_add`, `add`, `plan_remove`, `remove`, `fields`, `json`), `crates/apps/studio/src/app/world_tag.rs` (`find`, `WorldTag`, `now`, `set`, `with_kind`, `apply_json`, `plan_save`, `save`, `plan_add`, `add`, `plan_remove`, `remove`), `crates/apps/studio/src/app/sky_tags.rs` (`item_of`, `doc_tag`, `write_root`, `set_field`, `plan_add`, `plan_remove`), `crates/apps/studio/src/ui/light_sky.rs`, `crates/apps/studio/src/api/world.rs` (`clouds.save`), `crates/apps/studio/src/api/environment.rs` (`env.set` `cloud_cover`, `world`, `world_tag`). Tests: `app::clouds::tests`, `app::world_tag::tests`, `app::sky_tags::tests`, `api::tests::env_tests`, `api::tests::world_tests`.

A map's cloud layer is its `clds` tag and its world its `wrld` tag
([clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag",
has the fields; [day-night.md](../../engine/native-render/lighting/day-night.md)
the world). Studio reads and writes them as tag data, in two places:

| Where | Found as | An edit |
|---|---|---|
| The open map's tag document | the first tag of the group, while the document is the map's (`sky_tags::doc_tag`) | writes the tag's root (`sky_tags::write_root`): an ordinary tag edit, one undo step a drag, and on a paired game an `edit.batch` the game puts in force at its next frame (`game_core::sky_tag_store::written`) |
| The `content/sky` source | the last `tag` item whose `maps` take the map and whose source ends `.clds.yaml` or `.wrld.yaml` (`sky_tags::item_of`), in the package the game read, else the checkout's | kept over the source in the draft (`EnvState::draft.clouds`, `world_draft`) while the open map holds no such tag (a map not built with the item yet). Each draft is unsaved on its own (`EnvState::cloud_draft`, `world_source_draft`): counted in the Environment header and named under it with the source it writes, and a row of the unsaved-edits list with its map and package ([studio-flow.md](studio-flow.md), "Unsaved edits at every exit") |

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

Studio's own game gets the whole layer as one `render.environment`
(`play::env_sync::cloud_for`), and its Clouds row On, as soon as it has
loaded, when the open map holds no `clds` tag: a disc map's layer is only in
`content/sky`, and the play copy is served as Studio wrote it, without the
package's items ([editor-play.md](editor-play.md)). The fields above then sit
over that layer. The map's painted cloud layers are not part of it: a game
sent its layer this way keeps the painted clouds whole under the volumetric
ones, where a map built with the tag fades one into the other. A game started
outside Studio takes the tag from the package as it reads the map. A
`clouds.<field>` param on a game with no layer draws nothing.

With no game paired nothing is sent. Studio's own pictures (the Clouds
editor's march and the viewport's [preview](time-of-day.md#studios-preview)) read the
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
**Clear** resets them. The tag library lists both groups under "Sky, fog,
clouds and world" (`app::kinds`), each field with its label from the
definitions (`tag-defs-data/defs/clds.txt`, `wrld.txt`), so `edit.set` on
`clds:sky\clouds` or `wrld:sky\world` is the same edit.

## Bake

The Bake tab and the automatic bake queue are available only for
[custom maps](light-bake-background.md#which-maps-bake) created with **New map**.
Retail maps use the shipped lightmaps for their game. `env.tab` omits
`bake` on these levels and refuses requests to show it.

| Control | Does |
|---|---|
| All BSPs, BSP | every BSP of the map, or the one named (default 0) |
| Draft, Standard, Final | the tier (`--tier`); Standard by default, about 6 s a BSP, about 30 s the first time after a trace change |
| **Bake** `<map>` | asks first in a dialog (what bakes, **Bake**, **Not now**; `lighting.bake {ask, confirm}`), then starts the bake (when it ends Edit's views and a paired game take the new bake at once, with no button); a failure is one line and opens its log in Output; it is off while any bake runs, and the reason names the map that bakes. Its progress (the BSP baking, the BSPs done, the seconds) and **Cancel** show under it for the open map's own bake. While another map bakes, the line reads `<open> is not baking · <other> is baking: Baking BSP 0 ...` and **Cancel `<other>`'s bake** stops that map's job (a queue's: **Cancel queue**); nothing of the other map's result shows. A bake cannot be queued behind a running one, so **Bake** `<open>` is offered once it ends |
| Last result | The open map's newest bake, always with the map's name: `Baked <map> in N s · <where>`, `<map> failed: <why>` or `Cancelled <map> after N s`, then a line per BSP (`BSP 0 standard: baked in 6.3 s, 52.4 MB`); a BSP's tooltip is its steps. `<where>` is `written` (the bundle is on disk, no game has it), `written, waiting for the game to reload` (the paired game is asked and has not answered), `live in the game` (it swapped the bundle in) or `written, not live: <why>` (the game plays another map). The game's reload refusal shows under the newest bake's result only |
| **Generate lightmaps...** | opens the [Generate lightmaps](#generate-lightmaps) page; **Bake** is off while its queue runs |
| Lightmaps | the shading views and each BSP's lightmap ([Lightmaps](#lightmaps)) |

```text
Bake ──> background job bake-lightmaps: h2 lighting lightmaps <map> [--bsp N | --all] --tier T --data <data root>
           │ stdout and stderr lines (the job's log, job.log)
           └─> parse_log: "baking at" (a BSP starts), "phases, memory M: ..." (its steps),
               the .h2lm line, "<status> in S s, B bytes" (it ends), "failed in S s: why"
success ──> light_bake_settle ──> reload outbox ──> play: lighting.reload on the paired game
                                                     └─> the active BSP swaps in the bundle, map stays
                                                         answered: the bake's `applied`
```

Studio runs [`bake-lightmaps`](studio-console.md) as a background job. The
Output pane shows its output and log. Problems lists its diagnostics. The job writes
`<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` in the paired game's data folder.

Every completed bake sends [`lighting.reload`](../../extensions/agent/agent-api.md#lighting-where-each-bsps-lightmaps-come-from)
to the paired game. The game keeps drawing the active BSP until the newest bundle for its state hash is ready, then swaps it in one frame.
With no game paired, the next launch reads the bundle. The call also takes `pages` for a page-at-a-time swap.

## Generate lightmaps

A page of the strip ([frame.md](frame.md#tool-pages), `generate-lightmaps`)
that bakes several maps one after another. It opens from the Bake
section's **Generate lightmaps...**; closing it leaves the queue running; its state is the app's (`light_queue::Dialog`,
`light_queue::Queue`), shared with `lighting.bake {maps}` and
`lighting.bake.queue`.

| Control | Does |
|---|---|
| Current map, Maps..., All custom maps | Choose a single BSP, all BSPs in this map or several eligible maps. Search narrows the list that Select all acts on. |
| Draft, Standard, Final | the tier, as for **Bake** |
| Skip maps already up to date | on (default): `--resume`, so a BSP whose bundle of this state has this tier or a higher one is kept. Off: no `--resume`; a BSP of the same tier bakes again, and a bundle of a higher tier is still kept (the verb has no force switch) |
| Low, Balanced, High | the memory profile (`--memory`) |
| Summary line | `12 maps, 31 BSPs, about 4 min`: the BSPs counted at 6 s each. A BSP count is read only for the open map; another map counts `ASSUMED_BSPS` (2), so the line is "about" |
| **Generate**, **Cancel** | start the queue, or close the page |

```text
Generate ──> Queue [map, map, ...] ──> one background job bake-lightmaps per map, in order
   frame ──> light_queue_tick: the running map's log ──> state, percent
                            └─> the next map starts when that job ended (a failed map does not stop the rest)
```

Once started the dialog shows the queue: a bar per map (`queued`, a
percent while it runs, `baked`, `up to date` when every BSP was kept,
`failed` with its error as the tooltip, `cancelled`) and one for the whole
queue, weighted by each map's BSPs. A map's percent is the BSPs ended of
those expected, or the verb's own `progress` line when it prints one.
**Cancel queue** stops the running map's job and drops the maps waiting. **Cancel** on a running bake of a queue does the same, and every Cancel holds the background bake: nothing starts again until a bake is asked for or `lighting.bake.auto {enabled: true}`.
**Close** leaves the queue running: the Output pane shows each
`bake-lightmaps` job. **New bake** returns to the form once the queue ended.

One queue and one bake run at a time. Each map that bakes sends the
paired game `lighting.reload` as **Bake** does. The background bake
([light-bake-background.md](light-bake-background.md)) takes no scan and
starts no piece while the queue has work, and a queue waits for a
background piece that is running.

## Lightmaps

The Bake section's **Lightmaps** group shows how the World shades and each
BSP's lightmap (`ui/light_bake.rs`, `app/lightmaps_view.rs`,
`app/lightmap_status.rs`). It has no window of its own: **Content >
Lightmaps** and `lighting.view {open: true}` bring the World forward with the
Environment tool on the open map's lightmaps section, and show the side panel
even when the session kept it hidden (`App::show_lightmaps`,
`App::lightmaps_section`). On a map that is not custom, which has no Bake
section, that is the **Lightmaps** section (its baked light's brightness and
set), and the status line says why there is nothing to bake; the shading
views stay in the World toolbar's View menu.

```text
+-- Bake ---------------------------------------------------+
| [All BSPs]  [Draft|Standard|Final]  [Bake courtyard]       |
| Lightmaps                                                  |
| [Game|Flat|Lightmap only|Texel density|Collision]          |
| Texel density: a colour ramp from 1/4 to 16 lightmap ...   |
| [atlas]  BSP 0 . 12.3 MB                                   |
| [thumb]  Baked 2026-12-11 14:03 . 5 min ago                |
|          Out of date: the recipe changed since             |
| Recipe                                                     |
+------------------------------------------------------------+
```

| Row | Shows |
|---|---|
| Shading | the World's look, one segmented row: Game, Flat, Lightmap only, Texel density, Collision (the View menu's Shading; `view.lighting`). While Texel density is chosen a legend line says what the ramp is: the renderer's `lightmap_density` ramp, 1/4 to 16 lightmap texels a world unit |
| BSP rows | each BSP with a bundle on disk: its atlas as a thumbnail (the first page's ambient light, tone-mapped, read on a thread so the tool never waits; Halo 3 bundles show none), its size, when it was baked in the machine's local time (the bundle file's time, so an earlier session's or the CLI's bake shows) with its age; the tooltip of a thumbnail says whether it is still being read |
| Out of date | marked on each BSP row (`App::lightmaps_stale`, `lighting.lightmaps`' `stale`): a recipe save since the last bake (`rebake_needed`), or edits to the level's geometry or lights the background bake has not baked (`bake_dirty`) |

Bake is the section's **Bake** row above, behind its confirm
(`lighting.bake {ask, confirm}`). `lighting.lightmaps` answers the BSPs, the
bake and the shadings in one call; `lighting.view` shows the section and sets
the shading.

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
the picture keeps the lit world until that load is done.

## Bake in the background

The level's lighting is tracked as edits settle and bakes when asked. The
foot line says where it stands (`Lighting up to date`, `Lighting out of date`);
see
[light-bake-background.md](light-bake-background.md).

## Recipe

Studio exposes three fields of the map's [lightmap recipe](../../engine/native-render/lighting/gpu-lightmaps.md#install).
The editor and the bake resolve them over `content/lighting` and the
packages under the data root.

| Field | Control | Range (`RecipeDoc::check`) |
|---|---|---|
| `sun_radius_deg` | slider | above 0, at most 10 |
| `shade_density` | 1x, 2x, 4x, 8x | 1, 2, 4 or 8 |
| `sky_gain` | slider | 0 or more |

**Save recipe** writes the changed fields into the file of the last
`lightmap` item that takes the map: only those lines change, comments stay,
a field the file lacks is added, and a file changed since it was read is
refused. When maps share a recipe, Studio warns that saving also affects
the other maps. An edit marks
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
under its plain name (`play::look::PLAIN`): `clouds.coverage`, `clouds.opacity`,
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
| **A: …▾**, **B: …▾** | what the slot flips to: Retail, Evolve (`graphics.lighting`, the dials left as they are), or one of the map's sets |
| **Save set** | keeps every dial set now, the lighting chosen and the Sun strip's pose (once set) as a named set of this map's; a set of the same name is replaced |
| **Apply set▾**, **Delete set▾** | a set on the game, or gone (a slot naming it goes back to Retail or Evolve) |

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

**All terms | Ambient term**: Evolve's light whole, or the ambient term alone. Each sets `lightmap.view` and chooses Lighting Dynamic (`light_sets::Term::sets`):

| View | `lightmap.view` |
|---|---|
| All terms (`dynamic`) | default |
| Ambient term (`ambient`) | 5 |

The view the dials show now is underlined; a term whose dial the game
does not list is greyed with the reason.

## Per-light inspector

The **Lights** section lists the game's live lights (`sim.lights`: its
lights in slot order, then its glow lights), read every 2 s while the tool
is drawn. **Pick in World** arms the Inspect tool: its next click in the
World is also a `render.pick {lights: true}`, and the strongest light that
lit that point is shown, matched to the list by position (within 0.25 wu;
`light_inspect::match_pick`). **Pick at centre** picks under the
crosshair. **Choose a light** appears when the game returns a nonempty
list. The menu shows the current selection. An empty frame or a failed
read shows a single message.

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
| Not saved | the sun and lightmap values: no package holds them yet |
| One bake | a second Bake or `lighting.bake` is refused while one runs |
| Reload | the active BSP only: a BSP the game is not drawing reads its bundle at its own next load |
| Not saved to a package | the sun and lightmap values; a named dial set keeps them per map in Studio's data root (A/B); the time of day and cycle type are the Environment store's |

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
[lighting-editor.md](lighting-editor.md): every light of the level edited in one list.
