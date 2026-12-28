# Halo 1 live reflections

Status: Slices 1 to 4 are built; slices 5 to 10 are design. The mirrors, the march and the probe it reuses are built for Halo 2 ([graphics-options.md](post/graphics-options.md), "Reflections").
Code: `crates/engine/native-render/src/frame_graph/{probe,lake,mirror,reflections}.rs`, `crates/formats/shaders/src/psh/ssr.rs`, `crates/games/h1-render/src/` (the family), `crates/games/h1-convert/src/shad.rs` (the stems), `crates/engine/engine/src/render/live_cubes.rs` and `crates/games/h1-render` (which levels' objects read the probe). Tests: named per slice.
Switch: none. The row is Settings > Video > Reflections (`graphics.reflections`).

```text
                      Retail                 Planar                          Full
 swat water          its cube               probe                           probe (no mirror, no march)
 soso objects         its cube               probe (world + sky)             probe (world + sky + objects)
 first-person weapon  its cube               probe, read along R             probe, read along R
 senv world           its cube               probe                           probe; march first (native senv)
 sgla glass           its cube               probe                           march, then probe
                                             └────────── live image replaces the cube texel only ──────────┘
                                                 tint, mask, Fresnel, brightness stay Halo 1's
```

On a Halo 1 level, Planar and Full replace the texel a reflection fetch reads and nothing after it. Halo 1's multipurpose mask, tints and brightness weigh the live image as they weigh the cube, so a surface whose live image equals its cube draws Retail's pixels. Retail draws no mirror, no probe and no march, and its frame does not change. Halo 2 levels are untouched: the probe is planned only where `FrameScene::halo1` is set.

## Decisions

| # | Question | Picked | Why |
|---:|---|---|---|
| 1 | Water | the cube, or the probe where the frame has one; no lake mirror | Halo 1 retail has no planar mirror: it draws a cube through a four-layer ripple. A `swat` converts to `water\water_pool` and takes the game-neutral water renderer with `Options::cube_reflection`, so `water::planes` leaves it out and the mirror replay (a full-resolution redraw of world, objects and sky) is never planned for it ([water.md](water.md), "Halo 1") |
| 2 | Objects | a live cube probe per player view, amortised at 2 faces a frame | a weapon or a visor reflects what is beside and behind the camera, which a screen march cannot find; one probe serves every object, where a cube per object costs a world replay each |
| 3 | March (SSR) on objects | none where the cube is read before the copy (layer 3, the family's opaque pass); the march stays first in passes drawn after it (layer 8, glass) | `reflection_copy` is taken before layer 8; a layer-3 fragment has no colour to march |
| 4 | Planar against Full | Planar: mirrors and the probe of the world and sky. Full: objects in the probe, and the march where a pass can take it | Planar is the cheap tier and already gives both owner asks; Full adds what costs more |
| 5 | The mask | the fetch is replaced, nothing after it | Retail's look where the live image equals the cube; no gain, no remap |
| 6 | First person | the probe read along `R` with no parallax move, never the march | the weapon is drawn in its own depth range, so a march from its depth finds nothing true |
| 7 | Split screen | one cube per game view; the face budget is one constant shared by the views | caps are constants (graphics-options.md, "Rules and limits") |
| 8 | VR | one cube for both eyes at the head's centre; each eye reads it with its own position | two cubes 6 cm apart hold the same image; a probe in one eye only is rivalry |
| 9 | Quest | Retail by default; Planar's probe at 64 texels and 1 face a frame, 1 mirror a view at half size; Full not offered | the headset is fill and CPU bound ([quest.md](../../apps/h2host/quest.md)) |
| 10 | Scope | Halo 1 levels only, any game mode | the owner's decision; Halo 2's probe keeps its campaign rule |

Not picked: a cube rendered per object (six world replays per shiny object); a march over last frame's colour for layer-3 fetches (needs reprojection and smears on cuts); one global probe for all split-screen views (wrong for three of four players).

## What Halo 1 reflects, and where the fetch is today

| Group | Halo 1's reflection (Retail) | Converted to | Where the cube is fetched | Live today |
|---|---|---|---|---|
| `swat` | a cube through the ripple (**V** eight disc tags, `h1_convert::shad::SWAT_REFLECTION`) | `water\water_pool` (`shad::WATER_POOL`), sorted layer 15 | stage 1, a cube on a 2D bump stage: `xps_ssr_fetch_pool`, `xps_ssr_pool_r` | no: the water renderer draws it with `cube_reflection` (the cube, or the probe at Planar and Full), so no plane reaches the lake mirrors |
| `soso` with a reflection | `base × light + cube × tint × mask`, mask the multipurpose red times the vertex alpha (**E** `0x6f340`) | `opaque\tex_bump_env` (`shad::TEX_BUMP_ENV`); the mask is the base copy's alpha (`h1_assets::bitmaps::mask::halo2_reflection_mask`) | layer 3, pass `lightmap_env`, stage 1 (`CUBEMAP`) | no: `program::march_scope` marks layer 8 only |
| `soso` with a change colour | the same | `opaque\tex_bump_env_four_change_color` | layer 8, pass `default_environment_map_tangent_space`, stage 3 (`DOT_RFLCT_SPEC`) | the march at Full; the probe in a campaign at Full |
| `senv` with a reflection | `mix(cube^8, cube, tint) × brightness`, weighed by the diffuse alpha (**E** `0x75c10`) | `opaque\tex_bump_env` | layer 3, `lightmap_env`, stage 1 | no |
| `sgla`, transparent groups with a cube | the glass's own cube | `transparent\one_alpha_env` (`shad::ONE_ALPHA_ENV`) | its sorted pass, stage 0 | no: layer 15 is not marched |

The stems' layers are read from retail shaders on those templates (**V** `h2 shader coagulation.map` on the Chief's visor, `tex_bump_env`, and his armour, `tex_bump_env_four_change_color`). `tex_bump_env` has no layer 8 at all: its cube is in the lighting pass. That pass also binds the normalisation cube (engine texture 1) at a `CUBEMAP` stage in its per-vertex implementation, which `psh::ssr::is_reflection` would mark; a layer-3 mask must leave engine textures out.

## The frame

```text
 view's ops:  reflection_view | layer 1, 3, H1 ObjectStage, 5, 7 | lake mirrors | probe faces + mips | reflection_copy | layer 8 | ... | 15 | first person
              └ early rows ─┘    └ read the cube drawn up to last frame ┘                             └ late rows ───┘
```

| Stage | Planned by | When | Does |
|---|---|---|---|
| `reflection_view` | `frame_graph::reflections::plan_early` | a game view of a Halo 1 level at Planar or Full | writes the view's early rows (`Targets::early_view`) after the op before its first stage: lake rows none, probe rows of the cube where it was whole before the frame (`ProbePlan::ready`), else none, march steps 0 (`reflections::glass_march`); binds one-texel copies. A view whose first stage opens the frame has no op to follow: it is named once and gets none. The view's stages between it and the view's `reflection_copy` bind these rows; before it, or with none (Retail), they bind nothing and a marked pass reads its cube (`Walk::stage_with`) |
| lake mirrors | `frame_graph::lake::plan` | Planar, Full; a view above a flat water plane | unchanged for Halo 2/3 water: the two largest planes, each a replay of the world, objects and sky; a Halo 1 level's `swat` water adds none |
| probe faces | `frame_graph::probe::sites`, `plan` | Planar, Full on a Halo 1 level; each game view | `FACES_PER_FRAME` faces across all views in turn (`probe::Rota`); all six for a new cube, a cut or a jump past `probe::JUMP` |
| `reflection_copy` | `reflections::plan` | as built, and at Planar for a view with a probe (no copy, no march steps); a probed view with no layer 8 or water gets it at its probe's op | unchanged; its probe rows are the same cube's |

A layer-3 pass and the family's opaque pass draw before the frame's faces, so they read the cube as the last frames left it. The cube is whole from its first frame (six faces at once) and at most three frames old after that, which is the probe's own latency under Halo 2. The early and late rows are two uniform buffers, so no stage reads rows another stage wrote later in the frame.

### The probe on a Halo 1 level

| Fact | Halo 2 (built) | Halo 1 level |
|---|---|---|
| Gate | Full, `FrameScene::campaign` | Planar or Full, `FrameScene::halo1` (new), any mode |
| Views | the first game view that draws layer 8 | every game view, before its first stage of layer 8 or later or that draws water, else after its last opaque stage; VR's two eyes are one view's cube: the eyes' walks share one set (`Targets::share_probes`) and the second walk of a draw draws no faces (`probe::Schedules::plan`) |
| Centre | `probe::subject`'s head, else the camera | the same; in VR the midpoint of the eyes |
| Faces hold | opaque world and sky | Planar: the same. Full: also the view's objects (`ObjectsPass::mirrored_packets`) whose sphere does not hold the centre |
| Budget | 2 faces a frame | 2 faces a frame over all views (`probe::Rota`): 4 players, a whole cube every 12 frames |
| Readers | objects' layer-8 passes | every marked fetch of the level: objects, first person, world, glass |
| Accumulation (`Game(1)`) | the same as a Halo 1 level's | one texel, the mean of the view's own window of the target (`frame_graph::face_accumulation`), taken before the faces: a face draws no layer 1 and its pixels are not the view's, so a world material that reads the accumulation (Halo 1's converted `senv`) is its lighting times the view's average albedo. In split screen each view's layer 1 clears the whole target, so the view's texels at a face's pixels were nothing for every view but the top-left one |

