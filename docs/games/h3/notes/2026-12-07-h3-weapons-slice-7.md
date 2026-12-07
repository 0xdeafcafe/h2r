# Halo 3 weapons slice 7: grenade projectiles (2026-12-07)

Owner rule: close enough, not Halo 3 exact. Reuse Halo 2's projectile step; add Halo 3's numbers on top through a seam. No XEX tracing. Tests are written, not run.

## What is in

| Piece | Where |
|---|---|
| The seam: `drag` after gravity, `stick` after a hit, `detonation` before the end-state detonation, `fuse` as the age timer advances, `settle` for a held projectile; the default `StepHost` methods answer nothing, so Halo 2 is unchanged | `sim-objects` `projectile_steps.rs`, `projectile_step/run.rs` |
| Per-projectile state: the spin draw, bounced, attached and ticks stuck, rest ticks, the settle target and angular speed; section layout version 5 | `h3-sim` `projectile::state`, `H3Store::projectile_mut`; the bridge hands the step the world's stores (`sim-bridge` `ProjTags::store`) |
| Drag turn and spin applied: the nose turns toward the velocity and rolls by the stored spin, for a definition that does not set its own orientation from the velocity (flags bit 0) | `run.rs` `turned`, `rotate` |
| Spike settle applied: each tick of a held spike turns the nose toward the into-surface direction by the spring's step and rolls it by the damped settle spin | `Spike::settle`, `Halo3Projectile::settle`, `run.rs` `settled` |
| Timers: "timer starts when at rest" (two ticks under 0.001 u moved, or stuck) and "after the first bounce" hold the age timer; `detonation_max_time_if_attached` runs it out `timer` upper bound seconds after the stick; `minimum_velocity` runs a bounced timer out below that speed | `Timers::fuse`, `run.rs` |
| Spike drag: speed changes by `drag_speed_k * s^e` per second, never past zero; the nose turns `drag_angle_k * t` of its angle to the velocity | `h3-sim` `projectile::Spike` |
| Spike attach: sticks when the surface's response says `attach` and the hit is not a protected player; held by Halo 2's hold (flags bit 3), velocity zeroed | `Spike::attaches`, `run.rs` |
| Spike settle and spin: flight spin between the block's bounds, the settled spin damped linearly, the attach spring `min(k, s*err^e)` with damping | `Spike::start_spin`, `settled_spin`, `settle` |
| Firebomb: detonation plays `projection_offset` from the hit along the surface normal (back along the velocity without one); Halo 2's detonation then spawns the effect's projectiles there | `Firebomb::origin`, `run.rs` |

Marks: every formula is D (this port's reading of the `brute_grenade` and `fire_bomb_grenade` numbers; the XEX's code for them is unread). The numbers are E (research note).

## Gaps

- The bridge's `StepHost` (`sim-bridge` `sim_projectile/step.rs`) answers `drag`, `stick` and `detonation` through `projectile_steps::registered()` for a definition whose format and the match's movement model are the game's. `stick` reads the hit's material (`Collision::material`, record `+0x24`) against the `proj` material-response rows (own row, else the default row; response word 3 is attach); `protected` is a hit player's spawn protection (see below). Written, not compiled or run.
- `protected` is read: `StepCalls::protected_player` takes the hit object (`Collision::hit_object`), and when it is a biped or vehicle with a player, reads Halo 2's spawn protection, the player's spawn grace (`Player::SPAWN_GRACE`, `+0x194`, set to the tick rate at each spawn and run down by the player update); above zero is protected, so a spike does not stick to a freshly spawned player. A level hit, a non-unit and an unmanned unit are not protected. No new callout (guest reads only). Written, not compiled or run; the read is untested beyond the grace test.
- A spike that hits an object follows it by position only: the state keeps the object and the hit point in the object's frame (forward, left, up), and `ProjectileStep::follow` carries it each tick from the object's current frame (`ProjectileStepHost::object_frame`, read from the body's `+0x64`, `+0x70`, `+0x7c`). The nose does not turn with the object, and a gone object leaves the spike where it last was. Halo 2's sticky plasma path (the guest hit's parenting) was not reused: the hit function is Halo 2's and the spike is held by the hold bit alone. Written, not compiled or run.
- The roll spin applied to a stuck spike is the damped settle spin; `Stick::spin` itself is not used by the step beyond the `Some`.
- `minimum_velocity` is read as "a bounced timer runs out below this speed" (firebomb: 100); the unit and the meaning are unchecked, so it may detonate every firebomb on its first bounce, which its 0.05 s timer nearly does anyway.
- The detonation's normal is the last hit's record (`Collision::normal`, `+0x28`); a projectile that never hit has a zero normal and the offset falls back to the velocity.
- Not ported: material responses other than `attach`, the sibling projectiles' own effects (the `effe` was not read).
