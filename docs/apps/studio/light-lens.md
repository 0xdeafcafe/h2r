# The Light lens: the game's look as dials

Status: Built. Tested on a fake game; not yet tuned against a running one.
Code: `crates/apps/studio/src/ui/light.rs` (`draw`), `crates/apps/studio/src/play/look.rs` (`dials`, `control_of`, `plan_save`, `write`), `crates/apps/studio/src/play/engine.rs` (`Engine::set_param`, `Play::engine_pump`, `params_pump`), `crates/apps/studio/src/api/world.rs` (`light.params`, `light.set`, `clouds.save`); the power tools in `crates/apps/studio/src/ui/light_ab.rs`, `ui/light_inspect.rs`, `app/light_sets.rs` (`quick`, `Term`, `capture`, `plan_apply`, `SetStore`, `store`), `app/light_inspect.rs` (`lights_of`, `match_pick`, `Inspector`), `play/light_tools.rs` (`Play::light_tools_pump`, `frame_light`) and `api/light_tools.rs` (`light.sets`, `light.view`, `light.inspect`). Tests: `play::look::tests`, `play::engine::tests`, `app::light_sets::tests`, `app::light_inspect::tests`, `api::tests::world_tests`, `api::tests::light_tools_tests`.
Switch: none.

The level's **Light** lens at Here tunes the paired game's look by eye: the
sun, the lightmap's brightness, the live bounce and the volumetric clouds.
Each dial is one of the game's own `render.param` parameters, changed live,
and **Save to map…** writes the tuned clouds into the map's item in
`content/sky`. The rule: the lens lists every parameter the game lists and
no others.

## How it works

Open a level, then pick **Light** in the Bench's lens tabs (Playtest, Light,
Cinematics, Scripts, Live). The power rows come first (Quick, A/B, Term
view), then the groups, then the light inspector (Lights).

| Group | Parameters | Control |
|---|---|---|
| Sun | `sun.*`, drawn as the Sun strip (`world.sun`, [game-view.md](game-view.md), "Sun") | time of day, sweep, yaw, pitch, strength; under Lighting Dynamic, else **Use Dynamic lighting** |
| Lightmaps | `lightmap.scale`, `lightmap.source`, `lightmap.view` | a slider; a menu of the sets (the Lighting row's, Retail, Rebaked); a menu of the view's terms |
| Live bounce | every `gi.*` ([dynamic-live-gi.md](../../engine/native-render/lighting/dynamic-live-gi.md), "Dials") | `gi.bounce`, `gi.bounce.view`, `gi.live`, `gi.exposure.auto` switches; `gi.view` a menu of the terms; the others sliders (`gi.sky`, `gi.lamps`, `gi.glow`, `gi.exposure` 0 to 4; `gi.fill`, `gi.bounce.gain`, `gi.water` 0 to 2; `gi.floor` 0 to 0.2; `gi.bounces` 0 to 8; `gi.shoulder` 0 to 1.5) |
| Clouds | every `clouds.*` field, valued from the layer in force (`render.clouds`) | sliders over the ranges the layer's checks allow; `full_res` a switch |
| Other values | any other parameter | a slider, folded; `shadows.source` and `ao.source` a menu of their values |

```text
lens drawn ──> params_wanted ──> pump: render.param (list) + render.clouds, every 2 s
dial moved ──> Engine::set_param: row shows it, one Ask::Param (a later move replaces it)
pump ──> render.param {name, value} ──> game draws it next frame
cloud set sent ──> render.clouds again 250 ms later (Save waits for it)
```

A list answer that was sent before a set keeps the set's row until the set's
own answer arrives (`Engine::param_answered`).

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

`light.params`, `light.set`, `clouds.save`, `light.sets`, `light.view`
and `light.inspect` in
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
| Range | Studio's table (`look::control_of`), from `SkyClouds::check` for the clouds; a row's own `min` and `max` win when the game gives them; it widens to take a value outside it |
| Reset | shown once a dial is set; a cloud field goes back to the map's item's value, the others to the game's default |
| No game | the lens says so and offers the scenario's run action (**Start round**, **Run mission**), which starts the level in the World |
| Save to map… | off until the game's layer has every set in it, and with no cloud field set. It plans the save (`look::plan_save`) and shows the files, new or changed, and a line per field; **Write** writes it (`look::write`), refused when a file changed since |
| Which item | the last `sky-clouds` item whose `maps` take the map. One naming the map alone is edited in place: only the set fields' lines change, comments and `painted_clouds` stay. A map sharing an item, or with none, gets `<map>.clouds.yaml` copied from the one in force and an item naming it alone added last to `package.toml`, so the other maps keep theirs |
| Which package | the one the game read (`render.clouds` `package`), else `content/sky` above Studio's working directory |
| When it shows | the game reads the item at the map's next load; until then the session's sets keep the picture |
| Not saved to a package | the sun, lightmap and bounce values; a named dial set keeps them per map in Studio's data root (A/B) |

## Not verified

The lens has not been driven against a running game: the dials' feel (the
ranges, one set a frame while dragging), a save followed by a reload, the
A/B flip's speed with many dials, and a light picked in the World.

## Related

[benches.md](benches.md), "7. Light"; [clouds.md](../../engine/native-render/post/clouds.md);
[inspect.md](inspect.md), "Live values".