`FrameScene::halo1` is set where `campaign` is (`render_bridge::scene_step`), from `engine::render::object_lighting::light::halo1_level`: the level's `ltmp` carries the converter's marker. The object rule at Full keeps a player's own body, and the vehicle the camera sits in, out of their own cube. Halo 1's families must draw in a probe face and a mirror (slice 8), or a level loses its surfaces from its reflections as each family lands.

## The fetch

```mermaid
flowchart LR
  F[reflection fetch, direction R] --> M{"Full, pass drawn after the copy: march"}
  M -- hit --> S[colour copy at the hit]
  M -- "miss, or no march" --> W{"what does the view hold?"}
  W -- "flat Halo 2/3 water, a lake mirror" --> L[mirror at the pixel, moved by the ripple]
  W -- "a probe" --> P["probe along R (moved onto its sphere; first person: R alone)"]
  W -- "nothing: Retail" --> C[Halo 1's cube]
  S --> X["Halo 1's combine: tint, multipurpose mask, brightness"]
  L --> X
  P --> X
  C --> X
```

### Stems (until a family lands)

| Stem pass | Mark | Fetch |
|---|---|---|
| object layer 3 (`lightmap_env`, `old_lightmap_tangentspace`) | built: `program::probe3_scope` at `object_program::compile_object_pass`, under `object_program::live_cubes_scope` (`EngineStages::live_cubes`): the pass's cube stages bound to a bitmap (`object_program::probe3_stages`), not an engine texture | `xps_ssr_fetch_probe` under the early rows: no march, the probe, else the cube |
| object layer 8 | built (`march_scope`, `probe_scope`) | built; the probe answers because the level has one |
| world layer 3 (`lightmap_env` on an `senv`) | `probe3_scope` where the world compiles layer 3 (`look::selected_bsp_pass_sampled`, `program::material_gpu`) | the same |
| sorted layer 15, `one_alpha_env` | `march_scope` extended to a sorted pass with a marked cube on a Halo 1 level | `xps_ssr_fetch_probe` under the late rows: march at Full, the probe, the cube |
| `water_pool` | built (`program::lake_scope`, `pool_scope`) | built; a cube on the bump stage (`swat`) is read along the view's reflection off the water (`xps_ssr_pool_r`), after the march at Full; the lake mirror is not read for it |

