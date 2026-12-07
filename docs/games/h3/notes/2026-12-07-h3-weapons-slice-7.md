# Halo 3 weapons slice 7: grenade projectiles (2026-12-07)

Owner rule: close enough, not Halo 3 exact. Reuse Halo 2's projectile step; add Halo 3's numbers on top through a seam. No XEX tracing. Tests are written, not run.

## What is in

| Piece | Where |
|---|---|
| The seam: `drag` after gravity, `stick` after a hit, `detonation` before the end-state detonation; three default `StepHost` methods answer `None`, so Halo 2 is unchanged | `sim-objects` `projectile_steps.rs`, `projectile_step/run.rs` |
| Spike drag: speed changes by `drag_speed_k * s^e` per second, never past zero; the nose turns `drag_angle_k * t` of its angle to the velocity | `h3-sim` `projectile::Spike` |
| Spike attach: sticks when the surface's response says `attach` and the hit is not a protected player; held by Halo 2's hold (flags bit 3), velocity zeroed | `Spike::attaches`, `run.rs` |
| Spike settle and spin: flight spin between the block's bounds, the settled spin damped linearly, the attach spring `min(k, s*err^e)` with damping | `Spike::start_spin`, `settled_spin`, `settle` |
| Firebomb: detonation plays `projection_offset` from the hit along the surface normal (back along the velocity without one); Halo 2's detonation then spawns the effect's projectiles there | `Firebomb::origin`, `run.rs` |

Marks: every formula is D (this port's reading of the `brute_grenade` and `fire_bomb_grenade` numbers; the XEX's code for them is unread). The numbers are E (research note).

## Gaps

- The bridge's `StepHost` (`sim-bridge` `sim_projectile/step.rs`) answers `drag`, `stick` and `detonation` through `projectile_steps::registered()` for a definition whose format and the match's movement model are the game's. `stick` reads the hit's material (`Collision::material`, record `+0x24`) against the `proj` material-response rows (own row, else the default row; response word 3 is attach); `protected` is always false (the rules' player protection is not read). Written, not compiled or run.
- `Drag::turn` and `Drag::spin` and `Stick::spin`, and `Spike::settle`, are computed and tested but not applied: the Halo 2 step keeps its own orientation (flags bit 0 aligns to the velocity), and no per-projectile Halo 3 state exists.
- The detonation's normal is the last hit's record (`Collision::normal`, `+0x28`); a projectile that never hit has a zero normal and the offset falls back to the velocity.
- Not ported: the spike's `detonation_max_time_if_attached` and "timer starts at rest" flags (Halo 2's fields handle what they can), the firebomb's "timer after first bounce" and `minimum_velocity`, material responses other than `attach`, the sibling projectiles' own effects (the `effe` was not read).
