# Glow lights: glowing objects cast light

Status: Built; the live check on Coagulation is pending (see "Not verified").
Code: `crates/engine/render-bridge/src/native_lights/glow.rs` (a model's glowing regions, their lights, rank and fade), `crates/extensions/game-render/src/native_glow_lights.rs` (the frame step's source, the models' glowing triangles and the maps' means), `crates/engine/native-render/src/glow_lights.rs` (which Lighting draws them, the params), `crates/extensions/game-render/src/native_lights_glue/host.rs` (the draw). Tests: `render_bridge::native_lights::glow::tests`, `native_render::glow_lights::tests`, `game_render::native_glow_lights::tests`, `game_render::render_lights::tests`, `game_render::lights_agent::tests`.
Switch: `render.param glow.lights` (1) and `glow.lights.scale` (2), in [inspect.md](../../../apps/studio/inspect.md) "Values"; no environment variable.

Retail's glow is the material alone and draws no light: on Coagulation
the power-ups and teleporters have no `ligh` attachment, so their
self-illumination lights nothing around them. Under Lighting
Dynamic each glowing region of a visible object's render model (a
glowing material's triangles on one node) casts one live sphere light of
its glow's colour from where it glows; a region smaller than a power-up's
glow (a Warthog's tail lights) casts none. The lightmaps-only placed
lights stay baked under every value ([native-lights.md](native-lights.md),
"Which lights exist").

The same budget also covers compact emissive patches in visible BSP
clusters. `game-render/src/native_glow_lights/structure.rs` groups adjacent
triangles of each opaque or transparent part. A patch needs positive
lightmap emission strength and a radius of at most one world unit.
For a self-illumination mask, the renderer samples each triangle's
centroid in the base texture and keeps triangles reaching 20% in any
colour channel. This separates small bright tips from a dark stem.
Masked patches use four times the authored emission to compensate
for local falloff. Dim patches get up to one extra stop before ranking,
limited to half intensity in the brightest channel before the default
2× glow scale. The probe bake still uses the texture mean.

The frame step ranks these patches with the objects and applies the same
minimum area, strength, reach and fade. `sim.lights` identifies a patch
by its BSP, shader and region under `source: "structure"`.

## How it works

```mermaid
flowchart LR
  I[open view's instances] --> M[model's glowing materials]
  M --> T[their triangles, by node: regions]
  T --> G[place, colour, strength, reach]
  G --> R[rank and fade per view]
  R --> H[host-light constants]
  H --> P[layer 12, Dynamic frames]
```

| Step | Rule | Code |
|---|---|---|
| Glowing material | `mode +0x60` materials (`0x20` bytes, shader datum `+0xc`) whose `shad +0x0c` parameter element has a self-illumination map and a colour above zero ([live-gi.md](live-gi.md), "Emission") | `glow::read_model`, `GlowMaterial::decode`, from the tags in guest memory, once a model a map |
| Regions | the drawn parts of the model's default sections (each region's first permutation, its highest detail) whose material glows, triangle by triangle, each on the node that carries its first corner (that vertex's heaviest influence through the section's node map, or the section's rigid node `+0x2c`) and taken into that node's space by its inverse rest frame (`mode` node `+0x28`). Triangles of one material on one node join while their boxes lie within 0.25 world units (`JOIN`); a region's centre is its triangles' area-weighted centre, its radius half its box's diagonal, its area theirs. At most 16 a model, the largest (`MAX_REGIONS`). Read from the running map on a background thread; a model makes no light until they are in, and none when its geometry does not read (logged once) | `glow::regions`, `game_render::native_glow_lights::glow_triangles` |
| Emission | a region's material's colour times the map's mean times `lightmap_emission` when set. The map's mean is its smallest level's, decoded from the running map on the same thread; a model makes no light until its maps' means are in | `GlowMaterial::emission`, `glow::model_glow` |
| Colour | the emission times `glow.lights.scale`, its brightest channel held at 1 with its hue | `glow::glows_of` |
| Where | the region's centre on its node's pose this frame (`FrameScene::nodes_of`), so a light rides the part that glows | `glow::glows_of` |
| Strength | the colour's luminance times the region's area on the pose. A region under 0.02 world units squared (`MIN_AREA`, about 0.19 m²: tail lights, indicators, a weapon's display) and a strength under 0.05 (`MIN_STRENGTH`) make no light | `glow::glows_of` |
| Reach | the region's radius plus 4 times the strength's square root, that term held in 0.5 to 6 world units | `glow::glows_of` |
| Left out | an object that owns or carries a lit light (a light record with flag 2 whose `+0x4c` or `+0x58` names it): its `ligh` already lights | `glow::lit_owners` |
| Rank and fade | per view and region (an object and the index of its region) the 8 highest scores (`CAP`; the light's radius over its distance from the camera, times its luminance: retail's projected-size rank), each gaining 0.125 of weight a frame; a light that leaves fades out where it last was, at most 4 (`FADING_CAP`) | `glow::choose` |
| Draw | a host light: no datum, no `ligh` tag, no specular colour, no shadow; its constants from `native_lights::host::constants`, its layer 12 (no colour B, so no layer 13) the materials' own passes over the structure, placements and objects its sphere meets, so bump maps light per pixel. The object's own parts are lit too | `native_lights_glue/host.rs`, `RunPass::glow` |
| Which frames | a stage of Dynamic frames alone (`Stage::glow_light`, `glow_lights::skips`); a Retail frame, a capture under Retail included, skips it. The frame step makes none while the last walk drew Retail (`glow_lights::active`) | `frame_graph.rs`, `stereo_run.rs` |
| Other renderer-made lights | one gate for all: `glow_lights::skips` on a stage the game did not make (`Draws::beyond_the_game`: glow, emitted, spot and the host's own, the Forge monitors' bodies, `Draws::Host`); the frame step makes the emitted lights and the spot only while `glow_lights::emitted_active` and `spot_active` (the last walk drew Dynamic). Lighting Retail, and the Retail graphics preset, draw only the lights the game made | `glow_lights.rs`, `native_lights_glue.rs` |

## Interfaces

The frame step calls the source once a game view, after the view's
candidates are in the scene (`scene_step::set_glow_lights`,
`native_lights::view::draw_view`), and hands the lights to the host
beside the ranked and host lights (`Host::draw_view_lights`, `glow`).
The same source adds the emitted lights, plasma bolts and shield
flashes, which draw as glow lights do ([emitted-lights.md](emitted-lights.md)).

## Checks

| Check | How |
|---|---|
| Which glow lights drew | `sim.lights`' `glow` rows, `source` `glow`, with each `region`, `position` and `area` ([agent-api-checks.md](../../../extensions/agent/agent-api-checks.md), "sim.lights") |
| Where a light sits | a Warthog's `glow` rows: none for its tail lights (each under `MIN_AREA`); a camouflage's row at the ball, not under it |
| Which lit a pixel | `render.pick {lights: true}`: a glow light's row has `source` `glow` |
| A/B | `render.param glow.lights 0` (1, the default, draws them); `glow.lights.scale` multiplies their colour ([inspect.md](../../../apps/studio/inspect.md), "Values") |

## Cost

At most 12 lights a view, each one host light's layer-12 pass
over the parts its sphere meets (no layer 13, no shadow map), the same
work as a Forge monitor's light. On the CPU each view walks its
instances once (a hash lookup per model, a node transform per region)
and the light array once. A model's regions are read once a map on the
background thread.

## Rules and limits

Not built: an object's colour functions and change colours (the glow is
the tag's colour), a permutation picked at run time (the default
sections stand in) and a shadow. A skinned triangle rides its first
corner's heaviest node alone. Which power-ups, teleporters and grav
lifts have a glowing region over `MIN_AREA` is not counted on the
disc.

## Not verified

- That Coagulation's camouflage, overshield and teleporters have a
  glowing material, and so a light: `render.pick {lights: true}` beside
  each lists a `glow` light under Dynamic and none under Retail.
- That a Warthog's red glow under it is gone: its `glow` rows are empty
  or sit at its lit parts, and `render.pick {lights: true}` on the ground
  under it lists no `glow` light.
- The look against the owner's eye: the colour, reach, strength and
  `MIN_AREA` constants are first guesses.

## Related

[native-lights.md](native-lights.md) ("Which lights exist", the host
lights),
[live-gi.md](live-gi.md) ("Emission"),
[graphics-options.md](../post/graphics-options.md) ("Lighting").