The scope is set by the level's claim, so a level no game claims compiles the text it always did (`psh::ssr::WGSL` unchanged, as `wgsl_lake` and `wgsl_probe` add to it). A marked pass binds group 2 (`psh::ssr::GROUP`); where the frame plans no probe it binds `reflections::no_march` with `reflections::no_probe`, whose rows read the cube.

Which levels' objects read the probe is a seam (docs/dev/multi-game.md, "Seams"): `engine::render::live_cubes::LiveCubeLevel`, asked by the objects' glue when a level's load begins (`native_objects_glue::Glue::load`, `live_cubes::claimed`). `h1_render::register`, called by the app at startup, registers the claim of a level whose `ltmp` root holds the converter's `h1lm` marker (`engine::render::object_lighting::light::halo1_level`). The engine names no game: the claim is by that marker, not by where the map came from.

### The family

| Piece | Design |
|---|---|
| Module | `h1/reflection.wgsl` (new), included by a family's WGSL beside `common.wgsl`: `h1_reflection(cube, sampler, R, frag) -> vec4f`, the cube's own fetch replaced as above; `h1_water_reflection` for `swat`, the lake mirror at the fragment's pixel moved by the ripple, then the probe, then the cube |
| Reference | `h1/reference/reflection.rs` (new): the same choice on the CPU, so each family's reference maths calls one function |
| Layout | group 2 is `reflections::layout`, after the family's frame (0) and batch (1) groups (`h1::pipeline::Layouts`); a pipeline key bit `reflects` only on a look with a cube role, so a look with none keeps its two groups |
| Mask | none of its own: `soso` multiplies the fetch by the multipurpose channel its origin names (`h1_contract::shaders::model::XBOX_CHANNEL_ORDER`), `senv` by its diffuse alpha, exactly as for the cube |
| `senv` under Full | the reflection term draws as a second additive draw at the layer-8 site (depth equal, after `reflection_copy`), so it can march; the opaque program then leaves the term out by a key bit. Halo 1 draws it as its own additive pass (**E** `0x75c10`). Retail and Planar keep the folded program |
| `R` | world space, as the probe is read (`psh::ssr::probe_direction`); **S** that Halo 1's vertex programs hand the cube a world-space vector |
| Water planes | `h1::world` reports a flat `swat` part through `Stage::water_planes`, so `lake::plan` mirrors it as it does a stem's |

