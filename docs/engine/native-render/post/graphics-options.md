# Graphics options: menu rows for modern rendering

Status: Slices 1 (the page), 2 (Measure), 3 (Texture Filtering), 4 (Shadows: High), 5 (Lighting), 7 (Reflections: Planar), 9 (Edge) and 11 (Defaults) are built; 8 (Reflections: Full) are built. The other stages are not. Retail rendering and the parts named "Partly built" below exist in `native-render`. The page offers only the built values; a value with no stage logs once by name in `frame_graph::walk` and draws without it (`RenderOptions::unbuilt`). No row's GPU cost is measured yet: every figure below needs measuring.
Code: `crates/engine/native-render/src/options.rs` (`RenderOptions`, `Preset`), `frame_graph.rs` (`walk`), `renderer.rs`, `frame_owner.rs`; `crates/extensions/game-core/src/graphics_options.rs` (the Defs, the preset), `render_glue.rs` (`render_options`, `graphics_rows`, the rows the browser's draw reads too: `web_runtime::services::draw`), `video_screen.rs` (the Graphics row and its page), `ui.rs` (`Screen::offer`), `content/ui/settings/graphics.yaml`; `render.capture {options}` in `agent-proto` and `agent`. It builds on `crates/engine/native-render/src/lighting.rs` (`Lighting`, `shadow_scale`), `frame_graph.rs` (`walk`), `frame_graph/shadows.rs`, `sun_tiles_gpu.rs`, `light_choice.rs`, `cone_shadows.rs`, `crates/formats/shaders/src/psh/shadow.rs`, `crates/engine/render-bridge/src/water_end/ocean/reflection.rs`, `crates/platform/gfx/src/translate.rs` (`SamplerKey::from_stage`), `crates/extensions/game-core/src/setting_defs.rs` and `setting_feed.rs`. Tests: `options::tests`, `contact_ao::tests`, `frame_graph::contact::tests`, `graphics_options::tests`, `setting_defs::tests`, `setting_feed::tests` (the Graphics tests), `render_glue::tests::graphics_rows_lay_the_store_over_the_launch_options`, `video_screen::tests`, `render_probe::frame::tests`, `private_capture::tests`, `world_layers_gpu::frame_graph`.
Switch: `H2_LIGHTING` is the Lighting row's lock; the other variables of "The rows" are listed in [switches.md](../../../runtime/switches.md). The knobs the Lighting row drives have no variable ("Internal knobs").

A Graphics page of setting rows that turn on modern rendering in the native renderer: sharper and more shadows, the renderer's own lights, real reflections, edge anti-aliasing, anisotropic filtering. Each row is a `settings::Store` setting fed to a settings page in package data ([adding-ui.md](../../../extensions/game/adding-ui.md), "Add a setting row"), read by the render thread at a frame boundary. The rule that must hold: every row is render-only. The scene, the guest and the simulation are the same at every value, so `render.scene`'s hash and `sim.hashes` do not move with the rows, and films, snapshots and co-op peers do not carry them.

The aim is retail's look drawn with a modern pipeline: each option keeps the material's own passes and changes how one input is made (a shadow map, a reflection fetch, a sampler), so the art reads as Bungie's at every value.

## The rows

| Row | Values (default first: see "Decisions" 1) | Store key | Variable | Replaces | What it draws | GPU ms, M3 at 4x (needs measuring) | State |
|---|---|---|---|---|---|---:|---|
| Graphics (preset) | Retail, Enhanced, Custom | `graphics.preset` | `H2_GRAPHICS` | nothing | sets the rows below; Custom when one differs from both presets | 0 | Built |
| Lighting | Retail, Evolve | `graphics.lighting` | `H2_LIGHTING` | the row's lock | Retail uses the game's lighting. Dynamic shades the world from the sky, sun and local lights with moving shadows | unmeasured | Built |
| Reflections | Retail, Planar, Full | `graphics.reflections` | `H2_REFLECTIONS` | nothing | Retail: the ocean's mirrored sky, materials' own cubes. Planar: the ocean's mirror draws the opaque world and objects too. Full: Planar, and environment-map passes trace the depth buffer before their cube; in a campaign, objects' (visors, glass) read a live probe of the world before it | Planar +1 to 3 on ocean views; Full +1 to 2.5 more, and the probe's 0.6 to 1.2 in a campaign | Built |
| Anti-Aliasing | Off, Edge (the player setting starts Edge) | `graphics.anti_aliasing` | `H2_AA` | nothing | Edge: one morphological pass (SMAA 1x) on the scene before the HUD | +0.5 | Built |
| Texture Filtering | Retail, 4x, 8x, 16x (the player setting starts 16x) | `graphics.texture_filtering` | `H2_ANISO` | nothing | raises the anisotropy clamp on plain image fetches, on the world and on objects | +0.3 to 1.0 | Built |
| Clouds | Off, On, Fast (an experiment) | `graphics.clouds` | `H2_CLOUDS` | nothing | On: a raymarched volumetric cloud layer over the open sky of a map whose content names one, before Edge and Glamour, per eye ([clouds.md](clouds.md)). Fast: the same marched at a third of the picture each way, and a level's [mist](mist.md) with a third of the cells. Off: the retail sky. Lighting Retail draws none either way | +2 to 3 at 4K per eye; Fast about a third less | Built |
| VR Resolution | 50%, 75%, 100%, 125% (not a preset row) | `graphics.vr_resolution` | `H2_VR_RESOLUTION` | the headset stream's eye at 125% | the headset eye's size as a percentage of the headset's recommended one, and the stream's default bitrate with it (vr-head-look.md, "Resolution") | the pixels, not a stage | Built |
| Glamour | Off, On (the player setting starts On; see "The preset") | `graphics.glamour` | `H2_GLAMOUR` | nothing | On: bloom, a depth cavity (creases darkened, ridges lifted), deeper object shadows and a highlight shoulder over the scene before the HUD, per eye; contrast and saturation stay retail's ([glamour.md](glamour.md)). Off: the retail look | +0.5 | Built |
| Sun Glare | Off, On (the player setting starts On) | `graphics.sun_glare` | `H2_SUN_GLARE` | nothing | On: the warm glare around the sun in Glamour's composite, under every Lighting value on a map with a sun bake (the sky tag's sun, with the live override). Nothing with Glamour Off | +0.1 | Built |
| Lightmap Filtering | Retail, Bicubic (the player setting starts Bicubic) | `graphics.lightmap_filtering` | `H2_LIGHTMAP` | nothing | Bicubic: the world's lightmap page is read with four bilinear taps in place of one (a cubic B-spline), the same colours without the texel blocks; under Dynamic's split pages both the indirect and the direct page are read this way | +0.2 | Built |
| Sharpen | Off, On (the player setting starts On) | `graphics.sharpen` | `H2_SHARPEN` | nothing | On: a mild luma-only sharpen at the end of Glamour's composite. Nothing with Glamour Off | +0.1 | Built |
| Soft Particles | Off, On (the player setting starts On) | `graphics.soft_particles` | `H2_SOFT_PARTICLES` | nothing | On: every game's particles fade over half their radius as they near the scene's surface behind them, read from the depth attachment held read-only ([native-particles.md](../objects/native-particles.md#soft-particles)). Off: the hard depth test, the cut Halo 2 retail drew; retail had no such fade | +0.1 (guess) | Built |

Lighting's costs are the sums of its parts' estimates: Ultra +0.8, the live sun +2 to 3.5.

The costs column holds **Estimate** or **Guess** per display frame at 2560x1920 (4.92 M pixels) on a base M3, against 16.7 ms at 60 fps, from the notes in "Evidence". Measured GPU time per stage and per row at 1080p and 4K on an M3 Pro, 06b at the spawn, is in [2026-12-03-gpu-stage-times.md](../notes/2026-12-03-gpu-stage-times.md): at 4K, Reflections Full adds 4.6 ms (`reflection_march`), Contact 2.5 ms (`contact occlusion`, its two passes `contact occlusion` and `contact apply`), Edge 1.0 ms (`smaa`), 16x 0.3 ms, and the chosen lights and Ultra add no stage at that spot. `profile.gpu` measures a window ([agent-api-render.md](../../../extensions/agent/agent-api-render.md)).

**Known values.** A row's `Def` holds exactly the values the page offers (`graphics.yaml`; `graphics_options::tests::every_row_holds_only_the_values_the_page_offers_and_steps_among_them`). Any other value from the file, `H2_*` or a set runs the row at its default (Retail or Off), reported once by key (`RenderOptions::from_vars_lenient`; `RenderOptions::from_env` reads the environment once, so a typo in one variable never stops the launch or another row), so a press, the picker and the renderer never see one (`render_glue::render_options` reads an unknown value as the default). The file keeps such a value: a build that offers it (a newer one, another worktree's) reads it back, and only the player's next choice on that row writes over it (`Store::load`, `Store::set`; [settings-menu.md](../../../formats/settings/settings-menu.md); `graphics_options::tests::raised_rows_survive_a_build_that_does_not_know_them`). The Lighting row reads `evolved` and `vibey`, the names of a removed value, as Dynamic in the file and `H2_LIGHTING` (`graphics_options::LIGHTING_ALIASES`, `native_render::lighting::lighting_from`). A file that still names the retired rows `graphics.shadows`, `graphics.lightmaps` or `graphics.ambient_occlusion` loads: no setting reads those keys, and the file keeps them. A value joins its `Def` in the slice that builds its stage and offers it. `H2_LIGHTING=dynamic` is the row's Dynamic value; the relight values are launch values read by `native_render`, with no row: the row stays Retail.

**Evolve** is what a person reads for the Lighting row's live light. The file, `H2_LIGHTING` and `settings.set` call it `dynamic`, and so do the renderer's pages, which write Dynamic. Retail and Evolve are the only two offered.

Value names follow [settings-menu.md](../../../formats/settings/settings-menu.md), "Placement and naming": the file key is the label in lower case with underscores (`anti_aliasing`, `texture_filtering`), a value name its label (`retail`, `high`, `4x`), but for Evolve's `dynamic`. Every row is `Scope::View`, `Tier::User`, `Apply::Live` including Lighting's Dynamic: a level with no bundle of ours draws the no-bake path under it, the sun its sky names and the live sky term ([dynamic-live-gi.md](../lighting/dynamic-live-gi.md), "No bake"). `H2_LIGHTING`'s review values `relight-on` and `relight-off` ([relighting-review.md](../lighting/relighting-review.md)) stay launch values with no row.

Considered and given no row:

| Option | Why not |
|---|---|
| Bloom, HDR | retail draws its own bloom (layer 17, 250 passes) and the colour-pass glow ([native-post.md](native-post.md)); both are tuned to 8-bit targets (`frame_graph::targets::COLOUR_FORMAT`, `Rgba8Unorm`). A float chain with tone mapping retunes every glow and screen effect |
| MSAA | alpha test is `discard`, the W-buffer writes `frag_depth` per pixel, and the sample count recompiles every pipeline ([high-resolution.md](high-resolution.md), "Filtering, anisotropy and MSAA"). Supersampling is the Resolution row |
| TAA, motion blur, screen-space GI | the renderer has no motion vectors, and display frames between ticks are drawn from blended cameras ([framescene.md](../../frame-scene/frame-scene.md), section 7) |
| Hardware ray tracing | experimental in wgpu 30 on Metal, over 12 ms for one shadow ray a pixel ([dynamic-lighting.md](../lighting/dynamic-lighting.md), "Hardware ray tracing on Apple") |
| Time of day | sky and fog are tuned to the baked sun (dynamic-lighting.md, "Content") |

## Where each sits in the frame

```mermaid
flowchart LR
  A["layers 1, 3, 5"] --> B[layer 7]
  B --> C["copy colour + depth (Reflections: Full)"]
  C --> D["layer 8: env map, SSR then cube"]
  D --> E["lights 10-14: guest's or the renderer's; tiles (Shadows)"]
  E --> F["object shadows: sun tiles"]
  F --> G["sky, 15, 16, water; ocean mirror (Planar)"]
  G --> H[particles, ribbons]
  H --> I["17, glow, screen effects"]
  I --> J["AA: Edge"]
  J --> K[HUD, UI]
```

The game view's ops are retail's layers in order (`render_bridge::one_frame`, [vibey-lighting.md](../lighting/vibey-lighting.md), "Pass taxonomy: the layers"); the graph inserts its own stages between them as it does the object shadows (`frame_graph::graph_stages`, `last_stages`). Texture Filtering has no stage: it is a sampler key.

## How it works

### The options reach the frame

`native_render::options::RenderOptions` holds a field per row (`ROW_FIELDS`) and two more for Lighting (`LIGHTING_KNOBS` holds `shadows` and `lightmaps`). The render thread reads the store at the start of each display frame. `FrameReport` and the agent API report the options used for that frame.

- `render.capture` takes `options: {lighting, shadows, ...}` beside `lighting`; a missing field is the setting's value, and a knob named beside `lighting` overrides what the row set. Two captures of one tick go to `render.compare`.
- `render.frame` reports each inserted stage with its draws and, from slice 2, its GPU time.
- The scene does not know the options: `scene-extract` extracts every candidate light and caster whatever they are ([vibey-lighting.md](../lighting/vibey-lighting.md), "The scene does not know the mode").
- The fade (`0x00040890`), letterbox bars and HUD draw in the overlay slot after Edge smoothing. Dynamic's adaptive exposure applies to the scene before the overlay. Compare shots at the same window size.

### Lighting

The row sets three fields in `RenderOptions::set_lighting`. The test `options::tests::the_lighting_row_sets_its_knobs` checks each combination.

| Lighting | Lightmaps | World | Lights | Shadows |
|---|---|---|---|---|
| Retail (default) | Retail: the map's own | the map's | Retail: the game's ranked lights | Retail |
| Dynamic | Retail | analytic [cluster lighting](../lighting/dynamic-cluster-light.md) | Dynamic | Ultra |

Retail draws the map's lightmaps. Dynamic shades the world without sampling the baked pages. The relight review values of `H2_LIGHTING` set the lights alone.

Only Dynamic adds [glow lights](../lighting/glow-lights.md).

| Lights | Technique | Code |
|---|---|---|
| Retail | the guest's ranking (`light_gather::visible::from_handles`), layers 12 and 13 per light ([native-lights.md](../lighting/native-lights.md), "The light pass in the one frame") | built |
| Dynamic | Sky, cluster lights, sun and local shadows with [adaptive exposure](../lighting/adaptive-exposure.md) | [Dynamic](../lighting/dynamic-live-gi.md) |
| Glow (Dynamic) | each visible glowing object (a self-illuminated material: power-ups, teleporters, grav lifts, glowing scenery) casts one unshadowed sphere light of its glow's colour, at most 8 a view plus 4 fading, through the material's own layer-12 passes ([glow-lights.md](../lighting/glow-lights.md)) | built; a stage of Dynamic frames alone (`Stage::glow_light`); `glow.lights` switches it for an A/B |

Studio can compare a custom map's [offline bake](../lighting/gpu-lightmaps.md) with its own lightmaps using the Rebaked knob. Shipped maps keep their lighting. Converted levels can carry imported pages.

### Internal knobs

The knobs the Lighting row drives stay fields of `RenderOptions` with all their values, for checks and A/B shots; none is a setting, a page row or a variable. A `render.param` per knob forces it over the row on a running game: 0, its default, follows the row; any other value forces one (`RenderOptions::with_forced_knobs`, applied last by `render_glue::render_options`, so `render.frame` names what was drawn). The params are the renderer's, not the player's: 0 gives the row back, and nothing saves them.

| Knob | Values | Param (0 the row's) | Also set by | What for |
|---|---|---|---|---|
| `shadows` | Retail, High, Ultra, Off | `shadows.source`: 1 Retail, 2 High, 3 Ultra, 4 Off | `render.capture {options: {shadows}}` where the scene source draws it; tests | Ultra (drawn as High) and Off (no object shadows) are knob values alone |
| `lightmaps` | Retail, Rebaked | `lightmap.source`: 1 Retail, 2 Rebaked | `render.capture {options}` | retail's pages against our bundle under one lighting; Studio's Light tool, **How the baked light is drawn** ([light-lens.md](../../../apps/studio/light-lens.md)) |

`render.capture`'s top-level `lighting` names the lights alone (`retail`, `dynamic`, the relight values; `evolved` and `vibey` read as `dynamic`); `options.lighting` names the row, which brings its knobs.

`light_choice::choose` ranks candidates for the lights Dynamic shades.

Retail data used: the light datum array and definitions, the materials' layer-12 and 13 passes, the sky's light direction, the lightmap pages. Dynamic changes the layer-3 lightmap fetch.

### Shadows

The shadow map kind stays retail's: depth maps compared per receiver ([vibey-lighting.md](../lighting/vibey-lighting.md), "What this means for the technique"). Volumes are not adopted ([notes/not-adopted.md](../../notes/not-adopted.md)).

| Value | Local lights | Objects under the sun | The edge |
|---|---|---|---|
| Retail | the guest's shadowed lights at target 9 (512 at every render scale), layers 10, 11, 14 | sun tiles: one depth tile per caster, 128 to 2048 texels in a 4096 atlas, up to 32 casters ([native-shadows.md](../lighting/native-shadows.md), "The object shadows in the one frame") | Retail (NV2A 2x2) for lights; Sharp for sun tiles |
| High | the same lights' maps drawn at `shadow_scale`: the map target (target 9) is made at least twice the guest's size, so 1024 at 1x and 2x and 2048 at 4x | as Retail | Sharp: four bilinear comparison taps, then a one-pixel ramp ([vibey-lighting.md](../lighting/vibey-lighting.md), "The edge") |
| Off | as Retail | none: the object-shadow stage is not planned | Retail |
| Ultra | as High | as Retail | Sharp |

Dynamic's [sun shadow](../lighting/sun-soft-shadows.md) uses a cached 1024² map for static geometry and a separate 512² map for moving casters. The Shadows knob controls the object and local shadows in the table.

High changes two things in the one frame and nothing the guest draws. `Targets::set_shadow_floor` (`frame_graph/targets.rs`) makes target 9 and the slot that aliases it at least `shadow_scale` times the guest's size (with no floor, Retail and Off, `entry_size` keeps the guest's 512 at any render scale), and every map's viewport and freeze follow the target's size (`native_lights_glue/host/shadow.rs`, `frozen_size`). Each layer-11 receiver whose pass compares a depth map is compiled twice by the light worker (`materials.rs`): with retail's filter, and with `PixelOptions::sharp_shadow` (`shadow_look::compile_receiver`'s `sharp`), and in Dynamic a third time with `PixelOptions::local_shadow` (`Compiled::local`, [dynamic-lighting.md](../lighting/dynamic-lighting.md) slice 6), the local lights' lookup in place of the compare. `ExternalAttachments::sharp_shadows` picks which a frame draws (`Compiled::edge`), so one sealed frame draws either, and `render.capture {options: {shadows}}` differs from Retail only near shadow edges and at 1x in the map's resolution. A map is drawn into the target's own region and frozen per light, in the guest's order, not into a shared atlas; the sun's atlas and the local lights share one only with Dynamic. Under Ultra the flashlight's map is larger than the others (above).

