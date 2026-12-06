# Halo 3 bipeds: research (2026-12-06)

Research for [h3-bipeds.md](../h3-bipeds.md). Base commit `6cc9ef3e90`.

Sources: Halo 3's `default.xex` in the `h3` Ghidra project (no symbols,
addresses as Ghidra loads them); Assembly's retail Halo 3 plugins `bipd`,
`hlmt`, `matg` and `weap`, turned into definition text with
`scripts/h3-plugin-to-def.py` in a scratch folder (not committed); this
repository's Halo 2 definitions (`crates/formats/tags/src/defs/unit.txt`,
`hlmt.txt`, `matg.txt`) and converter (`crates/tools/h3convert/src/characters.rs`,
`objects.rs`).

Reproduce: copy `disc/ghidra/h3` to a folder whose path has no
dot-prefixed part, open the copy with `analyzeHeadless ... h3 -process
default.xex -readOnly -noanalysis` and a script that clears the no-return
flag on the register save and restore helpers (`0x8258dc00..0x8258e800`)
and disassembles past every call whose fall-through was left undefined,
then decompiles. Memory reads (`memory read`, `find bytes`) go
through `ghidra-cli` on the resident `h3` bridge, which they do not change.
The shared project was not written.

Slice 1 (the sections from [Mode updates](#mode-updates) on) used the same
read-only copy with four more probe steps: clear the no-return flag of any
function a call lands in (the floating-point save and restore helpers at
`0x82593d00..0x82593e00` are entered mid-body), clear a call's
`CALL_RETURN` flow override before healing, create a function at the
nearest `mfspr r12,LR` above an address no function holds, and scan the
executable blocks for `bl`/`b` words to an address (Ghidra's references
miss most calls). Fused operations are counted by mnemonic (`fmadds`,
`fmsubs`, `fnmadds`, `fnmsubs`) over each healed function body. Retail
tag data was read with a scratch Python reader over `h3map`'s definition
format (`disc/halo3.iso`, every multiplayer map); the `bipd`, `hlmt` and
full `matg` definitions came from Assembly's retail plugins through
`scripts/h3-plugin-to-def.py`. Slice 1 base commit `18c82e28cd`.

Marks: **E** read from the decompiled or disassembled code, or from
retail bytes; **S** inferred from use, not proved.

## Type definitions

Each object type is a record whose first word names it and whose second is
its group tag. Bipeds have four parents (**E**, memory at each address):

| Record | Name | Group |
|---|---|---|
| `0x8273d030` | `object` | `obje` |
| `0x8273d220` | `motor` | none |
| `0x8273d128` | `unit` | `unit` |
| `0x8273d318` | `biped` | `bipd` |
| `0x8273d410` | `vehicle` | `vehi` |

The `biped` record lists its parents at `+0xac..+0xb8` (object, motor,
unit, biped); the vehicle's at the same offsets. Function slots of the
`biped` record that are not the shared no-op `0x825bec98`:

| Slot | Function | Seen doing | Role |
|---|---|---|---|
| `+0x30` | `0x82345180` | | **S** |
| `+0x34` | `0x823451d8` | | **S** |
| `+0x38` | `0x82345248` | clears biped `+0x6ac..+0x6b3`, calls `0x823454e0` | new (**S**) |
| `+0x3c` | `0x823451d0` | `addi r4, r4, 0x6c` then branch to `0x82321558` | **S** |
| `+0x4c` | `0x820e5950` | per tick: parent and seat test, timers, counter `+0x491` held at `0x7f`, the mixing board, `0x820e6100`, root offset `0x82345300` | update (**S**: the walk that calls it) |
| `+0x50` | `0x820e6238` | calls `0x820e6260` | **S** |
| `+0x5c` | `0x820ea3a0` | function values; export `0x23a` is \|velocity (`+0x78`)\| over `bipd +0x420` | function export (**E**) |
| `+0x74` | `0x82110ee8` | clears a held object at `+0x44a..+0x460` | **S** |
| `+0x88` | `0x82345e80` | resets aim and look vectors unless `bipd +0x38c` bit 3 | **S** |
| `+0x9c` | `0x8210dff8` | | **S** |
| `+0xa0` | `0x823454e0` | called by `+0x38` | **S** |

`0x820a1fd8` initialises a unit's runtime fields and reads the unit
definition's grenade type and count (`+0x284`, `+0x286`): unit creation
(**S**).

Biped object fields read on the way (**E**): the motor mode byte `+0x4c2`
(values 1 to 6 seen), the velocity `+0x78`, the throttle `+0x1f0..+0x1f8`
(`0x820e6100`), the mode word at `object + [object + 0x166]`.

## The motor system

Halo 3 runs a biped through a motor: a mode (ground, airborne, dead, and
so on) and the tasks that mode allows. `0x8236d448` reads the mode word
and indexes the pointer array at `0x8273cac8` (**E**).

Each task is a `0x20`-byte record: an index, its name, then its functions.
Each mode's functions sit in the table at `0x8279dd18..0x8279e0f8`, right
before the mode's task list and count (**E** for the layout; which slot
is the per-tick update is **S**, by the vehicle mode, whose slot after the
shared `0x8236d448` is `0x82390550`, the function that calls the vehicle
physics dispatcher `0x820f1b88`).

| Mode (by its tasks) | Task list, count | Functions in order (update **S**) |
|---|---|---|
| ground | `0x8273c5e0`, 29 | `0x82382e48`, `0x82382f48`, `0x8236d448`, update `0x82384920`, `0x82385508` |
| airborne | `0x8273c440`, 12 | `0x82385640`, `0x82385780`, `0x8236d448`, update `0x82385fa0`, `0x823864b8` |
| dead | `0x8273c3e8`, 6 | `0x82386f90`, `0x82388628`, `0x82387060`, `0x8236d448`, update `0x82388e48`, `0x82389220`, `0x82389ea0`, `0x82389f48`, `0x82389f80` |
| seated | `0x8273c320`, 10 | `0x8238a2c8`, `0x8236d448`, update `0x8238a308`, `0x8238a458` |
| flying | `0x8273c290`, 12 | `0x8238a708`, `0x8236d448`, update `0x8238aa60`, `0x8238ac08` |
| perch | `0x8273c248`, 10 | `0x8238b498`, `0x8236d448`, update `0x8238b928`, `0x8238ba88` |
| bunker | `0x8273c184`, 9 | `0x8238bdf8`, `0x8236d448`, update `0x8238be48`, `0x8238c038` |
| climbing | `0x8273c114`, 12 | `0x8238c148`, `0x8236d448`, update `0x8238c6f8`, `0x8238c998`, `0x8236f290`, `0x8236f448` |
| leap | `0x8273c0c8`, 3 | `0x8238d610`, `0x8236d448`, update `0x8238df10`, `0x8238e2e0`, `0x8238e660`, `0x8238e760`, `0x8238e860` |
| posture | `0x8273c058`, 8 | `0x8238ea98`, `0x820e0e80`, `0x8236d448`, update `0x8238eb08`, `0x8238eca8` |
| vehicle | `0x8273c008`, 12 | `0x8238f6d0`, `0x8236d448`, update `0x82390550`, `0x821c1258` |
| custom animation | `0x8273befc`, 5 | `0x82391540`, `0x823915b0`, `0x8236d448`, update `0x82391e00`, `0x82391ee0` |

The ground and airborne updates share three callees (**E**, decompiled):
`0x820e6800`, `0x820e6c18` (the movement build, **E** in
[Character physics](#character-physics)) and `0x820e8c70` (the commit). The ground
update adds `0x820e6440`, `0x82383248` and `0x82384050`; the airborne
update `0x82386188`, `0x823857a8` and `0x82385bc0`. Both end in
`0x820dc840` and `0x82358270` (**S**: the animation side).

Tasks the multiplayer bipeds use, with their first function (**E**, from
the records):

| Task | Record | Functions |
|---|---|---|
| `biped_ground_default` | `0x8273c480` | `0x82382128`, `0x82382198` |
| `biped_ground_jump` | `0x8273c4a0` | `0x82382248`, `0x82382348`, `0x820e63c0` |
| `biped_ground_dash`, `biped_airborne_dash` | `0x8273c4c0`, `0x8273c420` | `0x82385610` |
| `biped_airborne_default` | `0x8273c400` | `0x8242d298` |
| `melee` | `0x8273bbe8` | `0x82396a78` |
| `biped_stun` | `0x8273bc28` | `0x82395740` |
| `biped_accelerate` | `0x8273bc48` | `0x82396160` |
| `unit_die` | `0x8273bb68` | `0x82395508` |

`dash` is the melee lunge (**S**: `weap +0x1b0` bit 2 is named
`non_lunge_melee_dash_disabled`).

## Mode updates

Each mode update below is **E** as its mode's per-tick update. It is the
one function of its mode that builds a movement (`0x820e6c18`) and commits
it (`0x820e8c70`), at the call sites listed. The walk from the object
update to the mode table slot (through `0x8236d448`) was not traced.

| Mode | Update | Calls build, commit at | Own steps (**E**) |
|---|---|---|---|
| ground | `0x82384920` | `0x82384acc`, `0x82384b00` | timers at motor `+0x1d`, `+0x25`; `0x820e6440`; turning `0x82383248`; `0x820e6800` (teleport reset); build; ground step `0x82384050` (landing hand-off, ground tasks); commit; `0x82384620`; `0x82384780`; animation `0x820dc840`, `0x82358270` |
| airborne | `0x82385fa0` | `0x8238609c`, `0x823860d0` | `0x82386188` (about-to-land ray, below); airborne tick counter motor `+0xb` (to 127); `0x823857a8`; `0x820e6800`; build (no ground flag); `0x82385bc0` (airborne animation pick); commit |
| dead | `0x82388e48` | `0x8238909c`, `0x82389118` | `0x82389468`; ragdoll hand-off `0x82388820` in multiplayer; settle counters motor `+0xc`, `+0xd`; `0x82389ea0`; build; `0x82388960`; commit; `0x82387a90` |

Other motor modes build and commit through the same pair: `0x8238ab50`,
`0x8238b9e0`, `0x8238bf00`, `0x8238c8ac`, `0x8238dfd0`, `0x8238ebc0`,
`0x82391e7c`.

The motor state is at `object + [object + 0x166]`: `+0x20` the landing
kind, `+0x22`, `+0x23` the landing ticks, `+0x34` the landing speed × dt,
`+0x1e` ticks since the jump.

## Character physics

The movement build `0x820e6c18` runs the character physics, a component
at `object +0x4c0`: `+0x4c0` flags (bit 0 from the step's result),
`+0x4c2` the physics mode, `+0x4c3` a grace counter, `+0x4c8` the mode's
data. The physics mode is not the motor mode (**E**):

| `+0x4c2` | Physics mode | Input (`0x8236df68`) | Step (`0x820abe40`) | Frame |
|---|---|---|---|---|
| 1 | ground | `0x820e6e60` | `0x820e7118` | `0x822b1b38` |
| 2 | flying | `0x820e24a0` | `0x820e2808` | `0x82300158` |
| 3 | dead | copy of `+0x4c8` | `0x822dea38` | `0x822df170` |
| 4, 5 | (unnamed) | `0x8210f0d8` | `0x822df9e0` | none |
| 6 | melee dash | target, radius `bipd +0x398` | `0x822f4c48` → `0x822f50e0` | none |

One build (**E**): `0x8236df68` fills the input record (below);
`0x820abe40` runs the mode's step into an output record; `0x820e29b8`
classifies the result for animation; `0x820e66f8` moves the object's
bounds; `0x820e6c18` sets the object's forward and up (`+0x60`, `+0x6c`)
and runs the frame function. The commit `0x820e8c70` hands the output
velocity to the object's Havok rigid bodies (`0x820e2c88` → `0x820e8f68`
linear, `0x820eb078` angular; physics instance at `object +0xa0`,
`0x48`-byte rigid body records, bodies of type 6 and 7 skipped). An object
without rigid bodies (`object +0xac` bit 7 clear) moves by
`position += velocity × dt` (`0x82318860`) and its velocity is zeroed.

**Move and collide is Havok's** (**E**). No Halo 3 routine sweeps the
biped's shape through the world: the world step integrates the rigid
body, and the character physics reads back the contact points Havok left
on it. The queries the movement makes:

| Query | Function | Use |
|---|---|---|
| contact points of the biped's rigid bodies | iterator `0x820e7880` / `0x820e7990` over `0x44`-byte points (`+0x20` height, `+0x24..+0x2c` normal) | ground in `0x820e7498`: a point below `radius + origin.z − 0.001` whose `normal · up` exceeds `cos 30°` (`0.866`) |
| ground object's surface frame | `0x8225a478` | standing on a moving object |
| ground velocity at the feet | `0x8209fcb8`, `0x8209ff18` | the jump and the input subtract it |
| a ray | `0x8209d600` | airborne `0x82386188`: a ray from the feet down `0.4` decides "about to land" for the animation |
| dash target | `0x822f4d98` | the melee dash reads the target's position and velocity |

The biped's shape is the `bipd`'s `pill_shapes` (standing and crouching),
`sphere_shapes` and `dead_sphere_shapes` (retail values below).

### Input record (`0x8236df68`, `0x820e1640`)

| Offset | Field | Source (**E**) |
|---|---|---|
| `+0x08` | physics definition | `bipd + 0x38c` (`biped_flags_2` onwards) |
| `+0x14`, `+0x18` | ground object, physics instance | |
| `+0x20` | speed scale | `(1 − player_information[+0x34] × object +0x390) × 0x8236dda0()` for a `use_player_physics` biped, else 1 |
| `+0xa0`, `+0x110` | forward, up | |
| `+0xac` | adhesion scale | `bipd.ground_adhesion_velocity_scale` when above 0 |
| `+0x14c` | gravity | the build's float argument (**S**: world gravity) |
| `+0x154..+0x15c` | animation velocity | root motion of the playing animations (`0x820e1ce8` → `0x822faf30` → `0x820e1da0`) × the animation's playback rate × 30, × speed scale (the ×30 is `0x822faf30`; [slice 7 note](2026-12-06-h3-bipeds-air-and-dead.md#findings-that-change-earlier-pages)) |
| `+0x160` | ground acceleration | `4.8` (`0x82000a1c`) |
| `+0x164` | air acceleration | 0 at the build; its later writer not traced |

The stun term: `stun = dt × object +0x492 / bipd.stun_duration (+0x334)`
feeds `object +0x390` (**E**).

**Halo 3 bipeds move by their animations' root motion** (**E**).
`0x820e1da0` sums the primary animation's movement and up to two blend
animations', each weighted, and multiplies the per-frame delta by 30;
with no movement animation (`0x820dc770` false) the wanted velocity is
zero. `matg player_information` run and sneak speeds are not read on
this path (**S** that nothing else reads them for players). `0x8236dda0`
returns `(full_speed_multiplier − 1) × ramp + traits speed`, the ramp from
`matg player_control` `seconds_to_start`, `seconds_to_full_speed`,
`decay_rate` (retail `full_speed_multiplier` is 1, so the ramp adds
nothing) and the traits speed from `0x820f0660`.

### Ground step (`0x820e7118`, `0x820e7a38`)

```text
ground_step(phys, in, out):                         0x820e7118
  if in.ground_object: frame = surface_frame(...)   0x8225a478
  else: found = ground_from_contacts(phys, in)      0x820e7498
  out.velocity = solve(phys, out, in, found)        0x820e7a38

solve:                                              0x820e7a38, 50 fused
  if !(in.flags & 1):                               ; no ground physics
    v = fwd·a.x + (up×fwd)·a.y + up·a.z             (a = speed × animation velocity)
  elif in.flags & 4:                                ; airborne
    dv = limit(speed × animation velocity − v, in.+0x164)   horizontal
    v.xy += dv.xy;  v.z −= dt × gravity
  else:                                             ; on the ground
    d = animation direction on the ground plane
        (climb_inflection_angle bends it on steep ground)
    s = |animation velocity| × slope_scale(d.z) × speed
    dv = limit(d·s − v, in.+0x160)
    unless just jumped:
      push = clamp(|v| × 0.4545 × hi, lo, hi)       (lo, hi) = (0.24, 0.468); crouched (0.12, 0.234)
      push ×= ground_adhesion_velocity_scale if > 0
      dv −= normal × push
    v += dv
  moving ground: v follows the ground, capped (0x820e83c0)

limit(want, accel):                                 0x822b19f8, 3 fused
  m = |want|; cap = dt × accel
  if reversing and m > 0.8:
    f = min(1, (m − 0.8) × 0.238); cap += dt × f² × 20
  return m <= cap ? want : want × cap / m
```

`slope_scale(z)` reads the physics definition `+0x58..+0x74`
(`bipd +0x3e4..+0x400`): `downhill_velocity_scale` beyond the downhill
cutoff, a blend to 1 at the downhill falloff, 1 between the falloffs, a
blend to `uphill_velocity_scale` from the uphill falloff to its cutoff
(**S** in the branch order; the decompiler folds the compares at
`0x820e7f60..0x820e7ff0`).

Turning (`0x82383248`, 31 fused, **E**): the facing turns toward the
wanted facing by at most `dt × moving_turning_speed` (`bipd +0x30c`);
`stationary_turning_threshold` (`+0x36c`) and `pivot_throttle_scale`
(`+0x4d8`) bound the turn in place.

### Jump (`0x82384e48`)

`biped_ground_jump`'s task function `0x820e63c0` calls it (`0x820e63d4`),
as does `0x82385200`.

```text
jump(b):                                                    6 fused
  jv = bipd.jump_velocity                                   +0x318
  if b is a player: jv = (1 − pi[+0x38] × b.stun) × jv       fnmsubs at 0x82384f2c
  v = velocity − ground_velocity
  d = up · v
  if d < jv: velocity += up × (jv − d)
  unless 0x82516748 refuses:
    0x82122330; motor +0x1e = 0; set velocity (0x820e2b70)
    matg falling_damage jumping_damage (+0x24) response
```

`pi` is `matg player_information[0]`. Assembly's plugin names `pi[+0x38]`
`stun_turning_penalty`; the jump reads it, not `stun_jumping_penalty`
(`+0x3c`). Retail holds `0.8` and `1.0` there, so the plugin's name is in
doubt (**S**).

### Landing (`0x82385230`)

The ground motor's transition `0x82385508` calls it (`0x823855cc`) when
`0x8210b210` reports a landing (it tests a `0.16` s time; **S** in
meaning), with the landing speed from `object +0x538`;
`0x82382378` also calls it.

```text
land(v):                                         soft_min +0x324, hard_min +0x328, hard_max +0x32c
  forced = object +0x448 bit 1
  if forced:          kind = hard; x = hard_max;     range = hard_max − hard_min
  elif v < soft_min:  return
  elif v >= hard_min: kind = hard; x = v;            range = hard_max − hard_min
  else:               kind = soft; x = v − soft_min; range = hard_min − soft_min
  t_max = maximum_hard_landing_time (+0x320) or maximum_soft_landing_time (+0x31c)
  response: matg falling_damage hard_landing_damage (+0x44) or soft_landing_damage (+0x34)
  if range > 0:
    f = clamp(x / range, 0, 1)
    motor.+0x20 = kind; motor.+0x22 = 0
    motor.+0x23 = min(127, int(ticks_per_second × t_max × f + 0.5))   fmadds at 0x823853e4
    motor.+0x34 = dt × v
```

Hard takes `x = v`, not `v − hard_min` (**E** as decompiled; the port
checks the disassembly). `death_hard_landing_velocity` (`+0x330`) is read
at `0x8235f624`; falling damage proper (`matg falling_damage`
`distance_damage` `+0x68`) is applied through `0x820f43c8` from
`0x820e5950`; neither path's maths was traced.

### Crouch (`0x8236e968`)

```text
crouch_step(b):                                    returns the change
  step = dt × crouch_transition_velocity (+0x370)  an AI character's own rate if set
  c = object +0x370
  if crouch held (object +0x174 bit 22): step = min(step, 1 − c)
  else: step = −min(step, c)
  physics mode 6: step = 1 − c
```

Callers `0x8210b284`, `0x8210b528`, `0x8236ecf8`.

### Melee dash (`0x82346220`, physics mode 6)

The dash task `0x82385610` calls `0x82346220(biped, target, arg, forced)`:

```text
dash_start:
  unless mode 6 already, the target is a biped and not self:
    v = velocity clamped to 1.5 (0x820e83c0)
    physics mode = 6 (0x822b1610)
    +0x4c8 flags: bit 0 forced, bit 1 target is a player, bit 4 not crouched, bit 8
    +0x4d0 target, +0x4d4 arg, +0x4d8 start position (object +0x1a8), +0x4e4 v
```

Each tick, step 6 sets the grace counter to `ticks × 0.3` and runs
`0x822f50e0` (29 fused): it tracks the target (`0x822f4d98`), budgets
ticks (`0x822f4910`: `2`, or `6` when forced, plus distance over speed,
at most `30`), steers the velocity at the target, and ends when the
target is beyond `5`, on arrival, or after `budget + 6` ticks
(`0x822f4ac8`). Its constants include `3.0`, `0.3333` and `18.85`.

## Damage

| Routine | Role (**E**) |
|---|---|
| `0x820f43c8` | apply one damage instance to an object and its parents |
| `0x8233a1f0` | damage amount from the `jpt!` |
| `0x82339fb0` | impulse (`instantaneous_acceleration`; biped threshold `0.3`) |
| `0x823396b8` | shield |
| `0x82339050`, `0x823394d0` | body |
| `0x8233d3f0` | seat scale |
| `0x823387d0` | area damage over `hlmt` targets |
| `0x8233b630` | damage section responses |
| `0x82336398` | kill |
| `0x82339c80`, `0x820f5af0` | aftermath record and bookkeeping |
| `0x820dd9e0` | per-tick update: stun countdowns, recharge (from `0x8231d080`) |
| `0x820f5770` | damage table lookup |
| `0x823362d8` | vitality at creation |

Object fields (**E**): `+0xf0` maximum body, `+0xf4` maximum shield (from
`hlmt new_damage_info[0]` `+0x28`, `+0x7c` at creation), `+0xf8` body and
`+0xfc` shield as fractions, `+0x100..+0x10c` recent damage, `+0x110`
shield stun ticks, `+0x112` body stun ticks, `+0x114` damage flags (bit 2
dead). `0x820de6a0` returns `new_damage_info[0]`.

```text
amount(dd, jpt):                                         0x8233a1f0, 2 fused
  r = jpt.damage_upper_bound[0], or a game-RNG pick between [0] and [1]
      (x = x × 0x19660d + 0x3c6ef35f; (x >> 16) / 65536)
  a = (1 − dd.scale) × jpt.damage_lower_bound + dd.scale × r
  a += dd.+0x74; a ×= dd.+0x5c
  game engine and traits multipliers

apply(obj, dd):                                          0x820f43c8, up the parent chain
  impulse; kill when the conditions call for it
  if !(dd flags 0x20) and !(jpt skips_shields): shield     0x823396b8
  if !(jpt only_hurts_shields): body                       0x82339050
  aftermath

shield:                                                  0x823396b8, 2 fused
  d = max(0, remaining); s = max(0, obj.shield)
  M = max(max_shield × difficulty(2, team), s)            0x820ca4e0
  k = table(jpt.general, jpt.specific, shield material)
  k ×= 1 / traits damage_resistance unless jpt ignores_damage_resistance
  pts = k × d;  obj.shield −= pts / M
  traits shield vampirism (+0x2d2) to the causer
  if obj.shield < 0:
    remaining = (1 / k) × (−obj.shield × M); obj.shield = 0   fmadds at 0x82339ab8
    shield depleted effect (0x823367c0)
  if obj.shield < shield_damaged_threshold (hlmt +0x90): shield damaged effect
  if pts > shield_minimum_stun_damage (+0x84), or emptied with damage left, or EMP (side_effect 3):
    obj.+0x110 = int(ticks × shield_stun_time (+0x88) / traits recharge + 0.5)

body:                                                    0x82339050, 1 fused
  pts = 0x823394d0: remaining / resistance
        × table(jpt.general, jpt.specific, material +0x80 or indirect +0xde)
  M = max_body × difficulty(1, team)
  section responses (0x8233b630)
  obj.body −= pts / M (floor 0.0001 when it cannot die)
  if obj.body × M <= 0: kill
  if pts > minimum_stun_damage (+0x2c): obj.+0x112 = int(ticks × stun_time (+0x30) + 0.5)

update:                                                  0x820dd9e0, 1 fused at 0x820de594
  shield: if +0x110 > 0: count down
          else shield += dt × shield_recharge_velocity (+0xe0) × traits recharge × difficulty(3, team)
          (above 1, traits overshield 0x821d74d8, decays)
  body:   if +0x112 > 0: count down
          else body = min(body + dt × health_recharge_velocity (+0xe4), recharge_fraction (+0x38))
```

`table` is `matg damage_table` element 0, or element 1 when the game
variant's `+0x154` bit 7 is set: the product of the armour modifiers found
by binary search for the damage group names against the armour names
(**E**, `0x820f5770`).

### `jpt!` fields the victim's maths reads

The damage code holds `jpt + 0x10` (**E**):

| Field | Offset | Read by |
|---|---|---|
| `side_effect` | `+0x10` | shield stun (EMP) |
| `category` | `+0x12` | `falling` skips the difficulty scale |
| `flags` | `+0x14` | bits 5, 6 `only_hurts_shields`, 9 `skips_shields`, 13 `ignore_seat_scale_for_direct_damage`, 17, 20 `ignores_damage_resistance`, 22 |
| `damage_lower_bound`, `damage_upper_bound` | `+0x1c`, `+0x20` | amount |
| `instantaneous_acceleration` | `+0x40` | impulse |
| `rider_direct_damage_scale` | `+0x44` | seat scale |
| `general_damage`, `specific_damage` | `+0x50`, `+0x54` | damage table |
| `custom_response_label` | `+0x58` | section responses |

Halo 3 adds to Halo 2's `jpt!` (`crates/formats/tags/src/defs/jpt_.txt`):
the named `flags` word, `stun` and `maximum_stun` (`+0x34`, `+0x38`),
`custom_response_label` (`+0x58`, which shifts the later fields by 4),
`area_of_effect_spike_radius` and `area_of_effect_spike_damage_bump`
(`+0x70`, `+0x74`), and the forward and outward velocity, radius and
exponent (`+0xd8..+0xec`).

## Fused operations

`fmadds`, `fmsubs`, `fnmadds`, `fnmsubs` per function (**E**):

| Function | Fused | Function | Fused |
|---|---|---|---|
| ground solve `0x820e7a38` | 50 | turning `0x82383248` | 31 |
| melee dash `0x822f50e0` | 29 | jump `0x82384e48` | 6 |
| commit `0x820e8c70` | 5 | speed `0x8236dda0` | 4 |
| ground step `0x820e7118` | 3 | limit `0x822b19f8` | 3 |
| amount `0x8233a1f0` | 2 | shield `0x823396b8` | 2 |
| landing `0x82385230` | 1 | body `0x82339050` | 1 |
| update `0x820dd9e0` | 1 | `0x820f43c8` | 0 |

The port keeps each fused operation as `mul_add` in the same operand
order.

## Constants

| Address | Value | Use |
|---|---|---|
| `0x82022160` | `0.866` | ground contact: minimum `normal · up` |
| `0x82000a1c` | `4.8` | ground acceleration |
| `0x8202af7c` | `30` | root motion per frame to per second (read at `0x822faf30`, times the playback rate `+0x14`) |
| `0x82026484` | `1.5` | dash start speed cap |
| `0x82024264` | `5` | dash end distance |
| `0x82022518` | `0.3` | dash grace counter, seconds |
| `0x8202490c` | `0.0001` | body floor when it cannot die |
| `0x82022dc0` | `0.5` | rounding |
| `0x8202251c`, `0x820221fc` | `0`, `1` | |

## Retail data

Read on every multiplayer map of `disc/halo3.iso` (chill, construct,
cyberdyne, deadlock, guardian, isolation, riverworld, salvation, shrine,
snowbound, zanzibar) with the plugin definitions. Every value is the same
on all eleven, and the Spartan and Elite agree (**E**):

| Tag | Field | Value |
|---|---|---|
| `bipd` (root `0x4e0`) | `jump_velocity` | `3.08` |
| | soft, hard landing time | `0.6`, `0.1` |
| | soft, hard, maximum hard landing velocity | `0.5`, `3.8`, `10` |
| | `death_hard_landing_velocity` | `0` |
| | `stun_duration`, `crouch_transition_velocity` | `1.7`, `5` |
| | standing, crouching height, radius, mass | `0.725`, `0.5`, `0.175`, `125` |
| | `maximum_slope_angle` | `50°` (radians in the tag) |
| | `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` | `0`, `0`, `0` |
| | `pill_shapes` | 2 (standing, crouching) |
| `hlmt` | `maximum_vitality`, `maximum_shield_vitality` | `45`, `70` |
| | `recharge_time`, `shield_recharge_time` | `5`, `2` |
| | `health_recharge_velocity`, `shield_recharge_velocity` | `0.2`, `0.5` |
| | `stun_time`, `shield_stun_time` | `10`, `5` |
| `matg player_information` | `+0x34`, `+0x38`, `+0x3c` penalties | `0.8`, `0.8`, `1.0` |
| | run speeds (unused on the player's path), acceleration, airborne acceleration | `2.25`, `2`, `2`; `9.6`; `1.05` |
| `matg player_control` | `seconds_to_start`, `seconds_to_full_speed`, `decay_rate`, `full_speed_multiplier` | `4`, `0.8`, `2`, `1` |
| `matg falling_damage` | harmful distance, maximum distance | `6..10`, `14` |
| | velocity bounds, maximum velocity | `6.205..8.011`, `9.479` |
| `matg damage_table` | elements, damage groups | `2`, `21` |
| `jpt!` battle rifle bullet | damage, flags | `6`, `can_cause_headshots`, `ignore_seat_scale_for_direct_damage` |

The `falling_damage` velocities are `√(2 g d)` of their distances with
`g = 3.2087` world units/s², the same for all three pairs: Halo 3's world
gravity, which a `gravity_scale` of 0 leaves unscaled (**S** that 0
means 1).

## Not traced

| Item | Lead |
|---|---|
| The walk from the object update to the mode slot | `0x820e5950` → motor → `0x8236d448` |
| The writer of the air acceleration `+0x164` and the gravity argument | callers of `0x820e1640` in `0x8236df68` |
| Death by landing speed, falling damage maths | `0x8235f624`; `0x820e5950` → `0x820f43c8` |
| `slope_scale`'s compare order | disassembly `0x820e7f60..0x820e7ff0` |
| The dead step's maths | `0x822dea38` |
| Overshield decay | `0x820dd9e0`, `0x821d74d8` |

Scanning for absolute `bipd` offsets found few readers: the character
physics fields (`bipd +0x38c..+0x43c`) are read relative to their own
struct, so a scan has to use offsets from `+0x38c` or `+0x3d0`.
`0x8240cb38` encodes a unit's network state, body and shield vitality
among it (it names `body-vitality-exists`, `shield-vitality-exists`).

## Halo 3 tag fields

From Assembly's retail plugins, read on retail data with the values in
[Retail data](#retail-data) (**E** for the fields named there; the rest
by the same definitions, whose sizes match the retail roots).

`bipd` (`object` to `+0xf8`, `unit` to `+0x30c`, the biped part after):

| Bytes | Fields |
|---|---|
| `+0x30c..+0x37c` | turning, `biped_flags`, jump velocity, landing times and velocities, stun duration, camera heights, crouch transition, autoaim and lock-on, node indices, headshot scale, area damage effect |
| `+0x38c..+0x3ac` | `biped_flags_2` (centred at origin, spherical, player physics, climb any surface, flying, not physical, dead collision group, suppress ground planes on bipeds), heights, radius, mass, living and dead materials |
| `+0x3ac..+0x3c4` | dead sphere, pill and sphere shapes (`0x70`, `0x60`, `0x70` each) |
| `+0x3d0..+0x3fc` | slope angles and scales, their cosines and sines |
| `+0x400..+0x40c` | `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` |
| `+0x410..+0x41c` | bank angle, apply and decay times, pitch ratio |
| `+0x420..+0x438` | maximum and sidestep velocity, acceleration, deceleration, angular velocity and acceleration, crouch velocity modifier |
| `+0x43c` | `flying_flags` |
| `+0x440..+0x47c` | contact points, reanimation, death spawn |
| `+0x480..+0x4ac` | leap: flags, damping, roll delay, cannonball scales and bounds, anticipation, reaction force, lobbing desire |
| `+0x4b0..+0x4dc` | ground normal damping, root offset and leaning, foot roll and pitch, pivot |

`hlmt +0x88` `new_damage_info` (`0x100` each): flags, indirect material
and section, reporting types, `maximum_vitality` `+0x28`,
`minimum_stun_damage` `+0x2c`, `stun_time` `+0x30`, `recharge_time`
`+0x34`, `recharge_fraction` `+0x38`, `maximum_shield_vitality` `+0x7c`,
shield material `+0x80`, shield minimum stun damage, stun time, recharge
time, damaged threshold `+0x84..+0x90`, three shield effects, damage
sections (`0x44`), nodes, `shield_recharge_velocity` `+0xe0` and
`health_recharge_velocity` `+0xe4` (runtime), damage seats.

`matg`: `player_control` `+0x104` (`0x88` each; the full-speed ramp at
`+0x20..+0x2c`); `player_information` `+0x158` (`0xc0` each: walking, run
and sneak speeds and acceleration, airborne acceleration, stun movement,
turning and jumping penalties, stun time bounds); `damage_table` `+0xd4`
(damage groups, armour modifiers); `falling_damage` `+0x170` (`0x78`:
distances, `jumping_damage` `+0x24`, `soft_landing_damage` `+0x34`,
`hard_landing_damage` `+0x44`, `distance_damage` `+0x68`, the velocities).
The game reads the `matg` through the pointer at `0x827cf604`, whose
offsets are the tag's plus 4 (**E**: `+0x15c` for `player_information`).

`weap`: `magnetism_angle` `+0x354`, `magnetism_range` `+0x358`,
`magnetism_falloff_range` `+0x35c`; melee damage references per hit,
lunge, empty and clang `+0x26c..+0x31c`.

## Halo 2 counterparts

Halo 2's `bipd` root is `0x314` bytes. Fields of the same name and meaning
sit at `bipd +0x1ec..+0x312` in the order Halo 3 keeps them, less the
fields below, which Halo 2 has no byte for (`defs/unit.txt`, `group bipd`):

| Halo 3 field | Halo 2 |
|---|---|
| `biped_flags_2` | `+0x264`, `physics_flags` (bits 0 to 6 named as Halo 3's; bit 7 `suppress_ground_planes_on_bipeds` has no Halo 2 bit), the start of the character physics `0x001d6d00` reads (**S** that the bits agree) |
| `climb_inflection_angle`, `airborne_reaction_time_scale`, `ground_adhesion_velocity_scale`, `gravity_scale` | none |
| `flying_flags` | none |
| `reanimation_morph_muffins` | none |
| the leap block, the ground and foot fields `+0x480..+0x4dc` | none |

Halo 2 keeps a model's damage information in `hlmt +0x60` (`0xf8` each,
`new_damage_info` in `defs/hlmt.txt`, every typed field named); the converted Halo 3 `hlmt`
(`h3convert::objects::hlmt_root_variants`) writes none.

Slice 6 re-read the ground solve and its callees from the disassembly: [2026-12-06-h3-bipeds-ground-solve.md](2026-12-06-h3-bipeds-ground-solve.md). Where it differs from "Ground step" above, it is right.