### First person and the visor

| Case | Rule | Why |
|---|---|---|
| First-person weapon and arms (`ViewSlot::FirstPerson`, slot 10) | bind the view's early rows with the probe's radius 0: the probe is read along `R` | the parts sit in world space under the game view's camera and field of view ([native-objects-first-person.md](objects/native-objects-first-person.md)), so `R` is true; they are within arm's reach of the centre, so the sphere move adds nothing |
| First person and the march | never | their depth is the view's auxiliary range (`View::aux_depth`), not the copy's |
| The Chief's visor | an object like any other: the probe at the camera, or at the subject's head in a close shot (`probe::subject`) | Halo 1 shows the visor in third person only: other players, cutscenes |
| The player's own body in the cube | left out (the sphere rule) | the cube is drawn from inside it |
| A first-person part of a Halo 1 family | drawn only once h1-shaders.md's gap "First person's Halo 1 parts" closes; the family's fetch then takes the same rows | `first_person_items.rs` refuses the part |

## Cost

All figures are **S** per display frame on the lab laptop at the scene's size, built from graphics-options.md's own estimates; `profile.gpu {passes: true}` on Blood Gulch and the second campaign level replaces them (slice 10).

| Tier | Work | GPU | CPU |
|---|---|---|---|
| Retail | none | 0 | 0 |
| Planar, no water in view | 2 probe faces (128 texels, world and sky) and the mips | 0.6 to 1.2 ms | 0.4 to 1.0 ms |
| Planar, water in view | the above, and 1 or 2 mirrors, each the opaque world, objects and sky again | plus 1 to 3 ms a mirror | plus one replay's encode a mirror |
| Full | Planar, objects in the faces, `reflection_copy` and the march in layer 8, glass and native `senv` | plus 0.2 to 0.5 ms (faces), plus 1 to 2.5 ms (march; 4.6 ms measured at 4K on a Halo 2 level, [note](notes/2026-12-03-gpu-stage-times.md)) | plus the objects' encode per face |
| Split screen, n views | the probe budget is shared; mirrors and the march are per view | probe as above; mirrors and march times n at 1/n the pixels | n mirror encodes |
| VR | the probe once; mirrors and the march per eye (`lake.rs`: each eye its own mirror) | probe as above; mirrors and march doubled | mirrors doubled |
| Quest, Planar | 1 face a frame at 64 texels; 1 mirror a view at half size; no march | **S** under 1 ms without water, 2 to 4 ms with | the headset's bound; measure first |