Ultra draws as High.

The Lighting row picks the Shadows value ("Lighting"); as knobs they stay independent: Ultra is High at every Lighting value. `shadow_scale` takes the Shadows value in place of `Lighting`.

Retail data used: the light definitions' cone and no-shadow bit, the materials' layer-10 and 11 programs, each object's lighting sample for its direction.

### Reflections

```mermaid
flowchart LR
  R[env-map fragment: reflection vector R] --> M{"Full: march depth copy along R"}
  M -- hit --> S[colour copy at the hit]
  M -- "miss, off screen, ray at the camera; Planar: no march" --> W{"which mirror does the pass have?"}
  W -- "ocean: a planar stage (target 0x15), this view's mirror drawn before it (Full)" --> P[the ocean's mirror, as the pass's own stage fetches it]
  W -- "lake or pool: a water template's flat part, this view's lake mirror drawn (Planar, Full)" --> L[the view's lake mirror at the fragment's pixel, moved by the bump]
  W -- "a world surface, Full, its fragment on the view's floor plane" --> F[the view's floor mirror at the fragment's pixel]
  W -- "a world surface or an object's pass, Full, this view's probe drawn" --> E[the live probe along R, moved onto the probe's sphere]
  W -- "none: another pass, Retail, no probe or mirror yet" --> Q[the material's own cube, or a pool's own reflection image]
  S --> X[the pass's combiners: tint, mask, Fresnel]
  P --> X
  L --> X
  F --> X
  E --> X
  Q --> X
```

