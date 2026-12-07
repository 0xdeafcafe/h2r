# Halo 3 bipeds: the ground solve (2026-12-06)

Research for [h3-bipeds.md](../bipeds.md), slice 6. Read on 2026-12-06 from the `h3` project (read-only copy, no analysis,
`scripts` probe `dis` and `dec`), at the base commit of the slice. It
settles the `S` marks of [Ground step](2026-12-06-h3-bipeds-research.md#ground-step-0x820e7118-0x820e7a38);
where it differs, this page is right. `in` is the input record (`r31`),
`def` the physics definition (`in +0x8`, `bipd +0x38c`), `v` the velocity.

| Item | Reading |
|---|---|
| Flags (`in +0xc`) | bit 0 ground physics, 2 airborne, 3 crouching, 4 gravity, 5 lateral damping, 6 other frame, 11 braking |
| Speed scale (`0x8236e12c`) | `fnmsubs(stun, penalty, 1) × full_speed`, for a `use_player_physics` biped; it lands in `in +0x20` and is applied in the solve (`k = in.+0x20 × s`); the animation velocity `in +0x154..` already carries it once (`0x820e1aa0..0x820e1ac8`), so a speed other than 1 applies twice, as `h3_sim::ground` does ([slice 7 note](2026-12-06-h3-bipeds-air-and-dead.md#findings-that-change-earlier-pages)) |
| Direction on flat ground (`0x820e7dd4`, normal `z > 0.001`) | `bx = fmsubs(fwd.x, a.x, fwd.y·a.y)`, `by = fmadds(a.y, fwd.x, fwd.y·a.x)`, `bz = a.z − fmadds(n.y, by, bx·n.x) / n.z`, then the normaliser; the animation's forward and left turned by the forward vector's xy, not a projection of a world velocity |
| Steep (`n.z ≤ 0.001`) | a path through `climb_inflection_angle` (`def +0x74`), not ported |
| `\|a\|` (`0x820e7c48`) | `a.y²`, `fmadds` x, `fmadds` z |
| Normaliser `0x8209b308` | `y²`, `fmadds` x, `fmadds` z, `fsqrts`; below `0.0001` the vector is left and 0 returned; else `1 / len` then `fmuls` |
| Slope scale (`0x820e7f74`) | `z ≤ def+0x64` (`negative_sine_downhill_falloff`): the downhill scale, no blend (the cutoff `+0x68` is read only on a NaN path); above it `z ≥ def+0x70` (uphill cutoff): the uphill scale; `z ≤ def+0x6c` (uphill falloff): none; else `(up − 1)(z − falloff) / (cutoff − falloff) + 1`, no fused operation; the scale multiplies `\|a\|` |
| Wanted change | `d_i × (speed × scaled) − v_i`, `fmuls` then `fsubs`, not fused; `v` is the object's velocity as passed |
| Limit `0x822b19f8` | the normaliser; the dot of `v` and the unit direction `fmuls` z, `fmadds` y, x; braking needs the input's bit 11 as the argument, the dot below 0 and `m > 0.8`; `f = min(1, (m − 0.8) × 0.238)`; `cap = fmadds(f·f·20, dt, dt·accel)`; at or under the cap the change is `want`, else the unit direction × cap; returns whether it was cut; 3 fused |
| Adhesion push (`0x820e80e4`) | unless `in +0xb0` or the time gate: `\|v\|` as `v.z²`, `fmadds` y, x; `\|v\| × 0.4545 × hi` clamped to `lo..hi` (`0.24, 0.468`; crouching `0.12, 0.234`), `× in +0xac` when above 0; `dv_i = fmadds(n_i, −push, dv_i)` |
| After the push | bit 5: `dv.x`, `dv.y` `× (1 − in+0x9c)`; bit 4 and the change was cut: `dv.z = fnmsubs(dt, in+0x14c, dv.z)`; the output is `v + dv` (`fadds`) |
| Crouch `0x8236e968` | as the note's pseudocode; no fused operation; the rate is `def +0x370` |
| Turning `0x82383248` | not the facing turn Halo 2 does: it picks the stationary-turn animations (`0xf`, `0x10`) when the facing's cosine is at or below `def +0x36c + 0.0001` (`0.99` when the object flag `+0x188` bit 3 is set) and a biped without `turns_without_animating` is standing, and turns a biped with that flag by a step of `dt × def +0x30c` (animation-limited by `0x82382fb0`, `0x820bb2a8`); not ported |
| After the solve (`0x820e81e4`) | the carry cap (`0x820e83c0` called from `0x820e81e4`; `h3_sim::ground::carry_cap`): unless the object's first flag word or the input's flags have bit 2 set, and when the motor's kept tick number is the previous tick, `rel = v - (in+0x134 - obj+0x64)` is capped (`cap_speed`: squared length above `max²`, scaled by `max / sqrt`) to `max = sqrt(y² + z² fused + x² fused of obj+0x64 + (in+0x154 - motor+0x10)) + 0.5` (`0x82022dc0`), and the offset added back; the motor then keeps `in+0x154` and the tick number |
| Root motion ×30 | `0x822faf30`: the per-frame motion from `0x820e1da0` times `anim[+0x14] × 30.0` (`0x8202af7c`), the animation's playback rate times 30; `0x820e1da0` weights each blend animation by `int16 / 8192` (`0x820e6368`); `0x820e22a8` only reads one animation sample and scales nothing |
| Constants | `0.8 = 0x3f4ccccd`, `0.238 = 0x3e73cf3d`, `20 = 0x41a00000`, `0.4545 = 0x3ee8ba2e`, `0.001 = 0x3a83126f`, `0.0001 = 0x38d1b717` |
