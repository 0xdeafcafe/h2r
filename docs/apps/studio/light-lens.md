# A level's day, sky and light

Status: Built. Every value is Studio's own state; tested with no game.
Code (the tools): the World's Sky tool `crates/apps/studio/src/ui/screens/world/sky.rs` (`Sky`, `Part`) with `sky/own.rs` (`sun`, `bodies`, `Own::clouds`, `Own::world`) and `sky/game.rs` (`Air`, `the_night`, `the_eye`), its Light tool `crates/apps/studio/src/ui/screens/world/light.rs` with `light/baked.rs`, `light/shown.rs` and `light/room.rs`, the dials' rows `crates/apps/studio/src/ui/screens/world/gauges.rs` (`rows`), which section is asked for `crates/apps/studio/src/app/env_tab.rs` (`env_tab_show`, `tab_of`), and the Generate lightmaps page `crates/apps/studio/src/ui/light_dialog.rs`.
Code (the state): `crates/engine/level-light/src/` (the level lighting Studio reads with no game: `relight`, `lightmap_state`, `sky_light_package`, `material_look_package`, `rebake_job`, `sky_tag_store`), `crates/apps/studio/src/play/look.rs` (`dials`, `control_of`, `plan_save_light`, `plan_save_all`, `write`, `write_files`), `crates/apps/studio/src/play/engine.rs` (`Engine::set_param`, `Play::engine_pump`, `params_pump`), `crates/apps/studio/src/app/light_queue.rs` (`Queue`, `Plan`, `Dialog`, `App::light_queue_start`, `light_queue_tick`, `light_queue_cancel`), `crates/apps/studio/src/app/light_bake.rs` (`parse_log`, `App::light_bake_start`, `light_bake_status`, `light_bake_settle`), `crates/apps/studio/src/app/light_recipe.rs` (`RecipeStore`, `PackageStore`), `crates/apps/studio/src/play/light_reload.rs`, the game's `crates/extensions/game-render/src/lightmap_state.rs` (`reload`), `crates/apps/studio/src/app/light_sets.rs` (`Term`, `capture`, `plan_apply`, `SetStore`, `store`), `crates/apps/studio/src/app/light_inspect.rs` (`lights_of`, `match_pick`, `Inspector`), `crates/apps/studio/src/play/light_tools.rs` (`Play::light_tools_pump`, `frame_light`).
Code (the socket): `crates/apps/studio/src/api/world.rs` (`light.params`, `light.set`, `clouds.save`, `sky_light.save`), `crates/apps/studio/src/api/light_bake.rs`, `crates/apps/studio/src/api/light_tools.rs` (`light.sets`, `light.view`, `light.inspect`), `crates/apps/studio/src/api/environment.rs` (`env.get`, `env.set`, `env.sun`, `env.sky`, `env.tab`).
Code (the time of day): the viewport's bar and sun handle `crates/apps/studio/src/viewport/daylight.rs` (`Daylight::run`), `crates/apps/studio/src/app/environment.rs` (`EnvironmentStore`, `store`, `apply`, `set_hour`, `set_kind`, `set_sun`, `reset_sun`, `set_playing`, `set_speed`, `world_of_map`, `hour_on_path`, `preview`, `speeds`, `world`), the saved doc `crates/platform/sky-light/src/environment.rs` (`EnvDoc`, `Start`), the game's load-time read `crates/engine/level-light/src/sky_light_package.rs` (`start_environment`), Studio's preview pass `crates/tools/scenario-edit/src/render/day_light.rs` (`DayLight`, `DayPass`).
Tests: `ui::screens::world`, `play::look::tests`, `play::engine::tests`, `api::tests` (`world_tests`, `env_tests`, `light_tools_tests`), `app::env_tab::tests`, `app::environment::tests`, `app::light_bake::tests`, `app::light_queue::tests`, `app::light_sets::tests`, `app::light_inspect::tests`, `app::jobs::catalog::tests`, `game_render::lightmap_state::tests`, `sky_light::environment::tests`, `level_light::sky_light_package::tests` (`a_map_load_reads_its_saved_environment`), `scenario_edit::render::day_light::tests`, `native_render::sun_cycle::tests`.
Switch: none.