| Value | Technique | Where |
|---|---|---|
| Retail | the ocean's reflection: the sky drawn into target `0x15` from the camera mirrored about the water height, at the retail window (256 by 512) (`water_end::ocean::reflection`); every other reflection is the material's cube map in layer 8 | built |
| Planar | the ocean's mirror draws, before the sky, the view's opaque world and object stages again with the mirrored camera, an oblique clip at the water height and the target at the view's render scale; each view's largest lakes and pools on screen (two at most) get a mirror of their own, the world, objects and sky drawn from the view's camera reflected about the water into a target covering the view, which the water's passes read where the cube or the pool's reflection image was | built: `FrameOp::Mirror`, which the reflection pushes after clearing target `0x15`; the lakes and pools in `frame_graph::lake`; `frame_graph::mirror` replays the view's stages that `Stage::mirrors` (`WorldPass`, `ObjectsPass`) |
| Full | Planar (the ocean's mirror under its retail weights: "The ocean's mirror"), plus screen-space reflections in layer 8: the colour and depth before layer 8 are copied, and a cube fetch in a layer-8 pass marches that depth along R and reads the colour where the ray meets a surface, falling back, off screen, on a miss and for a ray at the camera, to the ocean's mirror in an ocean pass whose view has its mirror drawn before the layer-8 stage, to the view's lake mirror in a lake pass, to the view's floor mirror in a world pass whose fragment lies on the floor plane ("The floor mirror"), to the live environment probe in a world or an object's pass in a campaign ("The probe"), and to the cube in any other pass | built: the copy stage (`frame_graph::reflections`, `reflection_copy`), the `PixelOptions::ssr` bit per stage (`shaders::psh::ssr`), the planar fallback (`PixelOptions::ssr_planar`, set by `program::planar_scope` from `program::planar_stages`), the lake fallback (`PixelOptions::ssr_mirror`, set by `program::lake_scope`), the pool's (`PixelOptions::ssr_pool`, `program::pool_scope`), the probe's (`PixelOptions::ssr_probe`, `program::probe_scope`, `frame_graph::probe`), the floor's (`PixelOptions::ssr_floor`, `program::floor_scope`, `shaders::psh::ssr::Floor`), the bits set where a layer-8 program compiles (`program::march_scope`: the world's layer set in `layers_load`, an object's in `object_program::object_layer_pass_in`) and group 2 bound in the layer's draws (`reflections::bind`, `reflections::bound`); the ocean's mirror program (`ocean_gpu::OceanProgram::full`, `psh::water_fresnel`) |

#### The mirrors' replay

A mirror draws the view's stages that mirror again, in this order:

1. The target's depth is cleared: the ocean's reflection binds a colour with no depth, and a lake's mirror has its own colour and depth (`Targets::lake`), both cleared, the colour to the frame's clear colour.
2. Each opaque stage of the view that mirrors records again under the mirrored view (`mirror::inputs`): `c[0..12]` the mirrored words, the oblique clip row and range, and the target's size. The ocean's words are the reflection's, made from the camera as the scene was sealed, moved onto the camera the walk draws (`mirror::rebased`: a display frame's blend, each VR eye's), at the guest size 512 by 256. A lake's are the view's own words reflected about the plane (`mirror::reflected`: the clip rows through the reflection, the camera's basis and position reflected, the viewport the view's), at the view's guest size.
3. The world draws a selection made for the mirror where it is drawn (`WorldPass::mirror_parts`): the resident parts of every section whose bounds meet `mirror::frustum_of` (the mirrored view's sides and front from its x, y and w rows, and the water's side of the plane from its clip row), so a wall above the view's own screen is in the reflection of a view that looks down. No portal flood is made: the depth buffer settles what the mirror's walls hide. It is animated at the view's clock and drawn with no GPU cull (the cull's frustum and pyramid are the view's).
4. The objects draw the view's planned draws whose object's sphere meets the same volume (`ObjectsPass::mirrored_packets`, the spheres taken from the scene as drawn by `Stage::set_bounds`); a draw of no scene object, the sky's, is kept.
5. The camera's basis is mirrored, so winding reverses: every culled world pass, the ones that inherit the layer's cull and the ones that set their own `CULLMODE` (`program::InheritedCull::turned`, `InheritedCull::pass`), and each object draw's cull take the other winding (`mirror::flip_winding`, where `mirror::turned` finds the mirror's range); an object pipeline not yet resident is made at once. A pass left with its own winding draws its back faces in the mirror: the world inside out, its parallax running the wrong way (`frame_graph::mirror::tests::a_point_above_the_pool_lands_where_the_view_sees_its_reflection`, `program::tests::a_mirror_turns_the_winding_of_every_culled_pass`).
6. A replay draws no earlier layer of the view, whose depth a world pass that tests `Equal` (and writes none) draws on: such a pass tests `LessEqual` in a mirror and a probe face, and writes depth where it does not blend (`program::InheritedCull::replay`, `InheritedCull::replay_state`, set by `native_world_glue::configure_world_replay`). Left `Equal`, it matched the cleared far plane and drew nothing: a Halo 1 level's world was missing from its probe faces, and its water reflected the sky above the horizon and black below it (`program::tests::a_replay_draws_a_depth_equal_pass_on_a_cleared_depth`).
7. The sky draws last, depth-tested against what the replay drew: the ocean's is the reflection's own sky stage; a lake's is the view's sky stage (`Stage::pass` the sky) drawn again.

Under Dynamic lighting, the reflected world and opaque objects share the
view's light, exposure and shadow maps. Each mirror and live probe face
reconstructs world positions from its own camera and target dimensions.
For each layer-3 replay, `Walk::stage_with` saves the GPU projection in
draw order, sets the inverse, translation and pixel scale of the replay
and restores the saved rows after the draw
(`sun_world::SunShared::{replay_view, restore_view}`). This preserves the
active eye and the sun's enable flag across replays.

The oblique clip needs no clip plane in the translated programs. They are W-buffered, so their clip z only clips and the depth is w (`shaders::vsh`, `xvs_fixup`). The mirrored view sets `c[2]` to the row `g / 4 * (0, 0, 1, -height)`, where `g` is the length of the w row (depth units per world unit), and starts the W range at `mirror::OBLIQUE_LO` (below 0, which no real range does): `xvs_fixup` then keeps the program's own z, and the rasterizer's `0 <= z <= w` keeps the world above the plane. The program's epilogue leaves that row as window z, `z c[10].z / w` (`c[10].z` the depth full scale, `c[11].z` 0), so `xvs_fixup` takes it back as `z / zs * w` (`shaders::vsh::interp::fixup_w_buffer`; `frame_graph::mirror::tests::the_far_shore_is_in_the_mirror_through_the_programs_epilogue`).

A point above the plane that the mirrored camera sees has z below w for any field of view under about 150 degrees, so the far side is the range's own. Stages that do not mirror (decorators, decals, lights, transparents, the first person) draw nothing in a mirror.

What a mirror cannot show: an object the guest's visibility left out of the view's list (its draws are not planned), and the transparents.

#### The lake mirrors

Halo 2's own pools (the structure parts of a `water` template's material) draw in the water renderer, not the passes below: the water mirrors reach them through its planes ([water.md](../water.md), "Halo 2"), and the table's pool rows describe the passes it replaces. A lake or pool is a structure part, in any layer the layers' load draws (its transparents in layer 15), whose material's template is a water one (`world::is_water_template`: a `water` folder) and whose vertices are one horizontal plane (`world::WaterPlane::of`: flat within `world::WATER_FLAT`, with area). The load finds them (`layers_load::LayerData::water`) and compiles the water materials' passes with `program::lake_scope` in every layer.