Memory: a cube with its levels is about 520 KB (graphics-options.md, "The probe"); four views hold four.

## Rules and limits

| Rule | Meaning |
|---|---|
| Retail is untouched | Retail plans no stage of this page; a marked program under `reflections::no_march` returns the cube's texel, and `render.compare` of a Retail capture against master's shows no differing pixel |
| Halo 2 levels are untouched | no scope, no stage and no probe of this page where `FrameScene::halo1` is clear; their programs' text does not change |
| The fetch only | no slice changes a tint, a mask, a brightness or a blend; a look change belongs to the family's slice in h1-shaders.md |
| Render only | no row reaches the scene, the guest or the simulation (graphics-options.md, "Rules and limits") |
| Caps are constants | faces a frame, mirrors a view, the cube's size: constants per platform, never a governor |
| No quiet fallback | a marked pass with no group to bind logs once by name and draws the cube |

What it cannot show: transparents and dynamic lights in any reflection; objects in the probe at Planar; anything nearer a surface than the probe's centre (a big floor reads the room from the camera's point, not its own); a sloped or stepped water surface in a mirror; more than two mirrors a view.

## Checks

| Check | How | Shows |
|---|---|---|
| Stages | `render.frame` at each row: `reflection_view`, the faces (`opaque~mirror` slots), `probe mips`, the mirrors (`mirrored`), `reflection_copy`, `reflection_march` | each row plans what the table says; Retail plans none |
| Water | `render.stats` `native_mirror_lake_{replays,draws,empty}` on a level with a sea | the mirror is drawn and not empty |
| Probe readout | `render.stats`, `reflections.probes`: per view `{view, centre, faces_drawn, whole, age_frames, objects}` (`probe::stats`, the last display frame's), and `reflections.marked_draws {probe, mirror, cube}` (`reflections::marked_draws`, since the start, by what the rows bound for the draw held) | which draws read what |
| Probe picture | `render.reflection_probe {view, out}`: the cube as an upright cross PNG (`probe::cross`), in the agent cache's `frames` unless `out` names a path | the cube holds the level, right way up |
| Rows side by side | `settings.set` on `graphics.reflections`, a `render.capture` under each, and `render.compare` | Planar differs from Retail only inside marked pixels |
| Cost | `profile.gpu {passes: true}` | the cost table, measured, in a dated note |
| Identity | GPU test: the probe filled with the material's own cube (z turned), radius 0 | the live path equals Retail within 1/255 |
| Studio | `view.snapshot {camera, out}` of a level per row; `shader.preview` and `model.render` of each tag a slice touches | the renders a lane attaches; `shader.preview` stays Retail (no scene to probe) |

The two readouts are in the agent API because every slice's acceptance needs them ([agent-api-render.md](../../extensions/agent/agent-api-render.md), "`render.stats`" and "`render.reflection_probe`").

## Slices

One lane each, in order. A lane writes code and tests and attaches the checks; the coordinator runs the game. Slices 1 to 6 need no Halo 1 family; 7 to 9 follow h1-shaders.md's slices.

| # | Slice | Needs | Files | Tests | Accept |
|---:|---|---|---|---|---|
| 1 | **Water on the stem.** Built. A converted `swat` with a ripple lands on `water\water_pool`, which `h1_contract::shader::is_water_template` (`world::is_water_template`) accepts; its flat part is a `WaterPlane` (`layers_load::water_planes`), its stage-1 cube a pool stage (`program::pool_stages`), and `lake::plan` mirrors it at Planar and Full, not at Retail. Nothing needed fixing; the water rule moved to `h1-contract` so the converter's test calls it | none | `h1-contract/src/shader.rs`, `h1-convert/src/shad.rs`, `native-render/src/{world.rs,layers_load.rs}` | `shad::tests::only_the_water_pool_stem_is_a_water_template`; `shad_rebuild::every_halo1_shader_and_sky_shader_rebuilds` (discs): every `swat`, and nothing else, lands on a water template; `layers_load::tests::a_flat_water_pool_part_is_planned_a_mirror_at_planar_and_none_at_retail` | live, the second campaign level's shore: `native_mirror_lake_draws` above zero at Planar, zero at Retail; `render.compare` differs only in water pixels |
| 2 | **The level flag and the probe's site.** Built. `FrameScene::halo1` (`render_bridge::scene_step`, from `halo1_level`); `probe::sites` per game view at Planar and Full; one cube per view (`Targets::with_probe`, `probe_view(view)`); the shared face budget (`probe::Rota`); VR's shared cube (`Targets::share_probes`, `probe::Schedules::plan`); `reflection_view` and the early rows (`reflections::plan_early`, `Targets::early_view`); the late rows at Planar for a probed view | none | `frame-scene/src/{scene.rs,builder.rs}`, `render-bridge/src/scene_step.rs`, `native-render/src/frame_graph/{probe,reflections,targets}.rs`, `frame_graph.rs` | `probe::tests`: `a_halo1_scene_plans_a_probe_per_view_at_planar_and_a_halo2_scene_keeps_its_rule`, `four_views_share_two_faces_a_frame_in_turn`, `two_eyes_plan_one_cube`; `reflections::tests`: `the_early_stage_precedes_the_views_first_stage_and_writes_no_march`, `probes_plan_the_late_rows_at_planar_and_retail_plans_none` | `render.frame` on Blood Gulch lists `reflection_view`, the faces and `probe mips` at Planar, none at Retail; a Halo 2 level's frame report is unchanged |
| 3 | **The readouts.** Built. `render.stats`' `reflections`: `probes` from `probe::Schedules::stats` (each view's faces drawn and when, published by the display walk, `probe::publish`), `marked_draws` counted in `reflections::bound` by the rows the walk noted for the stage (`reflections::rows_scope`: early rows, late rows, none); `render.reflection_probe` through `render.target`'s reader (`target_tap::TapSource::Probe`, `Walk::read_probe`, the six faces read with `gfx::readback::try_read_texture_layer` and laid out by `probe::cross`) | 2 | `agent-proto-render/src/render.rs`, `game-render/src/{render_agent,render_probe,render_target}.rs`, `native-render/src/{target_tap.rs,frame_graph.rs}`, `frame_graph/{probe,reflections,targets}.rs`, `gfx/src/readback.rs`, `docs/extensions/agent/agent-api-render.md` | `agent_proto` `the_reflection_readouts_round_trip`; `render_probe::tests::the_reflection_counters_reach_the_wire`; `agent` `render_reflection_probe_is_listed_checks_its_params_and_writes_the_cross`, `render_frame_and_stats_through_the_socket`; `probe::tests::{the_stats_count_each_views_faces_and_their_age, the_cross_lays_the_faces_out_upright}`; `render_target::tests::a_probe_ask_is_read_at_the_frames_end`; `target_tap::tests::only_the_scene_snapshot_is_an_engine_texture` | the cross PNG of Blood Gulch shows the canyon and sky, upright |
| 4 | **Objects on the stems.** Built. `probe3_scope`; the layer-3 mask that leaves engine textures out (`probe3_stages`); the compile memo keyed by the scope (`PassInputs::live_cubes`); group 2 bound on the opaque objects stage (`ObjectsPass::record`, `reflections::bind`), whose stages before the view's copy read its early rows (`Walk::stage_with`); the live-cube seam (`game_render::live_cubes`) and its Halo 1 claim (`crates/games/h1-render`, registered by `boot`) | 2 | `shaders/tests/ssr.rs`, `native-render/src/{program.rs,object_program.rs,object_program_gpu.rs}`, `game-render/src/{live_cubes.rs,native_objects_glue.rs}`, `games/h1-render`, `apps/boot` | `shaders` `ssr::a_layer3_reflection_reads_the_probe_and_the_normalisation_cube_stays` (golden `ssr_probe3.wgsl`), `ssr::under_the_early_rows_a_probe_holding_the_cube_draws_retails_pixels` (GPU identity); `object_program::tests::{a_live_cube_levels_layer3_cube_reads_the_probe_and_any_other_levels_is_unchanged, the_normalisation_cube_is_never_marked}`; `live_cubes::tests::a_level_is_claimed_by_its_marker_and_unclaimed_without_one`; `h1_render::tests::a_converted_level_is_claimed_and_a_halo2_level_is_not` | Blood Gulch at Planar: a held weapon in third person and the Warthog differ from Retail inside their masked pixels only; `marked_draws.probe` above zero; Retail compare clean |
| 5 | **First person.** The first person's marked passes bind the early rows with radius 0; no march | 4 | `render-bridge/src/native_first_person.rs`, `game-render/src/native_first_person_glue.rs`, `object_program_gpu.rs` | `render-bridge` `tests/native_first_person.rs`: the first person's draws bind the probe group on a Halo 1 scene and the no-probe group at Retail | two Planar captures, facing the sky and facing a cliff: the weapon's masked pixels differ between them and equal each other at Retail |
| 6 | **World and glass on the stems.** `probe3_scope` on the world's layer 3; the sorted `one_alpha_env` mark; a water part that is not flat reads the probe | 4 | `native-render/src/look.rs`, `program.rs`, `layers_load.rs` | golden WGSL; GPU test through `walk` (`world_layers_gpu/frame_graph.rs`): a marked world batch binds the early rows; stereo single-pass readiness holds for a level with none marked | a reflective `senv` wall and a glass pane differ from Retail at Planar inside their pixels; a Halo 2 level's capture is unchanged |
| 7 | **The family's fetch.** `h1/reflection.wgsl`, `reference/reflection.rs`, group 2 and the `reflects` key bit; `h1::world` water planes | h1-shaders slice 2 (built) | `h1-render/src/{reflection.wgsl,reference/reflection.rs,pipeline.rs,world.rs,objects.rs}` | `h1-render/tests/h1_reflection.rs`: reference against WGSL on a grid; the identity test; a look with no cube keeps two groups | each family slice of h1-shaders.md (6, 8, 9, 10) calls the module and attaches a Planar render beside its Retail one |
| 8 | **Families in the replays.** `h1::objects::ObjectStage` and the family's world batches draw in a mirror and a probe face (`Stage::mirrors`, `record_mirrored`, turned winding) | 7, and the first opaque family (h1-shaders 8 or 10) | `native-render/src/h1/{world.rs,objects.rs}`, `frame_graph/mirror.rs` | GPU test through `walk`: a family batch is recorded again under `Replay::Mirror` and `Replay::Probe` with the replay's rows | the probe's cross PNG and a lake mirror show a level's family surfaces |
| 9 | **Full: objects in the cube; `senv` marches.** `Replay::Probe` with the sphere rule at Full; the native `senv` reflection as a second draw after the copy | 2 for the objects; 7 and h1-shaders 10 for `senv` | `frame_graph/{probe,mirror}.rs`, `h1/environment.rs`, `h1/world.rs` | `probe::tests`: an object holding the centre is left out, another is drawn, none at Planar; GPU test: the split `senv` equals the folded one where the march finds nothing | Full: a Warthog beside the player shows in the weapon's reflection; a reflective floor shows a box standing on it; `reflection_march` is timed |
| 10 | **Budgets and the measure.** Per-platform constants (`reflections::Budget`); Quest's caps and its page offering no Full; the dated cost note | 1 to 6 | `native-render/src/frame_graph/{probe,lake}.rs`, `options.rs`, `game-core/src/graphics_options.rs`, `docs/rewrites/native-render/notes/` | `options::tests`: Quest's budget; the page's offered values per platform | the note holds `profile.gpu` rows for Retail, Planar and Full, 1 view and 4, and the cost table cites it |

