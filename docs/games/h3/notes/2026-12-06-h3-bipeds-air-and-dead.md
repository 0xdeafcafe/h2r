# Halo 3 bipeds: airborne, jump, landing, dead (2026-12-06)

Readings for [h3-bipeds.md](../bipeds.md), slice 7. Read on 2026-12-06 from
the `h3` project (read-only copy, no analysis), with the probe `disr` (a
linear disassembly of an address range, defining instructions on the way)
and `dec`, after the steps in the
[research note's Reproduce paragraph](2026-12-06-h3-bipeds-research.md);
the no-return flag was also cleared on `0x82593d00..0x82593e00`. The base
commit is the merge of slice 6 into the cf441f71 line. Where this page
differs from the research note or the ground-solve note, this page is
right. `in` is the input record (`0x820e1640`), `motor` the biped's motor
block (`object + short[object + 0x166]`), `def` the `bipd`.

## Findings that change earlier pages

| Item | Reading |
|---|---|
| Root motion ×30 | not at `0x820e22a8`: that routine only reads one animation sample (frame data of types 1, 2 and 3). `0x820e1da0` weights each blend animation by `int16 / 8192` (`0x820e6368`, the constant `0x82000a04`). The ×30 is `0x822faf30`: `f31 = anim[+0x14] × 30.0` (`0x8202af7c`), then the per-frame motion `× f31`. The `30` is verified; the playback rate `+0x14` is a factor the host's root motion carries |
| Speed scale twice | `0x820e1640` stores the animation velocity times `in +0x20` into `in +0x154..+0x15c` (`0x820e1aa0..0x820e1ac8`); the ground solve multiplies by `in +0x20` again (`0x820e7ff4`) and so does the airborne branch (`0x820e7b98`). The speed scale applies twice for a stunned player. `h3_sim::ground` applies it twice too |
| Air steering | The airborne selector comes from `r7` at `0x82386084`, stored by `0x8236e33c` at caller +127. The ground path clears it at `0x82384ab4`. Both paths use the animation velocity during ordinary movement. |
| Motion suppression | The check at `0x820e1a74` uses callee +351, or caller +111 after the 240-byte frame. The store at `0x8236e348` reads unit-part flag bit 2. Death and ping paths set this flag at `0x82388b14` and `0x82396de8`. Resurrection clears it at `0x82386a88`. The host's airborne animation bit has a different meaning. |
| Gravity | `in +0x14c` is the world gravity (a global float at `thread + 0xe4`) times a scale (`0x8236e240..0x8236e254`); see Gravity below |
| Air acceleration | `in +0x164` is 0 unless the ground build `0x820e6e60` stores `matg player_information +0x24` (`0x820e707c`: a `use_player_physics` biped outside the state `0xb6`); `0x820e1640` defaults it to 0 (`0x820e1a58`) |

## Airborne update (`0x82385fa0`)

| Step | Reading |
|---|---|
| Counter | motor byte `+0xb`, one up while below `0x7f` (signed) |
| `0x82386188` | the about-to-land ray: a player's biped only, counts motor byte `+0xa` (to `0xfe`) while a ray from the feet down meets ground within the time the fall takes, and plays an animation action at the landing time (`0x82352f98`); animation and a `sim-collision` ray, not ported |
| `0x823857a8` | the airborne facing: turns `object +0x60` (forward) toward the aim `object +0x190` by `dt × def +0x30c`; the facing stays Halo 2's, not ported |
| Build | `0x820e6c18(f1 = 0, h, in, out, 0, 1)`: its sixth argument 0 is the speed scale not forced to 0, its seventh, 1, asks for the gravity scale; `0x8236df68` then fills the common input `0x820e1640` and the ground build `0x820e6e60` through the physics mode jump table `0x8236e3b4` |
| Velocity | the airborne branch of `0x820e7a38`, below |
| Landing | `0x823864b8` (the mode's last function): `0x8210b210` (the move's evaluation, which also takes the crouch step `0x8236e968`, clamped 0 to 1, `0x8210b2d0..0x8210b310`) finds ground, and the physics mode byte `+0x4c2` is 1 and the evaluation's flags bit 1: the transition is to the ground mode (record id `0xe`) with the landing speed `object +0x538` at `+0x28` |
| Enter, exit | `0x82385640` zeroes motor halfwords `+0x4`, `+0x8`, sets the physics mode to 1, sets animation floats `+0xc..+0x14` (from the vertical speed against `0.0001`: up, 0 and 0; else `0.25` and `0.5`) and `+0x18` to 0; `0x82385780` zeroes `object +0x6b2` |
| Ground enter `0x82382e48` | motor `+0x4`, `+0x8`, `+0xa`, `+0xe`, `+0x1d`, `+0x22`, `+0x23`, `+0x25`, `+0x26` to 0, `+0x1e` to `0x7f`, `+0x20` to `0xffff`; the airborne count `+0xb` is not touched |

### The airborne branch of the solve (`0x820e7b58..0x820e7c3c`)

```text
a = animation velocity (in +0x154..); s = in +0x20; f = forward.xy
bx = fmsubs(f.x, a.x, f.y·a.y);  by = fmadds(a.y, f.x, f.y·a.x)
want.x = s·bx − v.x;  want.y = s·by − v.y
want.z = brake and −v.z < 0 ? −v.z : 0          (brake = in flag bit 11)
change = limit(want, v, accel = in +0x164, brake)       0x822b19f8
out = v + change;  out.z = fnmsubs(dt, in +0x14c, out.z)    (one fused operation)
```

No moving-ground cap runs in the air: `0x820e81e4` skips it when the
definition flag `+0x38c` bit 2 or `in` flag bit 2 is set.

## Gravity

| Piece | Reading |
|---|---|
| `0x823463c0(object)` | `s = 1.0` (`0x820221fc`); `bipd +0x40c` above 0: `s = it`; `object +0x6a8` above 0: `s = it × s` |
| `0x8236df68` (`0x8236e1f4..0x8236e258`) | a player (`object +0x17c` set): `s` is the traits' gravity (`0x820f0748`, a table by a traits byte); any other: `0x823463c0` when the build's seventh argument is set, else 1; `in +0x14c = s × world gravity` (`fmuls`) |
| The dead update's build | its seventh argument is the falling test `0x82389ea0` |

`gravity_scale` 0 therefore means 1 (the first test is `> 0`), settled.
`airborne_reaction_time_scale` (`bipd +0x404`) has one reader in the code
this slice reached: `0x82385420`, below.

### Default Slayer jump

Read on 2026-12-12 at `8772ab8458` using the retail XEX and all 11
multiplayer maps on `disc/halo3.iso`. To reproduce, disassemble the ranges
below and follow the big-endian tag blocks in each map as in the
[research note](2026-12-06-h3-bipeds-research.md).

| Input | Retail reading |
|---|---|
| World gravity | `0x8222623c..0x82226274` loads `0x40857af5` from `0x82035894` (4.1712594 wu/s²) and stores it through the thread's `+0xe4` pointer. The movement build loads that float at `0x8236dfc8..0x8236dfe0` and multiplies by the scale at `0x8236e254`. |
| Player gravity | In `wezr` (`multiplayer\game_engine_settings`), find `variant_name_slayer` in the `+0x10` block (stride `0x50`). The map override at `+0x2c` names the default traits at `+4`. Find that row in the `+4` traits block (stride `0x40`). Its movement bytes at `+0x1c` are `05 03 03 00`. Gravity byte 3 selects `1.0` from `0x820221fc` via `0x820f0748` and `0x820f07c0`. |
| Launch speed | Both `mp_masterchief` and `mp_elite` have `bipd +0x318 = 3.08` wu/s. With no stun the multiplier at `0x82384f1c..0x82384f30` is 1. |
| Mode change | `0x823855d4` calls the jump gate. A nonzero result branches at `0x823855e0` to `0x823855f8` (return 1), skipping the leave test at `0x823855e8`. The five-tick walk-off grace only applies when the jump did not launch. |

In the port, `step_host::finish` moves the pill by the new velocity divided
by 30. A standing jump on a static floor moves at launch speed on tick 1.
From tick 2 each step subtracts `g / 30` from vertical velocity.

The expected rise peaks at 1.188746 wu on tick 23 and the pill meets the floor
on tick 46. The `h3-sim` test
`a_slayer_jump_takes_the_full_arc_from_launch_to_floor_contact` checks
the velocity, pill height and mode along that arc.

For the game check, stand still on level ground on Guardian and send
`{"player":0,"ticks":60,"steps":[{"buttons":["a"],"ticks":1}]}` to
`probe.move`. Check `model = halo3` and start counting from the first
`slide.velocity_in[2]` near 3.08. That row should show `store.h3.mode`
`airborne`, with the next row's velocity near 2.941 wu/s.

## Jump (`0x82384e48`) and its gate (`0x82385110`)

| Item | Reading |
|---|---|
| Entry | returns 0 when motor halfword `+0x20` is 1 or the physics mode byte `+0x4c2` is 6 |
| `jv` | `bipd +0x318`; with `object +0x17c` set `jv = fnmsubs(pi +0x38, object +0x390, 1.0) × jv` |
| `0x8209fcb8`, `0x8209ff18` | the object's position (its topmost parent's); the ground object's velocity at it, `linear + ω × (position − centre)` (`0x8209ff18(object, position, out, out, 0, 1)`), true when a ground object holds the biped |
| Lift | `v_rel = v − ground` (when held); `d = fmadds(up.x, v_rel.x, fmadds(up.z, v_rel.z, up.y·v_rel.y))`; below `jv` (`!(d >= jv)`): `v = fmadds(up_i, jv − d, v_i)` on the object's own velocity `0x8209cb80` |
| Player hook | with `object +0x16c` set: `0x82516748(player, object, flag, jv, &v)`; it returns 1 on every path, so a jump is never refused. When the player's state `+0x388` is none and flag `+0x6b8` bit 6 is set it replaces `v` by `(p+0x83c × p+0x844, p+0x840 × p+0x844, p+0x848)`; then, with a ground object, `v += ground` (`0x82385040..0x82385068`: players only) |
| After | `0x82122330(object, 4, 2, 1.0)` (an event), motor `+0x1e = 0`, the velocity is set (`0x820e2b70`), the damage response `matg falling_damage +0x24` (`jumping_damage`) is applied through `0x8223e4b8` with the direction `−object[+0x1a8..]` |
| Gate `0x82385110` | motor `+0x1e` one up to `0x7f`; `object +0x188` bit 1 (jump held); a player also needs `object +0x491 (signed) < trunc(30 × 0.3 + 0.5)` = 9 (`0x82022518`); `dt × (+0x1e) > 0.16` (`0x8202908c`); then the launch, and on success `object +0x491 = 9` |
| `0x8210b210` flag | the ground transition `0x82385508` passes 1 to the evaluation while `dt × (+0x1e) < 0.16` |

