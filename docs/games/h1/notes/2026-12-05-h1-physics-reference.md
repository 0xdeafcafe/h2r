# Halo 1 physics: reference

Reference for [h1-physics](../physics.md). Commit 6cfb99a77e.

## Data kept from Halo 1

| Part of `h1mv` | Halo 1 source | Fields the step reads |
|---|---|---|
| `phys` | the vehicle's `phys` tag, whole | radius word (its sign picks the solver), mass, centre of mass, density, gravity scale, ground, water and air friction words, the moments and inertia matrices, every mass point (node, powered index, flags, masses, densities, position, forward, up, friction type and words, radius), every powered mass point |
| `vehicle` | the type words of `vehi` (`+0x2f0..+0x3b0`; the four references after them are converted) | flags, type, speeds, accelerations, turn and slide limits, wheel circumference, turn rate, blur, the flipping words |
| `biped` | the type words of `bipd` (`+0x2f0..+0x4f4`, then the contact points' elements) | turning speeds, flags, jump velocity, the landing and falling words, slope angles, air and ground movement words, standing and crouching heights, collision radius, autoaim width |
| `unit` | the unit block (`+0x17c..+0x2f0`; its blocks keep their counts only) | acceleration words, aiming and looking limits and rates, the seat list's order (pairs a rider with its seat) |
| `materials` | the vehicle terrain words (`+0x94`) of `matg`'s 32 material rows (`+0x194`, `0x374` each) | ground friction, normal, depth and damping scales per material type |
| `nodes` | the model's node names in Halo 1's order | pairs a mass point's node with the converted model's node |
| `player` | the first `0x88` bytes of `matg`'s player information element (`+0x170`; the step reaches it as `[[0x39be4c] +0x174]`, `0x4c14f`, **E**), empty for a `matg` with none | walking, double, run and sneak speeds and accelerations, airborne acceleration, stun movement and jumping penalties, the grenade origin; then the difficulty speed variance row and the falling damage words (`h1_contract::physics::player`) |

The converted `vehi` or `bipd` names its `h1mv` entry in the spare word pair
at `obje +0xa4`, the four characters `H1MV` and the entry's datum (the route
`H1PC` and `H1PP` take, `crates/games/h1-tags/src/attachment.rs`).
The entry's root (`h1_contract::physics::entry`) is a kind, a version and
one data field per part. The entry is keyed
`halo1\<path>.h1mv`; a conversion never reads its level or sandbox, so one
entry serves every map.

Converted, not kept: the model and animation (`antr` to `jmad`), seats,
weapons, camera, the Havok shapes built from Halo 1's collision model,
effects and sounds. The gravity constant is in the executable (`0x001fb648`,
**E**), so it is a named constant of `h1-sim`, not tag data.

### Vehicle step

Order is Halo 1's vehicle update (`0x00039450`, **E**), the update slot of
the vehicle type definition at `0x001fc2d0`.

| # | Stage | Halo 1 routine |
|---|---|---|
| 1 | Driver input to steering and throttle state | head of `0x39450` |
| 2 | Type control: the powered mass point inputs (table below) | by type |
| 3 | Physics entry | `0x84d40` |
| 3a | Body frame from the object | `0x81900` |
| 3b | Forces per mass point: gravity, ground spring and friction, water, air, antigravity | `0x83970`, ground probe `0x82380`, water depth `0x58020` |
| 3c | Add the queued external force and torque (object `+0x460` to `+0x474`), then clear them | `0x84d40` |
| 3d | Integrate velocities through the inertia matrices, sweep each mass point's move against the structure (a ray, `0x1721b0` flags `0xc0a1`, up to four passes), place the object (`0x8eb90`) | `0x81b90` |
| 3e | Object against object: nearby objects (`0x8d320`); another vehicle's mass points (`0x81160`), a biped (`0x846e0`) | `0x84c00` |
| 4 | Common tail: the material effects of sliding points, the suspension, the crash, the air and ground counters | `0x37330`, `0x369f0`, `0x37520`, `0x35630` |
| 5 | Flight ceiling for the two flying types | tail of `0x39450` |

The head and tail of `0x39450` (**E**; port `h1_sim::vehicle`). The object is
`ebp`, its definition `[esp+0x18]`; the mass point records are the
update's own stack (`esp+0xc90`, `0x130` each) and the powered inputs
`esp+0x90`.

