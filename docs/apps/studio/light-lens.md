# The Light lens: the game's look as dials

Status: Built. Tested on a fake game; not yet tuned against a running one.
Code: `crates/apps/studio/src/ui/light.rs` (`draw`), `crates/apps/studio/src/play/look.rs` (`dials`, `control_of`, `plan_save`, `plan_save_light`, `plan_save_all`, `write`), `crates/apps/studio/src/play/engine.rs` (`Engine::set_param`, `Play::engine_pump`, `params_pump`), `crates/apps/studio/src/api/world.rs` (`light.params`, `light.set`, `clouds.save`, `sky_light.save`); the Bake and Recipe groups: `crates/apps/studio/src/ui/light_bake.rs`, `crates/apps/studio/src/app/light_bake.rs` (`parse_log`, `App::light_bake_start`, `light_bake_status`, `light_bake_settle`), `crates/apps/studio/src/app/light_recipe.rs` (`RecipeStore`, `PackageStore`), `crates/apps/studio/src/play/light_reload.rs`, `crates/apps/studio/src/api/light_bake.rs`, the game's `crates/extensions/game-render/src/lightmap_state.rs` (`reload`); the power tools in `crates/apps/studio/src/ui/light_ab.rs`, `ui/light_inspect.rs`, `app/light_sets.rs` (`quick`, `Term`, `capture`, `plan_apply`, `SetStore`, `store`), `app/light_inspect.rs` (`lights_of`, `match_pick`, `Inspector`), `play/light_tools.rs` (`Play::light_tools_pump`, `frame_light`) and `api/light_tools.rs` (`light.sets`, `light.view`, `light.inspect`). Tests: `play::look::tests`, `play::engine::tests`, `api::tests::world_tests`, `app::light_bake::tests`, `app::jobs::catalog::tests`, `game_render::lightmap_state::tests`, `app::light_sets::tests`, `app::light_inspect::tests`, `api::tests::light_tools_tests`.
Code (Environment): `crates/apps/studio/src/ui/light_env.rs` (`draw`), `crates/apps/studio/src/app/environment.rs` (`EnvDoc`, `EnvironmentStore`, `store`, `apply`, `set_hour`, `set_kind`), `crates/apps/studio/src/api/environment.rs` (`env.get`, `env.set`), the day's shape in `crates/engine/native-render/src/sun_cycle.rs` (`pose`, `hour_at`). Tests: `app::environment::tests`, `api::tests::env_tests`, `native_render::sun_cycle::tests`.
Switch: none.

The level's **Light** lens at Here tunes the paired game's look by eye: the
sun, the lightmap's brightness, the live bounce and the volumetric clouds.
Each dial is one of the game's own `render.param` parameters, changed live,
and **Save to map…** writes the tuned clouds into the map's item in
`content/sky`. The rule: the lens lists every parameter the game lists and
no others. Above the dials, **Bake** bakes the level's lightmaps beside
Studio and the paired game reloads them without a map reload, and
**Recipe** edits the map's lightmap recipe.

## How it works

Open a level, then pick **View > Light, sky & atmosphere** (Shift+Cmd+L,
also in the command bar), or **Light** in the Bench's lens tabs (Playtest,
Light, Cinematics, Scripts, Live). The Environment section comes first, then Bake
and Recipe, the power rows (Quick, A/B, Term view), the groups, and the
light inspector (Lights).

