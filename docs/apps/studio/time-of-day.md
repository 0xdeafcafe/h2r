# Set the time of day in Studio

Status: Studio saves per-map environments. The match override needs an in-game check.
Code: `crates/apps/studio/src/ui/light_env.rs`, `crates/apps/studio/src/viewport/daylight.rs`, `crates/platform/sky-light/src/environment.rs`, `crates/engine/level-light/src/sky_light_package.rs`.
Switch: none.

Open a map in [Environment](light-lens.md) and choose how its clock runs.
**Save environment** keeps that choice for the map on this machine, for the
[edit target](studio-redesign.md#editing-a-disc-asset): with none set, the
save is refused. **Revert** discards edits since the last save.

| To get | Choose | Set |
|---|---|---|
| The original sky | Static | **Sky's own** |
| A fixed afternoon | Static | **17:30** on the time bar (open the **Lighting** or **Environment** tool) |
| A day in 12 minutes | Cycle | Start at **06:00** and set the period to **12 min** |
| A sunset cued by a scene | Scripted | Drive the sun from [Halo Script](../../formats/hs/haloscript.md) |

To try a cycle for one match, choose **Game Setup → Quick Options → Day-night cycle → On**
in a game type such as Siege. A [game type script](../../formats/variants/rules-variants.md#quick-options-in-the-lobby)
can set `day_night = true` in its settings, or an hour with `time_of_day = dusk`
([match-time-of-day.md](../../extensions/game/match-time-of-day.md)).
Choose **Dynamic** lighting in the
game to see the colours of the sky and fog follow the clock.

## What the map saves

The sky bar shows **Sky's own** for a static map. The Sun section marks the
hour on a graph of the sun's elevation and shows its strength, sweep and speed.
Use **Save environment** or **Revert** above the graph. The footer and the
clock say **Preview · unsaved** while a change is live and not saved, and
Quit, Restart or another map asks first: Save all saves it, Discard reverts it.

| Cycle type | Saved | Map default in Studio and the game |
|---|---|---|
| Static (retail) | `hour`, a dragged `sun {yaw, pitch}`, or neither: the sky's own sun | `sun.time` at the hour on the map's world, `sun.time.speed` 0; a dragged sun as the Sun strip's yaw and pitch, which stop the clock; neither: `sun.time` NaN and `reset` |
| Cycle | `period_minutes`, `start_hour` | `sun.time` at the start hour, then `sun.time.speed` = 24 / (minutes × 60) clock hours a game second (`sky_light::environment::speed_of`); the game walks the day on its world ([agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md)) |
| Scripted | the type alone | `sun.time.speed` back to 0; the sun is the map's script's (`time_of_day_set`, `time_of_day_fade`, `sun_set`, `sun_sweep`, [haloscript.md](../../formats/hs/haloscript.md)) |

A match can [run the clock](../../engine/native-render/lighting/day-night.md#map-and-match-defaults)
from a Static map's saved hour. The **Day-night cycle** Quick Option and
the game type's `day_night` setting leave this file alone. **Map default**
uses the saved state. Cycle and Scripted always keep their own clocks.

`strength` multiplies the day's light (the Sun strip's scale). A change
goes into the renderer's state at once, under Lighting Dynamic, which a
change chooses. Under Cycle the bar and the tool's line run with Studio's
clock from when the cycle was put on the draft; the renderer's own hour is
`render.sun`'s `cycle.hour`.

`env.get` groups the dials by name as `panels`
(`environment::PANELS`): Sky & atmosphere (`sky.*`, `atmo.*`, `haze.*`),
Clouds (`clouds.*`), Fog (`fog.*`, `rays.*`,
`shafts.*`) and Lightmaps (`lightmap.*`).

`environment::store` selects the `environment::EnvironmentStore` that saves
the draft. It writes one JSON file per map,
`<data root>/environment/<map>.json` (`sky_light::environment::EnvDoc`:
`package`, `cycle`, `hour`, `sun`, `period_minutes`, `start_hour`, `strength`, `night`, `exposure`). The `clds` tag stores cloud fields separately.

`package` names the local package the save is for: the edit target, as
every Studio write takes it (`environment::save_for_target`), and with no
edit target Unsorted (`scratch`, `App::save_package`). `env.set` and `env.sky` with `save` answer the package as
`saved_package` beside `saved_to`. A file saved before the field reads as
it is, with no package, until its next save. The game does not read
`package`.

At map load the game reads the same file
(`level_light::sky_light_package::ensure_for_match`, from the map load
that installs the `content/sky` items) and puts its `Start` in force:
`sun.time` and `sun.time.speed`, a dragged sun's angles, the strength, night settings and exposure limits.

A map with no file uses its own sky unless the match starts the clock.
An unreadable file produces a warning and leaves the sky alone. `render.clouds`' `sky_light` answer carries the doc
in force as `environment`.

## Studio's preview

Under the game's Lighting with a native world the viewport draws the time of
day through the game's frame graph (`viewport/level.rs`, [frame.md](frame.md),
"One World"): the sun at the hour or angles, the moon, the atmosphere, the
clouds are the game's passes, with the Lighting the Environment
chose. The one-pass preview below remains the picture of a map with no
native world and of a window with no device context.

The one-pass preview uses
the sun on the map's world (`day_cycle::World::sun_at`, the world from the
map's `wrld` tag as Studio edits it, `environment::world`), the
moon after sunset (`day_cycle::light_of`), the open sky's light and the
painted sky darkening and warming through dusk to a cool night, and the
cloud cover, once changed from the one the map was built with, dimming
and greying the sun, cooling the sky's light and greying the sky
(`environment::preview`, [The cover's weather](light-lens.md#the-covers-weather)).
One full-screen pass (`render/day_light.rs`) relights the native world's
lightmapped picture by the light now over the light the bake holds: the
surface normal from the depth buffer, `(0.45 ambient + 0.55 light n.l) /
(0.45 + 0.55 n.l_tag)`, sky pixels by the sky's ratio, fogged ones leaning
to the ambient by the map's fog. At the sky tag's own sun with no cloud
set every ratio is 1 and the picture is the map's.

| | Studio's preview | The game |
|---|---|---|
| Sun direction, rise and set | the map's world, as the game; a direction is always towards the sun, one conversion ([day-night.md](../../engine/native-render/lighting/day-night.md), "The convention") | the map's world |
| Moon | casts at 0.3 of the sun (`PREVIEW_MOON`) so its direction reads | `moon.strength` (1/25) over the night floor and exposure |
| Shadows | facing term only | static and moving shadow maps |
| Sky and fog | a tint ratio (night 0.14, `PREVIEW_NIGHT`; warm twilight) | the atmosphere model, `SkyTint`, fog tint |
| Clouds | the cover's weather over the light and the sky | the volumetric layer, lit by the tag's fields |

## Sky, clouds and sun in the viewport

Code: `crates/apps/studio/src/app/sky_pick.rs` (`open_sky_pick`, `has_clouds`, `lights`, `handles`, `light_at`), `crates/apps/studio/src/viewport.rs` (`open_sky`, the sky hover in `ViewportView::draw`), `crates/apps/studio/src/viewport/tools.rs` (`tool_input`), `crates/apps/studio/src/ui/inspector/sky.rs` (`draw`, `SKY_FIELDS`), `crates/apps/studio/src/ui/light_sky.rs` (`clouds_head`, `cloud_rows`), `crates/apps/studio/src/app/clouds.rs` (`fields`), `crates/apps/studio/src/fields.rs` (`panel_only`), `crates/apps/studio/src/api/view.rs` (`pick`). Tests: `app::sky_pick::tests`, `app::clouds::tests`, `api::tests::view_pick_tests`.

Everything in the level viewport's sky is clickable. What a plain left
click (no Alt, no tool armed, the objects mode) picks, in order:

| Under the pointer | Hover | Click |
|---|---|---|
| The time bar, with the Lighting or Environment tool open | its controls' own | the bar's control |
| The sun's or the moon's handle, with the same tools (within 14 points, `sky_pick::REACH`) | ring and "Sun · drag to move the sun, click to select" | picks the **Sun** (a drag moves it, above) |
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

While something of the sky is picked the inspector shows its panel (the
Outliner's Properties too, from the same check,
`ui::inspector::has_scene_pick`), with
**Sky | Clouds | Sun** above so each is one click away:

```text
 [ Sky | Clouds | Sun ]
 Time of day                        Clouds                           Sun
  Hour   h  ───●──────── 14:20       Coverage ─────●─── 0.55           Yaw    °  ──●───────
         [Play]  Day = 24 min ▾      Altitude ──●────── 1800           Pitch  °  ────●─────
  Cycle     [Static|Cycle|Scripted]  Wind x   ─●─────── 7.5            Strength  ───●──────
         [Save time of day]          …every cloud field                       [Reset]
 Sky tag  ascension_sky  Open tag    [Undo] [Save clouds]              + Time of day
  model, rotation, lights, fog_a, fog_b, sky_fog, clear/fallback/indoor colours
```

| Panel | Shows | Writes through |
|---|---|---|
| Sky | the time of day (hour, Play or Pause, speed, cycle type, Save) and the sky tag's fields that matter up front (`SKY_FIELDS`: the dome model and turn, the sky lights' direction, flare, colour and power, the fogs, the atmosphere and fallback colours), found from the open scenario's skies (`ui::sky::sky_tags`); **Open tag** shows every field | `environment::set_hour`, `set_playing`, `set_speed`, `set_kind`, `save`; the field panel (`fields::panel_only`), so an edit, its undo and its scope are any tag field's |
| Clouds | where the `clds` tag lives, **Add clouds** for a map with none, every cloud field, coverage first (`clouds::fields`: every `sky_clouds::FIELDS` name valued from the tag now); the range is `play::look::control_of`'s. A field changed since the source has the reset mark | each bar or switch is a tag edit (`clouds::set_field`), a colour's swatch one of its three channels (`clouds::set_fields`; the drag's first frame begins one undo step); **Undo** (`clouds::undo`), **Save clouds** (`clouds::save`, into the source) |
| Sun | yaw and pitch (the sun's or the path's now), strength, **Reset** for a custom sun, then the time of day | `environment::set_sun`, `set_strength`, `reset_sun` |

When a scenario references several sky tags, select the tag in **Sky**
before editing its fields. Studio shows the full path of the selected tag.
The selection leaves the sky assignments of the map's areas unchanged.

The panel's rows are the Environment tool's (`ui::light_sky`); both edit
the `clds` tag ([Clouds and the world as tags](light-lens.md#clouds-and-the-world-as-tags)).

`view.pick {uv, select?, size?}` answers what a click at `uv` (0 to 1 over
the picture) would pick, with the same tests in the same order, and with
`select: true` does what the click does
([agent-api-workspace.md](agent-api/agent-api-workspace.md)).