| Step | What | Addresses, cells |
|---|---|---|
| Parent | `+0xcc` set: velocity and angular velocity zeroed, `+0x04` bit 5 cleared, to the end | `0x39492..0x394b9` |
| Crouch, brake | unit control `+0x1b8` bit 0 sets `+0x424` bit 2; bit 1 (jump), or vehi flag bit 4 with the throttle `+0x228` against the speed `+0x42c`, sets bit 3 | `0x394be..0x3953a` |
| Turn angle | `fpatan` of the facing `+0x1d4` along the left (`up x forward`) over it along the forward | `0x39541..0x395b1` |
| Righting | while `+0x424` bit 4, a kind `+0x429`, `+0x42a` under 30 and up z at most 0.9: angular velocity about forward (kinds 1, 2; leaned by `forward x up` times the forward's fall) or `forward x up` (3, 4), at `up.z * -2` clamped to vehi `+0x340`, `+0x344`, signed 0.3 (kinds 2, 4) or -0.3; a tank keeps its velocity along forward (`0x11180`), a flying vehicle falls at least 0.01; otherwise the bit, kind and ticks are cleared | `0x395b5..0x3977a`; `0x1f1200`, `0x1f1208`, `0x1f0cc4`, `0x1f0ac8`, `0x1f0d80`; `0x11270` |
| Speed, slide | `0x80e10` toward the throttle (`+0x228`, `+0x22c`) at rate 1 by the words `vehi +0x2f8` and `+0x330`; under the brake the speed toward 0 and the slide stays | `0x3977a..0x397d2` |
| Turn | tread: `0x80e10` by the speed words toward `clamp(angle * 2/pi, -1, 1) * vehi +0x2f8` at rate 2, toward 0 while the speed is 0; others: the angle (negated backing up) clamped to `vehi +0x30c`, `+0x308` degrees, `0x80e80` (no wrap) at `vehi +0x314` degrees a second over 30 | `0x397d4..0x398ee`; `0x1f1198`, `0x1f0b40`, `0x1f0aac` |
| Wake | vehi flag bits 0, 1, 2, 3, 5 with a nonzero speed, turn, `+0x2e8`, `+0x2ec`, slide clear `+0x04` bit 5 | `0x398f0..0x39966` |
| Type control | the jump table at `0x39cf8`; no `phys` (`def +0x8c` -1) or at rest goes to `0x39b9c` | `0x39976..0x39b97` |
| Common tail | `0x37330 (eax object; inputs, records)` the material effects, `0x369f0 (object) -> al` the suspension, `0x37520 (eax records, ecx the velocity saved at 0x39980; object)` the crash when it answers 0, `0x35630 (eax object, edi records; inputs)` the counters (table below) | `0x39a01..0x39a44` |
| Rest, ceiling | at rest `+0x426` = 15; unless `+0x04` bit 24, types 3 and 5 spring the vertical velocity toward `[0x39be58] +0x10` (floor) and `+0x14` (ceiling) by 1/64 of the overshoot and 1/16 of the vertical velocity, scaled by `+0x2e8` | `0x39a49..0x39b1b`; `0x1f1138`, `0x1f0f38` |
| At rest | `+0x426` positive: `0x36870` the coast, `0x369f0` | `0x39b9c..0x39bb1` |
| Riders | vehi flag bit 6 and `-(terminal velocity) > velocity z` (`fchs; fcomp`, ordered), the terminal velocity `[[0x39be4c] + 0x18c] + 0x8c`: `0x95680` on each child (`+0xc8`, `+0xc4`) with the damage `+0x38` at scale 1 | `0x39bb6..0x39c62` |
| End | `0x41b40` when `def +0x44` names a graph; the blur bit `+0x424` bit 0 follows `abs(speed) >= vehi +0x318`, `0x8af00 (0x1f7560, -1, bit)` on a change; `al` 1 | `0x39c64..0x39cf4` |

The tail's routines (**E**; port `h1_sim::vehicle::tail`). `R` is a
mass point's record (`0x130` bytes), `mp` its `phys` mass point (`0x80`
bytes: `+0x24` flags, `+0x38` position, `+0x50` up, `+0x68` radius), the
falling damage element `[[0x39be4c] + 0x18c]`; clamps are `0` below 0, 1
above 1, NaN kept.