| Level | Shader | Template | Layer | Reflection stage |
|---|---|---|---|---|
| Delta Halo's lake (`05a_deltaapproach`) | `water_ocean` | `water\ocean_static` | 3 | stage 1, engine texture 19 (target `0x15`) through the bump: the BSP water definition's ocean grid (`water_end::ocean`) and its mirror (`FrameOp::Mirror`), not a world part |
| Ivory Tower (`cyclotron`) | `cyclo_water_pool` | `water\water_pool` | 15 | stage 1, the `water_reflection` image through the bump (`xps_ssr_fetch_pool`) |
| Delta temple (`05a_deltaapproach`, `05b_deltatowers`) | `temple_pool_water`, `grotto_water` | `water\water_pool` | 15 | stage 1, the cube `cubemap_temple` or `cubemap_grotto` on the 2D bump stage, read along the view's reflection off the water (`xps_ssr_pool_r`); the march at Full, then the cube, never the lake mirror |
| Gemini (`gemini`, map pack) | `scenarios\shaders\solo\highcharity\gemwater` | `water\water_pool_static` | 15 | stage 1, cyclotron's `water_reflection` through the bump |
| Delta temple's shore | `ocean_shore` | `transparent\waves` | 15 | none: its four stages are the shore image and seafoam, plain 2D fetches; not a water template, no mirror |
| Zanzibar's sea | `water_static` | `water\water_static` | 3 | stage 1, engine texture 19 (target `0x15`) through the bump: the ocean's own mirror, not a world part |
| Valhalla's river (Halo 3, `riverworld`) | `riverworld_water_rough` (`rmw `) | none: the native water shader | 15, first in the sorted list | the look's cube (Retail); its flat stretches' planes (`water::planes`), read within 0.5 units of a mirror's height (Planar); the march, then the mirror, then the probe, with `WATER_F0` 0.04 and `WATER_K` 2 (Full) ([water.md](../water.md), "Reflections") |

The sea is the ocean's pass (`water_end::ocean`), drawn over the ocean's grid, not a structure part: its mirror is `FrameOp::Mirror` into target `0x15`, which under Planar replays the world and objects at the view's render scale with the camera the walk draws reflected about the water, on the 512 by 256 window the guest's reflection made (`frame_graph::mirror::ocean_words`). The guest's own mirrored rows are not used for the world: `0x0003bd00` reflects the camera's rotation but moves only one translation word (`2h - t`), so its image is the world reflected about a plane that moves with the camera, which retail's sky alone does not show. Each replay is counted (`native_mirror_{ocean,lake}_{replays,draws,empty}` in the frame stats, `timeline::native::Mirror`; the render thread counts them and the next frame the game thread closes takes them, `phase::count_shared_index`), and a mirror that goes from drawing to drawing nothing, or back, logs its stages' draws, the water's height and the mirrored eye (`native_render`, `ocean mirror: the replay drew nothing (...)`); the world's and objects' replays log once when their volume selects nothing (`world mirror: no resident part meets the mirror's volume`, `objects mirror: none of the view's N draws meets the mirror's volume`). A structure part of a template with engine stages in layer 3 is refused by the world pass (`unbound engine texture`), so it has no mirror of its own.

A mirror chooses its world parts from all the resident ones by its own volume (`WorldPass::mirror_parts`), not from the view's, so a world any of whose parts reads the texture accumulation target asks for that target from its first frame (`native_world_glue::world_samples`, `GpuWorld::any_texaccum`): a mirror whose parts read it never finds it unbound. The replay writes its rows into the same material blocks the view's world stage copied the view's rows into earlier in the frame (`ProgramSet::selected_writes`), so the frame graph copies a stage's writes in draw order, just before its packets (`frame_graph::Walk::draws`): the mirror draws under its own rows, not the view's (`a_mirrors_replay_draws_with_its_own_rows_not_the_views`).

```
 view's ops:  ... layer 7 | lake mirror 0, lake mirror 1 | reflection_copy | layer 8 ...
                           \___ frame_graph::lake ______/  \__ uniform: march + lake row
