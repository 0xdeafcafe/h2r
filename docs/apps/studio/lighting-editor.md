# The Light tool: every light of a level

Status: Partly built. Placement edits reach the game when the level loads again; a light's look is live.
Code: `crates/apps/studio/src/ui/screens/world/light.rs` (`Light`, with `light/{look,baked,all}.rs`), `crates/apps/studio/src/app/light_hand.rs` (`Next`, `Grab`, `light_pick`, `light_lay`), `crates/apps/studio/src/app/lighting.rs` (`rows`, `placed`, `edit`, `add`, `give_tag`, `duplicate`, `delete`, `switch`, `tick`), `crates/apps/studio/src/viewport/light_tool.rs` (`light_input`, `overlay`), `crates/apps/studio/src/viewport/lighting.rs` (`lighting_gizmo`), `crates/apps/studio/src/play/light_tools.rs` (`lighting_pump`), `crates/apps/studio/src/api/lighting.rs` (`light.list`, `light.edit`, `light.place`). Tests: `app::lighting::tests`, `app::light_hand::tests`, `viewport::light_tool::tests`, `ui::screens::world::tests`, `api::tests::lighting_tests`.
Switch: none.

**Light** (L) in the World's strip puts lights in the level and changes how
they shine. Its pane is of the light that is picked, or, with none, of the
light a press puts down; under that are the baked light and a list of every
light there is: the scenario's light placements, the map's light tags, the
game's glow emitters, and the sun and sky. A light's look is a field of its
tag, so every placement, object and effect that uses the tag changes with it,
and the status bar says how many places that is.

## How it works

```text
 [snap 0.25 15°] | Point Spot Glow | Only this light | Copy Remove
 +--------------------------------------+  +- Light ----------------------+
 |        . - ~ - .                     |  |   Name    stair_lamp         |
 |      '     ●     '   a dot at each   |  |   Tag                        |
 |     '    / | \    '  light, in its   |  | v Light                      |
 |      '  /  |  \  '   colour          |  |   Colour Strength Reaches    |
 |        ' - ~ - '     the picked      |  |   Fades from  Cone  Pattern  |
 |                      one's reach     |  | v When it shines             |
 |                                      |  | v Bloom and flare            |
 | stair_lamp | Reaches 6.0 units       |  | v Baked light            ... |
 +--------------------------------------+  | > Used by           6 places |
  stair_lamp is used in 6 places. ...      |                              |
                                           +------------------------------+
```

