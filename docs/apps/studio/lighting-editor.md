# The Lighting tool: every light of a level

Status: Partly built. Placement edits reach the game when the level loads again; a light's look is live.
Code: `crates/apps/studio/src/app/lighting.rs` (`rows`, `placed`, `edit`, `add`, `duplicate`, `delete`, `switch`, `tick`, `rebake`), `crates/apps/studio/src/ui/lighting.rs` (`draw`), `crates/apps/studio/src/viewport/lighting.rs` (`lighting_gizmo`), `crates/apps/studio/src/play/light_tools.rs` (`lighting_pump`), `crates/apps/studio/src/api/lighting.rs` (`light.list`, `light.edit`, `light.place`). Tests: `app::lighting::tests`, `api::tests::lighting_tests`.
Switch: none.

The **Lighting** tool lists every light of the open level in one place:
the scenario's light placements, the map's light tags, the game's glow
emitters, and the sun and sky. The selected light's look is edited with
visual controls in the sidebar beside the World, and the World shows the
change. A light's look is a field of its tag, so every placement, object
and effect that uses the tag changes with it.

## How it works

Open a level and pick **Lighting** in the Scenario home's tool row, next to
**Environment** ([studio-redesign.md](studio-redesign.md#two-homes)). The
World stays beside it; nothing switches page.

```text
 Lights
 [Pick in World] [All on]
 (Placed lights 12) (Light tags 40) (Emitters 6) (Sun and sky 2)  ( ) In view
 Placed lights
  ■ lamp_blue   2.00  live + baked
  ■ torch       1.20  live
 Light tags
  ■ flashlight  1.00  live
 Emitters
  ■ temple_glow 0.80  live          Structure glow · shaders\temple region 1
 Sun and sky
  ■ Sun         1.50  live + baked
 ┌ lamp_blue ───────────────────────────────────────┐
 │ light_fixtures[3] · ligh:objects\lights\lamp_blue │
 │ [Dynamic|Both|Baked]                              │  baked or live
 │ ■ Colour                                          │  swatch, its picker
 │ [Intensity ▓▓▓░░░]  [Radius ▓▓░░]  [Falloff ▓░]   │  drag the bars
 │ (Cone)   Gel: caustic [Take off]   [Steady]       │  dial; a cone only
 │ [Frame] [Solo] [Mute]  Rebake this area           │
 │ [Move] Duplicate  Delete                          │  a placement
 └───────────────────────────────────────────────────┘
```

| Part | What it does |
|---|---|
| The list | `app::lighting::rows`, grouped by kind. Each row has a colour swatch, its intensity and whether it is baked, live or both; hovering it shows where it comes from. The kind chips and **In view** filter it (`lighting::shown`; in view is in front of the World's camera, inside its picture, within 250 world units) |
| Pick in World | arms the Environment tool's inspector pick ([light-lens.md](light-lens.md#per-light-inspector)): the next click in the World asks `render.pick {lights: true}`, and the row of the strongest light there is selected (`ui::lighting::follow_pick`) |
| Baked, Dynamic, Both | a placement's `lightmap_type`, else its tag's `default_lightmap_setting` |
| Colour, Intensity, Radius, Falloff, Cone | the tag's `diffuse_colour_upper` (the lower colour keeps its share), `intensity_bounds` (the lower bound keeps its share), `radius` (a cone's `cutoff_distance`), `falloff_distance` and `field_of_view`. A drag is one undo step |
| Gel, Steady | the tag's `bitmap` taken off; its brightness and colour animation cleared |
| Frame | brings the World's camera round to the light |
| Solo, Mute, All on | [Solo and mute](#solo-and-mute) |
| Rebake this area | the light's BSP (a placement's `origin_bsp_index`, else BSP 0) as a draft bake through the bake queue ([light-lens.md](light-lens.md#bake)); a custom map only |
| Move, Duplicate, Delete | [Placements](#placements); a light tag has **Place in level** |

### Where each kind comes from

| Kind | Read from | An edit goes to |
|---|---|---|
| Placed lights | the scenario's `light_fixtures` and `light_fixture_palette`, as the open level has them (`lighting::placed`) | its look: its `ligh` tag. Its move, its bake and its own shape (light flags bit 0: cutoff, which is a sphere's radius, falloff and cone): its row in the open level |
| Light tags | every `ligh` tag of the map; `placed` counts its placements, `live` the game's lights of it (`sim.lights` `definition`) | the tag |
| Emitters | the paired game's `sim.lights` `glow` rows: `structure` (a BSP surface's glow, such as the Regret temple's light) and `glow` (an object's model) | nothing: the glow is its shader's, and the row says so |
| Sun and sky | each of the scenario's `skies`, each sky's `lights` | the sky tag's `lights[i].parameters[0].color` and `power`. The direction and the time of day are the Environment tool's ([light-lens.md](light-lens.md#sun)) |

A tag edit goes through the open map's tag document, as `tag.set` does
(`tag_api::set_field`), so the game gets it live through the fan-out
([live-editors.md](live-editors.md)). The `ligh` fields the light record
reads each frame change at the next frame.

### Placements

A light placement is a row of the open level, as every placement is
([level-document.md](../../tools/scenario-edit/level-document.md)). The
tool edits that row, one undo step an action, and **Save** writes it with
the level. The tool writes no patches:

| Action | What the level gets |
|---|---|
| Move | the row's position. **Move** gives the selected placement a translate gizmo in the World (`viewport::lighting`); letting go moves the light |
| Duplicate | a copy of the row with no name, half a unit along x |
| Delete | the row removed; the last row takes its place in the list |
| Place in level | a copy of a placement of the tag when there is one, else a new row, with a palette entry when the palette lacks the tag; at the World camera's focus |

A package that keeps light placements as patches has them read into the
level as it opens
([level-document.md](../../tools/scenario-edit/level-document.md#placement-patches)),
and the tool says so.

### Solo and mute

Solo and mute switch the paired game's light passes: `render.toggle`
`light.skip<N>` ([agent-api-edit.md](../../extensions/agent/agent-api-edit.md#light-toggles)).
The game numbers a light by its origin, so the tool finds the number
first:

```mermaid
sequenceDiagram
    participant T as Lighting tool
    participant W as World camera
    participant G as Game
    T->>W: Frame the light
    Note over T: 0.4 s, the game's camera follows
    T->>G: render.pick at the centre, lights
    G-->>T: lights with n and position
    T->>G: render.toggle light.skipN off (mute), or every other number (solo)
```

1. Frame brings the World round to the light.
2. 0.4 s later, once the game's camera has followed, a `render.pick` at the
   centre asks for the lights there (`lighting::tick`).
3. The picked light nearest the light's position (within 1 world unit)
   gives its `n`.
4. **Mute** turns `light.skip<n>` off. **Solo** turns every number from 0
   to 511 off but `n`. **All on** turns each back.

The switches go out at the next frame (`Play::lighting_pump`). A game
that goes away takes them with it.

## Interfaces

| Method | Does |
|---|---|
| `light.list {kind?, in_view?}` | the rows, the group counts and the tool's state |
| `light.edit {id, colour?, intensity?, radius?, falloff?, cone?, gel?, flicker?, bake?, position?, select?, frame?, switch?, rebake?}` | one light's edit and actions |
| `light.place {action, id?, tag?, at?, to?}` | add, duplicate, delete, move |
| `light.new {at, toward?, preset?, …}` | a new light with a tag of its own, aimed ([level-lights.md](level-lights.md#new-lights)) |
| `light.presets` | the settings it starts from, by place |
| `lighting.at {at? \| uv?, normal?, bsp?, wait?}` | what lights one spot ([level-lights.md](level-lights.md)) |

The rows and refusals are in
[agent-api-workspace.md](agent-api/agent-api-workspace.md).

## Rules and limits

- A placement's edits reach the game when the level loads again. The
  game makes a placed light once, at load, from the scenario, so a moved
  placement does not move its light in the running game.
- An emitter is read-only here. A structure glow comes from its shader.
- Flicker is taken off here. A new light is made with one
  ([level-lights.md](level-lights.md#new-lights)). A tag's brightness
  animation is a function, edited in the tag editor.
- A new light's tag is in its package and not in the open map (`to_come`).
  An edit of its look changes the file there and is no undo step.
- Solo leaves lights numbered 512 or higher lit. The game numbers a light
  when it is first drawn, so moving lights (shots, muzzle flashes) push
  the numbers up over a long run.
- Solo and mute need the light in the World's picture: the pick at the
  centre finds no light that lights nothing there.
- Picking a light by its source in the World (`world.pick`) is a separate
  lane. Until it lands, **Pick in World** uses the inspector's light pick.

## Not verified

- That the H2 game reads a scenario light placement's own shape (light
  flags bit 0) over its tag's.
- A placement made by **Place in level** with no placement of its tag to
  copy (`Scenario::new_entry`): only a game load shows that the game makes
  its light.

## Related

- [light-lens.md](light-lens.md): the Environment tool, its per-light inspector and its bake.
- [cluster-light.md](cluster-light.md): each cluster's ambient, bounce and lights under Dynamic.
- [design-standards.md](design-standards.md): "Visual tools".