| Routine | What | Cells |
|---|---|---|
| `0x37330` material effects | with `vehi +0x3dc`: each point with `R` flag bit 1 (ground) and `s = |R +0x54|` (stored) over 0.03: `0x1746f0(effects, kind, R +0x70, position, direction, object +0x48, scale)`; position `R +0x04 + R +0x60 ((R +0x74 - mp +0x68) + 0.003)`, direction `R +0x60 * 0.5 + R +0x54 * (0.866 / s)`, scale `clamp((s - 0.03) * 4.545)`, kind 10 with `mp +0x24` bit 0 (metallic), else 9 | `0x1f0be8`, `0x1f1090`, `0x1f0ea4`, `0x1f0d20`, `0x1f0aa0` |
| `0x369f0` suspension | with a graph (`def +0x44`) whose vehicles block (`antr +0x24`) has an element: each of its suspension animations (`+0x68` block, `0x14` each: `i16` mass point, `i16` animation, `f32` extension, `f32` compression) with a point under `phys +0x74` and an animation not -1: the frame `0xb68b0`, the point `0xb5ea0` and its up `0xb5df0`; a ray `0x1721b0` (flags `0xc0a0`) from `P + U (c - com.z - (e - c))` along `U * 2 (e - c)`; `x = clamp(2 (1 - t))` (`t` 1 on a miss); byte `i` of `+0x44c` becomes `0xb0700(0, 1, (x + last) / 2)`, `last` its fraction (255 is 1); then with `vehi +0x3bc` and the largest rise over the last over 0.3: `0x2b660(sound, -1, clamp((rise - 0.3) * 1.667))`, answering 1; else 0. Nothing bounds `i` by the eight bytes | `0x1f0a98`, `0x1f0a78`, `0x1f0a68`, `0x1f0aa0`, `0x1f0bc0`, `0x1f103c` |
| `0xb0700` | `(lo, hi, v)` to a byte: `trunc((v - lo) / (hi - lo) * 255)` (`0x1d150`, the low byte), then down while `v` is under the byte's value (`hi` at 255) | `0x1f0aec`, `0x1f0a98` |
| `0x37520` crash | unless the element's `+0x48` and `vehi +0x3cc` are both -1: `d = |v - saved|` (`z * stored z` first, `fsqrt`, `fst`); over 0.02 with a grounded record: `s = (d - 0.02) * 45.45`; the damage `0x95680` on the vehicle at `clamp(s)` when `+0x48` is set, the crash sound `0x2b660` at `clamp(s)` when `vehi +0x3cc` is | `0x1f0ccc`, `0x1f11a4` |
| `0x35630` counters | `+0x428` up by one to 255; the first record with bit 1 zeroes it, counts `+0x42b` up to 255 and ends; a record with bit 4 (antigravity) zeroes `+0x428`; no grounded record zeroes `+0x42b` | |
| `0x36870` coast | `+0x426` down by one; velocity and angular velocity times 0.835 each, stored; position plus the velocity; the angular velocity normalised (`0x11120`), and for a length not 0 the rotation `0xb6090` by its `fsin`, `fcos` turns forward and up (`0xb5e40`, not renormalised); at 0 ticks the velocities zeroed; placed (`0x8eb90`) | `0x1f0fcc` |
| `0x36d20` thrusters | with `vehi +0x3ec` and `+0x2e8` over 0: at most 15 `hover thrusters` markers (`0x8d650`, `0x6c` each: forward `+0x3c`, position `+0x60`); per marker `d = 0xb5350(forward, 0, 15)` (the seed `0x2e364c`), a ray `0x1721b0` (flags `0x61`) along `d`; on a hit with `x = -forward.z (1 - t) * power` over 0: `0x112070(vehi +0x3ec, ..., min(x, 1))` with the locations `incident`, `normal`, `reflected` and `midpoint` (`0x1f75b8`, `0x1f75c4`, `0x1f75cc`, `0x1f75d8`) | `0x1f75a8` |
| `0xb5350` | `seed = seed * 0x19660d + 0x3c6ef35f`; `v` the table entry `(seed >> 16) * count >> 16`; the axis `forward x v` normalised; when positive, a second draw `u = (seed >> 16) / 65535` and the forward turned (`0xb11a0`) by the angle `u (hi - lo) + lo`, unconverted (radians) | `0x277698`, `0x27769c`, `0x1f0adc` |
| `0xb5460` | at start: the seed from the clock; the table the vertices of `0xb8840(16)`, the octahedron (`0x1eaf48`, faces `0x1eaf90`) split 16 ways (`0xb8680`, `0xb8580`, `0xb84b0`, `0xb8410`): 1026 unit vectors | |
| `0x35a70` export | not called by the update (the type definition's export slot): each of `vehi +0x31c`'s four sources writes object `+0xd4 + 4i`; source 0 keeps it; the jump table `0x35f20` (source - 1, 36 entries) | `0x1f0d40`, `0x1f0a9c`, `0x1f0b0c`, `0x1f0d64` |
| `0x36500` vehicle pose | not called by the update (`ecx` the handle): with a graph (`def +0x44`) and a vehicles element (`antr +0x24`, `+0x28`), slot 0 (`+0x60` word 0) through the steering screen `0xa39b0` at the turn `+0x434`; slot 1 the velocity across the body (`0x116f0` over `+0x18`, `+0x24`, `+0x30`) over `vehi +0x2f8`, plus 1, halved, clamped; slot 2 the speed `+0x42c` over `+0x2f8` (above 0) or `0.5 - speed / +0x2fc * 0.5`; slot 3 the forward velocity clamped to 0..1, over `\|+0x2f8\|`, clamped; slot 4 not read; slot 5 the travel `+0x438` over `+0x310` (0 when that is not above 0); each suspension entry `i` with an animation, the byte `+0x44c + i` over 255 (`ff` 1.0); each frame at the weight times the frame count less 1 (`0xa43d0`) | `0x1f0a68` (0), `0x1f0a78` (1), `0x1f0aa0` (0.5), `0x1f0a98` (1/255) |

The ramps (**E**; port `h1_sim::vehicle::ramp`): `0x80c10` one tick of signed acceleration by the words' acceleration and deceleration, limited to `|a| * max` or `-(|a| * min)`; `0x80e10` that toward a target, set to it when reached or passed; `0x80bb0` the direction (wrapping past half the range), `0x80d00` a clamped or wrapped step, `0x80e80` a fixed step toward a target.

Type control is selected by the `vehicle` type word through the jump table
at `0x39cf8` (**E**). The names are the tag definition's order (**S**: a
disc census of type word against vehicle confirms it).

