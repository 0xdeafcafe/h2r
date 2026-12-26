# Native depth of field

Status: Partly built. The state, the blur steps, the weights and the blur's targets (5 and 6) are retail's; the split by depth is a depth test on the scene, not retail's two renders. Not yet seen on a running game.
Code: `crates/engine/sim-script/src/natives/cinematic.rs` (`set_depth_of_field`), `crates/engine/engine/src/hs_runtime/host.rs` (`CinematicHost`), `crates/engine/engine/src/depth_of_field.rs`, `glow.rs` (`depth_of_field_combiner`); `crates/engine/render-bridge/src/native_post.rs` (`depth_of_field`), `one_frame/late.rs`; `crates/extensions/game-render/src/native_post_glue.rs` (`depth_plan`); `crates/engine/native-render/src/glow.rs` (`Draw::lerp`, `Draw::depth`). Tests: `sim_bridge::sim_native::hs_differential::builtins::evaluator_methods_match_the_lifted_evaluators`, `engine::depth_of_field::tests`, `native_post_glue::tests::the_blur_is_in_the_texels_of_targets_five_and_six`, `native_post_glue::tests::the_relax_shot_draws_a_far_blur_over_the_view_beyond_the_focus`, `native_post_glue::tests::each_side_blurs_only_its_own_half_of_the_depth`.
Switch: `impl.render.native` (on), listed in [switches.md](../../../runtime/switches.md).

A cutscene script's `cinematic_screen_effect_set_depth_of_field` blurs what is nearer or farther than a focus distance. The native post draws it after the view's scene, with the glow's blur.

```mermaid
flowchart LR
  S[script 0x2ab210] --> C[cinematic::set_depth_of_field]
  C --> H[CinematicHost]
  H --> R[record 0x5093e0 +0xd8..0xf8]
  R --> U[0x1fd20 each frame: +0x3c..0x48]
  U --> P[engine::depth_of_field::plan]
  P --> D[glue depth_plan: down-sample, blur, depth-tested lerp]
```

## What the guest does

| Step | Entry or owner | What it does |
|---|---|---|
| Set | `0x2ab210` via `cinematic::set_depth_of_field` | With a screen-effect record, the host writes focus at `+0xd8`, clamping negative values to zero. A negative or NaN duration leaves that side unchanged. Each other side gets its blur endpoints (near `+0xdc/+0xe0`, far `+0xec/+0xf0`) and start and end times. The end uses the double clock at `[0x004858a0]` plus the duration before rounding to single precision. |
| Update | `0x0001fd20`, every frame (`render_bridge::fade_record`) | each side's blend `(clock - start) / (end - start)` clamped to 0..1; `+0x3c` set when either blur is above 0, `+0x40` the focus, `+0x44` the near blur, `+0x48` the far blur |
| Scene wrapper | `0x00013680` | with `+0x3c` set, the focus above 0, no view kind 5..7 (`0x00016ac0`) and a full-screen single view (`0x00022710`): `render_scene_passes` twice (the depth clip at the focus over the far plane times `[0x0045dd40]`, set by `0x00013450`: the far half into the view, the near half into target `0x12`), then `0x00021a80(near, far, focus)` |
| Draw | `0x00021a80` | for each side with a blur above 0 (near first): a one-tap down-sample into target 5 (`0x00021c02`), `0x000211a0` on it (EAX 5, the other buffer 6, `0x00021c22`) (the blur as the step count, scale 1.0, growth 0, the screen effect's blur combiner), and the result blended over the view by the constant alpha `pow(min(blur, 1), 0.33)` (`[0x0045e500]`) |

## What the native post does

`engine::depth_of_field::plan` reads `+0x3c..0x48` ([`State`]), applies the wrapper's gates and gives each side's blur arguments, its weight and the split `focus / far * [0x0045dd40]` ([`focus_depth`]). `one_frame/late.rs` calls it after the flare pass, where the wrapper's `0x00021a80` ran, for the primary full-screen view.

The glue (`depth_plan`) turns it into `glow::Draw`s on the guest's targets 5 and 6 (`DOF_TARGETS`, 320 by 240 `LIN_A8R8G8B8`; the glow's 7 and 8 are 160 by 120), in the glow's pass (`GlowPass`). The plan's `down` and `other` sizes are 5's and 6's, so the blur's spread (`fraction * scale` of a target's texels) and the down-sample's and composite's scales (view over target) are retail's. The test `the_blur_is_in_the_texels_of_targets_five_and_six` pins the kernel:

| Draw | Is |
|---|---|
| down-sample | view to target 5, one tap, the one-stage combiner (`glow::depth_of_field_combiner`: `[0x0048503c]` `0x11001`, `[0x00484f88]` 8, `[0x00484f8c]` `0x1800`) |
| blur steps | `glow::blur` with `BlurArgs { steps: blur, scale: 1.0, growth: 0 }`, the blur combiner at strength 0, `y` 0 |
| composite | the result to the view through the one-stage combiner, `Draw::lerp` the weight (constant colour over its inverse), `Draw::depth` the split: the near side where the stored depth is at most it (`DrawDepth::at_or_nearer`, `GreaterEqual`), the far side where it is at least it (`DrawDepth::at_or_beyond`, `LessEqual`) |

The GPU's depth test puts the fragment first: the quad sits at the split and passes where `split <op> stored`. The stored depth grows away from the eye (the scene draws `LessEqual`), so the far side's compare is `LessEqual` and the near side's `GreaterEqual`. The test `each_side_blurs_only_its_own_half_of_the_depth` checks a subject nearer than the focus and a background beyond it against both composites (`DrawDepth::passes`).

A side the host cannot draw is a gap, `post: depth of field: <cause>`, logged once; `render.scene` counts `post_depth_of_field`.

### The worked example

01b_spacestation, "Relax, would ya?" (`x02_0050_jon`): `x02_01_dof` runs `(cinematic_screen_effect_set_depth_of_field 0.85 0.0 0.0 0.0 0.5 0.5 0.0)`. The focus is 0.85, the near blur 0, the far blur 0.5 over 0 seconds: one side, the far one, weight `0.5 ** 0.33` (0.7955), one blur step of half a spread, split at `0.85 / far * 16777215`. The test `the_relax_shot_draws_a_far_blur_over_the_view_beyond_the_focus` pins that draw list. The other 01b calls are `x02_07_dof_01` (focus 1.5, near blur 1 then 0.5 over 0.5 s, far blur 0 then 1) and `x02_08_dof` (focus 5.0, far blur 1).

## Not the same as the guest

- The guest renders the scene twice and blurs each half on its own, so a near object's colour never bleeds into the blurred far half, and the near half is feathered by an alpha written from depth (the first quad of each side, `0x00021b11`, `0x00021e3f`, not ported). Here one blur of the whole view is drawn only where the stored depth is on that side of the split. A bright near silhouette can tint the far blur at its edge.
- The split reference is the W-buffered stored depth (`floor(split) / [0x0045dd40]`, as `flare_gpu::reference`); a Z-buffered scene would need `weather_quad::depth`.
- The wrapper's byte argument (`bl`, `0x00013680`) is taken as 0, as it is for a game view.

## Not verified

- A frame from 01b's "Relax, would ya?" and 05a_deltaapproach's intro with the effect on and off, and the stored depth's convention at the split (`agent api render.frame`).

## Related

[native-post.md](native-post.md), [native-screen-effects.md](native-screen-effects.md), [native-post-frame.md](native-post-frame.md).
