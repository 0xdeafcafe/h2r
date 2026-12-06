# Halo 3 Hornet and Chopper: research (2026-12-06)

How the Hornet (`objects\vehicles\hornet\hornet`) and the Chopper (`objects\vehicles\brute_chopper\brute_chopper`) could run under the `halo3` sandbox. At the base, `convert_vehicle` refuses both: the Hornet fills `vtol_type`, the Chopper `chopper_type`, and both are in `UNSUPPORTED_TYPES` with no `template_of` row ([vehicles.md](../vehicles.md)). Supports [vehicles.md](../vehicles.md).

Sources: retail Riverworld (`maps/riverworld.map` of `disc/halo3.iso`, read through `h3map/src/defs/vehi.txt`, `weap.txt`, `jmad.txt`, `phmo.txt`; the copy read has SHA-1 prefix `7d1f1084ec92` and gives the Banshee's turn rate 9.4248 as [the vehicles evidence](2026-12-06-vehicles-evidence.md) does); Halo 3's `default.xex` in the `h3` Ghidra project (no symbols, addresses as Ghidra loads them); Halo 2's `default.xbe` through this repo's sim pages. Base: master `df13afd5de`.

Reproduce: the tag values with any `h3map` reader over the definitions named; the code with `scripts/ghidra`-style `decompile` on the `h3` project. Ghidra cuts every function that opens with a call to the register save helpers (`0x8258dc00..0x8258e800`, marked no-return) after that call; the decompilations below were taken with the helpers' no-return cleared and the bodies re-disassembled.

## Which block each fills

[The vehicles evidence](2026-12-06-vehicles-evidence.md) says the Hornet fills `human_plane_type`. It does not: Riverworld's Hornet fills `vtol_type` (`vehi +0x364`, one element), and no Riverworld or Guardian vehicle fills `human_plane_type`.

Halo 3 picks the type with `0x820a9548`: it scans the ten blocks from `vehi +0x310`, stride 12, and returns the first non-empty one's index (0 tank, 1 jeep, 2 plane, 3 scout, 4 fighter, 5 turret, 6 mantis, 7 vtol, 8 chopper, 9 guardian), 11 for none.

| Table (code that indexes it) | 7 vtol | 8 chopper | Others |
|---|---|---|---|
| `0x820f1bc8` (`0x820f1b88`): the physics update | `0x82375b18` | `0x82377818` | tank `0x8236fb80`, jeep `0x82370690`, plane `0x820f1cc8`, scout `0x823714e8`, fighter `0x82372b80`, turret none, mantis `0x82374528`, guardian `0x82375370` |
| `0x820db978` (`0x820db930`): node orientations | `0x82376da0` | `0x823784d0` | jeep `0x82370c30`, plane `0x820ed628`, scout `0x82372388`, fighter `0x82373a70` |

Function values: vtol `0x82376f48` (thruster values from a four-tick byte ring, `0x82377030`), chopper `0x82378690` (engine, gear, wheel and boost values).

## The Hornet: `vtol_type`

| `vtol_type +` | Field | Hornet | Read by |
|---|---|---|---|
| `0x0`, `0x4`, `0x8` | maximum left, right turn; turn rate | 0.0524, -0.0524, 1.0472 rad | none of the vtol functions above |
| `0xc`, `0x10`, `0x14` | left, right lift marker; thrust marker | `thrust_l`, `thrust_r`, `thrust` | the two lift markers by `0x823761e0` |
| `0x18`, `0x1c`, `0x20`, `0x24` | full and dead lift angle, up and down | 0.1745, 0.1396, -0.6109, -0.5585 | `0x82375980` (rise from aim pitch) |
| `0x28` | rise target lag | 0.15 .. 1 | `0x82375b18` |
| `0x30` | up acceleration | 0.5 .. 19 | `0x82375b18` (to `0x82377118`) |
| `0x38`, `0x3c` | maximum turn acceleration; turn acceleration gain | 6, 10 | `0x82376a28` |
| `0x40` | rotor damping | 2.25 | `0x82376c58` |
| `0x44`, `0x48` | maximum left, forward acceleration | 6, 9 | `0x823761e0` |
| `0x4c` | lift arm pivot length | 0.2 | `0x823761e0` |
| `0x50`, `0x54` | drag; constant deceleration | 0.075, 1 | `0x82375b18` |
| `0x58`, `0x5c`, `0x60` | magic angular acceleration exponent, scale, k | 1.15, 15, 1.25 | `0x82375b18` |
| `0x64`, `0x68` | lift angles acceleration; render lift angles acceleration | 6.2832, 6.2832 | `0x823768d8`; `0x82376da0` |
| `0x6c` | propeller rotation speed | 5 .. 27 | `0x82375b18` |

Rest of the Hornet's `vehi`: no friction or anti-gravity points; ground slopes 1, 0.999; gravity scale 1; radius 2.115; `vehicle_flags` `0xe8`; flipping 6 to 8; powered seat 1 s up, 0.1 s down; no boost fields.

The tick (`0x82375b18`, 1732 bytes):

1. Control (`0x82375980`): forward and left from the unit's throttle (`object +0x1f0`, `+0x1f4`); the rise is a ramp of the aim pitch from the dead to the full lift angle on each side, clamped to -1..1, or on the other branch the throttle's third axis.
2. Rise target (vehicle state `+8`): with no rise input it is held within the lag's lower bound (0.15) of the body's height; with input it is the height plus input times the upper bound (1).
3. `0x82377118` turns the vertical speed, gravity and the up acceleration range into the wanted up acceleration.
4. Each lift arm (`0x823761e0`, once per lift marker, state at `+0x3c` and `+0x4c`): the wanted acceleration (up; forward times -9; left times -6; yaw from `0x82376a28`) is taken into the arm's frame, each axis clamped to 0..1 of its own sign, scaled by the vehicle's power (`object +0x2ac`) and half the mass, and applied at the marker moved back the pivot length along the thrust. The arm angles turn toward the thrust at the lift angles acceleration (`0x823768d8`); the thrust over the largest of the turn, left and forward maxima is the arm's function value.
5. Torque is the sum of `r x F` over both arms.
6. Drag, when either term is above 0: deceleration `v * ((drag |v|)^2 + clamp(constant - (drag |v|)^2, 0, 30 |v|))` along -v, times mass. Below |v| = 1 / drag (13.3) the bracket is the constant 1, so 9 of forward thrust would settle near 9 units a second (derived, not run).
7. Self-righting: the angle between the body's up and world up, as `k * power * (scale * angle)^exponent * mass` about their cross axis.
8. `0x820f2778` hands force and torque to the body (shared with the tank and the chopper).
9. Rotor damping (`0x82376c58`): unless attached, the angular velocity is blended by `clamp(rotor_damping * power * dt, 0, 1)`.
10. Propeller: speed from the range by function value `0x4a4` (and `0x4a5`), angle integrated at state `+0x5c`, wrapped.

## The Chopper: `chopper_type`

| `chopper_type +` | Field | Chopper | Same as `human_jeep_type`? |
|---|---|---|---|
| `0x0`, `0x4` | overdampen cusp angle, exponent | 0.0524 rad, 1.3 | yes, same offsets |
| `0x8`, `0xc`, `0x10` | maximum left, right turn; turn rate | 1.2217, -1.2217, 6.2832 rad | yes |
| `0x14`, `0x18` | engine moment; maximum angular velocity | 2500, 6.5 | yes |
| `0x1c` | gears (2 × `0x44`) | reverse ratio -0.4, forward 1 | yes |
| `0x28`, `0x38` | gear shift sound; wheel circumference | none; 6 | yes |
| `0x3c` | rotation marker | `antigrav_rotation` | no (jeep: `gravity_adjust`) |
| `0x40..0x4c` | magic turning scale, acceleration, maximum velocity, exponent | 0.7, 12, 3, 1.6 | no |
| `0x50..0x5c` | bank to slide ratio, exponent; bank to turn ratio, exponent | 6, 1.2, 3.1416, 1.1 | no |
| `0x60`, `0x64` | bank fraction; bank rate | 0.65, 12 | no |
| `0x68`, `0x6c` | wheel acceleration; gyroscopic damping | 7, 3 | no |

Rest of the Chopper's `vehi`: two friction points `left_front_tire`, `right_front_tire` (flags `0x6`: powered, front turning; radius 0.4); two anti-gravity points `left_antigrav`, `right_antigrav` (strength 0.5, height 0.4); ground friction 3.5, depth 0.125, bank lift 0.7, steering bank reaction 9; boost (`vehi +0x2d0..+0x2e0`) peak 6, rise 0.05, peak time 0.6, fall 0.1, dead time 3; boost collision damage `globals\collision_damage\vehicle_chopper_boost` (`+0x2c0`); driver and rider boost responses `globals\damage_responses\vehicle_boost` (`+0x42c`, `+0x43c`); `vehicle_flags` `0x23`.

The tick (`0x82377818`, 3256 bytes):

1. Engine and gears: `0x82394d68`, `0x82394f98` on `chopper_type +0x14` (the same two the tank's update calls).
2. Steering: each friction point with front turning (bit 2) is turned by the steering angle, rear turning (bit 3) by its negative.
3. Magic turning: at the rotation marker, the yaw between the aim and the heading goes through `0x82377618` (acceleration, maximum velocity, exponent) and becomes a torque about up, times the turning scale and the mass.
4. Bank: a lean target from the slide and from the turn (ratio and exponent each, the larger one wins), approached at the bank rate (`0x82577f38`, state `+0x34`); friction points on the leaning side lose `bank_fraction * lean^2` of their friction.
5. `0x820f2778` applies the forces.
6. Wheel: the wheel speed (state `+0x2c`) approaches the engine's at the wheel acceleration; the wheel angle (`+0x28`) wraps at the circumference.
7. Boost (`0x82378a28`, only the chopper calls it): while `object +0x448` bit 4 is set, the velocity gains `forward * boost_peak_power * fraction * dt`; the fraction (`0x820da2e8`) rises over `boost_rise_power` and falls over `boost_fall_power`, as times.
8. Gyroscopic damping (`0x82378af8`): the angular velocity's roll term is scaled by `1 - |engine speed| * dt / engine maximum angular velocity * gyroscopic damping`.

The ram is `boost_collision_damage`; its reader was not traced.

## The nearest Halo 2 types

Halo 2's definition `+1f0` picks the type physics through the table at `f069c`: 0 tank `f1cd0`, 1 jeep `f1f80`, 2 none, 3 `f2360`, 4 `f3010`, 5 `f4800`, 6 `2056e0` ([object-update-bodies-units.md](../../../rewrites/sim-objects/object-update-bodies-units.md), "The type physics"). Type 3 is held by the Pelican and Phantom (`tags` `unit.txt`, `vehicle_type`); `TYPE_BLOCKS` maps no Halo 3 block to it.

### Hornet

| Hornet need | Banshee (5, `f4800`) | Pelican (3, `f2360`) | Ghost (4, `f3010`) |
|---|---|---|---|
| hover in place | no: a flier | yes | on hover points only |
| rise and fall on input | no | through its lift (`+1f4`, `+1f8`) | no |
| strafe | slides | slides (`+22c..+238`) | slides |
| speed limit | speed fields | speed fields | speed fields |
| Halo 3 numbers that carry | turns (3), none of the accelerations | none by name: `vtol_type` holds accelerations and gains, not speeds | none |
| player-flown in retail Halo 2 | yes | no (AI only) | yes |

Lost with any of them: the two lift arms and their angles (the model's arms and thruster effects run on those function values), the rise target with its lag, the cubic drag, the self-righting torque, rotor damping, the propeller. Every speed would be hand-picked, not Halo 3's.

### Chopper

| Chopper need | Warthog (1, `f1f80`) | Ghost (4, `f3010`) |
|---|---|---|
| engine, gears, wheel circumference, turns | yes: `DRIVE_FIELDS`, `GEAR_FIELDS` copy them as the jeep's | no |
| front wheel on friction points | yes | no |
| rear on anti-gravity points | not checked that `205be0` gathers hover points for a jeep | yes |
| magic turning, bank, wheel acceleration, gyroscopic damping | no | no |
| boost | Halo 2's `+1d0..+1e0` exist; Halo 2's boost scales a speed limit (`f2360` reads `+1d0`), Halo 3's chopper adds velocity | the same |
| ram damage | no slot | no slot |

Lost with the Warthog: the turn toward the aim (the Chopper steers by torque at `antigrav_rotation`, not only by wheel angle), the lean, the boost push and ram, and the gyroscope. It would drive as a two-wheeled Warthog.

## Recommendation: port both as native type physics

A template cannot carry either vehicle's handling. [h1-physics.md](../../../rewrites/h1-physics.md) takes the same route for Halo 1: the other game's movement runs as its own code in the native sim. Halo 3's types hand a force and torque to the rigid body (`0x820f2778`), as Halo 2's do to `2056e0`, so the port is two more type kernels, not a separate engine.

| Part | Where | Size |
|---|---|---|
| Sidecar entry: the Halo 3 type block, the boost words and the marker names re-interned as Halo 2 string IDs, keyed `halo3\<path>.h3mv` | the reader in `crates/tools/h3convert/src/vehicles.rs`; the layout beside the `vehi` definitions | ~250 lines |
| The `vehi` names it in a spare word pair (a mark and a reference), as [h1-physics.md](../../../rewrites/h1-physics.md) plans for `h1mv` | `vehicle_tag` | ~50 lines |
| `+1f0` keeps the template's type (the Pelican's 3 for the Hornet, if the store holds the Pelican; the Warthog's 1 for the Chopper), so the AI, camera, seat and HUD code that reads the type sees one it knows | `VEHICLES`, `TYPE_BLOCKS` | rows |
| The vehicle update tests the mark before the `f069c` table and runs the Halo 3 kernel | `crates/rewrites/sim-objects/src/vehicle.rs` | ~80 lines |
| `vtol` kernel: steps 1 to 10, the arm state (`+0x3c`, `+0x4c`), the four-tick thruster ring, function values | new `crates/rewrites/sim-objects/src/vehicle_physics/vtol.rs` | Halo 3: 11 functions, ~6.5 KB of PowerPC; Rust ~700 lines with tests (`f2360.rs` is 638) |
| `chopper` kernel: steps 1 to 8, the engine and gear pair, bank and wheel state, function values | new `.../vehicle_physics/chopper.rs` | Halo 3: 7 functions, ~5 KB, plus the engine pair (~0.6 KB) and four small helpers at `0x82366898..0x82366be8`; Rust ~800 lines |
| Boost ram: `boost_collision_damage` as the Chopper's collision damage while boosting | needs its reader traced first | open |

There is no Halo 3 oracle in the runtime, so the kernels are written from the decompilation as idiomatic Rust and tested on the formulas with the tags' numbers (step 6's settling speed is one such test), then flown through the agent API.

## The other parts

| Part | Hornet | Chopper | Converts today? |
|---|---|---|---|
| Render model, collision, `hlmt` variants | `hornet` | `brute_chopper` | the path is generic, but the type check refuses first |
| Physics model | built from collision; Halo 3's 10 rigid bodies sum to 5782.7 | 2 bodies, 6437.1 | the same |
| Vehicle graph (`jmad`) | 8 animations, modes `combat`, `any` | 6, `combat`, `any` | the same |
| Seats | `hornet_d`; `hornet_p_l`, `hornet_p_r` (flags `0x30`: third-person camera, allows weapons); boarding `hornet_b_d_l`, `_b_d_r`, `_b_p_l`, `_b_p_r` | `chopper_d`; boarding `chopper_b_f`, `_b_b`, `_b_h`, `_b_s` | `SEAT_FIELDS` copy them; the driver's bit 30 (prevents weapon stowing) is dropped, named |
| Seat animations on the Spartan | `masterchief.jmad` holds all seven `hornet_*` modes | it holds `chopper_d`, `_b_f`, `_b_b`; not `chopper_b_h`, `chopper_b_s` (seats 3 and 4) | through the biped's graph ([animation.md](../animation.md)); two Chopper boardings would have no animation |
| Weapon | `hornet_missile` (`weap`): trigger 0 spews barrel 0, the chaingun (8 to 10 rounds a second, 1 s spin-up, `hornet_bullet`); trigger 1 on the left trigger, latch, barrel 1, the missile (`hornet_missile` projectile, 2 s recovery), lock-on hold 1.5 s (`new_triggers +0x84`) | `chopper_gun`: one trigger, 4 rounds a second, `chopper_gun_bullet` | `arsenal::convert_item`; the lock-on hold has no Halo 2 field, `tracking_type` 1 copies |
| HUD | `ui\chud\v_hornet` | `ui\chud\v_chopper` | the weapon's HUD as [hud.md](../hud.md) converts others |
| Sounds and effects | engine, boost, thruster loops on `thrust_l`, `thrust_r`; thruster and running effects | engine, boost loops; boost and antigrav effects and lights | left out, named, as for every vehicle |

## Halo 2's types: which reads what

Read from Halo 2's `default.xbe` with `h2 disasm`, for the conversion that
followed this note ([vehicles.md](../vehicles.md), "The Hornet and the
Chopper").

| Code | Reads | Called by |
|---|---|---|
| Jump table `f069c` | type 0 `f1cd0`, 1 `f1f80`, 2 none, 3 `f2360`, 4 `f3010`, 5 `f4800`, 6 `2056e0` | the vehicle update (`efde0`) |
| `2056e0`, its tail `206090` | anti-gravity points `+0x2e8`, `anti_gravity_bank_lift` `+0x2d8`, `steering_bank_reaction_scale` `+0x2dc`, friction points `+0x2f0` | every type routine, at its end |
| `f14f0..f1c80` | `engine_moment` `+0x260`, gears `+0x268` | `f1cd0` (tank) and `f1f80` (jeep) only |

So the jeep (type 1) runs a front wheel on a friction point, a rear on
hover points, and an engine with gears: the Chopper's parts.

Type 3's lift (`f2360`): body `+0x1b8`, the lift input, is -1 when body
`+0x134` bit 23 is set and 1 when `+0x148` bit 1 is set. The vertical
velocity cell (`+0x370`) is driven toward the input times
`maximum_forward_speed` `+0x1f4` (up) or `maximum_reverse_speed` `+0x1f8`
(down), at the slide rates `+0x22c` (cap), `+0x230` (floor), `+0x234`
(acceleration) and `+0x238` (deceleration); `+0x1f4` times the boost
scale clamps all three cells. The boost scale, when body `+0x348` bit 4
is set, is `d1210() * (boost_peak - 1) + 1`. So the Hornet's
`up_acceleration` and its left thrust would share `+0x234`.

## Ghidra project

The decompilations cleared the no-return flag of the 35 functions at `0x8258dc00..0x8258e800` (register save and restore helpers, which return) and re-disassembled `0x82375b18`, `0x823761e0`, `0x82376a28`, `0x82376c58`, `0x82376da0`, `0x823772d0`, `0x82377540`, `0x82377818`, `0x823784d0`, `0x82378690`, `0x82378a28`, `0x82378af8`, `0x820da2e8`. The script meant to roll this back; the running bridge kept it, unsaved.
