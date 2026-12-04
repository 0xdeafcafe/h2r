# Glamour: bloom, sun glare and a mild grade

Status: built; the passes are not yet measured on the lab Mac, the cost below is an estimate.
Code: `crates/rewrites/native-render/src/glamour.rs` (`Glamour`, `Look`, `Params`, `sun_uv`), `glamour.wgsl`, `frame_graph.rs` (`walk_with`, `Walk::glamour`), `frame_graph/targets.rs` (`Targets::glamour`), `options.rs` (`Glamour`), `gpu.rs` (`GpuWorld::sun_frame` notes the sun and boosts its block), `sun_world.rs` (`SunBlock::boosted`), `frame_graph/reflections.rs` (`plan`, `glass_march`), `frame_graph/targets.rs` (`Targets::glass_view`); `crates/formats/shaders/src/psh/wgsl.rs` (`SUN_WGSL`, `xps_sun_boost`, `xps_sun_receive`) and `psh/ssr.rs` (`March::glass`, `xps_ssr_fresnel`); `crates/extensions/game-core/src/graphics_options.rs` (`GLAMOUR`), `content/ui/settings/graphics.yaml`. Tests: `glamour::tests`, `options::tests`, `sun_world::tests` (`the_boost_rides_...`), `reflections::tests` (`glamour_plans_a_view_only_stage_without_the_march`), shaders `ssr`/`sun` tests, `graphics_options::tests`, `setting_defs::tests::every_graphics_row_defaults_to_retail`, `setting_feed::tests`.
Switch: `H2_GLAMOUR` (see [switches.md](../../../runtime/switches.md)).

Glamour is a post layer over the scene's colour that makes the game read brighter and richer in a headset, where retail's 8-bit, low-contrast frame looks dull. It is an enhancement over retail: the Graphics page's Glamour row (`graphics.glamour`, Off or On) turns it on, it defaults to On, and Off draws the retail look. It reads and writes pixels only, so `render.scene`'s hash and the simulation do not move with it ([graphics-options.md](graphics-options.md)).

## Where it runs

Beside Edge anti-aliasing: after the last game view's last op and its graph stages, before the HUD and the UI (`walk_with`, `grade_after`). Edge runs first when both are on, so the bloom reads smoothed edges; the cloud layer ([clouds.md](clouds.md)) runs before both, so its bright tops bloom. A stereo draw walks the frame once per eye ([`immersive::walk_eyes`](../../../extensions/game/vr-head-look.md)); each eye has its own `Targets` and so its own copy and bloom textures, and its own camera for the sun's place on screen.

## What it draws

| Pass | Target | What it does |
|---|---|---|
| bright | 1/4 size, `Rgba16Float` | four bilinear taps over a 4 by 4 footprint, the highlight above `Look::threshold` (soft knee) kept |
| blur h, blur v | 1/4 size | nine-tap gaussian in five bilinear taps |
| down | 1/16 size | four bilinear taps of the 1/4 level |
| blur h, blur v | 1/16 size | the same gaussian: the wide glow |
| composite | the scene's colour | scene copy plus both levels at `near_gain` and `far_gain`, the sun glare, the highlight shoulder, a blend towards a smoothstep S curve (`contrast`) and saturation about luma |

Seven passes in all; the full-size work is one scene copy and the composite, bloom touches 1/16 and 1/256 of the pixels per level.

| Part | Behaviour | Code |
|---|---|---|
| Bloom | highlights (sky, glass glints, bright lamps and the sun's disc) bleed a soft glow; mid tones add nothing | `glamour.wgsl`, `bright`, `fs_composite` |
| Sun glare | a warm halo and core at the sun's screen position, scaled by how bright the wide bloom is there, so a wall in front of the sun hides it | `fs_composite`, `glamour::sun_uv` |
| Shoulder | colour is unchanged below `Look::shoulder` and rolled off above it, so the added light never clips to flat white | `fs_composite` |
| Grade | contrast 0.18 and saturation 1.12, the mild lift | `Look::GLAMOUR` |

The sun's direction is the world's own, noted by `GpuWorld::sun_frame` when the Dynamic lighting stage records its frame (`glamour::note_sun`) and cleared at the start of each walk; `sun_uv` projects it through the view's clip rows (`c[0]`, `c[1]`, `c[3]`, as `SunBlock::new` reads them), so each eye places it from its own camera. With no sun bake or retail lighting there is no glare, only bloom, shoulder and grade.

## Cost

Estimate, **S** (verify with `profile.gpu` on the lab Mac: the stage is named `glamour`): about 0.5 ms a frame at 4x, per eye in a headset; most of it is the scene copy and the composite. Textures are made at the first frame of a size and reused.

## The sun and the glass

Both boosts are parameters of the translated programs, set by the same row (`graphics.glamour`); Off writes zero and is retail's block and view, bit for bit.

| Boost | Where | Behaviour | Value |
|---|---|---|---|
| Dynamic sun | `SunBlock::light.w` (`SunBlock::boosted`, from `glamour::sun_boost`, noted per walk by `note_enabled`) | `xps_sun_boost`: the world's direct lightmap page `D` in `I + D * S` is scaled by `1 + g` and warmed (green by `1 - 0.1g`, blue by `1 - 0.3g`), so a sun-lit surface is stronger and warmer against its shade. An object's lit pass gets `xps_sun_receive`'s lit side scaled by `1 + g * share * lit` (brightness only, no warmth). Only where Dynamic lighting runs: no sun bake, no block, no boost | `Look::sun` 0.35 |
| Glass | `March::glass` in the reflection view's `reach.z` | `xps_ssr_fetch` scales the fetched reflection by `1 + glass * F`, `F = 0.25 + 0.75 (1 - cos)^5` (Schlick). `cos` is the surface's angle to the eye from the view ray `i` and the reflection `R` alone, `sqrt((1 - R.i) / 2)`, so no normal is needed | `Look::glass` 1.2 |

The glass class is the passes the Reflections march already marks: a cube reflection fetch (`CUBEMAP`, `DOT_RFLCT_SPEC`, `DOT_RFLCT_SPEC_CONST`, `DOT_STR_CUBE`, projective with a cube bound) compiled in the env-map layer (layer 8, `reflections::LAYER`; `PixelOptions::ssr`, `psh::ssr::reflection_stages`). Glass and visors are drawn there; other env-mapped surfaces of the layer (shiny armour) are the same class, as the translated programs do not name a material.

The boost is on the fetch only, so the pass's own tint, mask and Fresnel combiners still weigh it, and a surface with no cube reflection is untouched.

The view uniform is written by the `reflection_copy` stage.

With Reflections Full it also copies the scene and marches as before; with Glamour On and Reflections below Full the stage is still planned, copies nothing, writes the view with no march steps (`glass_march`) and the frame binds one-texel copies (`Targets::glass_view`). A program in a frame with no view uniform binds the all-zero view, whose boost is 0. Cost: the sun boost is a few multiplies per sun-lit fragment; the glass boost is one Fresnel (a normalise, a square root, a few multiplies) per marked cube fetch, and no extra pass or texture copy. Both run per eye, from the eye's own camera. Not measured on the lab Mac.

## What it does not change

The translated programs' other terms (the lightmap's indirect page, fog, local lights) and the materials themselves are untouched; glass glints also bloom because they are bright.

## Tuning

`Look::GLAMOUR` holds every constant (threshold, knee, gains, shoulder, contrast, saturation, glare strength, tint and radius, the sun and glass boosts); `glamour::tests::the_look_is_a_mild_grade` bounds them.
