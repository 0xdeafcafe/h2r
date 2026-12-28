# World pick: hover and click anything drawn

Status: Partly built. Clusters, instances, water, objects, lights, lens flares, decals and the sky are picked through the game's CPU pick; the GPU pick target is not built (see "Rules and limits"). Not run against a game yet.
Code: `crates/apps/studio/src/app/world_pick.rs` (`WorldPicks`, `App::world_pick_source`, `App::select_world_pick`), `play/world_pick.rs` (the pump), `viewport/world_pick.rs` (`overlay`, `click`), `ui/screens/world/properties.rs` (the pane), `api/world_pick.rs` (`world.pick`); the game's `crates/extensions/game-render/src/world_pick_agent.rs` and `crates/extensions/agent-proto-render/src/world_pick.rs` (`PickId`, `PickRecord`, `compose_picks`). Tests: `studio::api::tests::world_pick_tests`, `studio::app::world_pick::tests`, `agent_proto_render::world_pick::tests`.
Switch: none.

In the objects mode with no tool armed, whatever the game drew under the
pointer has a hover and a click, as placements do. Studio's own pick
(placements, live objects, markers, volumes) answers first; the paired
game's `world.pick` answers the rest. A click opens the thing's source in
Properties beside the World, with no page or tool change. Objects come before
anything else, and the structure (the ground, walls, roofs and built-in pieces)
is picked only while it is what is worked on: **Structure** in the Level pane,
`world.tool {structure: true}`. A press on the ground otherwise selects nothing.

| Under the pointer | Hover label | A click selects |
|---|---|---|
| a cluster's part | `Cluster 14 · bsp_02` | the cluster as the area, its shader in Properties; only while the structure is worked on |
| an instanced-geometry placement | `Instance 3 · definition 12 (×12) · bsp_02` | the definition as the area, its shader; only while the structure is worked on |
| a part the water renderer draws | `Water · lake_water shader` | its shader (the cluster or instance as the area) |
| a light, within 12 pixels of its origin | `Light · temple_beam (placed light 3)` | its `ligh`; Properties names what lit it and the object it is on |
| a lens flare's point | `Lens flare · sun` | its lens |
| a decal quad | `Decal · bitmap name` | its bitmap |
| an object's sphere (when Studio's own pick has none) | `Object · column` | its definition |
| open sky | Studio's own sky hover ([light-lens.md](light-lens.md)) | the sky, its clouds or its sun; Properties has the way to the Sky tool |

## How it works

```mermaid
sequenceDiagram
  participant V as viewport (hover, click)
  participant W as app::world_pick
  participant P as play::world_pick
  participant G as game world.pick
  V->>W: point(uv) when the pointer moves
  P->>W: next_call (one in flight, the newest point)
  P->>G: world.pick {x, y, unit: fraction}
  G-->>P: {hit, under}
  P->>W: answered: the hover, or a click's answer
  V->>W: click: taken_at(uv), or ask and select on the answer
  W->>W: select_world_pick: area, tag, Properties
```

| Step | Rule | Where |
|---|---|---|
| Ask | Only while the pointer is over the picture, free, in the objects mode with nothing of Studio's under it. Studio keeps the point in pane coordinates and sends fractions of the full frame, including the overscan margin. One call is in flight at a time. A call unanswered after 1.5 s is given up | `WorldPicks::next_call_in` |
| Hover | The answer is shown while the pointer is within 0.6 % of the picture of its point: a thin silhouette of the picked cluster, instance, water part or decal, a point outline for a light or flare, and a label at the cursor | `viewport/world_pick.rs` `overlay` |
| Click | A click Studio's pick answers with `Select(None)` takes the first of the hover's records `taken` lists: those seen, objects first, the structure only while it is worked on. The same spot again takes the next. With none, nothing is selected. With no answer yet the click is asked; the answer's ray goes through Studio's own pick first, so a placement or a live object wins over the ground the game drew behind it | `viewport/world_pick.rs` `click`, `taken`, `App::land_world_click` |
| Source | The record's shader or definition is found by name in the open map, of its group (`shad`, `ligh`, `lens`, `bitm`); a cluster by its index in the BSP's list, an instance's definition from the BSP's placements (`StructureRender::instances`) | `App::world_pick_source` |
| Select | The selected silhouette is thicker. The area becomes `areas.selected` without framing; the tag is selected (`NavAction::SelectTag`); a record with no tag clears the selection | `App::select_world_pick` |
| Properties | What it is and its number, and the BSP; its material, light, glare, picture or object tag as a tag field that opens it in a tab; how often a built-in piece stands; what lit a light and the object it is on; where the press landed. **Go to it**, **Edit its shape** for an area, **Style this water** for the level's own water. **Under the pointer too**: what is under it, a row each; a press selects it | `ui/screens/world/properties.rs` |

Moving the camera clears the hover even when the pointer stays still.
A late hover reply from the old pose is ignored. A click stays pending
until its reply or timeout.

The pick holds while its tag is the selection (or, with no tag, while
nothing is selected and its area stays); a click that picks a placement
lets it go (`App::drop_world_pick`).

## Interfaces

| Method | Side | Params | Answer |
|---|---|---|---|
| `world.pick` | game | `{x, y, unit?, view?, radius?}` | `{frame, view, window, origin, direction, hit, under, notes}` ([agent-api-render-checks.md](../../extensions/agent/agent-api-render-checks.md)) |
| `world.pick` | Studio | `{}` reads; `{x, y}` asks a hover; `{x, y, select: true}` asks a click | `{asked, pointer, pending, hover, picked, note}` ([agent-api-workspace.md](agent-api/agent-api-workspace.md)) |

A record's pick ID is two `u32` words, the texel an `Rg32Uint` pick target
holds (`agent_proto_render::PickId`):

| Word | Bits | Holds |
|---|---|---|
| 0 | 24..32 | kind: 1 cluster, 2 instance, 3 water, 4 object, 5 light, 6 flare, 7 decal, 8 sky; 0 nothing |
| 0 | 16..24 | the BSP's index in the scenario |
| 0 | 0..16 | the part: a structure part, a flare's view, a decal's cluster |
| 1 | all | the owner: cluster, placement (water: bit 31 set), object or light handle, flare entry, decal record |

## Rules and limits

| Rule | |
|---|---|
| Cost | Nothing until asked: the game reads on the call, Studio asks only while its pointer is over the picture. Tag names are read once per map load (`world_pick_agent::tag_names`) |
| Order | A light or flare within its radius and not more than 0.25 behind the nearest opaque surface comes first; then the nearest; what an opaque hit hides is listed last, `hidden` (`compose_picks`) |
| Objects | Tested by bounding sphere, as `render.pick`: a sphere is wider than its model |
| Not picked | effects, particles and contrails; a light's beam away from its origin unless the level draws it as a structure part (then it is that part and its shader) |
| GPU pick target | Not built: the ID layout above is the target's, so a pass that writes it answers the same records. It needs every pass that draws a pickable thing to write the ID, which the CPU pick does not |
| Halo 1 read from its source | No game runs it: no records |

## Not verified

- A hover and click on a running game: the pick on Studio's own game at rest, an instance's shader and a light's `ligh` shown in Properties.
- The pick's time per call on a large level (Delta Halo's BSPs).
- Whether a light's origin sits where a lamp's glow is drawn, for the 12-pixel radius.