## Evidence

| Fact | Label | Source |
|---|---|---|
| The lake mirror, the march, the probe and their fallback order | **Code** | `crates/engine/native-render/src/frame_graph/lake.rs`, `mirror.rs`, `reflections.rs`, `probe.rs`; `crates/formats/shaders/src/psh/ssr.rs` |
| On a Halo 2 level the probe is planned only at Full in a campaign, for one view, without objects; on a Halo 1 level per game view at Planar and Full | **Code** | `frame_graph::probe::sites`, the module's header |
| Only layer 8 is marked for the march; an object's probe bit follows it | **Code** | `program::march_scope`, `object_program::compile_object_pass`, `frame_graph::reflections::LAYER` |
| A water template is a `water` folder in the template's path | **Code** | `crates/games/h1-contract/src/shader.rs` (`is_water_template`, re-exported by `native-render/src/world.rs`) |
| `swat` converts to `water\water_pool`; `soso` and `senv` with a cube to `tex_bump_env`; a change-colour `soso` to `tex_bump_env_four_change_color`; glass to `one_alpha_env` | **Code** | `crates/games/h1-convert/src/shad.rs` (`WATER_POOL`, `TEX_BUMP_ENV`, `TEX_BUMP_ENV_FOUR_CHANGE_COLOR`, `ONE_ALPHA_ENV`) |
| `tex_bump_env` reads its cube in layer 3 (`lightmap_env`, stage 1) and has no layer 8; `tex_bump_env_four_change_color` reads it in layer 8 | **V** | `h2 shader coagulation.map <the Chief's visor and armour shaders> --disc <iso>` |
| Halo 1's `soso` and `senv` reflection terms | **E** | `0x6f340`, `0x75c10` ([reference](notes/2026-12-05-h1-shaders-reference.md)) |
| The family's pipelines hold two bind groups | **Code** | `crates/games/h1-render/src/pipeline.rs` (`Layouts`) |
| First-person parts draw in world space with the game view's camera, in an auxiliary depth range | **Code** | [native-objects-first-person.md](objects/native-objects-first-person.md), `render_bridge::native_first_person` |
| A Halo 1 level is known by its `ltmp` marker | **Code** | `crates/engine/engine/src/render/object_lighting/light.rs` (`halo1_level`), claimed for live cubes by `crates/games/h1-render` |
| Each VR eye draws its own mirror; the march stays per eye | **Code** | `frame_graph/lake.rs` (header), [stereo-single-pass.md](stereo-single-pass.md) |