```

1. `lake::plan` takes each game view's water planes from all its stages (`Stage::water_planes`; `LayerViewPass` gives the parts it draws that the load found), merges planes within `lake::SAME_HEIGHT` of each other, drops one the camera is not above, measures each on screen (`lake::screen_area`: the rectangle clipped to the space before the camera and the screen's sides), and keeps the largest two (`lake::PER_VIEW`). Retail plans none.
2. Each is drawn after the op before the view's anchor, its first stage that is layer 8 or draws water (`lake::anchor`; a pool's layer 15 in a view with no layer 8) (`Walk::lake_mirror`), into lake target 0 or 1. A split-screen view draws its own before its anchor, after the last view's water read them. When all water stages with planes use filtered mirrors (including Halo 3 water), each mirror uses half the scene width and height, rounded up even for scenes below 720p (`lake::target_size`). For a restricted mirror, `mirror::frustum_in` uses its scissor to exclude world geometry outside the sampled region before creating draw packets. If the reflected projection and sample region stay identical, each filtered mirror can serve one extra display frame. The two heights take turns refreshing. Camera motion, cuts, an eye view and inspection redraw the mirror. Waves sample the mirror every frame. A pixel-addressed lake or pool keeps both targets at scene resolution for every view.
3. A frame with a lake plans the copy stage for every game view that draws layer 8, and before the anchor of a view whose water comes first, under Planar too: below Full it copies nothing and writes the view uniform with no march steps (`reflections::glass_march`). The uniform's lake row is that view's (`reflections::lakes_of`, `psh::ssr::Lakes`): the mirrors' heights, how many, and the camera's height. The group binds the two lake targets at `psh::ssr::LAKE_BINDINGS` (`ReflectionCopies::mirrors`, `Targets::lake_views`); where none is drawn, a colour the lake row's count of 0 never reads.
4. A lake pass's fetch is `xps_ssr_fetch_lake(cube, R)` (`psh::ssr::WGSL_LAKE`; the water's own module reads a mirror at its height with `xps_ssr_water_mirror` instead, filtered, with no march and no glass boost: [water.md](../water.md), "Reflections"): the march first, and where it misses the mirror whose height is nearest the fragment's world z (the camera's plus the rise of its view point), read at the fragment's pixel moved by the bump: the surface's `R` less the flat water's reflection of the view ray, in view space, times `Lakes::distortion` (`psh::ssr::LAKE_DISTORTION`) half viewports. With no mirror the cube answers. A program without the bit is the text it always was (`psh::ssr::WGSL` is unchanged; `wgsl_lake` adds the lake row to the struct and the two mirrors).
5. A pool's pass has no cube: its reflection is an image read through the bump (`BUMPENVMAP`), stage 1 of `water_pool` and `water_pool_static` (`r0 = t3.a * t1`, the Fresnel weighing it, then the refraction `t2`). Under `program::lake_scope` the first such stage after the bump map that reads an image or target `0x15` (`program::pool_stages`, `psh::ssr::pool_stage`) takes `xps_ssr_fetch_pool(image, bump)` (`psh::ssr::WGSL_POOL`): the march along the flat water's reflection of the view ray, then the mirror nearest the fragment's height at its pixel moved by the bump's offset times `Lakes::distortion` viewports, then the image as retail reads it. Where the stage has a cube bound (Delta's temple pools), the cube is the reflection: `water_pool`'s vertex program (`rasterizer\vertex_shaders_xbox\water_pool`, both classifications) writes `oT1.xy` only, the screen position `(clip.xy + w c[21].xz) c[21].xy / w` (`c[21]` the structure upload's `(1, -1, -1, 0.5)`), the same as `oT2.xy` for the refraction, so the stage carries no direction; how the texture unit addresses a cube on a 2D bump stage is not known, and the screen position read as a direction draws streaks fanning from the screen's top-left corner. The direction is made from the fresnel stage's coordinate instead: `oT3.xy = 0.5 + 0.5 normalize(eye - p).xy` (`c[7]` the eye, `c[5].w` one half), the horizontal part of the view `v`; its z is the one that keeps `v` a unit vector, and the cube is read along `v`'s reflection off the flat water, `(-v.x, -v.y, v.z)`, leaned by the bump's offset along world x and y (`psh::ssr::POOL_VIEW_COORD`, `xps_ssr_pool_r`, `psh::ssr::pool_reflection`; `psh::ssr::WGSL_POOL_CUBE`). The pass then blends it as retail's combiners do, `t3.a * t1 + (1 - t3.a) * t2`: the fresnel image's alpha (0 looking straight down, about 0.45 at 25 degrees, 0.72 at grazing) weighs this reflection over the refraction. The fetch is `xps_ssr_fetch_pool_cube`: the march along the reflection where it hits (Full), else the cube. The lake mirror is not read: the cube is the reflection captured at the pool, canopy and walls included, which the mirror cannot show (its objects are the view's planned ones only), and a mirror there drew pale sky over most of the temple pool. A program without the bit reads the cube along the stage's own s, t and r (`psh::wgsl::bump_cube_coordinate`). The layer's stage binds the march's group where its layer has water (`LayerViewPass::has_water`). The copy is taken before layer 8, so a pool's march does not find the transparents drawn before it.

The cost: per lake, one replay of the view's opaque world (every resident part the mirror's volume meets, no GPU cull) and objects and the sky, at the mirror resolution; with two lakes in view, two. A frame with none costs nothing more.

#### The floor mirror

At Full the view's dominant reflective floor (in practice the floor the player stands on) gets a planar mirror of its own, shared by every surface on that plane, so a metal or tiled floor shows the world, the objects, the other players and the player's own body, from one replay a view and not one a surface. It is the lake mirror ([The lake mirrors](#the-lake-mirrors)) generalised from water to a plane chosen per view; water is unchanged.

1. The planes. A structure part of a material that is not water, has a layer-8 pass with a marked cube reflection and whose vertices are one horizontal plane (`WaterPlane::of`, `WATER_FLAT`) is a floor part (`layers_load::LayerData::floors`, found where layer 8 compiles). The layer's stage gives the parts the view draws as `Stage::reflective_planes`.
2. The choice (`lake::choose_floor`). Of a view's floor parts, those with the camera above them and some of its screen (`lake::screen_area`); parts within `lake::FLOOR_GROUP` (0.02) of the first of a group are one plane, their areas summed; the largest group whose area is at least `lake::FLOOR_MIN_AREA` (0.2, a twentieth of the screen) and not at a height a water mirror already holds (`lake::SAME_HEIGHT`). One plane a view; Retail and Planar plan none.
3. The cap. A view's mirrors, water and floor together, are at most `lake::PER_VIEW` (2): water planes take the slots first, the floor the one that is left, and a view with two water mirrors has no floor mirror. The floor's slot is the one after the water's (`LakeMirror::floor`, `slot`), in the same two targets (`Targets::lake`).
4. The replay. It is a lake's (`Walk::lake_mirror`: the view's opaque world and objects, the 3D sky's stages and the sky, under the view's words reflected about the plane), with the clip lifted `lake::FLOOR_LIFT` (0.02) above the plane: the floor's own parts lie in the plane, and the mirrored camera sees their back. The player's own body (`ObjectsPass::mirror_extra`) is drawn, as in every turned replay. Mirrors are counted with the lakes' (`timeline::native::Mirror`), logged as `floor mirror`.
5. The read. A world pass compiled with `PixelOptions::ssr_floor` (`program::floor_scope`, set for every world pass that is not water, with the probe's bit; `psh::ssr::wgsl_floor`, `WGSL_FLOOR`) takes `xps_ssr_fetch_floor(cube, probe, R)`. The march first; where it misses and the view's floor row is drawn (`Floor`, the uniform's twelfth row: height, slot, on, tolerance `psh::ssr::FLOOR_TOLERANCE` 0.03), a fragment whose world height (the camera's plus the rise of its view-space point) is within the tolerance of the plane reads the mirror at its pixel, moved by the lean of its reflection from the flat plane's times `LAKE_DISTORTION`, as a lake's fetch does; else the probe where it is drawn; else the cube. A surface off the plane, a vertical pane or a wall, reads the probe or the cube: the test has no normal, so a pane crossing the plane's height reads the mirror in a band 0.03 units high.
6. The cost: one more replay a frame per view, at the scene's size, unfiltered (the floor's read loads the mirror at the view's own pixels, so a frame with a floor mirror keeps both shared targets at full size and skips the filtered mirrors' reuse and scissor, `lake::plan`), drawn each frame because the mirrored camera moves with the camera (no cadence): one clear pass, the view's opaque world stages and objects with those whose sphere meets the mirror's volume, and the sky's stages, as one lake mirror does. A view with a floor and one lake pays two. Retail and Planar plan none.

Glass and metal walls (vertical surfaces) are left to the march and the probe: a planar mirror serves a plane.

The floor mirror is not read by object passes: an object's boots at the plane's height would read it.

#### The player in the mirrors

The first person leaves the view's owner (the local player's unit) out of the view's objects (`native_objects_glue::frame`, "the first-person owner"): its body draws as the first-person models, which no mirror replays (a mirror replays the opaque world, objects and sky only). A replay of that view alone would omit the player.

With the Reflections row at Planar or Full (`options::mirrors_draw_own_body`), the frame step also extracts the owner as a third-person biped (`draw_frame_objects` clears the first-person owner in a copy of the view globals and passes it to `setup::frame_models` with the same borrowed object records), keeps its opaque parts as scene instances, and the plan (`plan::split_by`) moves its draws from the opaque pass's view draws to `ObjectsPass::mirror_extra`, which only a mirror or probe replay draws. The body's walk takes its attachments too, so the weapons the unit holds (both hands when dual wielding) are the body's: every object that walk made records for (`own_handles` in `draw_frame_objects`) keeps only its opaque parts, and the plan moves all their draws to the mirrors, so a held weapon's world model never encodes in its owner's own view (its first-person model is the one that does). Each view does this for its own owner, so a split-screen view's mirror holds its own player and every other player as ordinary objects, and no view draws its own body.

| Technique | Holds the player | Why |
|---|---|---|
| Ocean mirror, lake and pool mirrors (Planar, Full) | yes | replays `ObjectsPass::mirrored_packets` over the view's draws and `mirror_extra` |
| Screen-space march (Full) | no | marches the colour copy of the view, which has no body in it |
| Floor mirror (Full) | yes | a mirror replay like the lakes' ("The floor mirror"): the player's body is among its draws |
| Live probe (Full, campaign) | no | the cube is drawn from the camera, inside the body, and leaves objects out ("The probe") |
| The material's cube | no | painted at build time |

A reflective floor that is not water has the floor mirror at Full ("The floor mirror"), which holds the body. Glass and metal walls have none: they read the march, whose copy has no body in it, and the probe, which holds the world and the sky.

#### Full's copy and march

1. With Full, each game view that draws layer 8 gets one `reflection_copy` stage after the op before its first layer-8 stage (`Stage::layer`). It copies the bound colour and depth into `Targets::reflection`'s textures (`gfx::external::ReflectionCopies`, at the scene's size and formats, kept across frames) and the march's per-view uniform beside them (`reflections::view_of`: the camera's basis, projection tangents and off-centre terms, the viewport in texels, the depth scale `far`, the march's cost; and the lake row). Every stage on the scene's colour sees the copies in `ExternalAttachments::reflections`.
2. A program whose `PixelOptions::ssr` marks a cube fetch (`psh::ssr::reflection_stages` names the stages: `CUBEMAP`, `DOT_RFLCT_SPEC`, `DOT_RFLCT_SPEC_CONST`, `DOT_STR_CUBE`, or a projective mode with a cube bound) declares three resources in bind group 2 (`psh::ssr::GROUP`: colour copy, depth copy, the view uniform) and sets `xps_frag`, the fragment's position, in `fs_main`. The fetch becomes `xps_ssr_fetch(cube, R)`: the cube is sampled as before, in uniform control flow, and the march replaces it by weight. A pass that also has a stage on target `0x15` (engine texture 19, a plain projective 2D fetch: the ocean's reflection stage, `program::planar_stages`) takes `xps_ssr_fetch_planar(cube, planar, R)` instead: `planar` is that stage's own fetch, at its own coordinates, so a miss shows the ocean's mirror where the cube would show the sky, and a hit still wins. That mirror answers only when the view uniform says it has one (`March::planar`, `reach.w`): the copy stage sets it for Full and a view whose `FrameOp::Mirror` is before its first layer-8 stage (`reflections::mirrored_before`), so Retail, Planar (the stage writes no march), and a Full view with no mirror drawn yet, keep the material's own cube. A lake pass takes `xps_ssr_fetch_lake` ("The lake mirrors"). The cube's alpha is kept. Only the world's water passes carry the lake mirrors, and its other passes the floor mirror ("The floor mirror").
3. The march is a screen-space walk of `R` taken to view space by the uniform's basis: the ray runs to `March::distance` or the near plane, is cut to the viewport, and takes at most `March::steps` steps of at least `March::stride` pixels with a perspective-correct `1/z`. The ray starts at the fragment's view-space depth in the depth copy's units (`xps_ssr_frag_depth`): the clip w of a W-buffered pass is the depth times `zs / far` (`zs` the depth full scale, `xps.depth.x`), and `position.w` its reciprocal, while the copy holds `w / zs` and the march reads it times `far`. A step that crosses a surface (the ray in front of the stored depth, then behind it within `March::thickness` or the step's own depth) is bisected `March::refine` times, and the colour copy's texel there is the hit, faded to the cube over `March::edge_fade` pixels at the viewport's edge. The step count, the stride and the bisections are the march's cost and resolution (`March::default()`, `reflections::march()`); the shader reads them from the uniform.
4. The copy is timed as `reflection_copy`; the layer-8 stage, which holds the march, as `reflection_march` (`Stage::marches`) in `render.frame`'s stage timings.
5. A layer-8 program is compiled with the bit whatever the row is (`program::march_scope`), and its pipeline layout holds `reflections::layout` after the textures'. A stage recording layer 8 holds `reflections::bind(t)`: the packets its draws make bind the frame's copies at group 2, or, where the frame has none (Reflections below Full, no glass boost and no lake), `reflections::no_march`, whose view is all zeros, so the march finds nothing and the cube answers as at Retail. A host that records a layer's passes itself (Studio's level view: `GpuWorld::encode_layer_stencil`, `fog_gpu::FogSet::draw_stencil`; the water's `water_gpu::WaterSet::draw` and `GpuWorld::water_encoded`) has no copies and binds `no_march` at group 2 for every marching program (`program::Gpu::march`), so the pipeline's layout is always met.

The depth copy holds the W-buffer, so a texel times `far` is the view depth. `R` is taken as world-aligned, as the game's cubes are; a material whose cube is addressed in another space is a gap to name.

The fetch is replaced and nothing after it, so the material's tint, mask and Fresnel combiners still weigh the reflection, and a surface with no layer-8 pass never reflects. What Full cannot show: anything off screen that no mirror holds, transparents and dynamic lights (the copy is taken before them).

#### The ocean's mirror

Under Planar and Full the ocean draws a second program, the same layer-3 pass compiled with its reflection stage (engine texture 19, target `0x15`, read through the bump) marked (`PixelOptions::water_fresnel`, `program::water_fresnel_scope`, `ocean_gpu::reflection_stages`). The water plane projects to the same pixel in both cameras, so `xps_mirror_uv` takes the fragment from the main viewport into the mirror's full window and adds the authored bump offset (`ocean_gpu::mirror_block`, binding 3 of group 0; `psh::water_fresnel::Block`). Nothing else changes: the retail combiners weigh the mirror and the final combiner fogs it, as retail's do with the sky the reflection pass draws into the target.

The weights are the pass's own (`water_ocean`, `water\ocean_static`, decoded by `h2 shader 05b_deltatowers 'scenarios\shaders\solo\deltatemple\water_ocean'`):

| Stage | Holds | Read |
|---|---|---|
| `t0` | the bump (`water_deltatemple`) | `project2d` |
| `t1` | the mirror, target `0x15` | `bumpenvmap` |
| `t2` | the lake's plane (`water_plane`: dark colour, alpha the lake's outline) | `bumpenvmap` from `t0` |
| `t3` | the Fresnel ramp (`water\fresnel`: alpha 0 at the centre to 0.66 at the edge) | `bumpenvmap` from `t0` |

```
spec = (bx2(v0) . bx2(t3))^8                      stages 0-3
r0   = bias(spec) v1 t2.a + t3.a (t1 t2.a) + (1 - t3.a) t2.rgb
rgb  = lerp(r0, fog.rgb, fog.a);  a = t2.a         final combiner, SRCALPHA / INVSRCALPHA
```

The mirror's weight is the ramp's alpha times the plane's, at most about 0.66 at grazing and near 0 looking down, and the fog covers the mirror with the rest of the colour. Full adds no weight of its own for the ocean: a blend after the final combiner would draw the mirror over the fog and at nearly 1 at grazing, a still mirror of the cliffs and clouds (`05b_deltatowers` at the shore). The retail program, which Retail draws, is the pass the scope does not reach (`the_mirror_program_reads_the_view_mirror_under_retail_weights`, `without_the_bit_the_pass_is_retails_byte_for_byte`, `with_the_bit_the_mirror_is_read_at_the_pixel_and_weighed_by_the_combiners`). The projection on the GPU matches the block's (`the_shaders_projection_is_the_blocks`).

Each frame the ocean draws counts the program it drew with in `render.stats`' `water.drawn` (`oceans_mirror`, `oceans_retail`, `oceans_mirror_no_stage` for Planar or Full on a pass with no stage on target `0x15`; `ocean_gpu::OceanChoice`), and a change of program is logged once (`ocean program: ocean mirror on: ...`, target `native_ocean`).

What to expect: the weight follows the angle, not the distance. From 62 units over Delta Halo's lake, pitched 0.4 down, the screen's centre meets the water at about 67 degrees, `F` about 0.4, and water 15 degrees above the horizon reaches about 0.57 (`the_lab_lake_view_meets_the_water_at_its_weights`); the lake there visibly mirrors the cliffs, and its bump contrast drops by about `F`. Measure the weight against Planar, not Retail: Retail's target `0x15` holds the sky alone, Planar's and Full's the replayed world.

The lakes and pools do not share the ocean's combine: a lake's or pool's mirror replaces its pass's own reflection fetch, and the material's combiners weigh it (`r0 = t3.a * t1` in `water_pool`), so their weight is the art's at every row.

#### The probe

`render.param` exposes `reflections.probe_interval` for measuring the
cost of live world materials independently of water. Zero selects their
authored reflections. Values 1 through 8 set the frames between face
updates when the material alone requests a cube.

The default is 1. Split-screen views take turns on update frames.

Visors, glass and metal on objects (Master Chief's and the Elites' helmets in cutscenes, other players, a vehicle's glass) and on the world (metal and glass surfaces) reflect mostly what is behind the camera or off screen, which the march cannot find. Under Full in a campaign (solo or co-op) or a generated coastal view their marked cube fetches fall back to a live cube of the world around the camera before the material's own cube. One cube a view serves every reflective surface in it: the world's non-water layer-8 passes read it as the objects do (`program::floor_scope` sets the probe's bit with the floor's). Halo 2 multiplayer objects keep the march and then the cube.

At Planar and Full, an opaque world material can request a live cube through `ShaderFamily::live_probe`. `WorldSelection` carries the request to `Stage::live_probe` only when the view selects such a material. The family uses an existing probe where available.

Otherwise all requesting views share a budget of **one 128 × 128 face per frame**. Both eyes share the cube at their midpoint. The material keeps its authored environment until the six faces are complete, including after a cut, a jump beyond four units or a break in demand.

`frame_graph::probe::current` exposes the previous frames' cube during the main world draw. A mirror or probe replay always uses the authored environment, preventing feedback. This path adds no screen copy and leaves the water and object passes' probe rows alone. `render.stats` reports face counts, completion and oldest face age under `reflections.probes`.

At Full, a cube serving only world materials also draws opaque objects already gathered for that view. Only stages opting in via `Stage::probe_objects` participate. First-person geometry and the mirror-only player body stay out.

`probe::ObjectCull` tests each bounding sphere against the current face and skips spheres enclosing the eye or projecting below one texel at the face centre. The face budget stays the same. Planar and probes sampled by objects keep the world and sky alone.

```
 view 0's ops:  ... layer 7 | lake mirrors | probe faces (2 a frame) + mips | reflection_copy | layer 8 ...
                                            \__ frame_graph::probe ________/  \__ uniform: probe rows