The writer of `object +0x491`'s decrement was not found (the scan only sees
code Ghidra had analysed); `jump_gate` takes it as an argument.

## Landing (`0x82385230(object, speed)`)

As the research note's pseudocode, with these readings:

| Item | Reading |
|---|---|
| Bounds | `bipd +0x324` soft, `+0x328` hard, `+0x32c` hard top; times `+0x31c` soft, `+0x320` hard |
| Forced | `object +0x448` bit 1: hard, `x = top`, `range = top − hard`; the bit is cleared |
| Not forced | `speed < soft` or `speed ≤ 0` (`0x8202251c`): none. `speed < hard`: soft, `x = speed − soft`, `range = hard − soft`. Else hard, **`x = speed`** (confirmed: `0x8238531c..0x82385328`), `range = top − hard` |
| Damage response | `matg falling_damage +0x34` (soft) or `+0x44` (hard) through `0x8223e4b8`, before the range test, with the direction `−object[+0x1a8..]` |
| Range above 0 | `f = x / range` held to 0..1 (NaN is 0); motor `+0x20` = class (0 soft, 1 hard), `+0x22 = 0`, `+0x23 = min(127, trunc(fmadds(30 × time, f, 0.5)))`, `+0x34 = dt × speed` |
| Caller `0x82385508` | the ground mode's transition: `0x8210b210` reports a landing, the physics mode is 1 and its flags bit 1 is set: `0x82385230(object, object +0x538)`; then the jump gate `0x82385110`. A successful launch or, failing that, a true leave test `0x82385420` enters airborne mode |

