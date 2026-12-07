# Level frame builder spike: option B of the Studio plan

Evidence for Studio's choice of compositor (decision 3 of the in-process
view plan: A, grow Studio's `Viewport`; B, a guest-free level frame
builder that runs `native_render::Renderer`). Recorded at commit
`39b451d1d4` (crate `crates/engine/level-frame`). Reproduce:
`cargo xtask test -p level-frame --no-ledger`; set `LEVEL_FRAME_DUMP=<dir>`
to write the three frames as `.ppm`.

## Verdict

**It works.** `level-frame` builds a `FrameScene` (one game view, camera,
clear colour) and the `FrameOp`s (bind, clear, one `Stage` per layer at
`Slot::Opaque`) with no guest, and `Renderer::capture_frame_with` walks
them under Lighting Dynamic. The test
`the_level_frame_draws_the_fixture_through_the_frame_graph_and_the_hour_changes_it`
draws the `scenario_edit::fixture` textured BSP and one placed quad model
at 640 by 480 and passes with `H2_GAPS=panic` (so no named gap fired):

| Check | Result |
|---|---|
| Level over the sky | more than 2% of pixels leave the clear colour (floor and model) |
| One object | the frame with the model differs from the bare one by more than 50 pixels |
| Noon vs midnight (`sun_live::set_time` 12 and 0, a cloud layer in force) | more than 2% of pixels differ: the graph's clouds pass, lit by the noted live sun, takes the sky from blue to near black |

What the hour did not change: the floor and the model. The fixture has no
lightmap bundle (no `.h2lb`), so `GpuWorld::sun_frame` finds no sun and the
world keeps its baked look; only the live sky term (`GpuWorld::sky_frame`)
and the passes that read the noted light follow the clock. A level with a
bundle goes through `attach_sun` (not exercised: no bundle in the fixture,
and no retail data in tests).

## Guest reads of the game's glue, and what replaces them

Read in `crates/extensions/game-render/src` (25.6K lines in `native_*_glue*`;
18.6K in the top-level files).

| Glue | Guest reads | Typed replacement |
|---|---|---|
| `native_world_glue` (3.3K) | the active BSP index (`render_bridge::native_world::ACTIVE_BSP`); the scene and stage palettes (`stage_palettes`, `scene_load_palettes`); the material clock (`layer_pass::render_time(&ReadMemory)`); the plan itself comes from the sealed `FrameScene` (`clusters_of`, `structure_levels_of`) | Studio holds the BSP and `NativeLoad` (`load::load_world`, `ScenePalette::read` from the XBE); the clock is a number; the scene's clusters and levels are made by the builder |
| `native_layers_glue` (1.0K + 0.8K `frame.rs`) | shader flags at `+0x16` through the guest tag table (`shader_flags`); the engine-texture switch words (`engine_words`: 4 guest words and target headers); slot words for bound engine textures | flags from the shader tag (`tags`); `EngineWords` as a value (all false for a level view, with the targets the graph owns); Studio's offline `layers_load::upload_static` already plans layers 1, 5, 7, 8, 15, 20 with no guest |
| `native_objects_glue` (3.9K + 1.0K + 0.6K + 0.5K) | the largest: 77 reads of D3D device state (render-state shadow slots, texture states, the cached fade stipple, `SETUP_CONTEXT` rows, the scene stencil mode, `CACHED_IMPLEMENTATION`, the pass descriptor), the instance's node matrices and bounds from the object table | the device state is the replay of what the guest set; for a level view it is one fixed state per pass (the plan built from the model and shader tags: `GpuModels`, `plan.rs`). Nodes and spheres come from the marker (`placement_matrix`, `rest_nodes`) |
| `native_lights_glue` (2.3K) | 10: light table, flare and shadow resource slots | scenario light placements and the lightmap's light records as typed rows (`frame_scene::light`) |
| `native_decals_glue` (0.6K), `native_decorators_glue` (0.8K) | 10 and 11: decal and decorator tables | decals and decorators from the BSP tag (`load`), as Studio's layer 20 reads them |
| `native_fog_glue`, `_fog_fans`, `_fog_quad`, `native_water_glue`, `native_ocean_glue` (1.6K) | the view's fog words, water and ocean parameters from device state | `ViewFog::of_sky` from the sky tag (Studio's Fog layer already does it); water planes from the BSP (`World::water`) |
| `native_post_glue` (2.7K) | 35: the screen-effect words, bloom and glow state | the scenario's and the sky's post values as a typed struct |