| Group | Parameters | Control |
|---|---|---|
| Sun | `sun.*`, drawn as the Sun strip (`world.sun`, [game-view.md](game-view.md), "Sun") | time of day (midnight to midnight, noon in the middle: sent as `render.sun`'s `time` in clock hours, so the game moves the sun, and the moon at night, the way the map's world turns, [dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Day and night"), sweep, yaw, pitch (-90 to 90; either stops the time), strength; under Lighting Dynamic, else **Use Dynamic lighting** |
| Lightmaps | `lightmap.scale`, `lightmap.source`, `lightmap.view` | a slider; a menu of the sets (the Lighting row's, Retail, Rebaked); a menu of the view's terms |
| Live bounce | every `gi.*` ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Dials") | `gi.bounce`, `gi.bounce.view`, `gi.live`, `gi.exposure.auto` switches; `gi.view` a menu of the terms; the others sliders (`gi.sky`, `gi.lamps`, `gi.glow`, `gi.exposure` 0 to 4; `gi.fill`, `gi.bounce.gain`, `gi.water` 0 to 2; `gi.floor` 0 to 0.2; `gi.bounces` 0 to 8; `gi.shoulder` 0 to 1.5) |
| Clouds | every `clouds.*` field, valued from the layer in force (`render.clouds`) | sliders over the ranges the layer's checks allow; `full_res` a switch |
| Other values | any other parameter, the `moon.*` and `night.floor` dials among them | a slider, folded (`moon.on` a switch); `shadows.source` and `ao.source` a menu of their values |

```text
lens drawn ──> params_wanted ──> pump: render.param (list) + render.clouds, every 2 s
dial moved ──> Engine::set_param: row shows it, one Ask::Param (a later move replaces it)
pump ──> render.param {name, value} ──> game draws it next frame
cloud set sent ──> render.clouds again 250 ms later (Save waits for it)
```

A list answer that was sent before a set keeps the set's row until the set's
own answer arrives (`Engine::param_answered`).

## Environment

The map's time of day and how its sun moves, in one place, with a level
open or a game paired. It shows with no game too: the cycle type and a save
need none.

```text
 Environment                      ascension · saved
 [ Static | Cycle | Scripted ]
 |00:00 ░░░░░06:00▒▒▒▒▒▒12:00▒▒▒▒▒▒18:00░░░░░|   timeline, 0-24 h, drag
 Sunrise  Noon  Sunset  Night  [Sky's own]       presets (Static: the sky's sun)
 Day length ──●── 24.0 min                       Cycle only
 Sun strength ──●── 1.00
 ┌ 17:30 · azimuth 172° · elevation 3° ──────┐   sun path: elevation over the
 │        .-'''-.                             │   day, horizon, the sun now
 │──────.'───────'.─────────── horizon ───────│
 └────────────────────────────────────────────┘
 [Save environment]  Revert
 ▸ Sky & atmosphere  ▸ Clouds  ▸ Fog & volumetrics  ▸ Lightmaps  ▸ Dynamic lights
```

| Cycle type | Saved | On the game |
|---|---|---|
| Static (retail) | `hour`, or none: the sky's own sun | `sun.time` at the hour on the map's world, `sun.time.speed` 0; on a game without `sun.time`, the Sun strip's `render.sun` pose of the hour (`sun_cycle::pose`); none: `sun.time` NaN and `reset` |
| Cycle | `period_minutes`, `start_hour` | `sun.time` at the start hour, then `sun.time.speed` = 24 / (minutes × 60) clock hours a game second (`environment::speed_of`); the game walks the day on its world ([agent-api-render-passes.md](../../extensions/agent/agent-api-render-passes.md)) |
| Scripted | the type alone | `sun.time.speed` back to 0; the sun is the map's script's (`sun_set`, `sun_sweep`, [haloscript.md](../../formats/hs/haloscript.md)) |

The day's shape is the game's: sunrise 06:00 at yaw 0, noon overhead at
yaw 90, sunset 18:00 at yaw 180, night below the horizon with the sun's
light faded to 0. Between 06:00 and 18:00 the timeline is the Sun strip's
time slider at `(hour - 6) / 12`. `strength` multiplies the day's light
(the Sun strip's scale). A change goes on the game at once, under Lighting
Dynamic, which a change chooses. Under Cycle the timeline's marker runs
with Studio's clock from when the cycle was put on the game; the game's
own hour is `render.sun`'s `cycle.hour`. **Cycle** is off, with the reason,
on a game that lists no `sun.time.speed`.

The sub-panels gather the game's own dials by name (`environment::PANELS`)
and draw them as the groups below do: Sky & atmosphere (`sky.*`, `atmo.*`,
`haze.*`), Clouds (`clouds.*`), Fog & volumetrics (`vol.*`, `fog.*`,
`rays.*`, `shafts.*`), Lightmaps (`lightmap.*`, and **Rebake needed** from
the Recipe), Dynamic lights (the live count from `sim.lights` and **Pick at
centre** for the inspector). A panel whose dials the game does not list
says so.

**Save environment** keeps the draft for the map through one trait,
`environment::EnvironmentStore`, which one function picks
(`environment::store`). The store in use is a JSON file a map,
`<data root>/environment/<map>.json`; the `atmosphere` tag takes its place
by a new store and that one function. **Revert** puts the saved one back.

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

The lens, `lighting.recipe` and `lighting.recipe.set` read and write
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

The dials the owner turns most, pinned at the top in this order, each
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
lights in slot order, then its glow lights), read every 2 s while the lens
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
| Reset | shown once a dial is set; a cloud or sky-and-atmosphere field goes back to the map's item's value, the others to the game's default |
| No game | the lens says so and offers the scenario's run action (**Start round**, **Run mission**), which starts the level in the World |
| Save to map… | off until the game's layer has every set in it, and with no cloud field and no sky or atmosphere field set. It plans the save (`look::plan_save_all`: the cloud layer's and the sky light's, whichever has a field set) and shows the files, new or changed, and a line per field; **Write** writes it (`look::write`), refused when a file changed since |
| Which item | the last `sky-clouds` item whose `maps` take the map. One naming the map alone is edited in place: only the set fields' lines change, comments and `painted_clouds` stay. A map sharing an item, or with none, gets `<map>.clouds.yaml` copied from the one in force and an item naming it alone added last to `package.toml`, so the other maps keep theirs |
| Which sky-light item | the same rule over the last `sky-light` item (`sky_light.save` writes it alone): the set dials `sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`, `atmo.albedo`, `atmo.scale` and `fog.aerial` go to the item's `authored`, `cloud`, `repaint`, `rayleigh`, `mie`, `albedo`, `scale` and `aerial`; a new file is `<map>.light.yaml`, copied from the item in force (the defaults when no item takes the map). When both items are new, both are added to `package.toml` in one write |
| Which package | the one the game read (`render.clouds` `package`), else `content/sky` above Studio's working directory |
| When it shows | the game reads the item at the map's next load; until then the session's sets keep the picture |
| Not saved | the sun, lightmap and bounce values: no package holds them yet |
| One bake | a second Bake or `lighting.bake` is refused while one runs |
| Reload | the active BSP only: a BSP the game is not drawing reads its bundle at its own next load |
| Not saved to a package | the sun, lightmap and bounce values; a named dial set keeps them per map in Studio's data root (A/B); the time of day and cycle type are the Environment store's |

## Not verified

The lens has not been driven against a running game: the dials' feel (the
ranges, one set a frame while dragging) and a save followed by a reload.
The Bake group is tested on a fake `h2` (a script printing the bake's
lines); a real bake followed by `lighting.reload` on a running game is not
yet checked.
ranges, one set a frame while dragging), a save followed by a reload, the
A/B flip's speed with many dials, and a light picked in the World.

## Related

[benches.md](benches.md), "7. Light"; [clouds.md](../../engine/native-render/post/clouds.md);
[inspect.md](inspect.md), "Live values".