| Part | What it does |
|---|---|
| Name | a placed light's own name, typed (`Action::NameObject`); with none it goes by its tag. A glow, the sun and a light of a tag only show theirs |
| Tag | the light a placement is; another takes its place as one step of Undo (`lighting::give_tag`). **Put one down**, on a light tag, makes it what the next press puts down |
| Colour, Strength, Reaches, Fades from, Cone | the tag's `diffuse_colour_upper` (the lower colour keeps its share), `intensity_bounds` (the lower bound keeps its share), `radius` (a cone's `cutoff_distance`), `falloff_distance` and `field_of_view`. A drag is one undo step, and so is an edit of several of them at once (`light.edit`). Only a light with a cone has a distance it fades from: a point light fades from its middle, and says so. Going to a light turns the view, or brings it nearer, when a wall is between |
| Pattern, Flare | the tag's `bitmap` and `lens_flare` |
| Lights | a placement's `lightmap_type`, else its tag's `default_lightmap_setting`: moving things and the level, moving things, or the level once it is baked |
| Flicker | whether the tag animates its brightness or colour. **Make it steady** clears both |
| Used by | the placements of the same tag. A press picks one, a double click goes to it |
| Baked light | The current BSP and its structure face count, outstanding work, **Bake this area** for that BSP and **Bake the level** for all of them. A custom level has quality, preview and recipe under **Bake settings** ([light-lens.md](light-lens.md#bake)) |
| More light settings (… on Baked light) | Browse lights, mute a light, change renderer settings or **Bake several levels** even if this level cannot be baked |
| How baked light is drawn, Other renderer settings | the renderer's own numbers ([light-lens.md](light-lens.md#dials)) |
| Compare two looks | Retail, Evolve or a kept look, one after the other; `\` goes to the other ([light-lens.md](light-lens.md#ab)) |
| The light of a room | [cluster light](cluster-light.md) |
| Browse lights | `app::lighting::rows`, by kind. **Only this BSP** filters lights with a location. A kind folds (`tool.hidden`); **Only those in the picture** leaves out what is not in front of the World's camera, inside its picture, within 250 world units |
| Only this light, Without this light | [Solo and mute](#solo-and-mute) |

### In the picture

Each placed light and each emitter has a dot in its colour. The picked one
shows how far it reaches: two rings round a point, the cone of a spot.

| Do | What happens |
|---|---|
| Press a dot | it is picked, here and in the level (`App::light_pick`), so Properties, Delete and the Move tool are of it too |
| Drag a dot | the light moves level with where it was, in steps of the grid while snap is on; the arrows of the picked one move it any way. Letting go is one step of Undo |
| Press nothing, with Point | the next light goes one unit off what was pressed, towards the camera |
| Press nothing, with Spot | it goes three units over what was pressed, and shines down on it |

What a press puts down (`light_hand::Next`) is made in the pane: its colour,
strength, reach, cone, what it lights, its flicker and its shadows, or one of
the kinds of light the game has, by place ([level-lights.md](level-lights.md#new-lights)).
It gets a light tag of its own in the level's package. **Same as** uses a light
the level has; a level that is saved in no package takes only those.

### Where each kind comes from

| Kind | Read from | An edit goes to |
|---|---|---|
| Placed lights | the scenario's `light_fixtures` and `light_fixture_palette`, as the open level has them (`lighting::placed`) | its look: its `ligh` tag. Its move, its bake and its own shape (light flags bit 0: cutoff, which is a sphere's radius, falloff and cone): its row in the open level |
| Light tags | every `ligh` tag of the map; `placed` counts its placements, `live` the game's lights of it (`sim.lights` `definition`) | the tag |
| Emitters | the paired game's `sim.lights` `glow` rows: `structure` (a BSP surface's glow, such as the Regret temple's light) and `glow` (an object's model) | nothing: the glow is its shader's, and the row says so |
| Sun and sky | each of the scenario's `skies`, each sky's `lights` | the sky tag's `lights[i].parameters[0].color` and `power`. The direction and the time of day are the Sky tool's ([light-lens.md](light-lens.md#sun)) |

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
| Move | the row's position, and with it the point it is aimed at, so that it shines the same way. The picked placement has a translate gizmo in the World (`viewport::lighting`); letting go moves the light |
| Another tag | the row's palette index, with a palette entry when the palette lacks the tag |
| Copy | a copy of the row with no name, half a unit along x |
| Remove | the row removed; the last row takes its place in the list |
| **Same as**, `light.place {action: "add"}` | a new row, with a palette entry when the palette lacks the tag; the call copies a placement of the tag when there is one |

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
    participant T as Light tool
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
- In the browser a press puts down only a light the level has, and nothing
  is baked, switched off or read from a game
  ([viewport-desk.md](../studio-web/viewport-desk.md#the-shell)).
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
- A light the game is asked for (`render.pick`, the Inspect tool) is picked
  here once (`App::light_frame`).

## Not verified

- That the H2 game reads a scenario light placement's own shape (light
  flags bit 0) over its tag's.
- A placement made by **Same as** or `light.place` with no placement of its tag to
  copy (`Scenario::new_entry`): only a game load shows that the game makes
  its light.

## Related

- [light-lens.md](light-lens.md): what the bake does, the sky's light and the per-light inspector.
- [cluster-light.md](cluster-light.md): each cluster's ambient, bounce and lights under Dynamic.
- [design-standards.md](design-standards.md): "Visual tools".