| Type | Kind | Routine | Slice |
|---|---|---|---|
| 0 | tread (tank) | `0x392e0` | 10 |
| 1 | wheeled (jeep) | `0x391c0` | 9 |
| 2 | boat | `0x38e90` | 12, only if the census finds one |
| 3 | plane | `0x38ac0` | 12 |
| 4 | hover (scout) | `0x37ff0` | 11 |
| 5 | flying (fighter) | `0x37f80`, with `0x37760` and `0x37ab0` | 12 |
| 6 | turret | none: `0x84d40` with no powered points | 8 |

Type 1, `0x391c0` (**E**; port `h1_sim::vehicle::wheeled`), called from
`0x399c5` with the handle and the records on the stack and the powered
inputs (the update's stack at `+0x90`) in `edi`; `ret 8`:

| Step | What | Routines, cells |
|---|---|---|
| Travel | `+0x438 = speed + +0x438`, stored; then `fmod` of it by `vehi +0x310` (the wheel circumference), stored; below 0, one circumference added | `0x391e1..0x39252`; `0x180ada` (the CRT's `fmod`: `fprem`), `0x1f0a68` |
| Inputs | only when `phys +0x68` (the powered mass point count) is 2: each input's ground friction scale (`+0x00`, `+0x60`) is the speed `+0x42c`; its quaternion (`+0x1c..+0x28`, `+0x7c..+0x88`) is `(0, 0, sin(t), cos(t))` and `(0, 0, -sin(t), cos(t))`, `t = turn +0x434 * 0.5` stored; `fcos` on the register, `fsin` on the stored dword | `0x39256..0x392b3`; `0x1f0aa0` |
| Entry | `0x84d40 (handle, inputs, records, 0, 0)`, or `(handle, 0, records, 0, 0)` for another count; `eax` its flags | `0x392b5`, `0x392cc` |

The other six scales of each input (`+0x04..+0x18`) are not written: they
are the update's stack. `0x83970` reads a scale only under its powered
point's flag bit, and the warthog's two points have the flags `0x1` (the
ground friction alone, census), so no wheeled vehicle on the disc reads
them. The second input turns the other way: the warthog steers both axles.

The hover control `0x37ff0` (**E**; port `h1_sim::vehicle::hover`), called
as (handle, the head's turn angle, the powered inputs, the records), `ret
0x10`. Object words: `+0x228`, `+0x22c` the throttle, `+0x2e8` the
driver's power, `+0x424` bit 3 the brake, `+0x428` the air ticks,
`+0x42b` the ground ticks (`0x35630`), `+0x444` the hover word; `F`, `L`, `U` forward,
`up x forward`, up; `h` the hover word.

| Step | What | Where, cells |
|---|---|---|
| Inputs | per powered point (`phys +0x68`): the antigravity scale (`+0x18`) the power, the quaternion `(0, 0, 0, 1)`; the other scales stay the update's stack (an antigravity-only point, every disc hover's, reads none) | `0x38097..0x380c8` |
| Give up | water depth at the object's location (`0x58020`) 0.5 or more, or `U.z` at most -0.2: the force and torque stay 0 and unscaled | `0x380ca..0x380e9`; `0x1f0aa0`, `0x1f0ef0` |
| Drive (`h > 0`) | the velocity in the frame (`0xb68b0`, `0xb5cf0`); `d = (top * throttle - v)` in x and y, 0 in z, `top` the top speed (`vehi +0x2f8`, times 0.8 braking); its length limited to the acceleration (`vehi +0x300`, times `1 - min(0.05 * +0x42b, 0.98)` when `+0x42b` is set and the angle is past pi/4; `0x119f0`); force `+= frame(d) * mass * h` | `0x38130..0x3823e`; `0x1f0bcc`, `0x1f0e88`, `0x1f0b0c`, `0x1f0da0` |
| Yaw (`h > 0`) | target `sqrt(abs(a) * 0.00698) * sign(a)`, or `a / 2` when `a` over it is under 2; the change from the spin about `U` clamped to 0.0035 (0.2 degrees); torque `+= U * change * phys +0x58 * h` | `0x38242..0x38357`; `0x1f11e0`, `0x1f0b04`, `0x1f11d4`, `0x1f11d8` |
| Air (`h < 1`) | level `F` and `L` flattened (`0x110d0`-shaped); upright: a levelling pitch and roll from their rise along `U` and their spin (times 15), the throttle's tilt `clamp(1 + abs(level) * sign(level * throttle), 0.3, 2.5) * throttle * 0.00155`, plus `(1 - U.z) * 0.00388` of the levelling; upside: `throttle * 0.00155`; torque `+= (L * pitch * phys +0x54 - F * roll * phys +0x50) * (1 - h)` | `0x3835b..0x38707`; `0x1f0b6c`, `0x1f0bc0`, `0x1f0be0`, `0x1f11d0`, `0x1f11cc` |
| Brake | `r = clamp(F . v / top, 0, 1)`; torque `+= L * phys +0x54 * h * r * -0.00582` (the nose up), force `+= up * mass * h * r * 0.004`; while `+0x428` is set, `n = L x up` normalised (`0x11120`) and `k = clamp(1 - +0x428 / 30, 0, 1)`: force `+= n * 0.002 k (1 - h) mass + up * 0.001 k (1 - h) mass` | `0x3870b..0x38930`; `0x1f11c8`, `0x1f11c4`, `0x1f0aac`, `0x1f11c0`, `0x1f0b10` |
| Power | force and torque times `+0x2e8` | `0x38932..0x3897f` |
| Physics | `0x84d40 (handle, inputs, records, force, torque)` | `0x3899e` |
| Hover word | target `clamp(max(U.z, 0.4) * held / powered, 0, 1)`, `held` the powered mass points whose record has the antigravity hit (bit 4); `h` moves to it, by at most 0.1 | `0x389a3..0x38aa3`; `0x1f0bdc`, `0x1f0ac4`, `0x1f0eb4` |
| Thrusters | `0x36d20 (handle)`: with a power and `vehi +0x3ec` set, effects at each `hover thrusters` marker (`0x8d650`, `0x112070`); no physics word | `0x38aaa` |

Stage 3d, `0x81b90` (**E**; port `h1_sim::physics::integrate`):

| Step | What | Routines, cells |
|---|---|---|
| Velocity | `v += force / mass`, each component stored | `phys +0x08`; `0x1f0a78` |
| Angular velocity | `w += (R^T I^-1 R) torque`, `R` the rows forward, `up x forward`, up | `0xb64a0`, `0xb5780` twice, `0xb5aa0`, `0xb5710`; `I^-1` the second inertial matrix (`phys +0x60` block, `+0x24`) |
| Turn | forward and up turned by `w` about its axis (`fsin`, `fcos` of its length), forward normalised, up made square to it | `0x81070`: `0x11120`, `0xb6090`, `0xb5e40` |
| Write | velocity `+0x18`, angular velocity `+0x3c` | |
| Sweep | up to four passes; each mass point's model position (`phys +0x78`, `+0x38`) through the moved frame, a ray (`0x1721b0`, flags `0xc0a1`, the object ignored) from where `0x83970` put it | the earliest `t` wins; the hit mask goes to `+0x478` |
| Hit | `t' = max(t - 0.0078125 / abs(n . move), 0)` (0.03125 when `n . move` is 0); a velocity into the surface loses `(1 - t')` of its normal part and the target is re-aimed; `w *= t'`; turn again from the unmoved pose | `0x1f0ff0`, `0x1f0fb0` |
| Place | no hit: position, forward, up (`0x8eb90`, then the cluster bookkeeping `0x8c9d0`, `0x8ddf0`, `0x8e970`); a fourth pass that hits leaves the pose | |
| Flags | `+0x04` bit 5 at rest (every point slow, three or more on the ground, none foreign, the squared lengths of `v`, `w`, `dv`, `dw` at most `0x1f0c18`, `0x1f0fec`, `0x1f0fe8`, `0x1f0fe4`); bit 1 any ground; bits 2 and 3 any water; bit 4 all water | `0x821b6` to `0x82370` |

A byte at `0x2e360c` (zeroed data; read only at `0x81d19`) skips the sweep
and places the moved pose at once (**S**: a debug global).

The physics entry branches on the sign of `phys +0x00` (**E**, `0x84d40`):
positive runs one large routine (`0x824b0`), otherwise the staged path 3a to
3e. The port covers both (`h1_sim::physics::single` for `0x824b0`).

`0x824b0` (**E**; port `h1_sim::physics::single`), against the staged path:

| Step | What | Routines, cells |
|---|---|---|
| Frame | scale 1, forward, `up x forward`, up, the object's position (the centre of mass); a point is placed from its offset from the centre of mass | `0xb68b0`; `0x826d2` |
| Weight | `-(g * mass)`, `g = GRAVITY * phys +0x1c` stored first; the fourth argument's force copied in (its z added), the fifth's torque copied | `0x82519`, `0x8261b`, `0x8263e` |
| Points | as `0x83970`, but the ground spring only when `phys +0x24` is positive, from the `phys` words (no `matg` rows), the friction scales times 0.125 on material type 31, the air lift `(abs(v . forward) * input) * mass`, no hover bit | `0x82a92` to `0x83386`; `0x1f0c20` |
| Velocity | `v += force / mass` (none for mass 0) | `0x833ff` |
| Angular velocity | `w += torque / I`, `I` about the torque's axis: per point `(abs(offset - (axis . offset) axis)^2 + 0.4 r^2) * point mass * phys +0x04`, summed; none when the torque is under 1e-4 or `I` is 0 | `0x8343c` to `0x83596`; `0x1f0bdc` |
| Place | position `+= v`, unswept; the leaf and cluster bookkeeping (`0x17a8b0`, `0x8c9d0`, `0x8e970`) | `0x83598` to `0x83677` |
| Turn | forward and up about `w / abs(w)` by `abs(w)` stored to a dword (`fsin`, `fcos`), `0xb11a0`; forward normalised, up made square to it and normalised | `0x8367c` to `0x83814`; `0xb11a0` |
| Flags | as `0x81b90`'s (`+0x04` bits 1 to 5), the squared new velocities summed x first | `0x83816` to `0x83955` |

The queued cells (`+0x460..+0x474`) are neither read nor cleared, `+0x478`
is not written and `0x84c00` does not run.

### Biped step

Order is Halo 1's biped update (`0x0004c980`, **E**), the update slot of the
biped type definition at `0x001fc228`, read instruction by instruction for
slice 13 (`h2 disasm` on the extracted `default.xbe`). The handle comes in
`ecx`; both exits answer 1 (`0x4cd19`, `0x4cd29`). Roles still marked **S**
are read from call shape; their slices confirm them.

| # | Stage | Halo 1 routine |
|---|---|---|
| 1 | Parent branch (`+0xcc` not -1): in a vehicle (the parent's `+0x64` is 1) the seat routine and the seat's own (`+0x1b8` bit 6), then a dismount test; a biped parent sets a flag. Skips 2 to 9 | `0x4b580`, `0x428f0`, `0x425d0` (**E** call order, roles **S**) |
| 2 | Orientation: forward and up by kind (flying, climbing, limp, upright) | `0x478d0` (**E**, ported) |
| 3 | The head: desired facing `+0x1d4` flattened unless the biped flies or climbs, the turn mode `+0x42a` from the animation turn byte `+0x253` (table `0x4cd3c`), throttle `+0x228` under 0.1 cleared, the counters `+0x459` and `+0x45a` of `+0x424` bits 0 and 1 | inline (**E**, ported) |
| 4 | Facing: forward turned toward the desired facing, or the turn request byte (2, 3) for the animation; not for a limp biped (`+0xb6` bit 2) | `0x48090` (**E**, ported with its flying head and `0x3d320`) |
| 5 | Physics: the throttle to a velocity, ground, air or limp handling, then move and slide | `0x4b9d0` (its throttle branch at `0x4bc90` reads `+0x228`), `0x49600` (**E**, ported, slice 14) |
| 6 | Ground fit (limp), the airborne stage (`+0x424` bit 0), `+0x460` or `+0x424` bit 1 stages | `0x4a9f0`, `0x48e10`, `0x4b410`, `0x4b3a0` (**E**, ported, slice 15) |
| 7 | Melee timer `+0x45d`, then `0x4b000`, `0x49280`, `0x493e0` | (slice 15) |
| 8 | The unit animation update; its answer 1 launches the jump | `0x41b40` (**E**), then `0x4b170` (**E**, ported: the only reader of the super jump cheat byte) |
| 9 | A limp biped at rest (`+0x04` bit 5) counts its ticks in `+0x6c` | inline (**E**, ported) |

`0x478d0` (`eax` the handle; **E**):

| Biped | Forward and up |
|---|---|
| flying (`bipd +0x2f4` bit 2), not limp | up made square to forward and the world's up, turned about forward by `+0x468` (the cosine in a register, the sine stored) |
| climbing (bit 6), not limp | with a surface (`+0x430` not -1), up turned toward the normal `+0x46c` about `up x normal` by 10 degrees (`0x1f0d68`), the normal itself when that passes it, about forward when they are opposite; forward square to it, from the old up when forward is parallel |
| limp, not airborne | up and forward turned by `acos(up . normal)` about `up x normal` (`0x1d05c`, the CRT's `acos`), unless within `1e-4` |
| otherwise | forward's z cleared and normalised (the world's forward without length), up the world's |

`0x48090` (stack: handle, the two request bytes; **E**): nothing with the
animation state `+0x257` at 0. The wanted direction is the desired facing's
x and y (`0x110d0`), or for a climbing biped `(up x facing) x up`; the sine
and cosine of the angle to forward pick: turn mode 1 or `bipd` flag bit 0,
forward turned by `bipd +0x2f0` over 30 and snapped onto the wanted
direction when the sine changes sign (no turn with control flag bit 8);
turn mode 0, the request 3 or 2 when the cosine is under `bipd +0x4c8` (0.99
with control flag bit 5), held back by state 5, unit flag bit 14, control
flag bit 8 and the unit flag bit 20 of `bipd +0x17c`. A cosine under -0.9
takes the side from the animation turn byte.

`0x4b170` (stack: handle; **E**): refused when airborne or `+0x460` is 1.
The speed is `bipd +0x3b4`; a player's (`+0x1c8`) times `1 - [[0x39be4c]
+0x174] +0x84 x +0x3d4`, times 4 under the cheat byte `0x2fab54`. Up times
the speed less the velocity along up is added when that is positive; an
actor (`+0x1a8`, else `+0x1a4`) aims it through `0x157fb0` (answers 1 on
every path); airborne set, `+0x45c` cleared, `+0x430` -1, effect 4 at
contact points 0 and 1 (`0x4af60`).

Being thrown is not a separate path: an impulse (a blast, a Havok vehicle
contact) changes the object's velocity, and stages 5 and 6 carry it as
airborne movement. Flying bipeds use the branch of stage 5 that Halo 1 uses.

## Collision queries

| Halo 1 query | Halo 1 routine | Used by | Ours |
|---|---|---|---|
| Ray, with material | `0x1721b0` | biped ground and step checks, vehicle stuck checks | `sim_collision_bridge::queries::query::trace` with structure-only flags; `QueryResult.material` |
| Collision features in a sphere | `0x171f10`, with `0x88110`, `0x868f0` | biped slide, mass point ground probe | new `sim_collision::queries::features::in_sphere` |
| Test a sphere or segment against gathered features | `0x86720`, `0x864c0` (**S** on which is which) | ground probe, vehicle and biped moves | new, in `h1_sim::world`, pure arithmetic |
| Depth of a point below the cluster's water plane | `0x58020` | mass point buoyancy, hover over water | new public `sim_collision::queries::liquid::depth`, from the private `liquid()` in `sim-collision-bridge/src/queries/query/clusters.rs` |
| World bounds | scenario cell read in `0x39450` | flying ceiling | the structure's world bounds |

## Oracle (rig)

| Piece | Where and how |
|---|---|
| Image | Halo 1's `default.xbe` from `H1_ISO` through `xiso`, analysed and lifted as reached (`lifted::code::Original`); `lifted::image::Image` is pinned to the Halo 2 image, so the rig loads its own (`tests/oracle/rig.rs`) |
| Memory | the image's RAM, one map's tag data (`a50`) at its `metadata_base` (`tests/oracle/tags.rs`), the first 64 KiB unmapped so a null pointer faults; the rig records every offset the routines touch in the object's block |
| Game state | a hand-built object table with one vehicle: table `0x2fc6ac` (data array, element block at `+0x34`, 12 bytes an element, the object at `+8`), tag index `0x39ce24` (**E**). The object's links (`+0xb4` to `+0xd0`) are -1; position, velocity, forward, up, angular velocity are `+0x0c`, `+0x18`, `+0x24`, `+0x30`, `+0x3c` (**E**) |
| Collision | answered from the analytic `World` (one plane); the port gets the same plane |
| Compare | pose, velocity and per mass point state (`0x130` bytes each) every tick, bit for bit |

Routines intercepted at entry (`Hook::Answer`, in `tests/oracle/mod.rs`):

| Routine | Stands for |
|---|---|
| `0x171f10` | features in a sphere: 1 when the plane is within the radius |
| `0x86720` | test the point against the gathered features: depth, the plane, no owner, no material |
| `0x1721b0` | ray with material: the first front-to-back crossing of the plane |
| `0x17a8b0` | BSP leaf at a point: -1, so `0x58020` takes its no-liquid answer |
| `0x8ddf0`, `0x8e970` | cluster bookkeeping at the end of `0x8eb90`: the object is listed nowhere |
| `0x8d320` | objects near a box (Havok's job): none |

`0x8eb90` writes the pose and is not intercepted; the oracle reads the pose
after each tick.

The tick's x87 control word is `0x027f` (53-bit precision, round to nearest,
exceptions masked) (**S**: the game thread is not observed). The image's only
`fldcw` sites are in the C runtime and none of the tick's routines writes the
word, so a run is under the word it enters with. A trajectory is
bit-identical between `0x027f` and `0x037f` over 120 ticks and differs from
tick 0 under `0x007f` (24-bit). The compare is therefore bit for bit, and
the port reproduces the 53-bit register chains rather than one f32 rounding
per operation.

| Level | Entry run on the interpreter | Checks |
|---|---|---|
| 1 | `0x83970`, `0x81b90`, `0x81160` | the mass point kernels, one call each |
| 2 | `0x84d40` | a body falling, tumbling, resting, pushed (the queued cells and the entry's force and torque arguments), driven by scripted powered inputs (`tests/h1_oracle_entry.rs`); floating needs a water answer the rig does not give (the leaf routine answers -1) |
| 3 | `0x39450` | the whole update with its tail's callees answered and the globals zeroed (`tests/h1_oracle_vehicle.rs`): the turret dropped to rest and righted from its side, the warthog at rest, at full throttle, braking, turning and righted (slice 9) against `h1_sim::vehicle::step`; the head alone on a driven warthog and scorpion against `h1_sim::vehicle::head`; the ghost (`tests/h1_oracle_vehicle_hover.rs`) hovering at rest, at full throttle and braking, turning, strafing and dropped upside down, against `h1_sim::vehicle::step` with the hover word (slice 11); a driven vehicle of each other type as its slice lands |
| 4 | `0x478d0`, `0x48090`, `0x4b170` | a biped turning, jumping and falling with the move stubbed to a free plane, a limp, a climbing and a flying biped (`tests/h1_oracle_biped.rs`); `0x4b9d0` joins with slice 14 |

## Parity cases

Each case is an oracle test on the analytic world and, where a level exists,
an `h2 parity` check on a converted level through the agent API
([parity.md](../../h1-runtime/parity.md)). Reference numbers come
from the oracle run on the owner's disc, never from this page.

| Case | Object | Measured |
|---|---|---|
| Top speed, forward and reverse | each vehicle type | steady speed on a flat plane |
| Acceleration and braking | each vehicle type | ticks to top speed, stop distance |
| Turning circle | wheeled, tread (turn in place), hover | radius at full lock, yaw rate |
| Hover height | hover, flying at rest | rest height on a plane and over a step |
| Slope | wheeled, tread, biped | steepest slope climbed, slide angle |
| Water | each vehicle type, biped | float depth or sink, speed in water |
| Flip and land | wheeled, hover | settle pose and ticks after a drop upright, on a side, inverted |
| Flight | plane, fighter | climb rate, ceiling, cruise speed, bank |
| Jump arc, fall | biped | apex, air time, fall time, landing thresholds |
| Walk and crouch | biped | top speed, acceleration, strafe and backward speed |
| Thrown | biped, vehicle | path after a fixed impulse |
| Riding | biped in each seat | the rider stays on its seat marker through a turn and a jump |

## Evidence

All **E** are read with `h2 disasm` and `h2 graph` on Halo 1's `default.xbe`
(`h2 extract-xbe disc/halo1.iso <out>`; `h2 analyze --functions`).

| Point | Address | Label |
|---|---|---|
| Object type definitions: object, unit, biped, vehicle | `0x1fc0d8`, `0x1fc180`, `0x1fc228`, `0x1fc2d0` | **E** |
| Vehicle update; type switch and table | `0x39450`; `0x399a3`, `0x39cf8` | **E** |
| Type control routines | `0x392e0`, `0x391c0`, `0x38e90`, `0x38ac0`, `0x37ff0`, `0x37f80` | **E** (table targets), names **S** |
| Fighter helpers | `0x37760`, `0x37ab0`, `0x36d20` | **E** (callees of `0x37f80`) |
| Vehicle common tail; function export; vehicle pose | `0x37330`, `0x369f0`, `0x37520`, `0x35630`, `0x36870`; `0x35a70`; `0x36500` | **E** (call order and roles, from their bodies); the tag fields' names **S** |
| Physics entry and its branch on `phys +0x00`; single-routine path | `0x84d40`; `0x824b0` | **E** |
| Staged path | `0x81900`, `0x83970`, `0x81b90`, `0x84c00`, `0x81160`, `0x846e0` | **E** (call order), roles **S** |
| Mass point ground probe | `0x82380` | **E** (calls `0x171f10` then `0x86720`) |
| Queued force and torque on the object | `+0x460` to `+0x474` | **E** (`0x84d40`) |
| Gravity cell and readers | `0x1fb648`; `0x35fb0`, `0x37760`, `0x38ac0`, `0x492f0`, `0x49600`, `0x4b580`, `0x80720`, `0x81160`, `0x824b0`, `0x83970` | **E** |
| Water depth of a point | `0x58020` | **E** (cluster, its plane, a flag of the fog tag) |
| Ray test; collision result layout (type `+0`, `t` `+0x14`, point `+0x18`, plane `+0x24`/`+0x30`, material `+0x34`, owner `+0x44`) | `0x1721b0` | **E** (38 callers), role **S** |
| Features in a sphere; feature tests | `0x171f10`; `0x86720`, `0x864c0`, `0x172940`, `0x172bf0` | **S** |
| BSP leaf at a point | `0x17a8b0` | **E** (ecx the BSP, edx the point) |
| Unit update; biped update | `0x44ad0`; `0x4c980` | **E** |
| Biped orientation, facing; physics, move and slide; jump | `0x478d0`, `0x48090`; `0x4b9d0`, `0x49600`; `0x4b170` | **E** (orientation, facing and jump read whole; the rest call graph, roles **S**) |
| Biped constants: world vectors, tick, thresholds | `0x206f90` to `0x206f9c` (zero, forward, left, up), `0x1f0aac` (1/30), `0x1f0d70` (-0.9), `0x1f0d74` (0.99), `0x1f0d78` (0.01), `0x1f0d68` (10 degrees, a double), `0x1f0b50` (4), `0x1f0af8` (1e-4, a double) | **E** |
| Biped placement test (seat exit, teleport) | `0x4aa90` | **S** |
| Turret call: `0x84d40` takes `(handle, 0, mass point state array, 0, 0)`, each state `0x130` bytes, cleared by `0x83970` | `0x39b92` | **E** |
| Physics frame: handle, `phys` pointer (`vehi +0x8c`), mass point count at `phys +0x74` | `0x81900`, `0x83970` | **E** |
| Placement: `0x8eb90` writes the pose, then `0x8ddf0`, `0x8e970` list the object in clusters | `0x81b90` | **E** |
| Integrate helpers: basis, 3x3 product, transpose, matrix times vector, axis-angle matrix, rotate, normalise, turn | `0xb64a0`, `0xb5780`, `0xb5aa0`, `0xb5710`, `0xb6090`, `0xb5e40`, `0x11120`, `0x81070` | **E** |
| Entry arguments: handle, powered inputs, mass point records, a force and a torque to add (each may be 0); the queued cells added then cleared | `0x84d40` | **E** |
| Object against object with no other object: `0x172de0`, `0x81900`, `0x8d320` answers none, nothing written | `0x84c00` | **E** |
| Cells: object table, tag index, game globals, scenario | `0x2fc6ac`, `0x39ce24`, `0x39be4c`, `0x39be58` | **E** |