```

At Full a generated ocean requests a complete probe via `Stage::water_probe`. The first coastal view draws it from the camera before layer 8 or the sorted water stage, whichever comes first. The last visible sea sheet releases the request.

When a coastal view has a probe, `Stage::probe_groups` supplies the same generated terrain and opaque structures as its main world pass. Each face culls those sections with its own camera and shares the uploaded models. Only the player view publishes visible section counts. Cloud paint cubes skip this geometry.

1. In a campaign `probe::sites` places it at Reflections Full, `FrameScene::campaign` (the game globals' mode is 1, `0x004e6948 + 8`, set by `render_bridge::scene_step`), and the first game view that draws layer 8, after the op before that view's first layer-8 stage. Split-screen views after the first get no probe (their row says none). The point is the head of the nearest character-sized object the camera frames close up (`probe::subject`: a sphere of radius 0.15 to 1 unit, ahead by more than its radius and at most 2 units, within a tangent of 0.5 of the axis; the head 0.6 radii above the centre), else the camera's position. A Halo 1 level (`FrameScene::halo1`) has its own rule, a probe per view at Planar and Full in any mode ([h1-live-reflections.md](../h1-live-reflections.md), "The probe on a Halo 1 level").
2. `probe::Schedule` picks the faces (`probe::Schedules::plan`): all six for a new probe, a cut, a point that jumped more than `probe::JUMP` (4 units) or a frame after one with no probe; otherwise `probe::FACES_PER_FRAME` (2) in turn, the whole cube every three frames. Each view's cube is its own (`Targets::with_probe`); in VR each eye's walk keeps its own.
3. Each face (`Walk::probe`) clears the face's colour (128 by 128, `probe::SIZE`, the scene's format: the world's pipelines draw it) and depth, then replays the view's opaque stages that mirror, other than the objects, and then its sky, as the mirrors do ("The mirrors' replay"), under `mirror::Replay::Probe`: `c[0..12]` the face camera's words (`probe::face_words`) and the view's own W range and fog, no clip row, no turned winding (`mirror::probe_inputs`; `mirror::turned` is false). The objects are left out: a character's body would surround its own probe, and a visor shows the world and the sky. The colour is copied into the cube's face; one compute pass then box-filters the drawn faces' levels down to one texel (`probe::Mips`, `probe::LEVELS`).
4. The face cameras (`probe::face_camera`) are right-handed, 90 degrees, looking along the cube's axes with world z turned, so texel `(u, v)` of face `f` holds the world along the cube's direction of that texel with z turned, and a fragment reads the cube at `R` with z turned (`psh::ssr::probe_direction`).
5. An object's layer-8 pass is compiled under `program::probe_scope` (`object_program::compile_object_pass`, with the march's bit), whatever the row is: its marked fetch is `xps_ssr_fetch_probe(cube, probe, R)` (`psh::ssr::WGSL_PROBE`, declared by `wgsl_probe`: the struct's lake and probe rows, the cube at `psh::ssr::PROBE_BINDING`, its sampler). The probe is sampled where the cube is, in the same control flow, at `xps_ssr_probe_dir(R)`: the fragment's world position (the camera's plus its view point through the basis) moved along `R` onto a sphere of `probe::RADIUS` (4 units) about the probe's point, the direction from the point to there, z turned; a fragment outside the sphere reads along `R`. The mip the sample takes follows the footprint, so a curved or distant surface reads a blurred level. The march wins where it hits; where it misses the probe answers where the view's row says it is drawn (`eye.w`), else the cube. The cube's alpha stays and the pass's combiners still weigh the result, so a visor keeps its gold tint and its Fresnel. A water pass keeps its own mirror; a program without the bit is the text it always was.
6. The copy stage writes the probe rows (`reflections::probe_of`, `psh::ssr::Probe`: the camera's position and whether the probe is drawn, its point and radius) and the group binds the view's probe cube (`ReflectionCopies::probe`, `Targets::probe_view`), or a one-texel cube (`reflections::no_probe`) the row's 0 never reads.

The world's non-water passes sample the cube where they marked a reflection, one filtered tap each. Read the numbers from `render.stats` (`reflections.probes`) and `render.passes` after a run.

The expected cost, not yet measured: two faces a frame, each one replay of the view's opaque world (every resident part the face's volume meets, no GPU cull) and the sky at 128 by 128, so vertex-bound: about 0.3 to 0.6 ms of GPU and 0.2 to 0.5 ms of CPU a face on the laptop, 0.6 to 1.2 ms GPU a frame, the mips under 0.05 ms; the first frame after a cut or a jump draws all six. Memory: the cube with its levels (about 520 KB) and one face's colour and depth. The faces are timed in the `opaque~mirror` slots, the mips as `probe mips`.

What the probe cannot show: objects (other characters, vehicles), transparents and anything nearer the reflecting surface than the point; its reflection is the world from a point near the camera, not the surface's own.

On a Halo 2 level Retail's cubes stay the answer wherever no probe is drawn: Retail, Planar, ordinary multiplayer views, and the passes of split-screen views after the first. A Halo 1 level's probe (Planar and Full) is read by the world's non-water layer-8 passes too.

Retail data used: the ocean's height and colour, the layer-8 passes and their cube bitmaps (engine texture 26, the shader's bitmap parameter), the scene depth.

### Anti-Aliasing

Edge is SMAA 1x (edge detection on luma, blend weights, neighbourhood blend): three full-screen passes after the screen effects and before the HUD, so text and HUD art stay crisp. Its area and search tables are SMAA's own precomputed data (`crates/engine/native-render/data/smaa/`, with the project's MIT licence), and the shader (`smaa.wgsl`) is a port of its `SMAA.hlsl` at the high preset without the diagonal pattern search.

The stage is `native_render::smaa`, drawn by `frame_graph::walk` after the last game view's last op. It runs on the internal raster before the present's downsample, so it adds to the Resolution row's supersampling rather than replacing it. No motion vectors are needed, and a blended display frame is filtered like any other.

When Edge and Glamour run at the same point, Edge samples the scene and
writes the blend into a separate RGBA8 target. Glamour reads that result
and writes the scene. With Edge alone, the same target holds a copy of
the input and Edge writes the scene directly.

### Texture Filtering

The view-only override high-resolution.md designs ("Filtering, anisotropy and MSAA"): `SamplerKey::from_stage` takes the row's clamp and raises `max_anisotropy` only where the guest's min and mag filters filter (linear, or anisotropic as Halo 2's world bump maps are, at 4) with a linear mip filter, the texture is an ordinary uploaded image, the format is not depth, palette index or `HILO`, the stage has no `COLORSIGN`, and the fetch is a plain projective one. Bump-environment, normalisation, attenuation and dependent reads keep their filter, since they are data; a normal map fetched plainly, which the guest already filters anisotropically, takes the row's clamp. A guest clamp above the row's is kept.

Samplers are bind-group state in wgpu, so a change binds the texture groups again and builds no pipeline. Retail is the guest's own anisotropy.

Code: `gfx::translate::SamplerKey::from_stage_raised` (the filter rule), `program::MaterialProgram::plain_fetch` (the stage rule: a bitmap's own image, `Project2d`, no shadow map, no `COLORSIGN`), `program::Gpu::raised_samplers` (the raised samplers, made once per clamp and bound by `textures_with`), `program::raised_sampler_descriptor` (the descriptor), `options::texture_filtering_clamp` (the row `walk` sets for the frame). The world, fog and screen programs bind through `Gpu`. The object-lit programs take the raised descriptor for their plain fetches when built (`object_program_gpu::object_samplers`) and make their samplers and texture group again at the next draw after the row's clamp changes (`LitProgram::refilter`). The light, decorator and ocean programs make their samplers when built and keep the guest's.

A change of the row reaches the next draw of every world layer. The groups a load builds remember the clamp they were made with: the world's material programs (`ProgramSet`: each batch's group, the animated frame groups, and the relight and sun groups when installed) and the fog and later layers' sets (`fog_gpu::FogSet`, layers 1, 5, 7, 8, 16 and 20: each page's groups and frame groups). Before a draw, the step that makes the pipelines (`GpuWorld`'s `selection_refusal` and `prepare_pipelines` for `ProgramSet::refilter`, `FogSet::prepare_pipelines_stencil` for `FogSet::refilter`) compares the row's clamp with that one and, when they differ, binds those groups again from the kept stage views and lightmap pages. A material's pages and pipelines are not rebuilt.

Halo 3's world families (`h3::world::H3World`) read their maps through one sampler in their view group, which holds one group per row (`WRAP_CLAMPS`); `batch` binds the row's, so a change reaches the next batch and rebuilds nothing. Test: `h3_world_the_maps_sampler_follows_the_texture_filtering_row`.

The groups made for each view read the row when they are made: the passes that sample engine textures (`FogSet::supply`, kept while the views they bind are the same and made again after `FogSet::refilter`), the water (`WaterSet::groups_for`, kept per views and clamp) and the accumulation groups (`ProgramSet::accumulation_group`). Tests: `program::tests::a_change_of_texture_filtering_binds_the_world_groups_again_at_the_next_draw`, `fog_gpu::selection_tests::a_change_of_texture_filtering_binds_the_layer_groups_again_at_the_next_draw`.

### The preset

Graphics is a row of its own at the page's top. Choosing Retail or Enhanced writes every row below; changing a row below makes it Custom. The preset's value is derived, not stored apart, so the file can never disagree with its rows.

| Row | Retail | Enhanced |
|---|---|---|
| Lighting | Retail | Dynamic (live light, Ultra shadows) |
| Reflections | Retail | Planar |
| Anti-Aliasing | Off | Edge |
| Texture Filtering | Retail | 16x |
| Glamour | Off | On |
| Clouds | Off | Off |
| Sun Glare | Off | On |
| Lightmap Filtering | Retail | Bicubic |
| Sharpen | Off | On |
| Soft Particles | Off | On |

Enhanced is Lighting Dynamic drawn sharply; Full and Clouds are the user's own choices ("Decisions" 1). The player gets the crisp set unasked: the Glamour, Anti-Aliasing (Edge), Texture Filtering (16x), Sun Glare, Lightmap Filtering (Bicubic), Sharpen and Soft Particles settings start On (`graphics_options`, `setting_defs::tests::every_graphics_row_defaults_to_retail`), every other row, Lighting too, at Retail (or Off), so a fresh install reads Custom; each is its own row so the player can compare, and a row only turns off. The Retail preset writes every row Retail or Off (`graphics_options::RETAIL`), and the page offers all three preset values. `RenderOptions::default` stays retail everywhere: a host with no settings draws the game as it shipped.

The cost of Enhanced depends on the scene. Dynamic's frame time needs measuring with the other Enhanced rows enabled.

## Interfaces

**The page.** `content/ui/settings/graphics.yaml`, numbers from `0x1200` (past More Options' `0x1000` to `0x111f`), each row `feed: store.graphics.<key>`. The Def for each row is in `setting_defs.rs` with its variable as the lock, as LOD Distance's is. Example row:

```yaml
page: graphics
settings:
  - key: reflections
    number: 4610
    feed: store.graphics.reflections
    title: Reflections
    help: Planar draws the world and objects in the ocean's mirror. Full also traces the screen for shiny materials.
    default: 0
    options:
      - { value: 0, label: "Retail" }
      - { value: 1, label: "Planar" }
      - { value: 2, label: "Full" }
