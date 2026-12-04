# Single-pass stereo

Status: Partly built. `world`, `objects` and the `lights` stage's unshadowed passes draw both eyes in one multiview pass on a device with `MULTIVIEW`, under Retail, Vibey and Dynamic lighting; every other stage walks each eye. Not yet run on a headset.
Code: `crates/rewrites/native-render/src/stereo/single_pass.rs` (`multiview`, `EyeViews`, `eye_views_wgsl`, `Layered`, `program_source`, the sun's per-eye block helpers), `crates/formats/shaders/src/vsh/wgsl.rs` (`VertexOptions::stereo_rows`, `vs_stereo`), `crates/formats/shaders/src/psh/wgsl.rs` (`SUN_WGSL`'s `xps_eye` and the second eye's rows), `crates/rewrites/native-render/src/program.rs` (`stereo_fragment`), `crates/rewrites/native-render/src/sun_world.rs` (`SunBlock::with_right`), `crates/rewrites/native-render/src/frame_graph/stereo_run.rs` (the runs), `Stage::stereo` / `Stage::record_stereo` in `native_world_glue.rs`, `native_objects_glue.rs` and `native_lights_glue.rs` (`RunPass`), `light_gpu.rs` (`LightGpu::stereo_ready`, `stereo_uniforms_layout`), `crates/platform/gfx/src/context.rs` (the feature and view count). Tests: `crates/rewrites/native-render/tests/stereo_gpu.rs`, `crates/formats/shaders/tests/vsh.rs`, `stereo::single_pass::tests`.
Switch: none.

The stereo draw ([vr-head-look.md](../../extensions/game/vr-head-look.md), "The stereo draw") walks the whole frame once per eye (`frame_graph::walk_eyes`): every stage records, encodes and draws twice. A multiview pass draws both eyes from one recording: one draw call reaches both layers of a two-layer target, and the program picks its eye's camera by `@builtin(view_index)`. The rule: a stereo layer is texel for texel what the eye drawn alone gives.

## What wgpu offers here

| Piece | wgpu 30.0.2 (Cargo.lock) |
|---|---|
| Feature | `Features::MULTIVIEW`; on Metal from `supportsVertexAmplificationCount` (Apple silicon: 2 views) |
| View count | `Limits::max_multiview_view_count`, 0 by default: `GfxContext::new` asks for the adapter's when it offers the feature |
| Pass | `RenderPassDescriptor::multiview_mask` `0b11`; attachments are `D2Array` views of 2 layers (`Layered::array`) |
| Pipeline | `RenderPipelineDescriptor::multiview_mask` `0b11` (`MULTIVIEW_MASK`) |
| Shader | `@builtin(view_index)`, Metal's `amplification_id`; Metal routes view n to layer n |
| Not offered | `SELECTIVE_MULTIVIEW` (a mask with gaps) on Metal; only `0b11` is used |

Instanced stereo (an instance per eye, a viewport or layer each) is not needed while multiview is offered; WGSL has no layer output, so it would need a side-by-side target, which the frame's whole-target ops (clears, the edge pass) cannot share.

## How a stereo program reads its eye

```
 EyeViews (uniform)            program
 ┌──────────────────────┐      eye_row(view_index, i)   multiview pipeline
 │ left  c[0..18]       │ ───▶                          (both layers)
 │ right c[0..18]       │      eye_row(mono_eye(), i)   one eye's pipeline
 └──────────────────────┘      (STEREO_EYE override)    (the per-eye walk)
```

- `EyeViews::of([left, right])` packs each eye's `ViewInputs::constants`, the view registers the eye's walk gives (`frame_graph::view_inputs`): the view-projection rows, the viewport, the fog registers.
- `eye_views_wgsl(group, binding)` declares the block, `eye_row(eye, i)` and `mono_eye()`. One module serves both pipelines: the multiview one passes `view_index`, a per-eye one passes `mono_eye()` (its `STEREO_EYE` pipeline constant), so there is no second program.
- `Layered` is a two-layer target: `array` for the multiview pass, `layers[n]` for a pass that stays per eye, `layer_copy(n)` for a copy.

### The translated programs

A program translated in a `program::stereo_scope` (the world's sections, `compile_object_pass`) gets `VertexOptions::stereo_rows = 18`. Its `vs_main` text is the mono one, unchanged; the body moves into `xvs_vertex`, whose constant reads go through `xvs_c(i)`. The stereo entry, kept apart in `stereo_entry`, declares the eye block at `@group(0) @binding(2)` and is:

```
@vertex fn vs_stereo(@builtin(view_index) view, ...) {
    xvs_views[i] = eye_row(view, i)   for i in 0..18
    xvs_stereo = true                 xvs_c(i < 18) reads xvs_views
    return xvs_vertex(...)
}
```

`single_pass::program_source` appends the entry only on a `MULTIVIEW` device (naga rejects `view_index` otherwise). A `PipelineKey::multiview` pipeline draws with `vs_stereo`, `fs_stereo` (below) and mask `0b11`; the program's uniforms group binds `single_pass::eye_buffer`, which `write_eyes` fills once per run. There is one module per program and no second pipeline set: only the multiview variant of each.

### The fragment's eye

A stereo program's fragment reads its eye for one thing: the Dynamic sun's block. `program::stereo_fragment` splits the linked `fs_main` in two: `xps_fragment` holds the body, `fs_main` is a thin entry over it (the per-eye pipelines), and `fs_stereo`, appended with `vs_stereo`, takes `@builtin(view_index)`, sets the private `xps_eye` and calls `xps_fragment`. `gfx::pipeline::create_render_pipeline` picks `fs_stereo` for a multiview key whose program's entry is `fs_main`. A module with no `fs_main` of the translator's has no stereo entry and walks per eye.

### The Dynamic sun in a multiview pass

`SunBlock` (`XpsSun`) carries the fragment-to-world rows of two eyes: `inverse`, `offset`, `pixel` for view 0 and `right_*` for view 1. `xps_sun_world` picks by `xps_eye`; the cascades, splits and light are the eyes' shared ones (fitted to the cover, `GpuWorld::sun_frame`). The world stage's `record_stereo` builds the block from the left eye's view and the right's (`single_pass::set_second_eye`, set by the run), written once ahead of the run's draws. The objects' `sun_receive` and the world's lightmap stage read the same block.

The stages that stay per eye and read the block (the shadowed light passes, Dynamic's local-light receivers that cannot join) walk each eye with `xps_eye` 0, so the right eye's walk needs its rows first: `sun_frame` stashes the block both ways (`stash_sun`: both eyes with the left's first, and the eyes swapped). The walk writes the swapped one (`write_right_sun`) after the left eye's submits and before the right eye's, and the both-eyes one (`write_both_sun`) before each run after the first, which reads it again.

## What can go single-pass, and what blocks it

A stage can join a multiview pass when everything it reads per eye comes from `EyeViews` and everything it writes is the bound colour and depth. The audit of the stages a VR frame draws:

| Stage | Per-eye inputs | Blocker |
|---|---|---|
| `world` (`native_world_glue::WorldPass`) | view rows: read from the eye block by `vs_stereo`; the Dynamic sun's rows by `fs_stereo`; cull: once against the eyes' union (`immersive::stereo_cull_camera`), no occlusion pyramid in the run | single-pass under Retail, Vibey and Dynamic lighting. Per eye with texaccum |
| `objects` (`ObjectsPass`, `object_program_gpu::issued`) | `c[0..18]` read from the eye block by `vs_stereo`; the sun's rows by `fs_stereo` | single-pass (`LitObjects::stereo_ready`), under Dynamic lighting when the run's world stage wrote the sun's block (`single_pass::sun_block_stereo`). Per eye with a first-person aux depth, texaccum, a scene copy, a camera draw, or Dynamic lighting with no world stage in the run |
| `lights` (`RunPass`: Vibey's local lights, Dynamic's receivers) | `c[0..18]` read from the eye block by `vs_stereo` (the passes compile in a stereo scope, `light_look::compile`, `shadow_look::compile`); the sun's rows by `fs_stereo` (`xps_eye`) for a local receiver | single-pass (`RunPass::stereo`) when every pass has its multiview pipeline (`LightGpu::stereo_ready`) and, for a Dynamic receiver, the run's world stage wrote the sun's block. The passes sample no scene depth: the light's volume is drawn against the attachment's own depth. Per eye with render target 1 sampled in place, a shader gel's target, a shadow sequence (its caster run draws on target 9, its receivers compare the map it froze), the light probe, or a first-person part (its auxiliary depth puts its own `c[0..3]` in the uniforms) |
| `layers`, `decals`, `fog`, `water` | as `objects`; several take `t.depth.texture()` and make their own views or copies | each texture peek made layer-aware |
| `contact occlusion`, `clouds`, `smaa`, `glamour`, reflections' march | screen space over the eye's own colour and depth | stay per eye, on `Layered::layers[n]` |
| HUD overlay | each eye's HUD placement | already drawn once into the HUD layer when the HUD is its own layer |

### The frame graph's run

On a `MULTIVIEW` device, `walk_eyes` asks `stereo_run::run` for the runs: each run is a stage of the first game view on the scene targets whose `Stage::stereo` says yes and the stages after it that do too (a bind of the scene targets continues it; a stage this walk does not draw, for another lighting or cone setting, is passed over).

A frame has several runs where stages that stay per eye sit between the stages that join: the light passes come after the decals and the layers of the opaque block, so they are a run of their own. A run after the first needs `MIN_LATER_RUN` stages, since each run copies both eyes' colour and depth in and out.

No run means the per-eye walk, the fallback on every device without the feature. The capability picks it; there is no switch.

```
 left eye  ── ops before ──▶ submit
 right eye ── ops before ──▶ copy both eyes' scene colour+depth ─▶ Layered
                             (or the frame's clear, nothing drawn yet)
                             run: one multiview pass per stage
                             copy each layer back to its eye ─▶ submit
 per later run:
 left eye  ── ops between ─▶ submit
 right eye ── ops between ─▶ submit, then the run as above
 left eye  ── ops after ───▶ finish
 right eye ── ops after ───▶ finish (its report counts the runs)
```

The left eye's scene targets hold the runs' two layers (`Targets::stereo_layers`). Every stage between and after the runs reads its eye's own colour and depth as before, so the stages that stay per eye need no layer views. A run ends at the first op the graph's own work follows (contact shadows, the reflections' copy, the edge pass).

## Computed once per two-eye draw

Eye-independent work the eye walks share (`immersive::begin_eye_draw` numbers the draw):

| Work | Where it is shared |
|---|---|
| Sun cascades: fitted to the eyes' cover, drawn on the first walk | `gpu::GpuWorld::sun_frame`, `SunFrame::record` |
| Local-light faces (Dynamic lighting): planned from the draw's one offer, drawn on the first walk | `local_shadows::take_offer`, `SunFrame::record` |
| Sun tiles of the object shadows | `frame_graph::shadows` |
| Particle kernels: run once for the set | `frame_graph::particles` (`Pooled::updated`) |
| Vibey's light choice for the report | the reported walk only (`frame_graph::walk_with`, `reported`) |
| The HUD layer | the first eye's overlay stage |

Before `take_offer` kept the draw's offer, the first eye took it and the second eye and the scope ring planned no local lights, so the right eye drew no local-light shadows.

## Not verified

- The multiview pass on the M1 Max and the Quest stream: the GPU tests run where the adapter offers `MULTIVIEW`.
- The Dynamic sun in the multiview pass (`fs_stereo`, the two-eye block, the right-first write): written against `tests/stereo_gpu.rs` (`a_dynamic_lit_world_draw_in_stereo_equals_two_single_eye_draws`), not yet run on a GPU.
- The lights stage's run (`RunPass::stereo`, the second run, the both-eyes sun write between runs) and `a_light_draw_in_stereo_equals_two_single_eye_draws`: written without a GPU run.
- The saving of a stage moved to the multiview pass. The 1080p and 4K stage times ([notes/2026-12-03-gpu-stage-times.md](notes/2026-12-03-gpu-stage-times.md)) have `world` and `objects` scaling little with pixels, so their second-eye time is the candidate: about 2.3 ms and 1.6 ms a frame at 4K.