## Not verified

- That a converted level's water reaches `lake::plan` in a running game: its parts' flatness within `world::WATER_FLAT` on the disc's levels, and the mirror's replay holding the level. The unit tests hold the chain from the stem to the plan; slice 1's live line shows the rest.
- Which stage the first person's marked passes bind today. Slice 5 reads the code and fixes it.
- That Halo 1's vertex programs give the cube a world-space reflection vector (`soso` program `0x0a`, `senv`'s). Read with h1-shaders.md's slices 8 and 10; until then the stems' vectors are Halo 2's.
- The look of a live image under Halo 1's terms: its cubes are painted bright, and `senv`'s `cube^8` highlight expects them, so a live image may read dimmer than Retail. No gain is designed; the owner judges captures from slices 4 and 6. Battle Creek's creek at Planar reflects its canyon much darker than Retail's blue ([the note](../../apps/app/notes/2026-12-18-split-screen-perf.md)).
- Every cost in "Cost".
- That every object of a converted level reaches layer 3 with its cube on a bitmap stage in a running game; slice 4's live line (`marked_draws.probe` above zero at Planar) shows it.
- That binding group 2 on layer-3 passes keeps the stereo single-pass run on a Halo 1 level (stereo-single-pass.md keeps a marching stage per eye; a probe read marches nothing).
- Whether a layer-3 object pass on a sorted or faded draw takes another program that also holds the cube.

## Related

[h1-shaders.md](h1-shaders.md), [graphics-options.md](post/graphics-options.md), [native-water-fog.md](world/native-water-fog.md), [native-objects-first-person.md](objects/native-objects-first-person.md), [stereo-single-pass.md](stereo-single-pass.md), [quest.md](../../apps/h2host/quest.md), [agent-api-render.md](../../extensions/agent/agent-api-render.md), [multiplayer-sandbox.md](../../games/h1/multiplayer/multiplayer-sandbox.md).