## Leaving the ground (`0x82385420`)

`seconds = 0.18` (`0x82035d3c`); `bipd +0x404 > 0`: `seconds = scale × seconds`.
False when `object +0xac` bit 9 is set (the fixed-velocity flag of
`0x8209cb80`) or the evaluation flag `+0x4c0` bit 1 is clear. Otherwise true
when motor byte `+0x1d` (signed) is at least `trunc(fmadds(30, seconds, 0.5))`
and the physics mode byte `+0x4c2` is 1. The ground update `0x82384920`
counts `+0x1d` (to `0x7f`) while `+0x4c0` bit 1 is set, else zeroes it, and
`+0x25` likewise for bit 0.

## Dead update (`0x82388e48`)

| Step | Reading |
|---|---|
| Counters | with `+0x4c0` bit 1 clear (contact): motor `+0xd` one up (to `0x7f`); at `trunc(fmadds(30, f, 0.5))` ticks, `f = 0.066` (`0x82028f08`; `0.3` when motor `+0x18` is 1), `+0xc = 0`. With the bit set: `+0xc` one up, and at `0.18` s's ticks `+0xd = 0` |
| Falling `0x82389ea0` | true when `object +0xac` bit 9 is clear, motor `+0xc` is at least the `0.18` s ticks and `object +0x10` (the parent) is none; the build's gravity-scale flag |
| Orientation `0x822df170` | the physics mode 3 build: blends the forward and up toward `in +0xb4`, `+0x104` once the bytes `+0xc` and `+0xd` of the block at `object +0x4c8` are above 2; orientation, not translation |
| Not read | `0x82389468` (animation and ragdoll time, motor `+0xe`, `+0xf`), `0x82388820` (the multiplayer ragdoll hand-off, when `*(r13+0x80)+0x10 == 2`), `0x82388960`, `0x82387a90`, `0x820da3d8` |
| Velocity | none from the solve: the dead biped's velocity is the physics model's under gravity (`in +0x14c`), so the port answers it `Unported` (slice 8) |

## What the port does with it

`h3_sim::air` holds each maths piece above as a function with hand-worked
tests (`air_tests`); `biped::step_with` runs the airborne mode (the solve,
the airborne count, the crouch step, a landing on `Motion::landing_speed`
that enters the ground mode) and the landing classes on a ground tick; the
dead mode answers `Unported` (`biped::DEAD_VELOCITY`), and an airborne tick
with no `Motion::gravity` answers `Unported` (`air::NO_GRAVITY`). Not
ported, each named here: the airborne facing and the about-to-land ray
(animation and collision), the player jump hook's inputs (a host's), the
damage responses (the damage lane), the dead mode's ragdoll hand-off.