```

The Defs (`game::graphics_options`) hold every value of every row, so a variable or `h2 settings set` can name one; the page lists only the values whose stage is built, and the rest are comments in `graphics.yaml` until their slice. The preset row offers Retail, Enhanced and Custom: Custom is shown, never chosen to any effect. The preset is a setting kept equal to its rows (`graphics_options::install` listens to each row and to the preset), so the file, `h2 settings get` and the page agree.

Video's Graphics row opens a screen of ours, `video.graphics`, laid out as Display ([settings-menu.md](../../../formats/settings/settings-menu.md#video-screen)): a row per setting of the file, in its order, with the Def's label and value and a description under the list (`video_screen::GRAPHICS_HELP`). `graphics_options::page` reads the file for each row's offered values, and a press chooses among those only (`ui::Screen::offer`). The pause menus open it too, one line a row.

**The renderer.** `RenderOptions` in `native_render::options`; `Renderer::set_options` at a frame boundary; `frame_graph::walk` takes it; each inserted stage reads its field. No guest memory, tag, scene list or tick-visible write depends on it.

**The agent API.** `settings.set` changes a row in a running game (`graphics.lighting` takes `retail` or `dynamic`); `render.param` `shadows.source` and `lightmap.source` force a knob over it ("Internal knobs"); `render.capture {options}` draws one sealed scene with any options into a private target (a row left out is the setting's value; a bad name is `INVALID_PARAMS`; the reply names the rows); `render.compare` diffs two. The request rides the private-capture path of `lighting`: `PrivateCaptureScene::draw_with` takes the rows, and a scene source that draws more than lighting overrides it. `render.frame`'s and `render.stats`' frame report names the `options` the frame was drawn with. `render.stats` reports the Vibey, shadow and reflection counters (vibey-lighting.md, "Interfaces") under one `options` block.

## Rules and limits

| Rule | Meaning |
|---|---|
| Render only | `sim.hashes` and the scene hash equal across every value; tested in `scene-extract` that its inputs hold no option |
| Not recorded | films, snapshots and co-op do not record the rows; peers may differ |
| Caps are constants | no governor: a picture never depends on how fast the last frame was |
| No quiet fallback | a stage that cannot draw what its value asks logs once by name (`error_once`) and draws nothing, as the one frame's stages do ([native-renderer.md](../native-renderer.md)) |
| Split screen | each view pays its own stages; the guest's caps are shared between views |
| Display frames | every stage draws from the blended camera; at `alpha = 1` a display frame is the tick's 30 fps frame |
| No game data | every test builds invented scenes and materials |

## Slices

One lane each, in order. Each lane writes code and tests; the coordinator runs the game and the lab.

| # | Slice | Needs | Tests | Done when |
|---:|---|---|---|---|
| 1 (built) | **The page.** `RenderOptions` replaces `Lighting` through `Renderer` and `walk`; Defs for all seven rows with variables as locks; `content/ui/settings/graphics.yaml` and its entry row on Video; the preset as a derived value; `render.capture {options}`. Rows whose stage is not built are not on the page yet. Delete `setting_defs::tests::no_setting_selects_the_lighting` and update settings-menu.md's Video section | adding-ui slice 3 (built) | `setting_feed::tests`: the page, `h2 settings get` and the store agree for every row; the preset reads Custom after one row changes and writes all rows on Retail and Enhanced; `options_from_store` parses every variable and refuses a bad one by name; `render.capture` with default options equals one without | a row change shows in the next `render.frame` report |
| 2 (built) | **Measure.** GPU timestamp queries per graph stage in `gfx`, reported by `render.frame` and `render.stats`; the retail frame at 4x on the lab laptop | 1 | unit test of the query pool's ranges; GPU test: two stages give two ordered, nonzero times | a dated note with the retail frame's per-stage GPU ms at 1x and 4x; every later slice's estimate is replaced by a measured row there |
| 3 (built) | **Texture Filtering.** The sampler override and its exclusions | 1 | `translate` tests: each excluded case keeps its anisotropy, a plain linear mip fetch takes the row's clamp; no pipeline is created on a change (pipeline cache count unchanged) | lab: GPU ms at 16x against Retail |
| 4 (built) | **Shadows: High.** Wire the guest's shadowed lights as atlas tiles at `shadow_scale` with the Sharp edge into the one frame | 1 | the existing tile and edge tests moved to the one frame's graph; GPU test: a shadowed cone's ramp is at most 1.5 px wide at 4x | `render.compare` High against Retail differs only near local-light shadow edges |
| 5 (removed) | **Lighting: the chosen lights.** Removed with Lighting Evolved; `light_choice` stays | | | |
| 6 (removed) | **Shadows: Ultra cones.** Removed with Lighting Evolved; Ultra draws as High | | | |
| 7 (built) | **Reflections: Planar.** The mirrored opaque replay into target `0x15` at render scale with the oblique near plane | 1 | `frame_graph::mirror` tests: the clip row is 0 on the plane, positive above and negative below; GPU test through `walk` (`planar` in `world_layers_gpu/frame_graph.rs`): Retail records the reflection's own stages alone, Planar records the view's opaque stages that mirror again, after the clear and before the sky, with the mirror's words, the oblique range and target `0x15`'s size, and no stage of another view or slot; `shaders` test: the oblique range keeps the program's z | live: an ocean view's Planar capture differs from Retail only inside the ocean's pixels |
| 8 (built) | **Reflections: Full.** The colour and depth copy before layer 8; the SSR bit in `shaders::psh` for cube fetches; the layer-8 compile sets the bit (`program::march_scope`, whatever the row says, so a change of row needs no reload) and the layer's draws bind group 2: the frame's copies at Full, a view that finds nothing otherwise; the page offers Full | 7 | golden WGSL for a layer-8 program with and without the bit (`shaders/tests/ssr.rs`, `golden/ssr_retail.wgsl`, `ssr_full.wgsl`); GPU test in the same file: a box in front of an invented mirror material shows in it, with the box off screen the cube shows, and Retail ignores the screen; `frame_graph::reflections` tests (the copy's place, the basis and projection); GPU test through `walk` (`reflections_full` in `world_layers_gpu/frame_graph.rs`): Full copies before layer 8 and the other rows do not | live: GPU ms of `reflection_copy` and `reflection_march` at 4x |
| 9 (built) | **Anti-Aliasing: Edge.** SMAA 1x passes before the HUD | 1 | GPU test: a slanted invented edge has intermediate values after the pass, a flat field is unchanged, the HUD's pixels are unchanged | lab: GPU ms at 4x |
| 11 (built) | **Defaults.** A fresh install reads Custom | 2 to 10 | `graphics_options::tests::every_row_defaults_to_its_player_value_and_is_render_only` | the player's choice persists |

The [Dynamic lighting guide](../lighting/dynamic-live-gi.md) describes the world shader, shadows and exposure.

## Decisions

| # | Question | Picked |
|---:|---|---|
| 1 | Defaults | the crisp set (Glamour, Edge, 16x, Sun Glare, Bicubic lightmaps, Sharpen) starts On in the player's settings; every other row Retail or Off; the Retail preset and a host with no settings are retail everywhere |
| 2 | Preset or per-row | a Graphics preset row (Retail, Enhanced, Custom) above the rows, every row reachable |
| 3 | Where the rows live | a Graphics page opened from a Video row |
| 4 | Reflection misses | the material's own cube map; under Full, a world pass on the view's floor plane reads the floor mirror first ("The floor mirror"), and in a campaign a world or an object's pass reads the live probe ("The probe") |
| 5 | Separate Lighting, Shadows and Lightmaps rows | Lighting sets all three. Reflections has its own row |
| 6 | A row that does not fit the frame | always offered; its help text names the cost |

## Evidence

Labels as [dynamic-lighting.md](../lighting/dynamic-lighting.md), "Evidence labels", with **Guess** from [live-gi.md](../lighting/live-gi.md): a cost with no measurement behind it.

| Fact | Label | Source |
|---|---|---|
| Four local tiles 0.4 ms; sharp marks 0.4 ms; sun tiles and receivers 1.0 ms | **Estimate** | [vibey-lighting.md](../lighting/vibey-lighting.md), "Budget"; [notes/vibey-lighting.md](../notes/vibey-lighting.md), "budget arithmetic" |
| A texture tap at 0.09 ms per million on a base M3 | **Estimate** | [notes/live-gi-technique.md](../notes/live-gi-technique.md) |
| SSR: about 1.5 M env-mapped pixels at 4x, 16 depth taps and one colour tap each, so 1 to 2.5 ms | **Guess** | the tap price above; the env-mapped share of a frame is not counted |
| SMAA 1x: about 12 taps a pixel over 4.92 M pixels, 0.5 ms | **Guess** | the tap price above |
| Anisotropic 16x: up to 16 taps on oblique surfaces only | **Guess** | no measurement |
| Planar: the opaque block again at half the view's pixels | **Guess** | the retail opaque block's GPU time is not measured (slice 2) |
| Object shadows are sun tiles in every mode | **Code** | `crates/engine/native-render/src/frame_graph.rs`, `frame_graph/shadows.rs` |
| `light_choice::choose` ranks the lights Dynamic shades; `cone_shadows::Cone` is the geometry of `local_shadows` | **Code** | `crates/engine/native-render/src/light_choice.rs`, `cone_shadows.rs` |
| The ocean's reflection draws the sky, mirrored, and with Planar the opaque world and objects before it | **Code** | `crates/engine/render-bridge/src/water_end/ocean/reflection.rs`, `crates/engine/native-render/src/frame_graph/mirror.rs` |
| Layer 8 is the additive environment map, 977 passes | **E** | [vibey-lighting.md](../lighting/vibey-lighting.md), "Pass taxonomy: the layers" |

## Not verified

- That every layer-8 pass fetches its reflection through a cube stage the translator can recognise, and which water shaders' reflections are layer 8.
- The share of a frame's pixels with a layer-8 pass, which sets Full's cost.
- The floor mirror: no run has drawn it. Not checked: a layer-8 floor part is flat enough to be a plane in the shipped levels; the clip lift hides the floor's own parts and keeps the player's boots; the tolerance band reads right on a floor with a bump; the cost of the floor replay in passes, draws and GPU ms.
- That the oblique clip leaves every opaque program's W-buffer depth correct in the mirror, and that every opaque world pass inherits the device's cull (one that sets its own cull keeps its winding in the mirror).
- Every cost above, and the retail frame's GPU time at 4x on the native renderer.

## Related

- [vibey-lighting.md](../lighting/vibey-lighting.md), [dynamic-lighting.md](../lighting/dynamic-lighting.md), [live-gi.md](../lighting/live-gi.md): the lighting modes
- [native-shadows.md](../lighting/native-shadows.md), [native-lights.md](../lighting/native-lights.md): the shadow and light passes
- [native-water-fog.md](../world/native-water-fog.md): the ocean and the engine textures
- [high-resolution.md](high-resolution.md): resolution, filtering and MSAA
- [adding-ui.md](../../../extensions/game/adding-ui.md), [settings-menu.md](../../../formats/settings/settings-menu.md): the page and the rows
