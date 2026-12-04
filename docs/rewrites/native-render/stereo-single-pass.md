# Single-pass stereo

Status: Partly built. The device, the eye block and the two-layer target are built and tested; no game stage draws both eyes in one pass yet, and the frame graph still walks the frame once per eye.
Code: `crates/rewrites/native-render/src/stereo/single_pass.rs` (`multiview`, `EyeViews`, `eye_views_wgsl`, `Layered`), `crates/platform/gfx/src/context.rs` (the feature and view count). Tests: `crates/rewrites/native-render/tests/stereo_gpu.rs`, `stereo::single_pass::tests`.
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

## What can go single-pass, and what blocks it

A stage can join a multiview pass when everything it reads per eye comes from `EyeViews` and everything it writes is the bound colour and depth. The audit of the stages a VR frame draws:

| Stage | Per-eye inputs | Blocker |
|---|---|---|
| `world` (`native_world_glue::WorldPass`) | view rows staged per draw (`program::view_bytes`); GPU cull and two-phase occlusion against the eye's own depth pyramid | the pyramid and the late cull per layer, or a union cull |
| `objects` (`ObjectsPass`, `object_program_gpu::issued`) | `c[0..18]` written into every draw's 3 KB vertex block; first-person aux rows per eye (`aux_at_eye`) | the vertex translation (`shaders::vsh::wgsl`) reading view registers through `eye_row`; aux rows per eye |
| `layers`, `lights`, `decals`, `fog`, `water` | as `objects`; several take `t.depth.texture()` and make their own views or copies | each texture peek made layer-aware |
| `contact occlusion`, `clouds`, `smaa`, `glamour`, reflections' march | screen space over the eye's own colour and depth | stay per eye, on `Layered::layers[n]` |
| HUD overlay | each eye's HUD placement | already drawn once into the HUD layer when the HUD is its own layer |

Two frame-graph pieces are needed before the first stage moves: the eye targets' scene colour and depth as `Layered` (each eye's `Targets` on its layer, `Target::image_copy` at the layer), and a walk that draws a run of stereo stages once between the eyes' per-eye runs, submitting each eye's run so a stage's queue writes stay in eye order.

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
- The saving of a stage moved to the multiview pass. The 1080p and 4K stage times ([notes/2026-12-03-gpu-stage-times.md](notes/2026-12-03-gpu-stage-times.md)) have `world` and `objects` scaling little with pixels, so their second-eye time is the candidate: about 2.3 ms and 1.6 ms a frame at 4K.