Two of the World's tools have it. **Sky** (K) sets the time of day, the sky,
the clouds, the night and the air. **Light** (L) has the level's lights
([lighting-editor.md](lighting-editor.md)), the light that is baked into it
and how that is drawn. Studio holds each live renderer parameter
([Where the values live](#where-the-values-live)). The map's `clds` and `wrld`
tags are edited as [tags](#clouds-and-the-world-as-tags) and saved in
`content/sky`.

## How it works

Open a level, then press **Sky** or **Light** in the World's strip. **View >
Sky and weather** (Shift+Cmd+L) takes Sky, and **Level > Lightmaps** takes Light.
Each has one pane on the right, of bands that fold. Sky's are in four tabs:
Weather, Clouds, Sky and Air ([water-and-sky.md](water-and-sky.md#the-sky-tool)).

### Sections

```text
 +- Sky ----------------------------+   +- Light --------------------------+
 | v Skies              the level's |   | v The next light, or the picked  |
 | v The day                  14:30 |   | v Baked light               bake |
 | > Sun                        sun |   | > How the baked light is         |
 | > Ring, planet and moon      sky |   |   drawn                   bounce |
 | > Clouds                  clouds |   | > Compare two looks              |
 | > What it stands on        world |   | > The light of a room            |
 | > The air                        |   | > Everything else           more |
 | > Night                          |   | v In this level               41 |
 | > Getting used to the light      |   +----------------------------------+
 |   Save   Put back                |
 |   As the game has it             |     the words at the right of a band
 +----------------------------------+     are its id in env.tab
```

A level with a sky of its own has that sky's parts in place of Sun to What it
stands on ([water-and-sky.md](water-and-sky.md#the-sky-tool)). `env.tab {tab}`
takes the tool that has a section, opens its band and brings it into view:

| Id | Band | With a sky of the level's own |
|---|---|---|
| `weather` | the Weather tab | the same |
| `air` | The air | Wind and what falls |
| `sun` | [Sun](#sun) | the sky's Sun |
| `sky` | Skies | Skies |
| `clouds` | [Clouds](#clouds) | In the sky |
| `fog` | The air | Fog |
| `world` | What it stands on | The day |
| `bounce` | How the baked light is drawn | the same |
| `bake` | [Baked light](#bake), on a [level made in ick](light-bake-background.md#which-maps-bake) | the same |
| `more` | Everything else | the same |

What a band could not do is said at the top of the pane until the next press.

| Band of Sky | Has | Calls |
|---|---|---|
| Skies | the skies a level can be given ([the Sky tool](water-and-sky.md#the-sky-tool)) | `App::level_sky_start` |
| The day | [The day](#the-day) | `environment::set_hour`, `set_kind`, `set_speed` |
| Sun | [Sun](#sun) | `environment::set_sun`, `reset_sun`, `set_strength` |
| Ring, planet and moon | [Original sky or 3D sky](#original-sky-or-3d-sky) | `sky3d::choose`, `set_body` |
| Clouds | [their pane](#clouds) | `clouds::set_cover`, `set_fields`, `set_layer`, `add`, `remove` |
| What it stands on | a planet, a ring or nothing that turns, and its latitude, tilt, day of the year, length of a day, axis and ring. A level with no `wrld` tag of its own says what it goes by, and **Give it its own** adds one | `world_tag::set`, `add`, `remove` |
| The air | the atmosphere's [dials](#dials). **Keep for this level** says what it writes, then **Keep it** writes the level's `sky-light` item | `look::plan_save_light`, `look::write` |
| Night | every number of the night (`sky_light::night::DIALS`), and **Put the night back** | `environment::night::set`, `reset` |
| Getting used to the light | Evolve's exposure: what it aims for, how far it goes by day and by night, and how fast | `environment::set_exposure` |
| The foot | what the last change said. While something is not saved, **Save** keeps the day, the night and the light in the environment and each cloud or world draft in its source, and **Put back** takes the last saved ones. **As the game has it** is there while anything is set | `environment::save_all`, `revert_all`, `reset_to_game` |

Quit, Restart and a map change ask before an unsaved change is lost
([studio-flow.md](studio-flow.md), "Unsaved edits at every exit").

### The day

| Control | Press or drag | Calls |
|---|---|---|
| The line of the day | the sun's height over the hours with the sun on it. A press or a drag sets the hour, Left and Right a quarter of one | `environment::set_hour` |
| Dawn, Noon, Dusk, Night | that hour | `set_hour` with `environment::PRESETS` |
| Clock | it stands still or runs | `environment::set_kind` |
| A day takes | while it runs, the minutes from one midnight to the next | `environment::set_speed` |

On a scripted map the line and the hours are off, and the reason says the
map's script moves the sun.

### Sun

| Control | Does | Calls |
|---|---|---|
| Towards, Height | where the sun is, in degrees: 0 is north, 90 west. Its mark puts it back where the day has it | `environment::set_sun`, `reset_sun` |
| Strength | 0 to 2 times the sky's sun | `environment::set_strength` |
| Where it was made | the sky tag's own sun, as retail draws it, at no hour of the day | `environment::sun_to_the_skys` |

The sun also has its handle in the picture
([environment-state.md](environment-state.md#time-of-day)).

### Clouds

On a map made here, and on a level given a sky with clouds in it, the clouds are
layers of that sky ([one set of clouds](design/skybox.md#one-set-of-clouds)):
their numbers are the sky's, and so is the time bar's cover (`App::sky_set_cover`).
On any other level the band edits the map's `clds` tag
([Clouds and the world as tags](#clouds-and-the-world-as-tags)). Every edit
shows in the World's clouds the same frame. Its pictures, its ready-made
skies, its hours and its numbers are in [clouds-editor.md](clouds-editor.md).

| Control | Does | Calls |
|---|---|---|
| A number or a colour | that field of the tag, by a drag or typed; its mark puts it back | `clouds::set_fields`, `set_cover` |
| A ready-made sky | the shape of the clouds, all at once | `clouds_style::apply` |
| Add clouds, Remove | for a map with none, and for one an item gives them | `clouds::add`, `clouds::remove` |
| Let go of them | shown while render overrides stand over the tag | `clouds::clear_overrides` |

A line over the band says which other levels share the tag, since a change is
theirs too.

### Water

The [Water tool](water.md) places water on any open level.

### Original sky or 3D sky

**Content > Sky** (also the command pane; `Action::OpenSky`) takes the Sky
tool (`env.tab {tab:"sky"}` does the same). Its band **Ring, planet and moon**
has them **As they were painted** or **In the round** (`app::sky3d`, agents
`env.sky`). As they were painted, the default, is the level's sky untouched.
In the round is that same skybox rebuilt as 3D bodies to scale, its ring, one
planet and one moon where and as large as it paints them at the level's
authored hour, in place of the painted parts (not drawn under the 3D sky) and
wearing their pictures, lit by the live sun, which passes behind them; the day
turns them with the ring
([notes/2026-12-07-3d-sky.md](../../engine/native-render/notes/2026-12-07-3d-sky.md));
nothing is invented.

| Control | Does | Calls |
|---|---|---|
| As they were painted, In the round | the map's choice, in Studio's renderer at once (`day_cycle::set_sky_3d`, `sky_bodies::set_bodies`). The first 3D choice reads the bodies from the level's sky model; a sky with no ring, planet or moon refuses it and says why. Back to the original keeps the bodies | `sky3d::choose` |
| From | the kept sky they are from: every `sky-preset` item of the `content/sky` package, by family (Halo 1, Halo 2, Halo 3, Earth, Space, then Other), the level's own first. One that cannot be drawn (`unavailable`: flat mattes alone, an eye above the air alone, nothing to draw) or needs a far source Studio cannot find is said to be not to be had here. A pick the level's sky cannot satisfy is refused with what is missing. A pick sets the 3D sky on that preset and clears the edits, one undo step, saved as `"sky": {"choice", "preset"}`. A package that did not read lists its problems over it | `sky_presets::grouped`, `sky3d::choose_preset` |
| The same pick by `env.sky {preset}` | a preset's art and far models are part of the level: Studio copies what the map lacks (the donor `sky ` tag its `seed` names, far models' object tags) from the user's installed maps into the map's package as `3D sky:` take patches, or refuses the pick with the reason and writes nothing. Play and map reload apply the patches to the play copy | `sky3d::choose_preset`, `patch_store::sky_acquire`, `App::sky_takes_into` |
| **Put them back** | every number of every body back to what the preset gives this level; off with no preset | `sky3d::reset_to_preset` |
| Towards, Height (planet, moon) | where a sphere's centre stands | `sky3d::set_body` (`yaw`, `pitch`) |
| Towards, Leans, Colour (the ring) | its spin axis, how far that is off the level, and its colour, which tints the light the ring shines. A sphere has neither of the last two: its band lean turns an axis its frame does not use, and its colour is its picture's | `yaw`, `tilt`, `colour` |
| Size, Width; Far off, Radius | a sphere's angular radius or the ring band's width overhead (degrees); how far a sphere is or the ring's radius, in thousands of km. A sphere's distance follows from its true radius and its size: moving it out keeps its size on screen and makes it larger (`radius_km`). It runs over the radius limits at the sphere's size (`Body::ranges`), and a moon's stops short of the planet's radius (`sky3d::distance_range`): the renderer takes the larger sphere for the planet, so a moon the size of the planet is refused, not drawn swapped. Its shadows, its eclipses and how far it swings over the day read it | `size`, `distance_km`, `radius_km` |
| **Read them again** | the bodies from the level's sky; clears the pick and the edits (the sky is the level's own reading again) | `sky3d::resurvey` |

The numbers are **edits** over the picked preset, apart from the pick (`EnvDoc::edits`, each keyed by the part its body wears, `sky_light::selection`). The choice, the pick, the edits and the bodies are the environment draft's (`EnvDoc::sky`, `preset`, `edits`, `resolved`, `bodies`): a resolved sky's bodies are a view of the pick and edits, so **Save** keeps `"sky": {"choice", "preset"}` and `"edits"` in the map's environment file and the game resolves them at each map load with the same resolution; a sky of bodies of its own (read from the level, **Read them again**) saves them; an old file with a pick and a body snapshot is read as edits, and a bad sky is set aside while the rest of the file is kept; a 3D sky with no body and no preset to resolve is not saved (`sky3d::check_draft`). Cmd+Z takes back an edit, a drag one step.

The preset's rows are `env.sky`'s `sky.presets` too (`name`, `label`, `about`, `seed`, `family`, `own`, `bodies`, `layers`, `picked`). `sky.list`'s search takes the words `own` and `unavailable` as exact filters; others match label, name, about, seed, family, bodies and layers, ignoring case and spaces (`halo2` is `Halo 2`). Tests: `api::tests::env_tests` (`a_preset_pick_round_trips_and_reset_takes_the_dials_back`, `tuned_bodies_keep_their_widths_and_roles_and_an_empty_sky_does_not_save`), `app::sky_presets::tests`, `sky_light::sky3d::tests`.

### Dials

`gauges::rows` draws each of the renderer's parameters by its control
(`look::Control`):

| Control | Drawn as |
|---|---|
| Slider | a number: drag it, or press it and type |
| Switch | a tick |
| Choice | a menu |
| Three channels of one colour (names ending `r`, `g`, `b` after `.`, `_` or a space) | one swatch. A colour with a channel the renderer has not said is not drawn |

A dial shows its plain name and, where the renderer's own line for it gives
one, its unit after the number: × for a multiplier or a gain, km,
frames, stops, ° (`play::look::PLAIN`, `label_of`, `unit_of`). No unit
is guessed: a share or a 0 to 1 mix shows none, and a parameter the
table lacks shows its name spaced. The renderer's line is the tooltip. The
sources' first choice reads **As Lighting**. The mark at the end of a row puts
a dial that was set back.

| Group | Parameters | Where |
|---|---|---|
| Sun | `sun.*` ([game-view.md](game-view.md), "Sun") | not as dials: [Sun](#sun) and [The day](#the-day). The hour is sent as `render.sun`'s `time` in clock hours, so the game moves the sun, and the moon at night, the way the map's world turns ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night"); under Lighting Dynamic |
| Atmosphere | `sky.*`, `atmo.*`, `fog.aerial` | Sky, **The air**. `atmo.scale` and `fog.aerial` have no row: no pass reads the haze they set ([inspect.md](inspect.md)) |
| Lightmaps | `lightmap.scale`, `lightmap.source`, `lightmap.view` | Light, **How the baked light is drawn** |
| No-bake light | every `nobake.*` ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Dials") | Light, **Everything else** |
| Clouds | `clouds.*`, render overrides over the `clds` tag (`clouds.set`) | not drawn: the Clouds band says how many are set, and **Let go of them** resets them |
| Night | `moon.*`, `night.*`, `ring.shine` | Sky, **Night**, kept with the level |
| Other values | any other parameter, `shadows.source` among them | Light, **Everything else** |

```text
band drawn ──> App::light_dials ──> Play::engine_pump: Engine::refresh reads the hub, 10 a second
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
- **As the game has it** (`app::environment::reset_to_game`, `Engine::reset_to_game`)
  clears every set dial, the cloud overrides, the live sun and the lighting
  choice, and the draft's time, sun, strength, night and exposure, and sends each reset
  (`render.param` with a null value, `render.sun` with `reset`). It is there
  while anything is set (`app::environment::overridden`).

### Where the values live

Every value is Studio's own state, with no game paired: the renderer's
process-global parameters, written in Studio's process
([environment-state.md](environment-state.md)). Cmd+Z takes back the
tool's own last edit ([Undo](environment-state.md#undo)).

## Time of day

[Set the time of day](time-of-day.md) to keep a fixed hour, run a day-night
cycle or let a script control the sun. The map's saved environment supplies
the default. A game type can start the clock for a match.

The Sky tool's **Night** has the upper and lower sky, moon, floor, fog, ring
and twilight, and **Getting used to the light** Evolve's adaptive exposure. The
night stop range contains the day range. The adaptation rate is the fraction
per tick at 30 Hz.

`env.set` accepts partial `night` and `exposure` objects. Null resets a
single field or a whole section. Save keeps both in the map environment.
Retail bypasses Dynamic exposure.

`env.get` returns the paired game's shadow coverage under `shadows`, with its
age and request state: for the level's shadow map and the moving objects' map,
how many world units across they reach, world units a texel and where they are
centred, then the direction towards the sun at capture, the fade from the
camera and a redraw's progress. The first call schedules a read.
A null coverage has a reason when there is no usable shadow map.

The World's **Lighting** menu, and [two looks](#ab), show the same camera
under the other lighting without resetting the draft or the cycle. The agent
equivalent is
`env.set {compare: "retail"}` or `env.set {compare: "dynamic"}` alone.

## Sky, clouds and sun in the viewport

[Pick the sky, clouds or sun](time-of-day.md#sky-clouds-and-sun-in-the-viewport)
in World to select it. The Sky tool and the viewport change the same state.

## Clouds and the world as tags

Code: `crates/apps/studio/src/app/clouds.rs` (`find`, `CloudTag`, `now`, `set_field`, `set_cover`, `mirror`, `reset_live`, `take_back`, `pending`, `plan_save`, `save`, `plan_add`, `add`, `plan_remove`, `remove`, `fields`, `json`), `crates/apps/studio/src/app/clouds/weather.rs` (`weather`, `Weather`), `crates/apps/studio/src/app/world_tag.rs` (`find`, `WorldTag`, `now`, `set`, `with_kind`, `apply_json`, `plan_save`, `save`, `plan_add`, `add`, `plan_remove`, `remove`), `crates/apps/studio/src/app/sky_tags.rs` (`item_of`, `doc_tag`, `write_root`, `set_field`, `plan_add`, `plan_remove`), `crates/apps/studio/src/ui/screens/world/sky/own.rs`, `crates/apps/studio/src/api/world.rs` (`clouds.save`), `crates/apps/studio/src/api/environment.rs` (`env.set` `cloud_cover`, `world`, `world_tag`). Tests: `app::clouds::tests`, `app::world_tag::tests`, `app::sky_tags::tests`, `api::tests::env_tests`, `api::tests::world_tests`.

A map's cloud layer is its `clds` tag and its world its `wrld` tag
([clouds.md](../../engine/native-render/post/clouds.md), "The cloud tag",
has the fields; [day-night.md](../../engine/native-render/lighting/day-night.md)
the world). Studio reads and writes them as tag data, in two places:

| Where | Found as | An edit |
|---|---|---|
| The open map's tag document | the first tag of the group, while the document is the map's (`sky_tags::doc_tag`) | writes the tag's root (`sky_tags::write_root`): an ordinary tag edit, one undo step a drag, and on a paired game an `edit.batch` the game puts in force at its next frame (`game_core::sky_tag_store::written`) |
| The `content/sky` source | the last `tag` item whose `maps` take the map and whose source ends `.clds.yaml` or `.wrld.yaml` (`sky_tags::item_of`), in the package the game read, else the checkout's | kept over the source in the draft (`EnvState::draft.clouds`, `world_draft`) while the open map holds no such tag (a map not built with the item yet). Each draft is unsaved on its own (`EnvState::cloud_draft`, `world_source_draft`): said at the foot of the Sky tool with **Save** and **Put back**, and a row of the unsaved-edits list with its map and package ([studio-flow.md](studio-flow.md), "Unsaved edits at every exit") |

```text
 bar / env.set    / time bar ──> clouds::set_field ──┬─> tag document's clds root
   (the cover: set_cover,                            │     │  undo step, Pending
    coverage + its weather)                          │     └─> edit.batch ──> game, next frame
                                                     └─> no tag in the open map: the draft
                                                           └─> clouds.<field> render.param ──> game
 Save         ──> clouds::plan_save: the fields that differ from the source
              ──> each `fields:` line rewritten in place, comments kept
              ──> read back (sky_clouds::tag::read_source) == the layer, else refused
              ──> tags/<name>.clds.yaml
```

| Action | What it does |
|---|---|
| A cloud row | `clouds::set_field`: the value checked (`SkyClouds::check`, refused out of range), then the tag (or the draft) |
| The time bar's cover, `env.set {cloud_cover}` | `clouds::set_cover`: `coverage` and the light fields its weather moves ([The cover's weather](#the-covers-weather)), as one edit by the same rules |
| A world row, `env.set {world}` | `world_tag::set`: the whole root, checked (`SkyWorld::check`); a kind change drops the values that mean nothing on it (`with_kind`); a value cleared clears its `own_` bit |
| Reset on a row | the source's value back (a world value: its `own_` bit cleared) |
| **Save**, `clouds.save`, `env.set {save}` | the fields changed since the source, written into it. A source shared with other maps changes theirs too, and the band says which |
| A ready-made sky (`clouds.style`), a row of the clouds' pane, a drag on their marks | `clouds::set_layer` or `set_fields`: a tag edit by the same rules ([clouds-editor.md](clouds-editor.md)) |
| **Add clouds**, **Give it its own**, `clouds.save {add}`, `env.set {world_tag: "add"}` | a map no item takes gets `tags/<map>.clds.yaml` (or `.wrld.yaml`) from the open map's tag, else the defaults, and an item naming it alone, last in `package.toml`; a source of that name no item names (one a Remove left) is taken back as it is. The map takes it from its next build; Add clouds takes back the cover a Remove put on a paired game |
| **Remove** (clouds), **Take it away** (the world), `clouds.save {remove}`, `env.set {world_tag: "remove"}` | the item that gives the map its tag names it no more (`sky_tags::plan_remove`): a shared item keeps its other maps, an item of the map alone leaves `package.toml` with its comment and its source stays on disc. From its next build the map draws no clouds (no `wrld`: a planet whose noon sun is the sky's). Removing clouds takes the layer out of the viewport at once: the renderer's cloud state is cleared, every `clouds.*` override over it is reset and the open map's tag, which stays until the next build, is not drawn (`EnvState::cloud_removed`); [clouds-sun-fog.md](../../engine/native-render/lighting/clouds-sun-fog.md) says what the viewport draws. Refused for an item whose `maps` is a scope |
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
over that layer. The list of painted clouds is not part of it: a layer sent this
way stands in for every painted cloud the sky has. A game started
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
puts the source's coverage and light back. A ready-made sky sets
`coverage` alone.

The viewport's preview takes the same factors over the cover the map's
lighting was baked under (the open map's tag as built, else the source's;
`clouds::cover_over_built`), and greys the sky as the cover grows. The
game draws the tag's fields with no shader of its own changed.

### Overrides

The game's `clouds.<field>` `render.param` overrides (`clouds.set`) stay
over the tag's values until reset; the Sky tool's Clouds band counts them and
**Let go of them** resets them. The Library lists both groups under "Sky, fog,
clouds and world" (`app::kinds`), each field with its label from the
definitions (`tag-defs-data/defs/clds.txt`, `wrld.txt`), so `edit.set` on
`clds:sky\clouds` or `wrld:sky\world` is the same edit.

## Bake

The Light tool's **Baked light** and the automatic bake queue are only for
[levels made in ick](light-bake-background.md#which-maps-bake) created with **New map**;
another level says why it is not baked.
Retail maps use the shipped lightmaps for their game. `env.tab` omits
`bake` on these levels and refuses requests to show it.

| Control | Does |
|---|---|
| The background bake's line | what it is at, or that the light is up to date ([below](#bake-in-the-background)) |
| A card for each area | the areas (BSPs, counted from 1) that have a bake on disk, each with its light laid flat ([Lightmaps](#lightmaps)). A press makes **Bake this area** be of it |
| How well | Fast, As the level is played or The best there is: the tier (`--tier` draft, standard, final). Standard by default, about 6 s an area, about 30 s the first time after a trace change |
| **Bake this area**, **Bake the level** | bakes the pressed card's area (else the picked light's, else the first), or every one, through the [queue](#generate-lightmaps). When it ends the World and a paired game take the new bake at once, with no button. Both are off while other levels are being baked |
| While it runs | what it is at, a line of progress and **Stop**. A bake of another level names that level |
| How the last one ended | the level's newest bake: how long it took, and whether the game shows it, will in a moment, does not and why, or that the next game that loads the level will. A stopped or a failed one says so |
| Sun's size, Sky's light, Finer light | the [recipe](#recipe) |
| **Bake several levels** | opens the [Generate lightmaps](#generate-lightmaps) page, from any level |

The Bake pane opens a confirmation dialog for `lighting.bake {ask}`. Choose
**Bake** to start the job or **Not now** to dismiss the request. Escape also
dismisses it. `lighting.bake {confirm}` answers the same request.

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
that bakes several maps one after another. It opens from the Light tool's
**Bake several levels**; closing it leaves the queue running; its state is the app's (`light_queue::Dialog`,
`light_queue::Queue`), shared with `lighting.bake {maps}` and
`lighting.bake.queue`.

| Control | Does |
|---|---|
| Quality | Draft, Standard or Final, as for **Bake**. Cards use the level picture and show a time when the queue has a Standard estimate or the last completed whole-level bake gives a measured time for its tier. |
| Memory | Low, Balanced or High (`--memory`) |
| Skip levels already up to date | On by default (`--resume`). Keeps areas baked at this quality or higher. Turning it off bakes areas of the same quality again and keeps higher quality bundles. |
| Levels | Current, Pick levels… or All custom. **Pick levels…** opens the searchable list. Search narrows the list that Select all or a selection box acts on. For a Current bake, **Properties** can limit it to one area. |
| Summary line | `12 levels, 31 areas, about 4 min`. Each area counts for 6 s. Only the open level has a known count. Other levels count as two areas each (`ASSUMED_BSPS`). |
| **Generate**, **Cancel** | Start the queue with **Generate**. **Cancel** in the pane menu closes the page. |

```text
Generate ──> Queue [map, map, ...] ──> one background job bake-lightmaps per map, in order
   frame ──> light_queue_tick: the running map's log ──> state, percent
                            └─> the next map starts when that job ended (a failed map does not stop the rest)
```

Drag the divider beside **Bake lightmaps** to resize the inspector. The
**Lightmaps** tab shows **Quality** and **Memory**, then the **Queue**, the
running bake's progress and **Levels**. Choose a level in the document toolbar
or press its queue row to inspect it. The toolbar counts tracked rooms by
bake state. The running bake band shows the area's progress and names the
selected room when its sheet is part of that area's unfinished bake.

Click a room in the picture or select it with the arrow keys. **Frame room**
centres it. **Properties** lists rooms with their sheet numbers, and Return
frames the room from its list row. Each room is a structure cluster. Its sheet
follows the baker's sorted bitmap and palette pairs, including instances.
Rooms on one sheet finish together. The selected room and the last unfinished
sheet of the running area have bright blue projected outlines. Other outlines
are dim and waiting rooms are hatched. **Room names** labels visible rooms.
The selected room has first choice of space, and overlapping names are hidden.
The catalogue picture fills the view while the camera is starting. Use
**Properties** or the arrow keys to select a room during that time.

**Light only** and **Output** use a small ambient mip from each group
of finished sheets. **Show in Lightmaps** on a partial picture selects the
first room using that sheet in the open level. A saved bundle can supply
the picture when there
is no partial one. **In game** opens the connected level in the World.

The queue lists each level with its catalogue picture, state and available time.
Overall progress weights each
level by its area count. A running area contributes its own progress or
the fraction of finished sheets. **Stop queue** stops the current job
and clears waiting levels. Closing the page leaves the queue running.
**Show in Output** opens the selected job and **New bake** returns to
the form when the queue ends. So does the next bake started anywhere else
(`App::light_bake_start`), except a background one.

One queue and one bake run at a time. Each map that bakes sends the
paired game `lighting.reload` as **Bake** does. The background bake
([light-bake-background.md](light-bake-background.md)) takes no scan and
starts no piece while the queue has work, and a queue waits for a
background piece that is running.

## Lightmaps

The Light tool's **Baked light** has a card for each BSP with a bundle on disk
(`ui/screens/world/light/baked.rs`, `app/lightmaps_view.rs`,
`app/lightmap_status.rs`). **Level > Lightmaps** and
`lighting.view {open: true}` bring the World forward with the Light tool on the
open map's lightmaps section, and show the side panel even when the session
kept it hidden (`App::show_lightmaps`, `App::lightmaps_section`). On a map that
is not custom, which is not baked, that is **How the baked light is drawn**
(its brightness and set), and the status line says why there is nothing to
bake.

| Part | Shows |
|---|---|
| A card | its atlas as a thumbnail (the first page's ambient light, tone-mapped, read on a thread so the tool never waits; Halo 3 bundles show none). Its tooltip has the size and how long ago it was baked (the bundle file's time, so an earlier session's or the CLI's bake shows) |
| Out of date | a line over the cards (`App::lightmaps_stale`, `lighting.lightmaps`' `stale`): a recipe save since the last bake (`rebake_needed`), edits to the level's geometry or lights the background bake has not baked (`bake_dirty`), or edits not saved yet that Play or the level view showed (`light_shown_older`) |
| Shading | the World's look, in the View menu: Game, Flat, Lightmap only, Texel density, Collision (`view.lighting`). Texel density is the renderer's `lightmap_density` ramp, 1/4 to 16 lightmap texels a world unit |

`lighting.lightmaps` answers the BSPs, the bake and the shadings in one call;
`lighting.view` shows the section and sets the shading.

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

### Light in Play before a save

A bundle names the map file it was baked for by its checksum, and a level with
edits not saved yet plays from a copy with a checksum of its own. The copy is
lit by the level's last bake wherever the BSP's structure checksum is the same
(`app/light_bake/play_copy.rs`):

```text
 edits ─> the copy ─> which bake? ─> <data>/lightmaps/play-copies/<checksum>
                      (last_bake)     the level's name, the bake's checksum,
                                      the copy's file
                                            └─> the game, the level view
```

| | |
|---|---|
| Which bake | one of the level's file as it is saved, else the newest of the same structure (`lightmap_bundle::last_bake`) |
| Copies | Play's, a reload's (`map.reload`) and the level view's |
| Older | the copy's state hash has no bundle: its lights or recipe changed. Play says so once, and **Baked light** has its "Out of date" line |
| A new bake | the copies of the level that are still on disk take it (`App::light_copies_again`), and the running game reloads its light |
| A saved or shared map | takes only a bake of its own file. One whose bytes are a Play copy's, to the last, is lit as the copy while that copy is on disk, or until it is baked |
| A level built anew | a changed structure has no bake to take: the lightmap in the map |
| The browser | has no bakes on disk, so there is no note to write: levels draw the lightmap in the map |

## Bake in the background

The level's lighting is tracked as edits settle and bakes when asked. A line in
**Baked light** says where it stands (`Lighting up to date`, `Lighting out of
date`); see [light-bake-background.md](light-bake-background.md).

## Recipe

Studio exposes three fields of the map's [lightmap recipe](../../engine/native-render/lighting/gpu-lightmaps.md#install).
The editor and the bake resolve them over `content/lighting` and the
packages under the data root.

| Field | Control | Range (`RecipeDoc::check`) |
|---|---|---|
| `sun_radius_deg` | **Sun's size** | above 0, at most 10 |
| `shade_density` | **Finer light**: 1×, 2×, 4×, 8× | 1, 2, 4 or 8 |
| `sky_gain` | **Sky's light** | 0 or more |

**Save** writes the changed fields into the file of the last
`lightmap` item that takes the map: only those lines change, comments stay,
a field the file lacks is added, and a file changed since it was read is
refused. When maps share a recipe, Studio warns that saving also affects
the other maps. An edit marks
"rebake needed once saved"; a save marks **Rebake needed** until a bake
started after it succeeds, since the bundles on disk are of the old
recipe's state hash. **Put back** takes the last saved ones.

The tool, `lighting.recipe` and `lighting.recipe.set` read and write
through one trait, `light_recipe::RecipeStore`; `PackageStore` is the one
in use, and another store repoints where a save lands.

## A/B

The Light tool's **Compare two looks**:

| Control | Does |
|---|---|
| **Shows** | The first or The second: goes to that look. The `\` key goes to the other one, with the Light tool in hand and no text being typed |
| **The first**, **The second** | what each is: Retail, Evolve (`graphics.lighting`, the dials left as they are), or one of the map's kept looks |
| A kept look | a row each. A press puts it on; its mark forgets it (a slot naming it goes back to Retail or Evolve) |
| **Keep this look** | keeps every dial set now, the lighting chosen and the sun's place (once set) under the name in **Keep as**, for this map; one of the same name is replaced |

A set is the whole look: applying it sets its dials, puts every other set
dial back to the game's default, and chooses its lighting and sun
(`light_sets::plan_apply`). Dials are matched by name; one the game no
longer lists is named under the rows. Sets are kept per map: the paired
game's, else the level Here.

Every read and write of sets goes through one trait, `SetStore`, and one
function picks the store in use (`light_sets::store`). The store is a
JSON file a map, `<data root>/light-sets/<map>.json`; an `atmosphere` tag
takes its place by a new `SetStore` and that one function.

## Term views

`light.view {term}` shows Evolve's light whole, or the ambient term alone. Each
sets `lightmap.view` and chooses Lighting Dynamic (`light_sets::Term::sets`). In
the Light tool the same dial is under **How the baked light is drawn**:

| View | `lightmap.view` |
|---|---|
| `dynamic` (every term) | default |
| `ambient` | 5 |

A term whose dial the game does not list is refused with the reason.

## Per-light inspector

`light.inspect` lists the game's live lights (`sim.lights`: its lights in slot
order, then its glow lights) and picks one. A pick at a point of the World is
a `render.pick {lights: true}`, and the strongest light that lit that point is
the one, matched to the list by position (within 0.25 wu;
`light_inspect::match_pick`). In the window, the Light tool's list and its dots
in the picture do this ([lighting-editor.md](lighting-editor.md)).

It answers the light's source (`placed`, `object`, `effect`, `glow`), handle,
definition, colour (`colour_a`, or a glow light's `colour`),
the second colour, radius, intensity, cone, position and whether the main
view's ranking drew it. `sim.lights` gives no cone angle: the cone reads
"not given" with the axis the light points along (`forward`). A frame
brings the World's camera round to the light, from a span of half its
radius (0.5 to 6 wu).

```text
light.inspect {pick} ──> inspect.asks Pick{at}
light_tools_pump (before inspect_pump) ──> render.pick {x, y, lights: true}
answer ──> strongest light ──> sim.lights again ──> match by position ──> shown, framed
```

## Interfaces

`light.params`, `light.set`, `clouds.save`, `sky_light.save`, `light.sets`,
`light.view`, `light.inspect`, `env.get`, `env.set`, `env.sun`, `env.sky`,
`env.tab`, `lighting.view`, `lighting.lightmaps`, `lighting.bake`,
`lighting.bake.result`, `lighting.bake.cancel`, `lighting.bake.reload`,
`lighting.bake.status`, `lighting.bake.auto`, `lighting.recipe` and
`lighting.recipe.set` in
[agent-api-workspace.md](agent-api/agent-api-workspace.md). The game's
`lighting.reload`, `render.param` and `render.clouds`
([clouds.md](../../engine/native-render/post/clouds.md), "Tuning live"),
`sim.lights` ([agent-api-checks.md](../../extensions/agent/agent-api-checks.md))
and `render.pick {lights: true}`
([agent-api-render-checks.md](../../extensions/agent/agent-api-render-checks.md)).

## Rules and limits

| Rule | |
|---|---|
| Live | a set is written to the renderer's state in Studio's process: no package, tag or sim change until Save. It holds across map loads until reset |
| Range | Studio's table (`look::control_of`), from `SkyClouds::check` for the clouds and `SkyLight::check` for the sky and atmosphere dials; a row's own `min` and `max` win when it gives them; it widens to take a value outside it |
| Put back | a mark at the end of the row once a dial is set; a sky-and-atmosphere field goes back to its item's, the others to the renderer's default; a cloud or world row goes back to its tag source's value |
| No game | none is needed: every row, live dials included, is Studio's own state ([Where the values live](#where-the-values-live)) |
| Keep for this level | there once a sky or atmosphere dial is set. It plans the sky light's save (`look::plan_save_all`) and shows the files, new or changed, and a line per field; **Keep it** writes it (`look::write`), refused when a file changed since. The cloud layer is not saved here: `clouds.save` is refused with a pointer to the `clds` tag (`look::CLOUDS_IN_TAG`) |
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
yet checked, nor are the flip between two looks with many dials and a light
picked by `light.inspect`.

## Related

[benches.md](benches.md), "7. Light"; [clouds.md](../../engine/native-render/post/clouds.md);
[inspect.md](inspect.md), "Live values".
[lighting-editor.md](lighting-editor.md): every light of the level edited in one list.