The world and layers glue are the cheap part: their guest reads are
identifiers and a few words, and Studio's `NativeWorld` already holds the
data. The objects glue is the expensive part: most of its reads reproduce
the guest's per-draw device state, which a level view replaces with a plan.

## What the spike built

| Piece | Where | Lines |
|---|---|---|
| `LevelLayer` (what a host draws on the frame's attachments), `LayerStage` (the `Stage` that runs it), `Look` (clock, clouds, sky, Lighting), `LevelFrame::build` / `capture` | `crates/engine/level-frame/src/lib.rs` | 219 |
| the GPU test and its two layer adapters | `crates/engine/level-frame/tests/level_frame_gpu.rs` | 156 |
| `NativeWorld::record`, `NativeObjects::record`, `NativeWorld::sky_frame` (`render` and `render_all` now call the same recording code, with no clear and no submit) | `crates/tools/scenario-edit/src/native_view.rs` | about 150 changed |

The layers are Studio's own passes wrapped as stages. The graph's passes
ran around them without a change to `native-render`.

## What remains for parity

| Family | State after the spike | Work (lines, rough) |
|---|---|---|
| World, layers 1, 5, 7, 8, 15, 20 | drawn by `NativeWorld` as one stage; no GPU cull, no occlusion pyramid, no cascade sun (needs a bundle: `attach_sun` and `programs.install_sun`) | 300: split the stage per layer slot (`Opaque`, `AfterLights`, `Transparents`) so the graph orders them; call `attach_sun` with the level-light bundle |
| Objects | drawn as a stage; lit by the floor's lightmap texel, no shadows cast, none received, not in the scene | 2,000 to 2,500: fill `SceneBuilder::push_instance` and parts (the `theater-state` precedent) and mount the models in native-render's registry, so the graph's own object stages, cascades, contact and volumes see them |
| Lights | none | 1,200: scene lights and the Dynamic live-bounce offer (`live_bounce::attached`) |
| Decals, decorators | none | 800: planned from the BSP tag as layer 20 is |
| Water, ocean, lake and probe mirrors | none; the graph plans them from stage `FrameOp`s with `water_planes` | 600 |
| Clouds | drawn by the graph from `sky_clouds::set` | 0; the map's `clds` and `wrld` tags need installing (`level-light::sky_tag_store::install`) |
| Sky (painted cube, the sky object) | not drawn: the fixture has no sky object | 400: the sky model as an object part |
| Volumes, atmosphere, haze | graph-owned; they read the noted light and the scene's fog | 100 to wire the sky tag's fog |
| Post (bloom, glow, edge AA, glamour) | graph-owned by options; the guest's screen words are not given | 700 |
| Widescreen | not tried: the graph draws a 640 by 480 guest view and scales it | 200: `projection_factor` and the one widescreen rule (`canvas-fit`) |
| Host seams | `Renderer::capture_frame_with` reads the pixels back to the CPU; Studio draws into a texture its UI shows | 300: a draw-to-host-texture entry in native-render, on the UI's `wgpu` device |

Total for full parity: about 6,500 to 8,000 lines, against 25.6K of glue and
the 12K lines the plan estimated for the world, objects, lights and decal
plan.

## Risks, re-read

| Risk | Finding |
|---|---|
| R2 process-global looks | confirmed: the test sets `sun_live` and `sky_clouds` before each capture (`Look::put_in_force`). Two surfaces with two looks would race. The same under option A |
| R3 two compositors | gone under B: shadows, volumes, contact, clouds, glamour and the mirror and probe passes are the graph's, and nothing is copied. Under A each is a new call site outside the graph |

## Recommendation

Switch the viewport to B, in this order: the world and layers as slot-ordered
stages (cheap, the spike's pattern), then objects as scene instances (the
one expensive step, and the one that gives shadows and Dynamic's object
lighting), then lights. Keep Studio's gizmos, markers and selection
drawing in Studio, over the graph's colour. Grow `Viewport` (option A) for
nothing the graph already draws.

The two blockers to settle before the switch:

1. Studio has no `native_render::Renderer` today (it uses the UI's
   `WgpuRenderer`); the graph needs the GPU context the UI draws on, and a
   way to leave the scene's colour in a texture instead of `capture`'s
   readback. Not verified: that `Renderer`'s display targets can be shared
   with the UI's device without a copy.
2. Cost (risk R4) is unmeasured: Dynamic with cascades, bounce, volumes and
   clouds, with the editor's own passes. The test ran at 640 by 480 in under
   a second on a headless adapter, which says nothing about a window.

Not verified here: Dynamic with a sun bake (shadows, cascades, bounce),
objects through scene instances, a retail map, widescreen, or a window.
