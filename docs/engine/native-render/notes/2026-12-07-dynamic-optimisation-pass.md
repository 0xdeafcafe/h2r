# Dynamic lighting and clouds: optimisation pass

Evidence for [post/clouds.md](../post/clouds.md), [lighting/dynamic-gpu-memory.md](../lighting/dynamic-gpu-memory.md) and [lighting/live-sun-facing.md](../lighting/live-sun-facing.md).

## 2026-12-07: the measured frame

Lab Mac (M1 Max), Coagulation, camera behind base A, `profile.gpu` 4 s with passes, commit `210aab258e`. Few frames per window and a large resolution: trust the ratios. GPU ms a frame:

| Lighting | Frame | Largest passes |
|---|---:|---|
| Retail | 44.2 | Glamour 16.3 (composite 8.3, blur h 3.6, v 2.9, bright 0.8); world 10.8 (culled 7.4, depth pyramid 3.4); fog other 5.1 (native glow 3.4, depth words 1.75); layers 3.75; objects 2.4 |
| Evolved | 53.9 | + contact occlusion 7.6 (apply 5.9, occlusion 1.75), glow post 3.0 |
| Dynamic | 73.3 | world culled 20.7; volumes 12.3 (grid 9.5, apply 2.8); contact apply 5.4; cascades 0.8 |
| Dynamic + reflections | 88.0 | world culled 29.5; volumes 16.7 (grid 12.7) |
| Dynamic + reflections + clouds | 107.6 | clouds 24.8 (shafts 13.9, march 9.2, resolve 1.0, composite 0.7) |

Reproduce: `h2 lab run --host lab-mac --branch <branch> --level coagulation --serve --build-env H2_OPT=2`, then `h2 lab agent <job> profile.gpu '{"ticks":240,"passes":true}'` under each Lighting value.

## Changes and estimates

Estimates, not measured; the lab run of the branch settles them.

| Change | Code | Estimated saving | Risk |
|---|---|---|---|
| Clouds march one history texel of each 2x2 a frame (Bayer over 4 frames), resolve reprojects the rest | `clouds.wgsl` `fs_march`, `fs_resolve`, `march_phase`, `sparse_of`; `clouds.rs` `sparse_size` | march 9.2 to about 2.3 ms | a fast turn blurs the 3 in 4 texels not marched that frame until their march (clamped to the march's neighbourhood) |
| Shafts: a source made once a march texel, one filtered fetch a tap, at the march's size; not drawn where the froxel grid drew | `clouds.wgsl` `fs_shaft_source`, `fs_shafts`, `fs_composite` | 13.9 to about 0.3 ms (none under Dynamic) | under Dynamic the sky's rays are the froxels' alone |
| Soft sun: the nine-tap tent as four gather compares | `shaders/psh/wgsl.rs` `xps_sun_lit_soft` | about 1 to 3 ms of the world's 13 extra under Dynamic | none: the same weights |
| Decorator uniforms in the arena; served pyramids' own group; contact AO, reflections, smoke, frozen maps and accumulation groups kept | see [dynamic-gpu-memory.md](../lighting/dynamic-gpu-memory.md) | CPU: tens of buffers and groups a frame less; no GPU time | a kept group holds its textures until it goes |

What was checked and needs nothing: the atmosphere's LUTs are drawn only when the look or the sun changes (`Atmosphere::record`); the live bounce reads nothing back to the CPU; the sky numbers' readback runs once a sky refresh.
